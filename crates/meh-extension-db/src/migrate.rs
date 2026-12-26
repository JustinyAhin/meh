use rusqlite::{Connection, Transaction, TransactionBehavior};

pub type StepFailure = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug)]
pub enum RunError {
    TooNew,
    Step { step: usize, why: StepFailure },
    Dangling,
    Sqlite(rusqlite::Error),
}

impl From<rusqlite::Error> for RunError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

pub fn user_version(db: &Connection) -> rusqlite::Result<i64> {
    db.pragma_query_value(None, "user_version", |row| row.get(0))
}

pub fn steps_done(db: &Connection, total: usize) -> Result<usize, RunError> {
    let version = user_version(db)?;
    usize::try_from(version)
        .ok()
        .filter(|done| *done <= total)
        .ok_or(RunError::TooNew)
}

pub fn apply_steps(
    tx: &Transaction,
    total: usize,
    mut take: impl FnMut(&Transaction, usize) -> Result<(), StepFailure>,
) -> Result<usize, RunError> {
    let done = steps_done(tx, total)?;
    for at in done..total {
        take(tx, at).map_err(|why| RunError::Step { step: at + 1, why })?;
        if tx.is_autocommit() {
            return Err(RunError::Step {
                step: at + 1,
                why: "it ended the transaction, which isn't its own".into(),
            });
        }
    }
    Ok(done)
}

pub fn check_foreign_keys(tx: &Transaction) -> Result<(), RunError> {
    let dangling = "SELECT EXISTS (SELECT 1 FROM pragma_foreign_key_check)";
    let has_dangling: bool = tx.query_row(dangling, [], |row| row.get(0))?;
    match has_dangling {
        true => Err(RunError::Dangling),
        false => Ok(()),
    }
}

pub fn with_foreign_keys_disabled<T, E>(
    db: &mut Connection,
    work: impl FnOnce(&mut Connection) -> Result<T, E>,
) -> Result<T, E>
where
    E: From<rusqlite::Error>,
{
    let enforced: bool = db.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
    db.pragma_update(None, "foreign_keys", false)?;
    let ran = work(db);
    let restored = db.pragma_update(None, "foreign_keys", enforced);
    match ran {
        Ok(value) => {
            restored?;
            Ok(value)
        }
        Err(error) => {
            let _ = restored;
            Err(error)
        }
    }
}

pub fn run_in_transaction<E>(
    db: &mut Connection,
    total: usize,
    prepare: impl FnOnce(&Transaction, usize) -> Result<(), E>,
    take: impl FnMut(&Transaction, usize) -> Result<(), StepFailure>,
) -> Result<usize, E>
where
    E: From<RunError> + From<rusqlite::Error>,
{
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let done = steps_done(&tx, total)?;
    prepare(&tx, done)?;
    apply_steps(&tx, total, take)?;
    check_foreign_keys(&tx)?;
    tx.pragma_update(None, "user_version", total as i64)?;
    tx.commit()?;
    Ok(done)
}
