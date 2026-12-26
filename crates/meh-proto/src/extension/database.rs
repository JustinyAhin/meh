use super::MIGRATIONS;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const MAX_MIGRATIONS: usize = 64;
pub const MAX_MIGRATION_SIZE: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Migration {
    pub name: String,
    pub sql: Arc<str>,
}

impl Migration {
    pub fn path(&self) -> String {
        format!("{MIGRATIONS}/{}", self.name)
    }
}

pub fn is_migration_path(path: &str) -> bool {
    path == MIGRATIONS || path.starts_with(&format!("{MIGRATIONS}/"))
}

pub fn migration_name_in(path: &str) -> Result<Option<&str>, String> {
    let prefix = format!("{MIGRATIONS}/");
    let Some(rest) = path.strip_prefix(&prefix) else {
        return Ok(None);
    };
    if rest.is_empty() || rest.contains('/') {
        return Err(format!(
            "{path}: migrations must be SQL files directly inside {MIGRATIONS}/"
        ));
    }
    Ok(Some(rest))
}

pub fn migration_number(name: &str) -> Option<usize> {
    let stem = name.strip_suffix(".sql")?;
    let bytes = stem.as_bytes();
    if bytes.len() < 5 || bytes[3] != b'_' {
        return None;
    }
    if !bytes[..3].iter().all(u8::is_ascii_digit) {
        return None;
    }
    if !bytes[4..]
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
    {
        return None;
    }
    let number: usize = stem[..3].parse().ok()?;
    (number >= 1).then_some(number)
}

pub fn validate_migrations(migrations: &[Migration]) -> Result<(), String> {
    if migrations.len() > MAX_MIGRATIONS {
        return Err(format!(
            "{MIGRATIONS} can have at most {MAX_MIGRATIONS} files"
        ));
    }
    for (index, migration) in migrations.iter().enumerate() {
        let expected = index + 1;
        let Some(number) = migration_number(&migration.name) else {
            return Err(format!(
                "{MIGRATIONS}/{}: name must match 001_name.sql with lowercase letters, digits and underscores",
                migration.name
            ));
        };
        if number != expected {
            return Err(format!(
                "{MIGRATIONS}/{}: expected migration {:03}_*.sql in strict sequence starting at 001",
                migration.name, expected
            ));
        }
        if migration.sql.len() > MAX_MIGRATION_SIZE {
            return Err(format!(
                "{MIGRATIONS}/{} is over {} KB",
                migration.name,
                MAX_MIGRATION_SIZE / 1024
            ));
        }
    }
    Ok(())
}

pub fn collect_migrations(
    entries: impl IntoIterator<Item = (String, Arc<str>)>,
) -> Result<Vec<Migration>, String> {
    let mut migrations = Vec::new();
    for (path, sql) in entries {
        let Some(name) = migration_name_in(&path)? else {
            continue;
        };
        migrations.push(Migration {
            name: name.to_owned(),
            sql,
        });
    }
    migrations.sort_by(|a, b| a.name.cmp(&b.name));
    validate_migrations(&migrations)?;
    Ok(migrations)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_filenames_and_sequence_are_strictly_validated() {
        assert_eq!(migration_number("001_init.sql"), Some(1));
        assert_eq!(migration_number("064_add_index_2.sql"), Some(64));
        for bad in [
            "000_zero.sql",
            "01_two_digits.sql",
            "0001_four.sql",
            "001_.sql",
            "001_Upper.sql",
            "001_dash-name.sql",
            "001_init.txt",
            "init.sql",
        ] {
            assert_eq!(migration_number(bad), None, "{bad}");
        }

        let make = |names: &[&str]| {
            names
                .iter()
                .map(|name| Migration {
                    name: (*name).to_owned(),
                    sql: "CREATE TABLE t (id INT);".into(),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            validate_migrations(&make(&["001_init.sql", "002_more.sql"])),
            Ok(())
        );
        assert!(validate_migrations(&make(&["002_skip.sql"])).is_err());
        assert!(validate_migrations(&make(&["001_a.sql", "003_gap.sql"])).is_err());
        assert!(validate_migrations(&make(&["001_a.sql", "001_b.sql"])).is_err());

        let too_many: Vec<_> = (1..=MAX_MIGRATIONS + 1)
            .map(|n| Migration {
                name: format!("{n:03}_step.sql"),
                sql: "SELECT 1;".into(),
            })
            .collect();
        assert!(validate_migrations(&too_many).is_err());

        let too_big = vec![Migration {
            name: "001_big.sql".to_owned(),
            sql: "x".repeat(MAX_MIGRATION_SIZE + 1).into(),
        }];
        assert!(validate_migrations(&too_big).is_err());
    }
}
