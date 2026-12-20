use super::*;
use proptest::prelude::*;
use std::collections::HashMap;

fn apply_plan(items: &[(i64, Option<i64>)], plan: &ReorderPlan) -> Vec<(i64, Option<i64>)> {
    let mut updated: Vec<(i64, Option<i64>)> = items.to_vec();
    match plan {
        ReorderPlan::Noop => {}
        ReorderPlan::DenseShift {
            low,
            high,
            delta,
            moved_id,
            moved_rank,
        } => {
            for (_, rank) in &mut updated {
                if let Some(value) = rank
                    && (*low..=*high).contains(value)
                {
                    *value += *delta;
                }
            }
            for (id, rank) in &mut updated {
                if id == moved_id {
                    *rank = Some(*moved_rank);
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
    let dest = ref_index + usize::from(input.position == ReorderPosition::After);
    ids.insert(dest, moved);
    ids.into_iter()
        .zip(1_i64..)
        .map(|(id, rank)| (id, Some(rank)))
        .collect()
}

#[test]
fn plan_reorder_rejects_same_item_and_missing_members() {
    let items = vec![(1, Some(1)), (2, Some(2)), (3, Some(3))];
    assert_eq!(
        plan_reorder(
            &items,
            &Reorder {
                moved_item_id: 2,
                reference_item_id: 2,
                position: ReorderPosition::Before,
            }
        ),
        Err(ReorderFailure::InvalidReorder)
    );
    assert_eq!(
        plan_reorder(
            &items,
            &Reorder {
                moved_item_id: 99,
                reference_item_id: 2,
                position: ReorderPosition::After,
            }
        ),
        Err(ReorderFailure::InvalidItem)
    );
    assert_eq!(
        plan_reorder(
            &items,
            &Reorder {
                moved_item_id: 2,
                reference_item_id: 99,
                position: ReorderPosition::After,
            }
        ),
        Err(ReorderFailure::InvalidReference)
    );
}

#[test]
fn dense_noop_produces_zero_writes_while_gapped_noop_repairs_ranks() {
    let dense = vec![(10, Some(1)), (20, Some(2)), (30, Some(3))];
    let noop = plan_reorder(
        &dense,
        &Reorder {
            moved_item_id: 20,
            reference_item_id: 10,
            position: ReorderPosition::After,
        },
    )
    .unwrap();
    assert_eq!(noop, ReorderPlan::Noop);

    let gapped = vec![(10, Some(1)), (20, Some(10)), (30, None)];
    let repair = plan_reorder(
        &gapped,
        &Reorder {
            moved_item_id: 20,
            reference_item_id: 10,
            position: ReorderPosition::After,
        },
    )
    .unwrap();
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
        let len = ranks.len();
        let moved_idx = moved_raw % len;
        let mut ref_idx = ref_raw % (len - 1);
        if ref_idx >= moved_idx {
            ref_idx += 1;
        }
        let items: Vec<(i64, Option<i64>)> = ranks
            .into_iter()
            .enumerate()
            .map(|(index, rank)| (i64::try_from(index + 1).unwrap(), rank))
            .collect();
        let input = Reorder {
            moved_item_id: items[moved_idx].0,
            reference_item_id: items[ref_idx].0,
            position: if after { ReorderPosition::After } else { ReorderPosition::Before },
        };

        let plan = plan_reorder(&items, &input).unwrap();
        let actual = apply_plan(&items, &plan);
        let expected = oracle_order(&items, &input);
        prop_assert_eq!(&actual, &expected);
        prop_assert!(custom_ranks::is_dense(actual.iter().map(|&(_, rank)| rank)));
    }

    #[test]
    fn dense_inputs_always_use_range_shift_or_noop(
        len in 2_usize..40,
        moved_raw in any::<usize>(),
        ref_raw in any::<usize>(),
        after in any::<bool>(),
    ) {
        let moved_idx = moved_raw % len;
        let mut ref_idx = ref_raw % (len - 1);
        if ref_idx >= moved_idx {
            ref_idx += 1;
        }
        let items: Vec<(i64, Option<i64>)> = (1..=i64::try_from(len).unwrap())
            .map(|rank| (rank * 10, Some(rank)))
            .collect();
        let input = Reorder {
            moved_item_id: items[moved_idx].0,
            reference_item_id: items[ref_idx].0,
            position: if after { ReorderPosition::After } else { ReorderPosition::Before },
        };

        let plan = plan_reorder(&items, &input).unwrap();
        prop_assert!(
            matches!(plan, ReorderPlan::Noop | ReorderPlan::DenseShift { .. }),
            "dense input should use Noop or DenseShift, got {plan:?}"
        );
        let actual = apply_plan(&items, &plan);
        let expected = oracle_order(&items, &input);
        prop_assert_eq!(actual, expected);
    }
}
