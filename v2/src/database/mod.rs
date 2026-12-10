pub mod entities;
mod migrate;

use entities::{lineups, watchlist_items, watchlists};
use sea_orm::{
    ColumnTrait, Condition, ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbErr,
    EntityTrait, PaginatorTrait, QueryFilter,
    sea_query::{Alias, Expr, ExprTrait, Func, Query, SimpleExpr},
};
use std::{path::Path, time::Duration};

pub use entities::{Watchlist, WatchlistItem};

/// Open `path`, applying v2 migrations when needed.
///
/// Missing files are created empty, then baselined. Existing databases that already
/// match the baseline are stamped without re-running `CREATE` statements.
pub async fn open_database(path: &Path) -> Result<DatabaseConnection, DbErr> {
    prepare_database_file(path)?;
    let absolute = path
        .canonicalize()
        .map_err(|error| DbErr::Custom(format!("DATABASE_URL file is not reachable: {error}")))?;
    let mut options = ConnectOptions::new("sqlite::memory:");
    options
        .max_connections(2)
        .min_connections(1)
        .connect_timeout(Duration::from_secs(5))
        .acquire_timeout(Duration::from_secs(5))
        .sqlx_logging(false)
        .map_sqlx_sqlite_opts(move |options| {
            options
                .filename(&absolute)
                .in_memory(false)
                .create_if_missing(true)
                .read_only(false)
                .foreign_keys(true)
                .busy_timeout(Duration::from_secs(5))
        });
    let database = Database::connect(options).await?;
    migrate::run(&database).await?;
    validate_values(&database).await?;
    Ok(database)
}

fn prepare_database_file(path: &Path) -> Result<(), DbErr> {
    if path.is_file() {
        return Ok(());
    }
    if path.exists() {
        return Err(DbErr::Custom("DATABASE_URL must be a file".into()));
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|error| {
            DbErr::Custom(format!("Failed to create DATABASE_URL directory: {error}"))
        })?;
    }
    std::fs::File::create(path)
        .map_err(|error| DbErr::Custom(format!("Failed to create DATABASE_URL file: {error}")))?;
    Ok(())
}

async fn validate_values(database: &DatabaseConnection) -> Result<(), DbErr> {
    let invalid_watchlists = watchlists::Entity::find()
        .filter(invalid_watchlists_condition())
        .count(database)
        .await?;
    let invalid_items = watchlist_items::Entity::find()
        .filter(invalid_watchlist_items_condition())
        .count(database)
        .await?;
    let invalid_lineups = lineups::Entity::find()
        .filter(invalid_lineups_condition())
        .count(database)
        .await?;
    if invalid_watchlists != 0 || invalid_items != 0 || invalid_lineups != 0 {
        return Err(DbErr::Custom("Invalid stored database values".into()));
    }
    let foreign_key_violations = database
        .query_all_raw(sea_orm::Statement::from_string(
            sea_orm::DbBackend::Sqlite,
            "PRAGMA foreign_key_check".to_owned(),
        ))
        .await?;
    if !foreign_key_violations.is_empty() {
        return Err(DbErr::Custom("Invalid stored database values".into()));
    }
    Ok(())
}

fn typeof_expr<C: ColumnTrait>(column: C) -> SimpleExpr {
    Func::cust("typeof").arg(Expr::col(column)).into()
}

fn invalid_watchlists_condition() -> Condition {
    use watchlists::Column;
    Condition::any()
        .add(Column::Id.lte(0))
        .add(typeof_expr(Column::Name).ne("text"))
        .add(Column::ItemOrderMode.is_not_in(["release", "custom"]))
        .add(typeof_expr(Column::CreatedAt).ne("text"))
        .add(typeof_expr(Column::UpdatedAt).is_not_in(["text", "null"]))
        .add(typeof_expr(Column::LastWatchedAt).is_not_in(["text", "null"]))
        .add(typeof_expr(Column::LastItemAddedAt).is_not_in(["text", "null"]))
        .add(typeof_expr(Column::PausedAt).is_not_in(["text", "null"]))
}

fn invalid_watchlist_items_condition() -> Condition {
    use watchlist_items::Column;
    let author_entry = Alias::new("author_entry");
    let non_text_author = Query::select()
        .expr(Expr::val(1))
        .from_function(
            Func::cust("json_each").arg(Expr::col(Column::Authors)),
            author_entry.clone(),
        )
        .and_where(Expr::col((author_entry, Alias::new("type"))).ne("text"))
        .to_owned();
    let invalid_authors = Expr::case(
        SimpleExpr::from(Func::cust("json_valid").arg(Expr::col(Column::Authors))),
        SimpleExpr::from(Func::cust("json_type").arg(Expr::col(Column::Authors)))
            .ne("array")
            .or(Expr::exists(non_text_author)),
    )
    .finally(1);
    Condition::any()
        .add(Column::Id.lte(0))
        .add(typeof_expr(Column::TmdbId).ne("text"))
        .add(typeof_expr(Column::Source).ne("text"))
        .add(typeof_expr(Column::Title).ne("text"))
        .add(Column::MediaType.is_not_in([
            "movie", "episode", "game", "book", "comic", "anime", "manga",
        ]))
        .add(typeof_expr(Column::IsWatched).ne("integer"))
        .add(Expr::col(Column::IsWatched).is_not_in([0_i64, 1_i64]))
        .add(typeof_expr(Column::AddedAt).ne("text"))
        .add(
            Condition::all()
                .add(Column::Authors.is_not_null())
                .add(Into::<SimpleExpr>::into(invalid_authors)),
        )
}

fn invalid_lineups_condition() -> Condition {
    use lineups::Column;
    Condition::any()
        .add(Column::Id.lte(0))
        .add(typeof_expr(Column::Kind).ne("text"))
        .add(Column::Kind.is_not_in(["system", "custom"]))
        .add(
            Condition::all().add(Column::Kind.eq("system")).add(
                Condition::any()
                    .add(Column::SystemKey.is_null())
                    .add(typeof_expr(Column::SystemKey).ne("text"))
                    .add(Column::SystemKey.is_not_in([
                        "movie",
                        "television",
                        "game",
                        "book",
                        "comic",
                    ])),
            ),
        )
        .add(
            Condition::all()
                .add(Column::Kind.eq("custom"))
                .add(Column::SystemKey.is_not_null()),
        )
        .add(typeof_expr(Column::Name).ne("text"))
        .add(typeof_expr(Column::Enabled).ne("integer"))
        .add(Expr::col(Column::Enabled).is_not_in([0_i64, 1_i64]))
        .add(typeof_expr(Column::Rank).ne("integer"))
}
