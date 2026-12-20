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
        .map(|i| (i.tmdb_id.as_str(), i.media_type))
        .collect();
    let mut ordered: Vec<usize> = pending
        .iter()
        .enumerate()
        .filter_map(|(index, &(id, mt, _))| seen.insert((id, mt)).then_some(index))
        .collect();
    if ordered.is_empty() {
        return CustomOrderPlan::Unchanged;
    }
    ordered.sort_by(|&left, &right| {
        let key = |i: usize| {
            let date = pending[i].2.map(str::trim).filter(|v| !v.is_empty());
            (date.is_none(), date, i)
        };
        key(left).cmp(&key(right))
    });
    let mut slots: Vec<Slot> = existing
        .iter()
        .map(|i| Slot::Existing {
            id: i.id,
            custom_rank: i.custom_rank,
        })
        .collect();
    let mut last_anchor: Option<usize> = None;
    let anchored = insertion.reference_item_id().is_some();
    for pending_index in ordered {
        let splice_at = if let (true, Some(last_index)) = (anchored, last_anchor) {
            last_index + 1
        } else {
            let find = |ref_id: i64| {
                slots
                    .iter()
                    .position(|s| matches!(s, Slot::Existing { id, custom_rank: Some(_) } if *id == ref_id))
                    .ok_or(Some(ref_id))
            };
            match match insertion {
                InsertionIntent::Beginning => Ok(0),
                InsertionIntent::End => Ok(slots.len()),
                InsertionIntent::Before(id) => find(id),
                InsertionIntent::After(id) => find(id).map(|i| i + 1),
            } {
                Ok(index) => index,
                Err(reference_item_id) => {
                    return CustomOrderPlan::InvalidReference { reference_item_id };
                }
            }
        };
        slots.insert(splice_at, Slot::Pending(pending_index));
        if anchored {
            last_anchor = Some(splice_at);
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
