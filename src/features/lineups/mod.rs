mod editor;
mod model;
mod rules;
pub mod view;
pub(crate) mod web;

use crate::database::entities::{lineup_kind::LineupKind, lineup_watchlists, lineups, watchlist_stats, watchlists};
use crate::features::watchlists::storage::immediate;
use crate::features::watchlists::{
    CooldownCutoff, WatchlistRank, WatchlistRecord, Watchlists, all_summaries_in, compare_recency, hydrate,
    sync_dirty_stats,
};
use model::RankedLineup;
pub use model::{
    CustomLineup, Lineup, LineupManagementData, LineupOverview, LineupPreview, LineupReference, StagedLineup,
    SystemLineup, SystemLineupKey, WatchNow,
};
pub use rules::{LineupError, LineupErrorField, LineupRejection, LineupRejectionCode};
use rules::{find_target, resolve_complete_order, valid_watchlists, validate_custom_name};
use sea_orm::{
    ActiveModelTrait, DatabaseTransaction, FromQueryResult, PaginatorTrait, QueryOrder, QuerySelect, Set,
    TransactionTrait, prelude::*, sea_query::*,
};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveCustomLineup {
    pub id: Option<i64>,
    pub name: String,
    pub watchlist_ids: Vec<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineupChanges {
    pub name: Option<String>,
    pub enabled: Option<bool>,
}

#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum LineupMoveDirection {
    Up,
    Down,
}

pub(crate) enum StoredLineup {
    System { identity: lineups::Model, system_key: SystemLineupKey },
    Custom { identity: lineups::Model },
}

impl StoredLineup {
    pub(crate) fn identity(&self) -> &lineups::Model {
        match self {
            Self::System { identity, .. } | Self::Custom { identity } => identity,
        }
    }

    pub(crate) fn is_system(&self) -> bool {
        matches!(self, Self::System { .. })
    }

    pub(crate) fn reference(&self) -> LineupReference {
        match self {
            Self::System { system_key, .. } => LineupReference::System(*system_key),
            Self::Custom { identity } => LineupReference::Custom(identity.id),
        }
    }
}

pub async fn read_lineup_management(lists: &Watchlists) -> Result<LineupManagementData, DbErr> {
    sync_dirty_stats(&lists.0).await?;
    let (transaction, configured) = begin_seeded_read(&lists.0).await?;
    let mut summaries = all_summaries_in(&transaction).await?;
    let mut memberships: HashMap<i64, HashSet<i64>> = HashMap::new();
    for entry in lineup_watchlists::Entity::find().all(&transaction).await? {
        memberships.entry(entry.lineup_id).or_default().insert(entry.watchlist_id);
    }
    transaction.commit().await?;
    summaries.sort_by(compare_recency);
    let cutoff = CooldownCutoff::current();
    let ranks: Vec<_> = summaries.iter().map(WatchlistRank::from).collect();
    let by_id: HashMap<_, _> = summaries.iter().map(|summary| (summary.watchlist.id, summary)).collect();
    let lineups = configured
        .into_iter()
        .map(|entry| RankedLineup::build(entry, &ranks, &memberships, &cutoff).into_lineup(&by_id))
        .collect();
    Ok(LineupManagementData { lineups, watchlists: summaries })
}

pub async fn read_lineups(lists: &Watchlists) -> Result<Vec<Lineup>, DbErr> {
    Ok(read_lineup_management(lists).await?.lineups)
}

pub async fn read_lineup_overviews(lists: &Watchlists) -> Result<Vec<LineupOverview>, DbErr> {
    sync_dirty_stats(&lists.0).await?;
    let (transaction, configured) = begin_seeded_read(&lists.0).await?;
    let custom_counts = custom_lineup_overview_counts(&transaction, &CooldownCutoff::current()).await?;
    transaction.commit().await?;
    Ok(configured
        .into_iter()
        .map(|entry| match entry {
            StoredLineup::System { identity, system_key } => LineupOverview::System { identity, system_key },
            StoredLineup::Custom { identity } => {
                let (configured_count, eligible_count) = custom_counts.get(&identity.id).copied().unwrap_or((0, 0));
                LineupOverview::Custom { identity, configured_count, eligible_count }
            }
        })
        .collect())
}

