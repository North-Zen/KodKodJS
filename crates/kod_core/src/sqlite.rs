//! Native SQLite bindings (`node:sqlite` / `bun:sqlite`) powered by `rusqlite`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{params_from_iter, Connection};

static NEXT_DB_ID: AtomicU64 = AtomicU64::new(1);
static DATABASES: LazyLock<Mutex<HashMap<u64, Connection>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

const MAX_SAFE_JS_INTEGER: i64 = 9_007_199_254_740_991;

fn json_to_sql_value(v: &serde_json::Value) -> Result<SqlValue, String> {
    match v {
        serde_json::Value::Null => Ok(SqlValue::Null),
        serde_json::Value::Bool(b) => Ok(SqlValue::Integer(if *b { 1 } else { 0 })),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(SqlValue::Integer(i))
            } else if let Some(f) = n.as_f64() {
                Ok(SqlValue::Real(f))
            } else {
                Ok(SqlValue::Null)
            }
        }
        serde_json::Value::String(s) => Ok(SqlValue::Text(s.clone())),
        serde_json::Value::Object(obj) => {
            if let Some(tag) = obj.get("__kod_sqlite_type").and_then(|t| t.as_str()) {
                match tag {
                    "bigint" => {
                        let s = obj
                            .get("value")
                            .and_then(|val| val.as_str())
                            .ok_or_else(|| "Invalid BigInt SQLite parameter".to_string())?;
                        let parsed = s
                            .parse::<i64>()
                            .map_err(|_| format!("BigInt '{}' exceeds SQLite i64 range", s))?;
                        return Ok(SqlValue::Integer(parsed));
                    }
                    "blob" => {
                        let hex_str = obj
                            .get("hex")
                            .and_then(|val| val.as_str())
                            .unwrap_or_default();
                        let bytes = crate::zlib::hex_to_bytes(hex_str)
                            .ok_or_else(|| "Invalid BLOB hex in SQLite parameter".to_string())?;
                        return Ok(SqlValue::Blob(bytes));
                    }
                    _ => {}
                }
            }
            Ok(SqlValue::Text(v.to_string()))
        }
        other => Ok(SqlValue::Text(other.to_string())),
    }
}

fn parse_params(params_json: &str) -> Result<Vec<SqlValue>, String> {
    if params_json.trim().is_empty() {
        return Ok(Vec::new());
    }
    let arr: Vec<serde_json::Value> = serde_json::from_str(params_json)
        .map_err(|e| format!("Invalid SQLite parameters JSON: {}", e))?;
    arr.iter().map(json_to_sql_value).collect()
}

fn value_ref_to_json(val: ValueRef<'_>) -> serde_json::Value {
    match val {
        ValueRef::Null => serde_json::Value::Null,
        ValueRef::Integer(i) => {
            if !(-MAX_SAFE_JS_INTEGER..=MAX_SAFE_JS_INTEGER).contains(&i) {
                serde_json::json!({
                    "__kod_sqlite_type": "bigint",
                    "value": i.to_string(),
                })
            } else {
                serde_json::json!(i)
            }
        }
        ValueRef::Real(f) => serde_json::json!(f),
        ValueRef::Text(bytes) => {
            serde_json::Value::String(String::from_utf8_lossy(bytes).into_owned())
        }
        ValueRef::Blob(bytes) => serde_json::json!({
            "__kod_sqlite_type": "blob",
            "hex": crate::zlib::bytes_to_hex(bytes),
        }),
    }
}

fn row_to_json(
    row: &rusqlite::Row<'_>,
    col_names: &[String],
) -> rusqlite::Result<serde_json::Value> {
    let mut map = serde_json::Map::with_capacity(col_names.len());
    for (idx, name) in col_names.iter().enumerate() {
        let val = row.get_ref(idx)?;
        map.insert(name.clone(), value_ref_to_json(val));
    }
    Ok(serde_json::Value::Object(map))
}

/// Opens a SQLite database (`:memory:` or file path) and returns its numeric handle.
pub fn db_open(filename: &str) -> Result<u64, String> {
    let conn = if filename == ":memory:" || filename.is_empty() {
        Connection::open_in_memory()
    } else {
        Connection::open(filename)
    }
    .map_err(|e| format!("SQLite open error: {}", e))?;

    let id = NEXT_DB_ID.fetch_add(1, Ordering::SeqCst);
    DATABASES.lock().unwrap().insert(id, conn);
    Ok(id)
}

