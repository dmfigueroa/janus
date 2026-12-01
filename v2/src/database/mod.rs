use sea_orm::{ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbErr, QueryResult};
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path, time::Duration};

/// V1 owns the schema. V2 opens only existing files and never migrates them.
pub async fn open_database(path: &Path) -> Result<DatabaseConnection, DbErr> {
    let path = path.canonicalize().map_err(|error| {
        DbErr::Custom(format!("Existing DATABASE_URL file is required: {error}"))
    })?;
    if !path.is_file() {
        return Err(DbErr::Custom("DATABASE_URL must be a file".into()));
    }
    let mut options = ConnectOptions::new("sqlite::memory:");
    options
        .max_connections(2)
        .min_connections(1)
        .connect_timeout(Duration::from_secs(5))
        .acquire_timeout(Duration::from_secs(5))
        .sqlx_logging(false)
        .map_sqlx_sqlite_opts(move |options| {
            options
                .filename(&path)
                .in_memory(false)
                .create_if_missing(false)
                .read_only(false)
                .foreign_keys(true)
                .busy_timeout(Duration::from_secs(5))
        });
    let database = Database::connect(options).await?;
    // Explicit projections reject absent/renamed columns without synchronizing anything.
    database
        .query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Sqlite,
            "SELECT id,name,description,item_order_mode,created_at,updated_at,last_watched_at,last_item_added_at,paused_at FROM watchlists LIMIT 0".to_owned(),
        ))
        .await?;
    database
        .query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Sqlite,
            "SELECT id,watchlist_id,tmdb_id,source,media_type,title,parent_id,parent_title,season,episode,poster_path,release_date,vote_average,runtime,custom_rank,is_watched,authors,added_at FROM watchlist_items LIMIT 0".to_owned(),
        ))
        .await?;
    database
        .query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Sqlite,
            "SELECT id,kind,system_key,name,enabled,rank FROM lineups LIMIT 0".to_owned(),
        ))
        .await?;
    database
        .query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Sqlite,
            "SELECT lineup_id,watchlist_id FROM lineup_watchlists LIMIT 0".to_owned(),
        ))
        .await?;
    validate_schema(&database).await?;
    validate_values(&database).await?;
    Ok(database)
}

#[derive(Debug, Deserialize)]
struct TableContract {
    columns: Vec<ColumnContract>,
    #[serde(rename = "foreignKeys")]
    foreign_keys: Vec<ForeignKeyContract>,
    indexes: Vec<IndexContract>,
}

#[derive(Debug, Deserialize)]
struct ColumnContract {
    cid: i64,
    name: String,
    #[serde(rename = "type")]
    column_type: String,
    notnull: i64,
    dflt_value: Option<String>,
    pk: i64,
}

#[derive(Debug, Deserialize)]
struct ForeignKeyContract {
    id: i64,
    seq: i64,
    table: String,
    from: String,
    to: String,
    on_update: String,
    on_delete: String,
    #[serde(rename = "match")]
    match_option: String,
}

#[derive(Debug, Deserialize)]
struct IndexContract {
    seq: i64,
    name: String,
    unique: i64,
    origin: String,
    partial: i64,
    columns: Vec<IndexColumnContract>,
}

#[derive(Debug, Deserialize)]
struct IndexColumnContract {
    seqno: i64,
    cid: i64,
    name: String,
}

type SchemaBaseline = BTreeMap<String, TableContract>;

async fn validate_schema(database: &DatabaseConnection) -> Result<(), DbErr> {
    let baseline: SchemaBaseline = serde_json::from_str(include_str!("v1-schema.json"))
        .map_err(|error| DbErr::Custom(error.to_string()))?;
    for (table, contract) in &baseline {
        compare_columns(database, table, &contract.columns).await?;
        compare_foreign_keys(database, table, &contract.foreign_keys).await?;
        compare_indexes(database, table, &contract.indexes).await?;
    }
    Ok(())
}