pub async fn read_lineup(lists: &Watchlists, reference: LineupReference) -> Result<Option<Lineup>, DbErr> {
    if let LineupReference::Custom(id) = reference {
        return read_custom_lineup(lists, id, false, None).await.map(|lineup| lineup.map(Lineup::Custom));
    }
    sync_dirty_stats(&lists.0).await?;
    let (transaction, configured) = begin_seeded_read(&lists.0).await?;
    let Some(entry) = configured.into_iter().find(|entry| entry.reference() == reference) else {
        transaction.commit().await?;
        return Ok(None);
    };
    let ranks = WatchlistRank::load_sorted(&transaction).await?;
    let ranked = RankedLineup::build(entry, &ranks, &HashMap::new(), &CooldownCutoff::current());
    let shown: HashSet<i64> = ranked.configured.iter().chain(&ranked.eligible).copied().collect();
    let headers: Vec<_> =
        ranks.iter().filter(|rank| shown.contains(&rank.watchlist.id)).map(|rank| rank.watchlist.clone()).collect();
    let ids: Vec<_> = headers.iter().map(|header| header.id).collect();
    let summaries = hydrate(&transaction, headers, &ids).await?;
    transaction.commit().await?;
    let by_id: HashMap<_, _> = summaries.iter().map(|summary| (summary.watchlist.id, summary)).collect();
    Ok(Some(ranked.into_lineup(&by_id)))
}

pub(crate) const CUSTOM_LINEUP_PAGE_SIZE: usize = 48;

pub(crate) async fn read_custom_lineup_eligible_page(
    lists: &Watchlists,
    id: i64,
    offset: usize,
    limit: usize,
) -> Result<Option<(CustomLineup, bool)>, DbErr> {
    let Some(mut lineup) = read_custom_lineup(lists, id, true, Some((offset, limit + 1))).await? else {
        return Ok(None);
    };
    let has_more = lineup.eligible_watchlists.len() > limit;
    if has_more {
        lineup.eligible_watchlists.truncate(limit);
    }
    Ok(Some((lineup, has_more)))
}

pub(crate) async fn read_custom_lineup_identity(lists: &Watchlists, id: i64) -> Result<Option<lineups::Model>, DbErr> {
    custom_lineup_by_id(&lists.0, id).await
}

pub(crate) async fn read_custom_lineup_edit_state(
    lists: &Watchlists,

    id: i64,
) -> Result<Option<(lineups::Model, Vec<i64>)>, DbErr> {
    let transaction = lists.0.begin().await?;
    let Some(identity) = custom_lineup_by_id(&transaction, id).await? else {
        transaction.commit().await?;
        return Ok(None);
    };
    let member_ids = lineup_watchlists::Entity::find()
        .select_only()
        .column(lineup_watchlists::Column::WatchlistId)
        .filter(lineup_watchlists::Column::LineupId.eq(id))
        .into_tuple::<i64>()
        .all(&transaction)
        .await?;
    transaction.commit().await?;
    Ok(Some((identity, member_ids)))
}

async fn read_custom_lineup(
    lists: &Watchlists,
    id: i64,
    eligible_only: bool,
    page: Option<(usize, usize)>,
) -> Result<Option<CustomLineup>, DbErr> {
    if id <= 0 {
        return Ok(None);
    }
    sync_dirty_stats(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let Some(identity) = custom_lineup_by_id(&transaction, id).await? else {
        transaction.commit().await?;
        return Ok(None);
    };
    let cutoff = CooldownCutoff::current();
    let mut query = Query::select();
    query
        .expr(Expr::col((watchlists::Entity, Asterisk)))
        .from(watchlists::Entity)
        .inner_join(
            lineup_watchlists::Entity,
            Expr::col((lineup_watchlists::Entity, lineup_watchlists::Column::WatchlistId))
                .equals((watchlists::Entity, watchlists::Column::Id)),
        )
        .and_where(Expr::col((lineup_watchlists::Entity, lineup_watchlists::Column::LineupId)).eq(id))
        .order_by((watchlists::Entity, watchlists::Column::LastWatchedAt), Order::Asc)
        .order_by((watchlists::Entity, watchlists::Column::CreatedAt), Order::Asc)
        .order_by((watchlists::Entity, watchlists::Column::Id), Order::Asc);
    if eligible_only {
        query
            .inner_join(
                watchlist_stats::Entity,
                Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchlistId))
                    .equals((watchlists::Entity, watchlists::Column::Id)),
            )
            .cond_where(eligible_watchlist_condition(&cutoff));
    }
    if let Some((offset, limit)) = page {
        query.limit(limit as u64).offset(offset as u64);
    }
    let headers: Vec<WatchlistRecord> = transaction
        .query_all(&query)
        .await?
        .iter()
        .map(|row| WatchlistRecord::from_query_result(row, ""))
        .collect::<Result<_, _>>()?;
    let ids: Vec<_> = headers.iter().map(|header| header.id).collect();
    let summaries = hydrate(&transaction, headers, &ids).await?;
    transaction.commit().await?;
    let (configured_watchlists, eligible_watchlists) = if eligible_only {
        (Vec::new(), summaries)
    } else {
        let eligible = summaries
            .iter()
            .filter(|summary| summary.eligible() && !summary.watchlist.is_cooling_down(&cutoff))
            .cloned()
            .collect();
        (summaries, eligible)
    };
    Ok(Some(CustomLineup { identity, configured_watchlists, eligible_watchlists }))
}

