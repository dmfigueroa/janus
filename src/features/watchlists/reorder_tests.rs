use super::*;
use proptest::prelude::*;
use std::collections::HashMap;

fn apply_plan(items: &[(i64, Option<i64>)], plan: &ReorderPlan) -> Vec<(i64, Option<i64>)> {
    let mut updated = items.to_vec();
    match plan {
        ReorderPlan::Noop => {}
        ReorderPlan::DenseShift {
            low,
            high,
            delta,
            moved_id,
            moved_rank,
        } => {
            for (id, rank) in &mut updated {
                if id == moved_id {
                    *rank = Some(*moved_rank);
                } else if let Some(value) = rank
                    && (*low..=*high).contains(value)
                {
                    *value += *delta;
                }
            }
        }
        ReorderPlan::Renumber(changes) => {
            let map: HashMap<i64, i64> = changes.iter().copied().collect();
            for (id, rank) in &mut updated {
                if let Some(&next) = map.get(id) {
                    *rank = Some(next);
                }
            }
        }
    }
    updated.sort_by_key(|&(id, rank)| (rank.is_none(), rank.unwrap_or(i64::MAX), id));
    updated
}

fn oracle_order(items: &[(i64, Option<i64>)], input: &Reorder) -> Vec<(i64, Option<i64>)> {
    let mut ids: Vec<i64> = items.iter().map(|&(id, _)| id).collect();
    let src = ids
        .iter()
        .position(|&id| id == input.moved_item_id)
        .unwrap();
    let moved = ids.remove(src);
    let ref_index = ids
        .iter()
        .position(|&id| id == input.reference_item_id)
        .unwrap();
    ids.insert(
        ref_index + usize::from(input.position == ReorderPosition::After),
        moved,
    );
    ids.into_iter()
        .zip(1_i64..)
        .map(|(id, rank)| (id, Some(rank)))
        .collect()
}

fn req(moved_item_id: i64, reference_item_id: i64, after: bool) -> Reorder {
    Reorder {
        moved_item_id,
        reference_item_id,
        position: if after {
            ReorderPosition::After
        } else {
            ReorderPosition::Before
        },
    }
}

fn pick_reorder(
    items: &[(i64, Option<i64>)],
    moved_raw: usize,
    ref_raw: usize,
    after: bool,
) -> Reorder {
    let len = items.len();
    let moved = moved_raw % len;
    let r = ref_raw % (len - 1);
    let reference = if r >= moved { r + 1 } else { r };
    req(items[moved].0, items[reference].0, after)
}

#[test]
fn plan_reorder_rejects_same_item_and_missing_members() {
    let items = vec![(1, Some(1)), (2, Some(2)), (3, Some(3))];
    assert_eq!(
        plan_reorder(&items, &req(2, 2, false)),
        Err(ReorderFailure::InvalidReorder)
    );
    assert_eq!(
        plan_reorder(&items, &req(99, 2, true)),
        Err(ReorderFailure::InvalidItem)
    );
    assert_eq!(
        plan_reorder(&items, &req(2, 99, true)),
        Err(ReorderFailure::InvalidReference)
    );
}

#[test]
fn dense_noop_produces_zero_writes_while_gapped_noop_repairs_ranks() {
    let dense = vec![(10, Some(1)), (20, Some(2)), (30, Some(3))];
    assert_eq!(
        plan_reorder(&dense, &req(20, 10, true)).unwrap(),
        ReorderPlan::Noop
    );
    let gapped = vec![(10, Some(1)), (20, Some(10)), (30, None)];
    let repair = plan_reorder(&gapped, &req(20, 10, true)).unwrap();
    assert_eq!(
        apply_plan(&gapped, &repair),
        vec![(10, Some(1)), (20, Some(2)), (30, Some(3))]
    );
}

proptest! {
    #[test]
    fn dense_and_sparse_reorders_match_oracle_and_produce_contiguous_ranks(
        ranks in prop::collection::vec(prop::option::of(0_i64..40), 2..35),
        moved_raw in any::<usize>(),
        ref_raw in any::<usize>(),
        after in any::<bool>(),
    ) {
        let items: Vec<_> = ranks.into_iter().enumerate().map(|(i, r)| (i64::try_from(i + 1).unwrap(), r)).collect();
        let input = pick_reorder(&items, moved_raw, ref_raw, after);
        let plan = plan_reorder(&items, &input).unwrap();
        let actual = apply_plan(&items, &plan);
        prop_assert_eq!(&actual, &oracle_order(&items, &input));
        prop_assert!(item_order::is_dense(actual.iter().map(|&(_, rank)| rank)));
    }

    #[test]
    fn dense_inputs_always_use_range_shift_or_noop(
        len in 2_usize..40,
        moved_raw in any::<usize>(),
        ref_raw in any::<usize>(),
        after in any::<bool>(),
    ) {
        let items: Vec<_> = (1..=i64::try_from(len).unwrap()).map(|r| (r * 10, Some(r))).collect();
        let input = pick_reorder(&items, moved_raw, ref_raw, after);
        let plan = plan_reorder(&items, &input).unwrap();
        let ok = matches!(plan, ReorderPlan::Noop | ReorderPlan::DenseShift { .. });
        prop_assert!(ok, "dense input should use Noop or DenseShift, got {plan:?}");
        prop_assert_eq!(apply_plan(&items, &plan), oracle_order(&items, &input));
    }
}
