use super::items::{self, Participant};
use super::{MergeOutcome, MergeRequest, MergeTarget, deleted_source_ids, participant_ids};
use crate::database::entities::{lineup_watchlists, watchlists};
use crate::features::watchlists::storage::{
    bump_revision, read_next_rotation_position, stamp_last_added,
};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, SqliteTransactionMode,
    TransactionOptions,
    sea_query::{Expr, ExprTrait, OnConflict, Query},
};

pub(super) fn immediate() -> TransactionOptions {
    TransactionOptions {
        sqlite_transaction_mode: Some(SqliteTransactionMode::Immediate),
        ..TransactionOptions::default()
    }
}

pub(super) async fn apply(
    connection: &impl ConnectionTrait,
    request: &MergeRequest,
) -> Result<MergeOutcome, DbErr> {
    let participants = load_participants(connection, &participant_ids(request)).await?;
    let Some(participants) = participants else {
        return Ok(MergeOutcome::Rejected(super::MergeRejection::not_found()));
    };
    let custom = participants
        .iter()
        .any(|participant| participant.item_order_mode == super::super::ItemOrderMode::Custom);
    let target_id = resolve_target(connection, &request.target).await?;
    let source_ids = deleted_source_ids(request, target_id);
    copy_memberships(connection, &source_ids, target_id).await?;
    let changed = if custom {
        items::merge_custom(connection, &participants, target_id).await?
    } else {
        items::merge_release(connection, &source_ids, target_id).await?
    };
    if changed {
        stamp_last_added(connection, target_id).await?;
    }
    bump_revision(connection, target_id).await?;
    delete_sources(connection, &source_ids).await?;
    Ok(MergeOutcome::Merged {
        target_id,
        deleted_source_ids: source_ids,
    })
}

async fn load_participants(
    connection: &impl ConnectionTrait,
    ids: &[i64],
) -> Result<Option<Vec<Participant>>, DbErr> {
    let rows: Vec<Participant> = watchlists::Entity::find()
        .filter(watchlists::Column::Id.is_in(ids.iter().copied()))
        .into_partial_model()
        .all(connection)
        .await?;
    let modes: std::collections::HashMap<_, _> = rows
        .into_iter()
        .map(|participant| (participant.id, participant))
        .collect();
    if modes.len() != ids.len() {
        return Ok(None);
    }
    ids.iter()
        .map(|id| {
            modes
                .get(id)
                .copied()
                .ok_or_else(|| DbErr::Custom(format!("Missing merge participant {id}")))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

async fn resolve_target(
    connection: &impl ConnectionTrait,
    target: &MergeTarget,
) -> Result<i64, DbErr> {
    match target {
        MergeTarget::Existing(id) => Ok(id.get()),
        MergeTarget::New(name) => insert_merged_watchlist(connection, name.as_str()).await,
    }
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
    let row = connection
        .query_one(&insert)
        .await?
        .ok_or_else(|| DbErr::Custom("Missing merged watchlist row".to_owned()))?;
    row.try_get("", "id")
}

async fn copy_memberships(
    connection: &impl ConnectionTrait,
    source_ids: &[i64],
    target_id: i64,
) -> Result<(), DbErr> {
    if source_ids.is_empty() {
        return Ok(());
    }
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

async fn delete_sources(
    connection: &impl ConnectionTrait,
    source_ids: &[i64],
) -> Result<(), DbErr> {
    if source_ids.is_empty() {
        return Ok(());
    }
    watchlists::Entity::delete_many()
        .filter(watchlists::Column::Id.is_in(source_ids.iter().copied()))
        .exec(connection)
        .await?;
    Ok(())
}