async fn with_seeded_lineups<T>(
    lists: &Watchlists,

    operation: impl AsyncFnOnce(&DatabaseTransaction, Vec<StoredLineup>) -> Result<T, LineupError>,
) -> Result<T, LineupError> {
    let transaction = lists.0.begin_with_options(immediate()).await?;
    let mut existing = configured_lineups(&transaction).await?;
    let mut seeded = false;
    if !has_all_system_lineups(&existing) {
        seed_system_lineups_in(&transaction).await?;
        existing = configured_lineups(&transaction).await?;
        seeded = true;
    }
    match operation(&transaction, existing).await {
        Ok(value) => {
            transaction.commit().await?;
            Ok(value)
        }
        Err(LineupError::Rejected(rejection)) => {
            if seeded {
                transaction.commit().await?;
            }
            Err(LineupError::Rejected(rejection))
        }
        Err(error) => Err(error),
    }
}

pub async fn create_custom_lineup(lists: &Watchlists, name: &str) -> Result<i64, LineupError> {
    save_custom_lineup(lists, SaveCustomLineup { id: None, name: name.to_owned(), watchlist_ids: Vec::new() }).await
}

pub async fn save_custom_lineup(lists: &Watchlists, input: SaveCustomLineup) -> Result<i64, LineupError> {
    with_seeded_lineups(lists, async move |transaction, existing| {
        let target_id = match input.id {
            Some(id) => Some(
                find_target(&existing, LineupReference::Custom(id))
                    .ok_or_else(LineupRejection::not_found)?
                    .identity()
                    .id,
            ),
            None => None,
        };
        let trimmed_name = validate_custom_name(&input.name, &existing, target_id)?;
        if !valid_watchlists(transaction, &input.watchlist_ids).await? {
            return Err(LineupRejection::validation("One or more watchlists no longer exist.").into());
        }
        let lineup_id = match target_id {
            Some(id) => {
                update_lineup_fields(transaction, id, Some(trimmed_name), None).await?;
                id
            }
            None => {
                let next_rank = existing.iter().map(|entry| entry.identity().rank).max().unwrap_or(-1) + 1;
                lineups::ActiveModel {
                    kind: Set(LineupKind::Custom),
                    name: Set(trimmed_name.to_owned()),
                    rank: Set(next_rank),
                    ..Default::default()
                }
                .insert(transaction)
                .await?
                .id
            }
        };
        replace_members(transaction, lineup_id, &input.watchlist_ids, target_id.is_some()).await?;
        Ok(lineup_id)
    })
    .await
}

pub async fn update_lineup(
    lists: &Watchlists,

    reference: LineupReference,

    changes: LineupChanges,
) -> Result<(), LineupError> {
    with_seeded_lineups(lists, async move |transaction, existing| {
        let target = find_target(&existing, reference).ok_or_else(LineupRejection::not_found)?;
        if changes.name.is_none() && changes.enabled.is_none() {
            return Err(LineupRejection::validation("Provide a name or enabled state.").into());
        }
        if changes.name.is_some() && target.is_system() {
            return Err(LineupRejection::forbidden("Automatic lineups cannot be renamed.").into());
        }
        let trimmed = changes
            .name
            .as_deref()
            .map(|raw| validate_custom_name(raw, &existing, Some(target.identity().id)))
            .transpose()?;
        update_lineup_fields(transaction, target.identity().id, trimmed, changes.enabled).await?;
        Ok(())
    })
    .await
}

pub async fn set_lineup_watchlists(
    lists: &Watchlists,

    reference: LineupReference,

    ids: &[i64],
) -> Result<(), LineupError> {
    if matches!(reference, LineupReference::System(_)) {
        return Err(LineupRejection::forbidden("Automatic lineup membership is dynamic.").into());
    }
    with_seeded_lineups(lists, async move |transaction, existing| {
        let target = find_target(&existing, reference).ok_or_else(LineupRejection::not_found)?;
        if !valid_watchlists(transaction, ids).await? {
            return Err(LineupRejection::validation("Watchlist IDs must be distinct and exist.").into());
        }
        replace_members(transaction, target.identity().id, ids, true).await?;
        Ok(())
    })
    .await
}

