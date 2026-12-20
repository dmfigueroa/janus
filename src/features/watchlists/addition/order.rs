//! Custom-order insertion: pending items are release-sorted, then spliced one at a time.

use super::super::MediaType;
use super::InsertionIntent;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq, sea_orm::DerivePartialModel)]
#[sea_orm(
    entity = "crate::database::entities::watchlist_items::Entity",
    from_query_result
)]
pub struct StoredOrderItem {
    pub id: i64,
    pub tmdb_id: String,
    pub media_type: MediaType,
    pub release_date: Option<String>,
    pub custom_rank: Option<i64>,
}

pub struct RankedInsert {
    pub pending_index: usize,
    pub rank: i64,
}

pub struct RankUpdate {
    pub id: i64,
    pub old_rank: Option<i64>,
    pub rank: i64,
}

pub enum CustomOrderPlan {
    Unchanged,
    InvalidReference {
        reference_item_id: Option<i64>,
    },
    Writes {
        inserts: Vec<RankedInsert>,
        updates: Vec<RankUpdate>,
    },
}

enum Slot {
    Existing { id: i64, custom_rank: Option<i64> },
    Pending(usize),
}

pub fn plan_custom_order(
    existing: &[StoredOrderItem],
    pending: &[(&str, MediaType, Option<&str>)],
    insertion: InsertionIntent,
) -> CustomOrderPlan {
    let mut seen: HashSet<(&str, MediaType)> = existing
        .iter()
        .map(|item| (item.tmdb_id.as_str(), item.media_type))
        .collect();
    let mut ordered: Vec<usize> = pending
        .iter()
        .enumerate()
        .filter_map(|(index, &(provider_id, media_type, _))| {
            seen.insert((provider_id, media_type)).then_some(index)
        })
        .collect();
    if ordered.is_empty() {
        return CustomOrderPlan::Unchanged;
    }
    ordered.sort_by(|left, right| {
        let key = |index: usize| {
            let date = pending[index]
                .2
                .map(str::trim)
                .filter(|value| !value.is_empty());
            (date.is_none(), date, index)
        };
        key(*left).cmp(&key(*right))
    });
    let mut slots: Vec<Slot> = existing
        .iter()
        .map(|item| Slot::Existing {
            id: item.id,
            custom_rank: item.custom_rank,
        })
        .collect();
    let mut last_anchor: Option<(InsertionIntent, usize)> = None;
    for pending_index in ordered {
        let anchor_key = insertion.reference_item_id().map(|_| insertion);
        let splice_at = if let (Some(key), Some((last_key, last_index))) = (anchor_key, last_anchor)
            && last_key == key
        {
            last_index + 1
        } else {
            match match insertion {
                InsertionIntent::Beginning => Ok(0),
                InsertionIntent::End => Ok(slots.len()),
                InsertionIntent::Before(id) => reference_index(&slots, id),
                InsertionIntent::After(id) => reference_index(&slots, id).map(|index| index + 1),
            } {
                Ok(index) => index,
                Err(reference_item_id) => {
                    return CustomOrderPlan::InvalidReference { reference_item_id };
                }
            }
        };
        slots.insert(splice_at, Slot::Pending(pending_index));
        if let Some(key) = anchor_key {
            last_anchor = Some((key, splice_at));
        }
    }
    let (mut inserts, mut updates) = (Vec::new(), Vec::new());
    for (slot, rank) in slots.iter().zip(1_i64..) {
        match slot {
            Slot::Pending(pending_index) => inserts.push(RankedInsert {
                pending_index: *pending_index,
                rank,
            }),
            Slot::Existing { id, custom_rank } if *custom_rank != Some(rank) => {
                updates.push(RankUpdate {
                    id: *id,
                    old_rank: *custom_rank,
                    rank,
                });
            }
            Slot::Existing { .. } => {}
        }
    }
    CustomOrderPlan::Writes { inserts, updates }
}

fn reference_index(slots: &[Slot], reference_item_id: i64) -> Result<usize, Option<i64>> {
    slots
        .iter()
        .position(|slot| matches!(slot, Slot::Existing { id, custom_rank: Some(_) } if *id == reference_item_id))
        .ok_or(Some(reference_item_id))
}
