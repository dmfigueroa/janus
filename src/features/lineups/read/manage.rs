use super::super::LineupOverview;
use super::super::storage::{self, StoredLineup};
use crate::features::watchlists::{Watchlists, ready_ids_among};
use sea_orm::{DbErr, TransactionTrait};
use std::collections::{HashMap, HashSet};

pub async fn read_lineup_overviews(lists: &Watchlists) -> Result<Vec<LineupOverview>, DbErr> {
    storage::ensure_system_lineups_seeded(&lists.0).await?;
    let transaction = lists.0.begin().await?;
    let configured = storage::configured_lineups(&transaction).await?;
    let memberships = storage::memberships(&transaction).await?;
    let member_ids = memberships
        .values()
        .flatten()
        .copied()
        .collect::<HashSet<_>>();
    let ready_ids = ready_ids_among(&transaction, &member_ids).await?;
    transaction.commit().await?;
    Ok(configured
        .into_iter()
        .map(|entry| overview_from_entry(entry, &memberships, &ready_ids))
        .collect())
}

fn overview_from_entry(
    entry: StoredLineup,
    memberships: &HashMap<i64, HashSet<i64>>,
    ready_ids: &HashSet<i64>,
) -> LineupOverview {
    match entry {
        StoredLineup::System {
            identity,
            system_key,
        } => LineupOverview::System {
            identity,
            system_key,
        },
        StoredLineup::Custom { identity } => {
            let members = memberships.get(&identity.id);
            LineupOverview::Custom {
                configured_count: members.map_or(0, HashSet::len),
                eligible_count: members.map_or(0, |members| {
                    members.iter().filter(|id| ready_ids.contains(id)).count()
                }),
                identity,
            }
        }
    }
}
