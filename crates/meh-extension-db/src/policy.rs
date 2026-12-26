use rusqlite::{
    Connection,
    config::DbConfig,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};

pub const MIGRATIONS_TABLE: &str = "_meh_migrations";
pub const MAX_PAGE_COUNT: i64 = 16_384;
pub const BUSY_TIMEOUT_MS: u64 = 500;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyMode {
    Host = 0,
    Migrate = 1,
    RuntimeRead = 2,
    RuntimeWrite = 3,
}

impl PolicyMode {
    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Migrate,
            2 => Self::RuntimeRead,
            3 => Self::RuntimeWrite,
            _ => Self::Host,
        }
    }
}

#[derive(Clone)]
pub struct PolicyHandle {
    mode: Arc<AtomicU8>,
}

impl PolicyHandle {
    pub fn enter(&self, mode: PolicyMode) -> PolicyGuard {
        let previous = self.mode.swap(mode as u8, Ordering::SeqCst);
        PolicyGuard {
            mode: Arc::clone(&self.mode),
            previous,
        }
    }
}

pub struct PolicyGuard {
    mode: Arc<AtomicU8>,
    previous: u8,
}

impl Drop for PolicyGuard {
    fn drop(&mut self) {
        self.mode.store(self.previous, Ordering::SeqCst);
    }
}

fn is_migrations_table(name: &str) -> bool {
    name.eq_ignore_ascii_case(MIGRATIONS_TABLE)
}

fn is_sqlite_internal(name: &str) -> bool {
    name.len() >= 7 && name[..7].eq_ignore_ascii_case("sqlite_")
}

fn is_schema_table(name: &str) -> bool {
    name.eq_ignore_ascii_case("sqlite_schema") || name.eq_ignore_ascii_case("sqlite_master")
}

fn is_temp_schema_table(name: &str) -> bool {
    name.eq_ignore_ascii_case("sqlite_temp_schema")
        || name.eq_ignore_ascii_case("sqlite_temp_master")
}

fn is_autoindex(name: &str) -> bool {
    name.len() >= 17 && name[..17].eq_ignore_ascii_case("sqlite_autoindex_")
}

fn is_migrate_aux_table(name: &str) -> bool {
    name.eq_ignore_ascii_case("sqlite_sequence")
        || name.eq_ignore_ascii_case("sqlite_stat1")
        || name.eq_ignore_ascii_case("sqlite_stat4")
}

fn is_migrate_internal_table(name: &str) -> bool {
    is_schema_table(name) || is_migrate_aux_table(name)
}

fn is_reserved_table(name: &str) -> bool {
    is_migrations_table(name) || is_sqlite_internal(name)
}

fn is_denied_function(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "load_extension"
            | "fts3_tokenizer"
            | "sqlite_compileoption_used"
            | "sqlite_compileoption_get"
            | "sqlite_source_id"
            | "sqlite_offset"
    )
}

fn authorize(mode: PolicyMode, ctx: AuthContext<'_>) -> Authorization {
    if mode == PolicyMode::Host {
        return Authorization::Allow;
    }
    if matches!(ctx.action, AuthAction::AlterTable { .. }) {
        return match mode {
            PolicyMode::Migrate => authorize_migrate(ctx.action),
            _ => Authorization::Deny,
        };
    }
    if let Some(db) = ctx.database_name
        && !db.eq_ignore_ascii_case("main")
    {
        if mode == PolicyMode::Migrate
            && db.eq_ignore_ascii_case("temp")
            && matches!(
                ctx.action,
                AuthAction::Read { table_name, .. } | AuthAction::Update { table_name, .. }
                    if is_temp_schema_table(table_name)
            )
        {
            return Authorization::Allow;
        }
        return Authorization::Deny;
    }
    match mode {
        PolicyMode::Host => Authorization::Allow,
        PolicyMode::Migrate => authorize_migrate(ctx.action),
        PolicyMode::RuntimeRead => authorize_runtime_read(ctx.action),
        PolicyMode::RuntimeWrite => authorize_runtime_write(ctx.action),
    }
}

fn allow_if(allowed: bool) -> Authorization {
    match allowed {
        true => Authorization::Allow,
        false => Authorization::Deny,
    }
}