async fn compare_columns(
    database: &DatabaseConnection,
    table: &str,
    expected: &[ColumnContract],
) -> Result<(), DbErr> {
    let rows = pragma_rows(database, "table_info", table).await?;
    ensure_count(table, "columns", expected.len(), rows.len())?;
    for (row, expected) in rows.iter().zip(expected) {
        assert_i64(table, "cid", expected.cid, row)?;
        assert_text(table, "name", Some(expected.name.as_str()), row)?;
        assert_text(table, "type", Some(expected.column_type.as_str()), row)?;
        assert_i64(table, "notnull", expected.notnull, row)?;
        assert_text(table, "dflt_value", expected.dflt_value.as_deref(), row)?;
        assert_i64(table, "pk", expected.pk, row)?;
    }
    Ok(())
}

async fn compare_foreign_keys(
    database: &DatabaseConnection,
    table: &str,
    expected: &[ForeignKeyContract],
) -> Result<(), DbErr> {
    let rows = pragma_rows(database, "foreign_key_list", table).await?;
    ensure_count(table, "foreignKeys", expected.len(), rows.len())?;
    for (row, expected) in rows.iter().zip(expected) {
        assert_i64(table, "id", expected.id, row)?;
        assert_i64(table, "seq", expected.seq, row)?;
        assert_text(table, "table", Some(expected.table.as_str()), row)?;
        assert_text(table, "from", Some(expected.from.as_str()), row)?;
        assert_text(table, "to", Some(expected.to.as_str()), row)?;
        assert_text(table, "on_update", Some(expected.on_update.as_str()), row)?;
        assert_text(table, "on_delete", Some(expected.on_delete.as_str()), row)?;
        assert_text(table, "match", Some(expected.match_option.as_str()), row)?;
    }
    Ok(())
}

async fn compare_indexes(
    database: &DatabaseConnection,
    table: &str,
    expected: &[IndexContract],
) -> Result<(), DbErr> {
    let rows = pragma_rows(database, "index_list", table).await?;
    ensure_count(table, "indexes", expected.len(), rows.len())?;
    for (row, expected) in rows.iter().zip(expected) {
        assert_i64(table, "seq", expected.seq, row)?;
        assert_text(table, "name", Some(expected.name.as_str()), row)?;
        assert_i64(table, "unique", expected.unique, row)?;
        assert_text(table, "origin", Some(expected.origin.as_str()), row)?;
        assert_i64(table, "partial", expected.partial, row)?;
        compare_index_columns(database, &expected.name, &expected.columns).await?;
    }
    Ok(())
}

async fn compare_index_columns(
    database: &DatabaseConnection,
    index_name: &str,
    expected: &[IndexColumnContract],
) -> Result<(), DbErr> {
    let escaped_name = index_name.replace('\'', "''");
    let actual = database
        .query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Sqlite,
            format!("PRAGMA index_info('{escaped_name}')"),
        ))
        .await?;
    if actual.len() != expected.len() {
        return Err(DbErr::Custom(format!(
            "Incompatible v1 index: {index_name}: expected {} columns, got {}",
            expected.len(),
            actual.len()
        )));
    }
    for (row, column) in actual.iter().zip(expected) {
        let actual_seqno = row.try_get::<i64>("", "seqno")?;
        if actual_seqno != column.seqno {
            return Err(DbErr::Custom(format!(
                "Incompatible v1 index: {index_name}: expected seqno {}, got {actual_seqno}",
                column.seqno
            )));
        }
        let actual_cid = row.try_get::<i64>("", "cid")?;
        if actual_cid != column.cid {
            return Err(DbErr::Custom(format!(
                "Incompatible v1 index: {index_name}: expected cid {}, got {actual_cid}",
                column.cid
            )));
        }
        let actual_name = row.try_get::<String>("", "name")?;
        if actual_name != column.name {
            return Err(DbErr::Custom(format!(
                "Incompatible v1 index: {index_name}: expected column {}, got {actual_name}",
                column.name
            )));
        }
    }
    Ok(())
}

async fn pragma_rows(
    database: &DatabaseConnection,
    pragma: &str,
    table: &str,
) -> Result<Vec<QueryResult>, DbErr> {
    database
        .query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Sqlite,
            format!("PRAGMA {pragma}('{table}')"),
        ))
        .await
}

