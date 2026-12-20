use super::super::item_order::ItemOrderMode;
use super::super::storage::{
    bump_revision, items, read_next_rotation_position, stamp_last_added, update_watchlists,
};
use super::{
    MergeOutcome, MergeRejection, MergeRequest, MergeTarget, deleted_source_ids, participant_ids,
};
use crate::database::entities::{lineup_watchlists, watchlist_items, watchlists};
use sea_orm::{
    ActiveValue::NotSet,
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, IntoActiveModel, QueryFilter, Set,
    sea_query::{Alias, Expr, ExprTrait, Func, OnConflict, Query},
};
use std::collections::HashMap;

const MERGE_INSERT_CHUNK_SIZE: usize = 500;

#[derive(Clone, Copy, sea_orm::DerivePartialModel)]
#[sea_orm(entity = "watchlists::Entity", from_query_result)]
struct Participant {
    id: i64,
    item_order_mode: ItemOrderMode,
}

pub(super) async fn apply(
    connection: &impl ConnectionTrait,
    request: &MergeRequest,
) -> Result<MergeOutcome, DbErr> {
    let ids = participant_ids(request);
    let rows: Vec<Participant> = watchlists::Entity::find()
        .filter(watchlists::Column::Id.is_in(ids.iter().copied()))
        .into_partial_model()
        .all(connection)
        .await?;
    let by_id: HashMap<i64, Participant> = rows.into_iter().map(|row| (row.id, row)).collect();
    if by_id.len() != ids.len() {
        return Ok(MergeOutcome::Rejected(MergeRejection::not_found()));
    }
    let participants: Vec<Participant> =
        ids.iter().filter_map(|id| by_id.get(id).copied()).collect();
    let custom = participants
        .iter()
        .any(|participant| participant.item_order_mode == ItemOrderMode::Custom);
    let target_id = match &request.target {
        MergeTarget::Existing(id) => id.get(),
        MergeTarget::New(name) => insert_merged_watchlist(connection, name.as_str()).await?,
    };
    let source_ids = deleted_source_ids(request, target_id);
    if !source_ids.is_empty() {
        copy_memberships(connection, &source_ids, target_id).await?;
    }
    let changed = if custom {
        merge_custom(connection, &participants, target_id).await?
    } else {
        merge_release(connection, &source_ids, target_id).await?
    };
    if changed {
        stamp_last_added(connection, target_id).await?;
    }
    bump_revision(connection, target_id).await?;
    if !source_ids.is_empty() {
        watchlists::Entity::delete_many()
            .filter(watchlists::Column::Id.is_in(source_ids.iter().copied()))
            .exec(connection)
            .await?;
    }
    Ok(MergeOutcome::Merged {
        target_id,
        deleted_source_ids: source_ids,
    })
}

async fn insert_merged_watchlist(
    connection: &impl ConnectionTrait,
    name: &str,
) -> Result<i64, DbErr> {
    let position = read_next_rotation_position(connection).await?;
    let mut insert = Query::insert();
    insert
        .into_table(watchlists::Entity)
        .columns([
            watchlists::Column::Name,
            watchlists::Column::Description,
            watchlists::Column::PausedAt,
            watchlists::Column::LastWatchedAt,
            watchlists::Column::RotationEntryPosition,
        ])
        .values([
            Expr::val(name),
            Expr::val("Merged watchlist"),
            Expr::val(Option::<String>::None),
            Expr::val(position.clone()),
            Expr::val(position),
        ])
        .map_err(|error| DbErr::Custom(error.to_string()))?
        .returning_col(watchlists::Column::Id);
    connection
        .query_one(&insert)
        .await?
        .ok_or_else(|| DbErr::Custom("Missing merged watchlist row".to_owned()))?
        .try_get("", "id")
}

async fn copy_memberships(
    connection: &impl ConnectionTrait,
    source_ids: &[i64],
    target_id: i64,
) -> Result<(), DbErr> {
    let select = Query::select()
        .column(lineup_watchlists::Column::LineupId)
        .expr(Expr::val(target_id))
        .from(lineup_watchlists::Entity)
        .and_where(
            Expr::col(lineup_watchlists::Column::WatchlistId).is_in(source_ids.iter().copied()),
        )
        .to_owned();
    let mut insert = Query::insert();
    insert
        .into_table(lineup_watchlists::Entity)
        .columns([
            lineup_watchlists::Column::LineupId,
            lineup_watchlists::Column::WatchlistId,
        ])
        .select_from(select)
        .map_err(|error| DbErr::Custom(error.to_string()))?
        .on_conflict(
            OnConflict::columns([
                lineup_watchlists::Column::LineupId,
                lineup_watchlists::Column::WatchlistId,
            ])
            .do_nothing()
            .to_owned(),
        );
    connection.execute(&insert).await?;
    Ok(())
}

async fn merge_release(
    connection: &impl ConnectionTrait,
    source_ids: &[i64],
    target_id: i64,
) -> Result<bool, DbErr> {
    use watchlist_items::Column;
    if source_ids.is_empty() {
        return Ok(false);
    }
    const SHARED_COLS: [Column; 12] = [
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
    ];
    let select = Query::select()
        .expr(Expr::val(target_id))
        .columns(SHARED_COLS)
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
    let mut columns = vec![Column::WatchlistId];
    columns.extend(SHARED_COLS);
    columns.extend([
        Column::CustomRank,
        Column::IsWatched,
        Column::Authors,
        Column::AddedAt,
    ]);
    let mut insert = Query::insert();
    insert
        .into_table(watchlist_items::Entity)
        .columns(columns)
        .select_from(select)
        .map_err(|error| DbErr::Custom(error.to_string()))?
        .on_conflict(
            OnConflict::columns([Column::WatchlistId, Column::TmdbId, Column::MediaType])
                .value(Column::IsWatched, merged_watched)
                .to_owned(),
        );
    Ok(connection.execute(&insert).await?.rows_affected() > 0)
}

async fn merge_custom(
    connection: &impl ConnectionTrait,
    participants: &[Participant],
    target_id: i64,
) -> Result<bool, DbErr> {
    let mut merged: Vec<watchlist_items::Model> = Vec::new();
    let mut positions = HashMap::<(String, super::super::MediaType), usize>::new();
    for participant in participants {
        for item in items(
            connection,
            participant.id,
            participant.item_order_mode,
            None,
        )
        .await?
        {
            let key = (item.tmdb_id.clone(), item.media_type);
            if let Some(&position) = positions.get(&key) {
                merged[position].is_watched |= item.is_watched;
            } else {
                positions.insert(key, merged.len());
                merged.push(item);
            }
        }
    }
    watchlist_items::Entity::delete_many()
        .filter(watchlist_items::Column::WatchlistId.eq(target_id))
        .exec(connection)
        .await?;
    for (chunk_index, chunk) in merged.chunks(MERGE_INSERT_CHUNK_SIZE).enumerate() {
        let base_rank = (chunk_index * MERGE_INSERT_CHUNK_SIZE) as i64 + 1;
        let models = chunk.iter().enumerate().map(|(offset, item)| {
            let mut active = item.clone().into_active_model();
            active.id = NotSet;
            active.watchlist_id = Set(target_id);
            active.custom_rank = Set(Some(base_rank + offset as i64));
            active
        });
        watchlist_items::Entity::insert_many(models)
            .exec_without_returning(connection)
            .await?;
    }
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