fn authorize_migrate(action: AuthAction<'_>) -> Authorization {
    match action {
        AuthAction::Select | AuthAction::Recursive | AuthAction::Analyze { .. } => {
            Authorization::Allow
        }
        AuthAction::CreateTable { table_name } => {
            allow_if(!is_reserved_table(table_name) || is_migrate_aux_table(table_name))
        }
        AuthAction::DropTable { table_name } => allow_if(!is_reserved_table(table_name)),
        AuthAction::CreateIndex {
            index_name,
            table_name,
        }
        | AuthAction::DropIndex {
            index_name,
            table_name,
        } => allow_if(
            (!is_reserved_table(index_name) || is_autoindex(index_name))
                && !is_reserved_table(table_name),
        ),
        AuthAction::CreateView { view_name } | AuthAction::DropView { view_name } => {
            allow_if(!is_reserved_table(view_name))
        }
        AuthAction::AlterTable {
            database_name,
            table_name,
        } => allow_if(database_name.eq_ignore_ascii_case("main") && !is_reserved_table(table_name)),
        AuthAction::Reindex { index_name } => allow_if(!is_reserved_table(index_name)),
        AuthAction::Insert { table_name }
        | AuthAction::Delete { table_name }
        | AuthAction::Update { table_name, .. }
        | AuthAction::Read { table_name, .. } => {
            allow_if(is_migrate_internal_table(table_name) || !is_reserved_table(table_name))
        }
        AuthAction::Function { function_name } => allow_if(!is_denied_function(function_name)),
        _ => Authorization::Deny,
    }
}

fn authorize_runtime_read(action: AuthAction<'_>) -> Authorization {
    match action {
        AuthAction::Select | AuthAction::Recursive => Authorization::Allow,
        AuthAction::Read { table_name, .. } => allow_if(!is_reserved_table(table_name)),
        AuthAction::Function { function_name } => allow_if(!is_denied_function(function_name)),
        _ => Authorization::Deny,
    }
}

fn authorize_runtime_write(action: AuthAction<'_>) -> Authorization {
    match action {
        AuthAction::Select | AuthAction::Recursive => Authorization::Allow,
        AuthAction::Read { table_name, .. }
        | AuthAction::Insert { table_name }
        | AuthAction::Update { table_name, .. }
        | AuthAction::Delete { table_name } => allow_if(!is_reserved_table(table_name)),
        AuthAction::Function { function_name } => allow_if(!is_denied_function(function_name)),
        _ => Authorization::Deny,
    }
}

pub fn harden_connection(conn: &mut Connection, is_memory: bool) -> rusqlite::Result<PolicyHandle> {
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_WRITABLE_SCHEMA, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DQS_DML, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DQS_DDL, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_FTS3_TOKENIZER, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_ATTACH_CREATE, false)?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_ATTACH_WRITE, false)?;

    conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;

    conn.pragma_update(None, "page_size", 4096_i64)?;
    conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    conn.pragma_update(None, "max_page_count", MAX_PAGE_COUNT)?;
    if !is_memory {
        conn.pragma_update(None, "journal_mode", "DELETE")?;
        conn.pragma_update(None, "temp_store", "FILE")?;
    }
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update(None, "secure_delete", true)?;
    conn.pragma_update(None, "cache_size", -4096_i64)?;

    conn.set_limit(Limit::SQLITE_LIMIT_LENGTH, 1024 * 1024)?;
    conn.set_limit(Limit::SQLITE_LIMIT_SQL_LENGTH, 64 * 1024)?;
    conn.set_limit(Limit::SQLITE_LIMIT_COLUMN, 100)?;
    conn.set_limit(Limit::SQLITE_LIMIT_EXPR_DEPTH, 100)?;
    conn.set_limit(Limit::SQLITE_LIMIT_COMPOUND_SELECT, 50)?;
    conn.set_limit(Limit::SQLITE_LIMIT_FUNCTION_ARG, 32)?;
    conn.set_limit(Limit::SQLITE_LIMIT_ATTACHED, 0)?;
    conn.set_limit(Limit::SQLITE_LIMIT_LIKE_PATTERN_LENGTH, 256)?;
    conn.set_limit(Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 256)?;
    conn.set_limit(Limit::SQLITE_LIMIT_TRIGGER_DEPTH, 16)?;

    let mode = Arc::new(AtomicU8::new(PolicyMode::Host as u8));
    let seen = Arc::clone(&mode);
    conn.authorizer(Some(move |ctx: AuthContext<'_>| {
        let current = PolicyMode::from_u8(seen.load(Ordering::SeqCst));
        authorize(current, ctx)
    }))?;
    Ok(PolicyHandle { mode })
}
