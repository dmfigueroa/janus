use sea_orm_migration::prelude::*;

pub const TABLES: [&str; 4] = [
    "watchlists",
    "lineups",
    "watchlist_items",
    "lineup_watchlists",
];

pub fn replacement(name: &str) -> Alias {
    Alias::new(format!("constrained_{name}"))
}

fn text(name: &str) -> ColumnDef {
    let mut column = ColumnDef::new(Alias::new(name));
    column.text();
    column
}

fn integer(name: &str) -> ColumnDef {
    let mut column = ColumnDef::new(Alias::new(name));
    column.integer();
    column
}

fn identifier() -> ColumnDef {
    let mut column = integer("id");
    column.not_null().auto_increment().primary_key();
    column
}

pub(super) fn typed(name: &str, kinds: &[&str]) -> SimpleExpr {
    SimpleExpr::from(Func::cust("typeof").arg(Expr::col(Alias::new(name))))
        .is_in(kinds.iter().copied())
}

fn foreign_key(table: &str, column: &str, parent: &str) -> ForeignKeyCreateStatement {
    ForeignKey::create()
        .from(replacement(table), Alias::new(column))
        .to(replacement(parent), Alias::new("id"))
        .on_delete(ForeignKeyAction::Cascade)
        .to_owned()
}

pub fn watchlists() -> TableCreateStatement {
    let mut table = Table::create();
    table
        .table(replacement("watchlists"))
        .col(identifier())
        .col(text("name").not_null())
        .col(text("description"))
        .col(
            text("created_at")
                .not_null()
                .default(Expr::current_timestamp()),
        )
        .col(text("item_order_mode").not_null().default("release"))
        .check(Expr::col(Alias::new("id")).gt(0))
        .check(typed("name", &["text"]))
        .check(typed("created_at", &["text"]))
        .check(Expr::col(Alias::new("item_order_mode")).is_in(["release", "custom"]));
    for name in [
        "updated_at",
        "last_watched_at",
        "last_item_added_at",
        "paused_at",
    ] {
        table.col(text(name)).check(typed(name, &["text", "null"]));
    }
    table
}

pub fn items() -> TableCreateStatement {
    let mut table = Table::create();
    table
        .table(replacement("watchlist_items"))
        .col(identifier())
        .col(integer("watchlist_id").not_null())
        .col(text("tmdb_id").not_null())
        .col(text("source").not_null().default("tmdb"))
        .col(text("media_type").not_null())
        .col(text("title").not_null())
        .col(integer("is_watched").not_null().default(0))
        .col(text("authors"))
        .col(
            text("added_at")
                .not_null()
                .default(Expr::current_timestamp()),
        )
        .col(ColumnDef::new(Alias::new("vote_average")).double())
        .foreign_key(&mut foreign_key(
            "watchlist_items",
            "watchlist_id",
            "watchlists",
        ))
        .check(Expr::col(Alias::new("id")).gt(0))
        .check(Expr::col(Alias::new("media_type")).is_in([
            "movie", "episode", "game", "book", "comic", "anime", "manga",
        ]))
        .check(typed("is_watched", &["integer"]))
        .check(Expr::col(Alias::new("is_watched")).is_in([0, 1]));
    for name in ["tmdb_id", "source", "title", "added_at"] {
        table.check(typed(name, &["text"]));
    }
    for name in [
        "parent_id",
        "parent_title",
        "episode",
        "poster_path",
        "release_date",
    ] {
        table.col(text(name));
    }
    for name in ["season", "runtime", "custom_rank"] {
        table.col(integer(name));
    }
    table
}

pub fn lineups() -> TableCreateStatement {
    let column = |name| Expr::col(Alias::new(name));
    Table::create()
        .table(replacement("lineups"))
        .col(identifier())
        .col(text("kind").not_null())
        .col(text("system_key"))
        .col(text("name").not_null())
        .col(integer("enabled").not_null().default(1))
        .col(integer("rank").not_null())
        .check(column("id").gt(0))
        .check(typed("kind", &["text"]))
        .check(typed("name", &["text"]))
        .check(typed("enabled", &["integer"]))
        .check(typed("rank", &["integer"]))
        .check(column("enabled").is_in([0, 1]))
        .check(
            Expr::expr(column("kind").eq("custom"))
                .and(column("system_key").is_null())
                .or(Expr::expr(column("kind").eq("system"))
                    .and(typed("system_key", &["text"]))
                    .and(column("system_key").is_in([
                        "movie",
                        "television",
                        "game",
                        "book",
                        "comic",
                    ]))),
        )
        .to_owned()
}

pub fn memberships() -> TableCreateStatement {
    Table::create()
        .table(replacement("lineup_watchlists"))
        .col(integer("lineup_id").not_null())
        .col(integer("watchlist_id").not_null())
        .foreign_key(&mut foreign_key(
            "lineup_watchlists",
            "lineup_id",
            "lineups",
        ))
        .foreign_key(&mut foreign_key(
            "lineup_watchlists",
            "watchlist_id",
            "watchlists",
        ))
        .to_owned()
}

pub fn indexes() -> Vec<IndexCreateStatement> {
    [
        (
            "unique_watchlist_item",
            "watchlist_items",
            vec!["watchlist_id", "tmdb_id", "media_type"],
            true,
        ),
        (
            "by_watchlist_release_date",
            "watchlist_items",
            vec!["watchlist_id", "release_date"],
            false,
        ),
        (
            "by_watchlist_custom_rank",
            "watchlist_items",
            vec!["watchlist_id", "custom_rank"],
            false,
        ),
        (
            "lineups_system_key_unique",
            "lineups",
            vec!["system_key"],
            true,
        ),
        (
            "unique_lineup_watchlist",
            "lineup_watchlists",
            vec!["lineup_id", "watchlist_id"],
            true,
        ),
    ]
    .into_iter()
    .map(|(name, table, columns, unique)| {
        let mut index = Index::create();
        index.name(name).table(Alias::new(table));
        for column in columns {
            index.col(Alias::new(column));
        }
        if unique {
            index.unique();
        }
        index
    })
    .collect()
}