pub async fn delete_lineup(lists: &Watchlists, reference: LineupReference) -> Result<(), LineupError> {
    if matches!(reference, LineupReference::System(_)) {
        return Err(LineupRejection::forbidden("Automatic lineups cannot be deleted.").into());
    }
    with_seeded_lineups(lists, async move |transaction, existing| {
        let target = find_target(&existing, reference).ok_or_else(LineupRejection::not_found)?;
        lineups::Entity::delete_by_id(target.identity().id).exec(transaction).await?;
        Ok(())
    })
    .await
}

pub async fn reorder_lineups(lists: &Watchlists, references: &[LineupReference]) -> Result<(), LineupError> {
    with_seeded_lineups(lists, async move |transaction, existing| {
        let ordered_ids = resolve_complete_order(&existing, references)
            .ok_or_else(|| LineupRejection::validation("Provide every lineup exactly once."))?;
        persist_order(transaction, &existing, &ordered_ids).await
    })
    .await
}

pub(crate) async fn move_lineup(
    lists: &Watchlists,

    reference: LineupReference,

    direction: LineupMoveDirection,
) -> Result<(), LineupError> {
    with_seeded_lineups(lists, async move |transaction, existing| {
        let index =
            existing.iter().position(|entry| entry.reference() == reference).ok_or_else(LineupRejection::not_found)?;
        let neighbor = match direction {
            LineupMoveDirection::Up => index.checked_sub(1),
            LineupMoveDirection::Down => (index + 1 < existing.len()).then_some(index + 1),
        };
        let Some(neighbor) = neighbor else {
            return Ok(());
        };
        let mut ordered_ids: Vec<_> = existing.iter().map(|entry| entry.identity().id).collect();
        ordered_ids.swap(index, neighbor);
        persist_order(transaction, &existing, &ordered_ids).await
    })
    .await
}

fn has_all_system_lineups(configured: &[StoredLineup]) -> bool {
    configured.iter().filter(|entry| entry.is_system()).count() == SystemLineupKey::ALL.len()
}

async fn seed_system_lineups_in<C: ConnectionTrait>(connection: &C) -> Result<(), DbErr> {
    let models = SystemLineupKey::DEFAULTS.into_iter().zip(0_i64..).map(|((key, name), rank)| lineups::ActiveModel {
        kind: Set(LineupKind::System),
        system_key: Set(Some(key)),
        name: Set(name.to_owned()),
        enabled: Set(true),
        rank: Set(rank),
        ..Default::default()
    });
    lineups::Entity::insert_many(models)
        .on_conflict_do_nothing_on([lineups::Column::SystemKey])
        .exec_without_returning(connection)
        .await?;
    Ok(())
}

pub(super) async fn begin_seeded_read(
    database: &DatabaseConnection,
) -> Result<(DatabaseTransaction, Vec<StoredLineup>), DbErr> {
    let transaction = database.begin().await?;
    let configured = configured_lineups(&transaction).await?;
    if has_all_system_lineups(&configured) {
        return Ok((transaction, configured));
    }
    drop(transaction);
    let write_transaction = database.begin_with_options(immediate()).await?;
    seed_system_lineups_in(&write_transaction).await?;
    write_transaction.commit().await?;
    let transaction = database.begin().await?;
    let configured = configured_lineups(&transaction).await?;
    Ok((transaction, configured))
}

async fn configured_lineups<C: ConnectionTrait>(database: &C) -> Result<Vec<StoredLineup>, DbErr> {
    lineups::Entity::find()
        .order_by_asc(lineups::Column::Rank)
        .order_by_asc(lineups::Column::Id)
        .all(database)
        .await?
        .into_iter()
        .map(|stored| match (stored.kind, stored.system_key) {
            (LineupKind::System, Some(system_key)) => Ok(StoredLineup::System { identity: stored, system_key }),
            (LineupKind::Custom, None) => Ok(StoredLineup::Custom { identity: stored }),
            (kind, _) => Err(DbErr::Custom(format!("Unsupported lineup kind/system_key combination: {kind:?}"))),
        })
        .collect()
}

async fn custom_lineup_by_id<C: ConnectionTrait>(database: &C, id: i64) -> Result<Option<lineups::Model>, DbErr> {
    if id <= 0 {
        return Ok(None);
    }
    lineups::Entity::find_by_id(id).filter(lineups::Column::Kind.eq(LineupKind::Custom)).one(database).await
}

