pub mod manage_view;
mod model;
mod rules;
mod storage;
pub mod view;
pub(crate) mod web;
mod write;

pub use model::{
    CustomLineup, Lineup, LineupManagementData, LineupOverview, LineupPreview, LineupReference,
    StagedLineup, SystemLineup, SystemLineupKey, WatchNow,
};
pub use rules::{LineupError, LineupErrorField, LineupRejection, LineupRejectionCode};
pub use write::{
    LineupChanges, SaveCustomLineup, create_custom_lineup, delete_lineup, reorder_lineups,
    save_custom_lineup, set_lineup_watchlists, update_lineup,
};

use crate::database::entities::{lineup_watchlists, lineups, watchlist_items, watchlists};
use crate::features::watchlists::{
    CooldownCutoff, WatchlistRank, WatchlistRecord, WatchlistSummary, Watchlists, all_summaries_in,
    compare_recency, hydrate,
};
use model::ranked::RankedLineup;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, TransactionTrait,
    sea_query::{Condition, Expr, ExprTrait, Query},
};
use std::collections::{HashMap, HashSet};

pub async fn read_lineup_management(lists: &Watchlists) -> Result<LineupManagementData, DbErr> {
    let (transaction, configured) = storage::begin_seeded_read(&lists.0).await?;
    let mut summaries = all_summaries_in(&transaction).await?;
    let cutoff = CooldownCutoff::current();
    let memberships = storage::memberships(&transaction).await?;
    transaction.commit().await?;
    summaries.sort_by(compare_recency);
    let ranks = summaries
        .iter()
        .map(WatchlistRank::from)
        .collect::<Vec<_>>();
    let summaries_by_id = by_id(&summaries);
    let lineups = configured
        .into_iter()
        .map(|entry| {
            RankedLineup::build(entry, &ranks, &memberships, &cutoff).into_lineup(&summaries_by_id)
        })
        .collect();
    Ok(LineupManagementData {
        lineups,
        watchlists: summaries,
    })
}

pub async fn read_lineups(lists: &Watchlists) -> Result<Vec<Lineup>, DbErr> {
    Ok(read_lineup_management(lists).await?.lineups)
}

pub async fn read_lineup_overviews(lists: &Watchlists) -> Result<Vec<LineupOverview>, DbErr> {
    let (transaction, configured) = storage::begin_seeded_read(&lists.0).await?;
    let cutoff = CooldownCutoff::current();
    let custom_counts = storage::custom_lineup_overview_counts(&transaction, &cutoff).await?;
    transaction.commit().await?;
    Ok(configured
        .into_iter()
        .map(|entry| match entry {
            storage::StoredLineup::System {
                identity,
                system_key,
            } => LineupOverview::System {
                identity,
                system_key,
            },
            storage::StoredLineup::Custom { identity } => {
                let (configured_count, eligible_count) =
                    custom_counts.get(&identity.id).copied().unwrap_or((0, 0));
                LineupOverview::Custom {
                    identity,
                    configured_count,
                    eligible_count,
                }
            }
        })
        .collect())
}

pub async fn read_lineup(
    lists: &Watchlists,
    reference: LineupReference,
) -> Result<Option<Lineup>, DbErr> {
    if let LineupReference::Custom(id) = reference {
        return read_custom_lineup(lists, id, false)
            .await
            .map(|lineup| lineup.map(Lineup::Custom));
    }
    let (transaction, configured) = storage::begin_seeded_read(&lists.0).await?;
    let Some(entry) = configured
        .into_iter()
        .find(|entry| entry.reference() == reference)
    else {
        transaction.commit().await?;
        return Ok(None);
    };
    let ranks = WatchlistRank::load_sorted(&transaction).await?;
    let cutoff = CooldownCutoff::current();
    let ranked = RankedLineup::build(entry, &ranks, &HashMap::new(), &cutoff);
    let shown = ranked
        .configured
        .iter()
        .chain(&ranked.eligible)
        .copied()
        .collect();
    let summaries = hydrate_shown(&transaction, &ranks, &shown).await?;
    transaction.commit().await?;
    Ok(Some(ranked.into_lineup(&by_id(&summaries))))
}

