//! Reads `ledger.db` as any outside program could.

use std::path::Path;

use anyhow::Result;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Map, Value, json};

pub(crate) fn rows(ledger: &Path, query: &str) -> Result<Vec<Map<String, Value>>> {
    if !ledger.exists() {
        return Ok(Vec::new());
    }
    let db = Connection::open_with_flags(ledger, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.busy_timeout(std::time::Duration::from_secs(10))?;
    let mut statement = db.prepare(query)?;
    let names: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let mut found = statement.query([])?;
    let mut rows = Vec::new();
    while let Some(row) = found.next()? {
        let mut one = Map::new();
        for (at, name) in names.iter().enumerate() {
            let value = match row.get_ref(at)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(number) => json!(number),
                ValueRef::Real(number) => json!(number),
                ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
                ValueRef::Blob(bytes) => json!(bytes),
            };
            one.insert(name.clone(), value);
        }
        rows.push(one);
    }
    Ok(rows)
}

pub(crate) fn make(ledger: &Path, sql: &str) -> Result<()> {
    Ok(Connection::open(ledger)?.execute_batch(sql)?)
}