pub(super) async fn existing_watchlist_count<C: ConnectionTrait>(connection: &C, ids: &[i64]) -> Result<u64, DbErr> {
    if ids.is_empty() {
        return Ok(0);
    }
    watchlists::Entity::find().filter(watchlists::Column::Id.is_in(ids.iter().copied())).count(connection).await
}

async fn update_lineup_fields<C: ConnectionTrait>(
    connection: &C,

    id: i64,

    name: Option<&str>,

    enabled: Option<bool>,
) -> Result<(), DbErr> {
    if name.is_none() && enabled.is_none() {
        return Ok(());
    }
    let mut update = lineups::Entity::update_many().filter(lineups::Column::Id.eq(id));
    if let Some(name) = name {
        update = update.col_expr(lineups::Column::Name, Expr::val(name));
    }
    if let Some(enabled) = enabled {
        update = update.col_expr(lineups::Column::Enabled, Expr::val(enabled));
    }
    update.exec(connection).await?;
    Ok(())
}

async fn persist_order(
    transaction: &DatabaseTransaction,

    existing: &[StoredLineup],

    ordered_ids: &[i64],
) -> Result<(), LineupError> {
    let current: HashMap<_, _> = existing.iter().map(|entry| (entry.identity().id, entry.identity().rank)).collect();
    let updates: Vec<_> = ordered_ids
        .iter()
        .copied()
        .zip(0_i64..)
        .filter(|&(id, rank)| current.get(&id).copied() != Some(rank))
        .collect();
    if !updates.is_empty() {
        let rank_case = updates
            .iter()
            .fold(CaseStatement::new(), |case, &(id, rank)| case.case(Expr::col(lineups::Column::Id).eq(id), rank));
        lineups::Entity::update_many()
            .col_expr(lineups::Column::Rank, rank_case.into())
            .filter(lineups::Column::Id.is_in(updates.iter().map(|&(id, _)| id)))
            .exec(transaction)
            .await?;
    }
    Ok(())
}

fn eligible_watchlist_condition(cutoff: &CooldownCutoff) -> Condition {
    Condition::all()
        .add(Expr::col((watchlists::Entity, watchlists::Column::PausedAt)).is_null())
        .add(cutoff.admits())
        .add(
            Expr::col((watchlist_stats::Entity, watchlist_stats::Column::TotalItems))
                .gt(Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchedItems))),
        )
}

async fn custom_lineup_overview_counts<C: ConnectionTrait>(
    database: &C,

    cutoff: &CooldownCutoff,
) -> Result<HashMap<i64, (usize, usize)>, DbErr> {
    use lineup_watchlists::{Column, Entity};
    let eligible_case = CaseStatement::new().case(eligible_watchlist_condition(cutoff), 1_i64).finally(0_i64);
    let select = Query::select()
        .column((Entity, Column::LineupId))
        .expr_as(Func::count(Expr::col(Asterisk)), Alias::new("configured"))
        .expr_as(Func::sum(eligible_case), Alias::new("eligible"))
        .from(Entity)
        .inner_join(
            watchlists::Entity,
            Expr::col((watchlists::Entity, watchlists::Column::Id)).equals((Entity, Column::WatchlistId)),
        )
        .left_join(
            watchlist_stats::Entity,
            Expr::col((watchlist_stats::Entity, watchlist_stats::Column::WatchlistId))
                .equals((watchlists::Entity, watchlists::Column::Id)),
        )
        .group_by_col((Entity, Column::LineupId))
        .to_owned();
    let mut counts = HashMap::new();
    for row in database.query_all(&select).await? {
        counts.insert(
            row.try_get_by_index(0)?,
            (row.try_get_by_index::<i64>(1)? as usize, row.try_get_by_index::<i64>(2)? as usize),
        );
    }
    Ok(counts)
}

async fn replace_members<C: ConnectionTrait>(
    connection: &C,

    lineup_id: i64,

    watchlist_ids: &[i64],

    delete_existing: bool,
) -> Result<(), DbErr> {
    if delete_existing {
        lineup_watchlists::Entity::delete_many()
            .filter(lineup_watchlists::Column::LineupId.eq(lineup_id))
            .exec(connection)
            .await?;
    }
    if !watchlist_ids.is_empty() {
        let models = watchlist_ids.iter().map(|&watchlist_id| lineup_watchlists::ActiveModel {
            lineup_id: Set(lineup_id),
            watchlist_id: Set(watchlist_id),
        });
        lineup_watchlists::Entity::insert_many(models).exec_without_returning(connection).await?;
    }
    Ok(())
}