fn ensure_count(table: &str, key: &str, expected: usize, actual: usize) -> Result<(), DbErr> {
    if expected == actual {
        return Ok(());
    }
    Err(DbErr::Custom(format!(
        "Incompatible v1 schema: {table} {key}: expected {expected}, got {actual}"
    )))
}

fn assert_i64(table: &str, field: &str, expected: i64, row: &QueryResult) -> Result<(), DbErr> {
    let actual = row.try_get::<i64>("", field)?;
    if actual == expected {
        return Ok(());
    }
    Err(schema_field_mismatch(
        table,
        field,
        &expected.to_string(),
        &actual.to_string(),
    ))
}

fn assert_text(
    table: &str,
    field: &str,
    expected: Option<&str>,
    row: &QueryResult,
) -> Result<(), DbErr> {
    let actual = row.try_get::<Option<String>>("", field)?;
    if actual.as_deref() == expected {
        return Ok(());
    }
    Err(schema_field_mismatch(
        table,
        field,
        &format_optional_text(expected),
        &format_optional_text(actual.as_deref()),
    ))
}

fn format_optional_text(value: Option<&str>) -> String {
    match value {
        Some(text) => format!("{text:?}"),
        None => "null".into(),
    }
}

fn schema_field_mismatch(table: &str, field: &str, expected: &str, actual: &str) -> DbErr {
    DbErr::Custom(format!(
        "Incompatible v1 schema: {table} {field}: expected {expected}, got {actual}"
    ))
}

async fn validate_values(database: &DatabaseConnection) -> Result<(), DbErr> {
    let checks = [
        "SELECT count(*) AS invalid FROM watchlists WHERE id <= 0 OR typeof(name) != 'text' OR item_order_mode NOT IN ('release','custom') OR typeof(created_at) != 'text' OR typeof(updated_at) NOT IN ('text','null') OR typeof(last_watched_at) NOT IN ('text','null') OR typeof(last_item_added_at) NOT IN ('text','null') OR typeof(paused_at) NOT IN ('text','null')",
        "SELECT count(*) AS invalid FROM watchlist_items WHERE id <= 0 OR typeof(tmdb_id) != 'text' OR typeof(source) != 'text' OR typeof(title) != 'text' OR media_type NOT IN ('movie','episode','game','book','comic','anime','manga') OR typeof(is_watched) != 'integer' OR is_watched NOT IN (0,1) OR typeof(added_at) != 'text' OR (authors IS NOT NULL AND CASE WHEN json_valid(authors) THEN json_type(authors) != 'array' OR EXISTS (SELECT 1 FROM json_each(authors) WHERE type != 'text') ELSE 1 END)",
        "SELECT count(*) AS invalid FROM lineups WHERE id <= 0 OR typeof(kind) != 'text' OR kind NOT IN ('system','custom') OR (kind = 'system' AND (system_key IS NULL OR typeof(system_key) != 'text' OR system_key NOT IN ('movie','television','game','book','comic'))) OR (kind = 'custom' AND system_key IS NOT NULL) OR typeof(name) != 'text' OR typeof(enabled) != 'integer' OR enabled NOT IN (0,1) OR typeof(rank) != 'integer'",
    ];
    for sql in checks {
        let row = database
            .query_one_raw(sea_orm::Statement::from_string(
                sea_orm::DbBackend::Sqlite,
                sql.to_owned(),
            ))
            .await?
            .ok_or_else(|| DbErr::Custom("Incompatible v1 stored values".into()))?;
        if row.try_get::<i64>("", "invalid")? != 0 {
            return Err(DbErr::Custom("Incompatible v1 stored values".into()));
        }
    }
    let foreign_key_violations = database
        .query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Sqlite,
            "PRAGMA foreign_key_check".to_owned(),
        ))
        .await?;
    if !foreign_key_violations.is_empty() {
        return Err(DbErr::Custom("Incompatible v1 stored values".into()));
    }
    Ok(())
}
