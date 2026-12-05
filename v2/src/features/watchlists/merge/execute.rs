use super::items::{self, Participant};
use super::{MergeOutcome, MergeRequest, MergeTarget, deleted_source_ids, participant_ids};
use crate::features::watchlists::storage::NEXT_ROTATION_POSITION;
use sea_orm::{ConnectionTrait, DbErr, SqliteTransactionMode, TransactionOptions};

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
    let custom = participants.iter().any(|participant| participant.custom);
    let target_id = resolve_target(connection, &request.target).await?;
    let source_ids = deleted_source_ids(request, target_id);
    copy_memberships(connection, &source_ids, target_id).await?;
    let changed = if custom {
        items::merge_custom(connection, &participants, target_id).await?
    } else {
        items::merge_release(connection, &source_ids, target_id).await?
    };
    if changed {
        stamp_last_item_added(connection, target_id).await?;
    }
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
    let (placeholders, values) = in_clause(ids);
    let rows = connection
        .query_all_raw(statement(
            &format!("SELECT id, item_order_mode FROM watchlists WHERE id IN ({placeholders})"),
            values,
        ))
        .await?;
    let modes = rows
        .iter()
        .map(Participant::from_row)
        .collect::<Result<std::collections::HashMap<_, _>, _>>()?;
    if modes.len() != ids.len() {
        return Ok(None);
    }
    ids.iter()
        .map(|id| {
            modes
                .get(id)
                .copied()
                .map(|custom| Participant { id: *id, custom })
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
    let sql = format!(
        "INSERT INTO watchlists (name, description, paused_at, last_watched_at) \
         VALUES (?, 'Merged watchlist', NULL, {NEXT_ROTATION_POSITION}) RETURNING id"
    );
    let row = connection
        .query_one_raw(statement(&sql, vec![name.into()]))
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
    let (placeholders, mut values) = in_clause(source_ids);
    values.insert(0, target_id.into());
    connection
        .execute_raw(statement(
            &format!(
                "INSERT INTO lineup_watchlists (lineup_id, watchlist_id) \
                 SELECT lineup_id, ? FROM lineup_watchlists WHERE watchlist_id IN ({placeholders}) \
                 ON CONFLICT(lineup_id, watchlist_id) DO NOTHING"
            ),
            values,
        ))
        .await?;
    Ok(())
}

async fn stamp_last_item_added(
    connection: &impl ConnectionTrait,
    target_id: i64,
) -> Result<(), DbErr> {
    connection
        .execute_raw(statement(
            "UPDATE watchlists SET last_item_added_at = CURRENT_TIMESTAMP, \
             updated_at = CURRENT_TIMESTAMP WHERE id = ?",
            vec![target_id.into()],
        ))
        .await?;
    Ok(())
}

async fn delete_sources(
    connection: &impl ConnectionTrait,
    source_ids: &[i64],
) -> Result<(), DbErr> {
    if source_ids.is_empty() {
        return Ok(());
    }
    let (placeholders, values) = in_clause(source_ids);
    connection
        .execute_raw(statement(
            &format!("DELETE FROM watchlists WHERE id IN ({placeholders})"),
            values,
        ))
        .await?;
    Ok(())
}

fn in_clause(ids: &[i64]) -> (String, Vec<sea_orm::Value>) {
    (
        vec!["?"; ids.len()].join(","),
        ids.iter().copied().map(sea_orm::Value::from).collect(),
    )
}

fn statement(sql: &str, values: Vec<sea_orm::Value>) -> sea_orm::Statement {
    super::super::storage::statement(sql, values)
}
