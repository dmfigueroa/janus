use super::super::item_order::ItemOrderMode;
use sea_orm::{ConnectionTrait, DbErr, QueryResult};

#[derive(Clone, Copy)]
pub(super) struct Participant {
    pub id: i64,
    pub custom: bool,
}

impl Participant {
    pub(super) fn from_row(row: &QueryResult) -> Result<(i64, bool), DbErr> {
        let id = row.try_get("", "id")?;
        let mode = ItemOrderMode::from_stored(&row.try_get::<String>("", "item_order_mode")?)?;
        Ok((id, mode == ItemOrderMode::Custom))
    }
}

struct CopiedItem {
    tmdb_id: String,
    source: String,
    media_type: String,
    title: String,
    parent_id: Option<String>,
    parent_title: Option<String>,
    season: Option<i64>,
    episode: Option<String>,
    poster_path: Option<String>,
    release_date: Option<String>,
    vote_average: Option<f64>,
    runtime: Option<i64>,
    is_watched: bool,
    authors: Option<String>,
    added_at: String,
}

pub(super) async fn merge_release(
    connection: &impl ConnectionTrait,
    source_ids: &[i64],
    target_id: i64,
) -> Result<bool, DbErr> {
    if source_ids.is_empty() {
        return Ok(false);
    }
    let placeholders = vec!["?"; source_ids.len()].join(",");
    let mut values = vec![sea_orm::Value::from(target_id)];
    values.extend(source_ids.iter().copied().map(sea_orm::Value::from));
    let rows = connection
        .query_all_raw(statement(
            &format!(
                "INSERT INTO watchlist_items (\
                    id, watchlist_id, tmdb_id, source, media_type, title, parent_id, parent_title, \
                    season, episode, poster_path, release_date, vote_average, runtime, custom_rank, \
                    is_watched, authors, added_at\
                 ) \
                 SELECT NULL, ?, tmdb_id, source, media_type, title, parent_id, parent_title, \
                    season, episode, poster_path, release_date, vote_average, runtime, NULL, \
                    COALESCE(is_watched, 0), authors, added_at \
                 FROM watchlist_items WHERE watchlist_id IN ({placeholders}) \
                 ON CONFLICT(watchlist_id, tmdb_id, media_type) DO UPDATE SET \
                    is_watched = MAX(\
                        COALESCE(watchlist_items.is_watched, 0), \
                        COALESCE(excluded.is_watched, 0)\
                    ) \
                 RETURNING id"
            ),
            values,
        ))
        .await?;
    Ok(!rows.is_empty())
}

pub(super) async fn merge_custom(
    connection: &impl ConnectionTrait,
    participants: &[Participant],
    target_id: i64,
) -> Result<bool, DbErr> {
    let merged = combine(connection, participants).await?;
    connection
        .execute_raw(statement(
            "DELETE FROM watchlist_items WHERE watchlist_id = ?",
            vec![target_id.into()],
        ))
        .await?;
    for (index, item) in merged.iter().enumerate() {
        insert_ranked(connection, target_id, item, (index + 1) as i64).await?;
    }
    connection
        .execute_raw(statement(
            "UPDATE watchlists SET item_order_mode = 'custom', updated_at = CURRENT_TIMESTAMP \
             WHERE id = ?",
            vec![target_id.into()],
        ))
        .await?;
    Ok(!merged.is_empty())
}

async fn combine(
    connection: &impl ConnectionTrait,
    participants: &[Participant],
) -> Result<Vec<CopiedItem>, DbErr> {
    let mut merged: Vec<CopiedItem> = Vec::new();
    let mut positions = std::collections::HashMap::<(String, String), usize>::new();
    for participant in participants {
        let mode = if participant.custom {
            ItemOrderMode::Custom
        } else {
            ItemOrderMode::Release
        };
        for item in load_items(connection, participant.id, mode).await? {
            let key = (item.tmdb_id.clone(), item.media_type.clone());
            if let Some(position) = positions.get(&key).copied() {
                merged[position].is_watched |= item.is_watched;
            } else {
                positions.insert(key, merged.len());
                merged.push(item);
            }
        }
    }
    Ok(merged)
}

async fn load_items(
    connection: &impl ConnectionTrait,
    watchlist_id: i64,
    mode: ItemOrderMode,
) -> Result<Vec<CopiedItem>, DbErr> {
    connection
        .query_all_raw(statement(
            &format!(
                "SELECT * FROM watchlist_items WHERE watchlist_id = ? ORDER BY {}",
                mode.order_sql()
            ),
            vec![watchlist_id.into()],
        ))
        .await?
        .iter()
        .map(CopiedItem::from_row)
        .collect()
}

async fn insert_ranked(
    connection: &impl ConnectionTrait,
    watchlist_id: i64,
    item: &CopiedItem,
    rank: i64,
) -> Result<(), DbErr> {
    connection
        .execute_raw(statement(
            "INSERT INTO watchlist_items (\
                watchlist_id, tmdb_id, source, media_type, title, parent_id, parent_title, \
                season, episode, poster_path, release_date, vote_average, runtime, custom_rank, \
                is_watched, authors, added_at\
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            vec![
                watchlist_id.into(),
                item.tmdb_id.clone().into(),
                item.source.clone().into(),
                item.media_type.clone().into(),
                item.title.clone().into(),
                item.parent_id.clone().into(),
                item.parent_title.clone().into(),
                item.season.into(),
                item.episode.clone().into(),
                item.poster_path.clone().into(),
                item.release_date.clone().into(),
                optional_real(item.vote_average),
                item.runtime.into(),
                rank.into(),
                i64::from(item.is_watched).into(),
                item.authors.clone().into(),
                item.added_at.clone().into(),
            ],
        ))
        .await?;
    Ok(())
}

fn optional_real(value: Option<f64>) -> sea_orm::Value {
    match value {
        Some(value) => value.into(),
        None => None::<f64>.into(),
    }
}

fn statement(sql: &str, values: Vec<sea_orm::Value>) -> sea_orm::Statement {
    super::super::storage::statement(sql, values)
}

impl CopiedItem {
    fn from_row(row: &QueryResult) -> Result<Self, DbErr> {
        let watched: Option<i64> = row.try_get("", "is_watched")?;
        Ok(Self {
            tmdb_id: row.try_get("", "tmdb_id")?,
            source: row.try_get("", "source")?,
            media_type: row.try_get("", "media_type")?,
            title: row.try_get("", "title")?,
            parent_id: row.try_get("", "parent_id")?,
            parent_title: row.try_get("", "parent_title")?,
            season: row.try_get("", "season")?,
            episode: row.try_get("", "episode")?,
            poster_path: row.try_get("", "poster_path")?,
            release_date: row.try_get("", "release_date")?,
            vote_average: row.try_get("", "vote_average")?,
            runtime: row.try_get("", "runtime")?,
            is_watched: watched == Some(1),
            authors: row.try_get("", "authors")?,
            added_at: row.try_get("", "added_at")?,
        })
    }
}