pub(crate) async fn read_custom_lineup_eligible(
    lists: &Watchlists,
    id: i64,
) -> Result<Option<CustomLineup>, DbErr> {
    read_custom_lineup(lists, id, true).await
}

pub(crate) async fn read_custom_lineup_identity(
    lists: &Watchlists,
    id: i64,
) -> Result<Option<lineups::Model>, DbErr> {
    storage::custom_lineup_by_id(&lists.0, id).await
}

pub(crate) async fn read_custom_lineup_edit_state(
    lists: &Watchlists,
    id: i64,
) -> Result<Option<(lineups::Model, Vec<i64>)>, DbErr> {
    let transaction = lists.0.begin().await?;
    let Some(identity) = storage::custom_lineup_by_id(&transaction, id).await? else {
        transaction.commit().await?;
        return Ok(None);
    };
    let member_ids = storage::memberships_for_lineup(&transaction, id).await?;
    transaction.commit().await?;
    Ok(Some((identity, member_ids)))
}

async fn read_custom_lineup(
    lists: &Watchlists,
    id: i64,
    eligible_only: bool,
) -> Result<Option<CustomLineup>, DbErr> {
    if id <= 0 {
        return Ok(None);
    }
    let transaction = lists.0.begin().await?;
    let Some(identity) = storage::custom_lineup_by_id(&transaction, id).await? else {
        transaction.commit().await?;
        return Ok(None);
    };
    let cutoff = CooldownCutoff::current();
    let member_subquery = Query::select()
        .column(lineup_watchlists::Column::WatchlistId)
        .from(lineup_watchlists::Entity)
        .and_where(lineup_watchlists::Column::LineupId.eq(id))
        .to_owned();
    let mut query = watchlists::Entity::find().filter(
        Expr::col((watchlists::Entity, watchlists::Column::Id)).in_subquery(member_subquery),
    );
    if eligible_only {
        let has_unwatched = Query::select()
            .expr(Expr::val(1))
            .from(watchlist_items::Entity)
            .and_where(
                Expr::col((
                    watchlist_items::Entity,
                    watchlist_items::Column::WatchlistId,
                ))
                .equals((watchlists::Entity, watchlists::Column::Id)),
            )
            .and_where(
                Expr::col((watchlist_items::Entity, watchlist_items::Column::IsWatched)).eq(false),
            )
            .to_owned();
        query = query.filter(
            Condition::all()
                .add(watchlists::Column::PausedAt.is_null())
                .add(cutoff.admits())
                .add(Expr::exists(has_unwatched)),
        );
    }
    let mut headers = query.all(&transaction).await?;
    headers.sort_by(WatchlistRecord::compare_recency);
    let ids = headers.iter().map(|header| header.id).collect::<Vec<_>>();
    let summaries = hydrate(&transaction, headers, &ids).await?;
    transaction.commit().await?;
    if eligible_only {
        return Ok(Some(CustomLineup {
            identity,
            configured_watchlists: Vec::new(),
            eligible_watchlists: summaries,
        }));
    }
    let eligible_watchlists = summaries
        .iter()
        .filter(|summary| summary.eligible() && !summary.watchlist.is_cooling_down(&cutoff))
        .cloned()
        .collect();
    Ok(Some(CustomLineup {
        identity,
        configured_watchlists: summaries,
        eligible_watchlists,
    }))
}

async fn hydrate_shown<C: ConnectionTrait>(
    database: &C,
    ranks: &[WatchlistRank],
    shown: &HashSet<i64>,
) -> Result<Vec<WatchlistSummary>, DbErr> {
    let headers = ranks
        .iter()
        .filter(|rank| shown.contains(&rank.watchlist.id))
        .map(|rank| rank.watchlist.clone())
        .collect::<Vec<_>>();
    let ids = headers.iter().map(|header| header.id).collect::<Vec<_>>();
    hydrate(database, headers, &ids).await
}

fn by_id(summaries: &[WatchlistSummary]) -> HashMap<i64, &WatchlistSummary> {
    summaries
        .iter()
        .map(|summary| (summary.watchlist.id, summary))
        .collect()
}
