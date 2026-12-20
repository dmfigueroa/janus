use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde_json::{Map, Number, Value};
use sqlx::{
    Column, Row, TypeInfo, ValueRef,
    sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions, SqliteRow},
};
use std::{path::Path, time::Duration};

pub fn assert_read_only_sql(query: &str) -> Result<()> {
    let normalized = query.trim().to_ascii_uppercase();
    let allowed = ["SELECT ", "PRAGMA ", "WITH "]
        .iter()
        .any(|prefix| normalized.starts_with(prefix));
    if !allowed {
        bail!("Only read-only SELECT, PRAGMA, or WITH queries are permitted by verify-janus db.");
    }
    Ok(())
}

pub async fn open_read_only(database_path: &Path) -> Result<SqlitePool> {
    if !database_path.is_file() {
        bail!("Database file missing: {}", database_path.display());
    }
    let options = SqliteConnectOptions::new()
        .filename(database_path)
        .read_only(true)
        .busy_timeout(Duration::from_secs(5));
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .with_context(|| format!("opening SQLite read-only at {}", database_path.display()))
}

pub async fn database_counts(database_path: &Path) -> Result<(i64, i64)> {
    let pool = open_read_only(database_path).await?;
    let watchlists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM watchlists")
        .fetch_one(&pool)
        .await
        .context("counting watchlists")?;
    let items: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM watchlist_items")
        .fetch_one(&pool)
        .await
        .context("counting watchlist_items")?;
    pool.close().await;
    Ok((watchlists, items))
}

pub async fn query_rows(database_path: &Path, sql: &str) -> Result<Vec<Map<String, Value>>> {
    assert_read_only_sql(sql)?;
    let pool = open_read_only(database_path).await?;
    let rows = sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
        .persistent(false)
        .fetch_all(&pool)
        .await
        .with_context(|| format!("executing read-only query: {sql}"))?;
    pool.close().await;
    rows.iter().map(row_to_json_map).collect()
}

fn row_to_json_map(row: &SqliteRow) -> Result<Map<String, Value>> {
    let mut map = Map::new();
    for (index, column) in row.columns().iter().enumerate() {
        let value = decode_column(row, index)?;
        map.insert(column.name().to_owned(), value);
    }
    Ok(map)
}

fn decode_column(row: &SqliteRow, index: usize) -> Result<Value> {
    let raw = row.try_get_raw(index).context("reading raw SQLite value")?;
    if raw.is_null() {
        return Ok(Value::Null);
    }
    let type_name = raw.type_info().name().to_ascii_uppercase();
    match type_name.as_str() {
        "INTEGER" | "INT" | "INT4" | "INT8" | "BIGINT" | "BOOLEAN" => {
            let value: i64 = row.try_get(index).context("decoding SQLite integer")?;
            Ok(Value::Number(Number::from(value)))
        }
        "REAL" | "FLOAT" | "DOUBLE" | "NUMERIC" => {
            let value: f64 = row.try_get(index).context("decoding SQLite real")?;
            Ok(Number::from_f64(value)
                .map(Value::Number)
                .unwrap_or(Value::Null))
        }
        "BLOB" => {
            let bytes: Vec<u8> = row.try_get(index).context("decoding SQLite blob")?;
            Ok(Value::String(BASE64.encode(bytes)))
        }
        _ => {
            if let Ok(text) = row.try_get::<String, _>(index) {
                Ok(Value::String(text))
            } else if let Ok(integer) = row.try_get::<i64, _>(index) {
                Ok(Value::Number(Number::from(integer)))
            } else if let Ok(float) = row.try_get::<f64, _>(index) {
                Ok(Number::from_f64(float)
                    .map(Value::Number)
                    .unwrap_or(Value::Null))
            } else {
                let bytes: Vec<u8> = row
                    .try_get(index)
                    .context("decoding fallback SQLite value")?;
                Ok(Value::String(BASE64.encode(bytes)))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_guard_allows_select_pragma_with_and_rejects_writes() {
        assert!(assert_read_only_sql("SELECT id FROM watchlists").is_ok());
        assert!(assert_read_only_sql("  pragma table_info(watchlists)").is_ok());
        assert!(assert_read_only_sql("WITH cte AS (SELECT 1) SELECT * FROM cte").is_ok());
        assert!(assert_read_only_sql("DELETE FROM watchlists").is_err());
        assert!(assert_read_only_sql("UPDATE watchlists SET name = 'x'").is_err());
        assert!(assert_read_only_sql("INSERT INTO watchlists(name) VALUES('x')").is_err());
    }

    #[tokio::test]
    async fn query_rows_decodes_sqlite_types_in_read_only_mode() {
        let path =
            std::env::temp_dir().join(format!("janus-xtask-sqlite-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let write_opts = SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(write_opts)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE sample (id INTEGER, title TEXT, rating REAL, note TEXT)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO sample VALUES (1, 'Dune', 8.4, NULL)")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        let rows = query_rows(&path, "SELECT id, title, rating, note FROM sample")
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], Value::from(1));
        assert_eq!(rows[0]["title"], Value::from("Dune"));
        assert_eq!(rows[0]["rating"], Value::from(8.4));
        assert_eq!(rows[0]["note"], Value::Null);

        let _ = std::fs::remove_file(&path);
    }
}