/// Closes a SQLite database handle.
pub fn db_close(db_id: u64) -> bool {
    DATABASES.lock().unwrap().remove(&db_id).is_some()
}

/// Executes one or more SQL statements without returning rows.
pub fn db_exec(db_id: u64, sql: &str) -> Result<(), String> {
    let dbs = DATABASES.lock().unwrap();
    let conn = dbs
        .get(&db_id)
        .ok_or_else(|| format!("SQLite database {} is closed", db_id))?;
    conn.execute_batch(sql)
        .map_err(|e| format!("SQLite exec error: {}", e))
}

/// Executes a prepared statement and returns `{"changes": ..., "lastInsertRowid": ...}`.
pub fn db_run(db_id: u64, sql: &str, params_json: &str) -> Result<String, String> {
    let params = parse_params(params_json)?;
    let dbs = DATABASES.lock().unwrap();
    let conn = dbs
        .get(&db_id)
        .ok_or_else(|| format!("SQLite database {} is closed", db_id))?;
    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| format!("SQLite prepare error: {}", e))?;
    let changes = stmt
        .execute(params_from_iter(params.iter()))
        .map_err(|e| format!("SQLite run error: {}", e))?;
    let last_id = conn.last_insert_rowid();
    Ok(serde_json::json!({
        "changes": changes,
        "lastInsertRowid": last_id,
    })
    .to_string())
}

/// Executes a query and returns the first row as JSON, or `"null"` if none.
pub fn db_get(db_id: u64, sql: &str, params_json: &str) -> Result<String, String> {
    let params = parse_params(params_json)?;
    let dbs = DATABASES.lock().unwrap();
    let conn = dbs
        .get(&db_id)
        .ok_or_else(|| format!("SQLite database {} is closed", db_id))?;
    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| format!("SQLite prepare error: {}", e))?;
    let col_names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = stmt
        .query(params_from_iter(params.iter()))
        .map_err(|e| format!("SQLite query error: {}", e))?;
    match rows
        .next()
        .map_err(|e| format!("SQLite row error: {}", e))?
    {
        Some(row) => {
            let val = row_to_json(row, &col_names)
                .map_err(|e| format!("SQLite row conversion error: {}", e))?;
            Ok(val.to_string())
        }
        None => Ok("null".to_string()),
    }
}

/// Executes a query and returns all rows as a JSON array string.
pub fn db_all(db_id: u64, sql: &str, params_json: &str) -> Result<String, String> {
    let params = parse_params(params_json)?;
    let dbs = DATABASES.lock().unwrap();
    let conn = dbs
        .get(&db_id)
        .ok_or_else(|| format!("SQLite database {} is closed", db_id))?;
    let mut stmt = conn
        .prepare(sql)
        .map_err(|e| format!("SQLite prepare error: {}", e))?;
    let col_names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = stmt
        .query(params_from_iter(params.iter()))
        .map_err(|e| format!("SQLite query error: {}", e))?;
    let mut out = Vec::new();
    while let Some(row) = rows
        .next()
        .map_err(|e| format!("SQLite row error: {}", e))?
    {
        let val = row_to_json(row, &col_names)
            .map_err(|e| format!("SQLite row conversion error: {}", e))?;
        out.push(val);
    }
    Ok(serde_json::Value::Array(out).to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn js_sqlite_preserves_uint8array_blobs_and_64bit_bigint_precision() {
        let mut rt = crate::Runtime::new(crate::RuntimeConfig::default()).expect("Runtime::new");
        let script = r#"
            const { DatabaseSync } = require('node:sqlite');
            const db = new DatabaseSync(':memory:');
            db.exec('CREATE TABLE items (data BLOB, big INTEGER)');
            const raw = new Uint8Array([0, 127, 128, 255, 66]);
            const huge = 9007199254740993n;
            db.prepare('INSERT INTO items VALUES (?, ?)').run(raw, huge);
            const row = db.prepare('SELECT data, big FROM items').get();
            const isBlob = row.data instanceof Uint8Array
                && row.data.length === 5
                && row.data[0] === 0
                && row.data[2] === 128
                && row.data[3] === 255;
            const isExactBig = typeof row.big === 'bigint' && row.big === 9007199254740993n;
            db.close();
            module.exports = (isBlob && isExactBig);
        "#;
        let out = rt
            .execute_script(script, "test_sqlite_blob_bigint.js")
            .expect("script should execute");
        assert!(matches!(out, crate::JsResult::Boolean(true)));
    }
}
