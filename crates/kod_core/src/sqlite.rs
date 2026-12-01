//! Native SQLite bindings (`node:sqlite` / `bun:sqlite`) powered by `rusqlite`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{params_from_iter, Connection};

static NEXT_DB_ID: AtomicU64 = AtomicU64::new(1);
static DATABASES: LazyLock<Mutex<HashMap<u64, Connection>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn json_to_sql_value(v: &serde_json::Value) -> SqlValue {
    match v {
        serde_json::Value::Null => SqlValue::Null,
        serde_json::Value::Bool(b) => SqlValue::Integer(if *b { 1 } else { 0 }),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                SqlValue::Integer(i)
            } else if let Some(f) = n.as_f64() {
                SqlValue::Real(f)
            } else {
                SqlValue::Null
            }
        }
        serde_json::Value::String(s) => SqlValue::Text(s.clone()),
        other => SqlValue::Text(other.to_string()),
    }
}

fn parse_params(params_json: &str) -> Result<Vec<SqlValue>, String> {
    if params_json.trim().is_empty() {
        return Ok(Vec::new());
    }
    let arr: Vec<serde_json::Value> = serde_json::from_str(params_json)
        .map_err(|e| format!("Invalid SQLite parameters JSON: {}", e))?;
    Ok(arr.iter().map(json_to_sql_value).collect())
}

fn value_ref_to_json(val: ValueRef<'_>) -> serde_json::Value {
    match val {
        ValueRef::Null => serde_json::Value::Null,
        ValueRef::Integer(i) => serde_json::json!(i),
        ValueRef::Real(f) => serde_json::json!(f),
        ValueRef::Text(bytes) => {
            serde_json::Value::String(String::from_utf8_lossy(bytes).into_owned())
        }
        ValueRef::Blob(bytes) => {
            serde_json::Value::Array(bytes.iter().map(|b| serde_json::json!(*b)).collect())
        }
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
