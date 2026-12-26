use rusqlite::types::{Assign, ToSql, ValueRef};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use serde_json::{Map, Number, Value};
use std::collections::HashSet;

pub const MAX_SAFE_INTEGER: i64 = (1_i64 << 53) - 1;
pub const MAX_ROWS_PER_QUERY: usize = 2_000;
pub const MAX_BYTES_PER_QUERY: usize = 1024 * 1024;
pub const MAX_BYTES_PER_RENDER: usize = 2 * 1024 * 1024;
pub const MAX_STATEMENTS_PER_BATCH: usize = 64;

#[derive(Clone, Debug, PartialEq)]
pub enum SqlValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
}

impl SqlValue {
    pub fn from_json(value: Value) -> Result<Self, String> {
        match value {
            Value::Null => Ok(Self::Null),
            Value::String(text) => Ok(Self::Text(text)),
            Value::Number(number) => {
                if let Some(int) = number.as_i64() {
                    if !(-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(&int) {
                        return Err(format!(
                            "integer {int} is outside JavaScript's safe integer range"
                        ));
                    }
                    Ok(Self::Integer(int))
                } else if let Some(uint) = number.as_u64() {
                    if uint > MAX_SAFE_INTEGER as u64 {
                        return Err(format!(
                            "integer {uint} is outside JavaScript's safe integer range"
                        ));
                    }
                    Ok(Self::Integer(uint as i64))
                } else if let Some(float) = number.as_f64() {
                    if !float.is_finite() {
                        return Err("SQL parameters must be finite numbers".to_owned());
                    }
                    Ok(Self::Real(float))
                } else {
                    Err("SQL parameters must be finite numbers".to_owned())
                }
            }
            Value::Bool(_) | Value::Array(_) | Value::Object(_) => {
                Err("SQL parameters can only be null, finite numbers, or strings".to_owned())
            }
        }
    }
}

impl Serialize for SqlValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Null => serializer.serialize_unit(),
            Self::Integer(value) => serializer.serialize_i64(*value),
            Self::Real(value) => serializer.serialize_f64(*value),
            Self::Text(value) => serializer.serialize_str(value),
        }
    }
}

impl<'de> Deserialize<'de> for SqlValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Self::from_json(value).map_err(de::Error::custom)
    }
}

impl ToSql for SqlValue {
    fn to_sql(&self, assign: Assign<'_>) -> rusqlite::Result<()> {
        match self {
            Self::Null => assign.assign_null(),
            Self::Integer(value) => assign.assign_int(*value),
            Self::Real(value) => assign.assign_real(*value),
            Self::Text(value) => value.to_sql(assign),
        }
    }
}

pub type SqlRow = Map<String, Value>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SqlStatement {
    pub sql: String,
    #[serde(default)]
    pub params: Vec<SqlValue>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlWrite {
    pub changes: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SqlBatchResult {
    Rows { rows: Vec<SqlRow> },
    Write(SqlWrite),
}

pub fn check_column_names<'a>(
    names: impl IntoIterator<Item = &'a str>,
) -> Result<Vec<String>, String> {
    let mut seen = HashSet::new();
    let mut owned = Vec::new();
    for name in names {
        if !seen.insert(name) {
            return Err(format!("duplicate column name `{name}` in SELECT"));
        }
        owned.push(name.to_owned());
    }
    Ok(owned)
}

pub fn decode_value(value: ValueRef<'_>) -> Result<Value, String> {
    match value {
        ValueRef::Null => Ok(Value::Null),
        ValueRef::Integer(int) => {
            if !(-MAX_SAFE_INTEGER..=MAX_SAFE_INTEGER).contains(&int) {
                return Err(format!(
                    "integer {int} is outside JavaScript's safe integer range; use CAST(... AS TEXT)"
                ));
            }
            Ok(Value::Number(Number::from(int)))
        }
        ValueRef::Real(float) => {
            if !float.is_finite() {
                return Err("non-finite floating point value in query result".to_owned());
            }
            Number::from_f64(float)
                .map(Value::Number)
                .ok_or_else(|| "non-finite floating point value in query result".to_owned())
        }
        ValueRef::Text(bytes) => {
            let text = std::str::from_utf8(bytes)
                .map_err(|_| "query returned text that isn't valid UTF-8".to_owned())?;
            Ok(Value::String(text.to_owned()))
        }
        ValueRef::Blob(_) => {
            Err("BLOB values aren't supported; use hex() or CAST(... AS TEXT)".to_owned())
        }
    }
}
