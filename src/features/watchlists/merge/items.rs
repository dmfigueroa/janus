use super::super::item_order::ItemOrderMode;
use super::super::storage::update_watchlists;
use crate::database::entities::{watchlist_items, watchlists};
use sea_orm::{
    ActiveValue::NotSet,
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, IntoActiveModel, QueryFilter, Set,
    sea_query::{Alias, Expr, ExprTrait, Func, OnConflict, Query},
};

#[derive(Clone, Copy, sea_orm::DerivePartialModel)]
#[sea_orm(entity = "watchlists::Entity", from_query_result)]
pub(super) struct Participant {
    pub id: i64,
    pub item_order_mode: ItemOrderMode,
}

pub(super) async fn merge_release(
    connection: &impl ConnectionTrait,
    source_ids: &[i64],
    target_id: i64,
) -> Result<bool, DbErr> {
    use watchlist_items::Column;
    if source_ids.is_empty() {
        return Ok(false);
    }
    let select = Query::select()
        .expr(Expr::val(target_id))
        .columns([
            Column::TmdbId,
            Column::Source,
            Column::MediaType,
            Column::Title,
            Column::ParentId,
            Column::ParentTitle,
            Column::Season,
            Column::Episode,
            Column::PosterPath,
            Column::ReleaseDate,
            Column::VoteAverage,
            Column::Runtime,
        ])
        .expr(Expr::val(Option::<i64>::None))
        .expr(Func::coalesce([Expr::col(Column::IsWatched), Expr::val(0)]))
        .columns([Column::Authors, Column::AddedAt])
        .from(watchlist_items::Entity)
        .and_where(Expr::col(Column::WatchlistId).is_in(source_ids.iter().copied()))
        .to_owned();
    let merged_watched = Func::cust("MAX")
        .arg(Func::coalesce([
            Expr::col((watchlist_items::Entity, Column::IsWatched)),
            Expr::val(0),
        ]))
        .arg(Func::coalesce([
            Expr::col((Alias::new("excluded"), Column::IsWatched)),
            Expr::val(0),
        ]));
    let mut insert = Query::insert();
    insert
        .into_table(watchlist_items::Entity)
        .columns([
            Column::WatchlistId,
            Column::TmdbId,
            Column::Source,
            Column::MediaType,
            Column::Title,
            Column::ParentId,
            Column::ParentTitle,
            Column::Season,
            Column::Episode,
            Column::PosterPath,
            Column::ReleaseDate,
            Column::VoteAverage,
            Column::Runtime,
            Column::CustomRank,
            Column::IsWatched,
            Column::Authors,
            Column::AddedAt,
        ])
        .select_from(select)
        .map_err(|error| DbErr::Custom(error.to_string()))?
        .on_conflict(
            OnConflict::columns([Column::WatchlistId, Column::TmdbId, Column::MediaType])
                .value(Column::IsWatched, merged_watched)
                .to_owned(),
        );
    let result = connection.execute(&insert).await?;
    Ok(result.rows_affected() > 0)
}

pub(super) async fn merge_custom(
    connection: &impl ConnectionTrait,
    participants: &[Participant],
    target_id: i64,
) -> Result<bool, DbErr> {
    let merged = combine(connection, participants).await?;
    watchlist_items::Entity::delete_many()
        .filter(watchlist_items::Column::WatchlistId.eq(target_id))
        .exec(connection)
        .await?;
    insert_ranked_batch(connection, target_id, &merged).await?;
    update_watchlists()
        .col_expr(
            watchlists::Column::ItemOrderMode,
            Expr::val(ItemOrderMode::Custom),
        )
        .filter(watchlists::Column::Id.eq(target_id))
        .exec(connection)
        .await?;
    Ok(!merged.is_empty())
}

async fn combine(
    connection: &impl ConnectionTrait,
    participants: &[Participant],
) -> Result<Vec<watchlist_items::Model>, DbErr> {
    let mut merged: Vec<watchlist_items::Model> = Vec::new();
    let mut positions =
        std::collections::HashMap::<(String, super::super::MediaType), usize>::new();
    for participant in participants {
        for item in load_items(connection, participant.id, participant.item_order_mode).await? {
            let key = (item.tmdb_id.clone(), item.media_type);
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
) -> Result<Vec<watchlist_items::Model>, DbErr> {
    mode.apply_order(
        watchlist_items::Entity::find()
            .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id)),
    )
    .all(connection)
    .await
}

const MERGE_INSERT_CHUNK_SIZE: usize = 500;

async fn insert_ranked_batch(
    connection: &impl ConnectionTrait,
    watchlist_id: i64,
    items: &[watchlist_items::Model],
) -> Result<(), DbErr> {
    for (chunk_index, chunk) in items.chunks(MERGE_INSERT_CHUNK_SIZE).enumerate() {
        let base_rank = (chunk_index * MERGE_INSERT_CHUNK_SIZE) as i64 + 1;
        let models = chunk.iter().enumerate().map(|(offset, item)| {
            let mut active = item.clone().into_active_model();
            active.id = NotSet;
            active.watchlist_id = Set(watchlist_id);
            active.custom_rank = Set(Some(base_rank + offset as i64));
            active
        });
        watchlist_items::Entity::insert_many(models)
            .exec_without_returning(connection)
            .await?;
    }
    Ok(())
}
