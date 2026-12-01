//! Single Condition coverage for custom-order insertion planning.

use janus_v2::MediaType;
use janus_v2::addition::{
    InsertionPosition,
    order::{CustomOrderPlan, PendingInsert, StoredOrderItem, plan_custom_order},
};

fn stored(id: i64, rank: Option<i64>) -> StoredOrderItem {
    StoredOrderItem {
        id,
        tmdb_id: format!("existing-{id}"),
        media_type: MediaType::Movie,
        release_date: None,
        custom_rank: rank,
    }
}

fn pending(id: &str, release_date: Option<&str>) -> PendingInsert {
    PendingInsert {
        tmdb_id: id.into(),
        media_type: MediaType::Movie,
        release_date: release_date.map(str::to_owned),
    }
}

fn inserted_ids(plan: &CustomOrderPlan, pending_items: &[PendingInsert]) -> Vec<String> {
    match plan {
        CustomOrderPlan::Writes { inserts, .. } => {
            let mut pairs: Vec<_> = inserts
                .iter()
                .map(|insert| {
                    (
                        insert.rank,
                        pending_items[insert.pending_index].tmdb_id.clone(),
                    )
                })
                .collect();
            pairs.sort_by_key(|(rank, _)| *rank);
            pairs.into_iter().map(|(_, id)| id).collect()
        }
        _ => panic!("expected writes"),
    }
}

#[test]
fn beginning_places_the_new_item_first_and_renumbers() {
    let existing = vec![stored(10, Some(1)), stored(11, Some(2))];
    let pending_items = vec![pending("new", Some("2024-01-01"))];
    let plan = plan_custom_order(
        &existing,
        &pending_items,
        InsertionPosition::Beginning,
        None,
    );
    let CustomOrderPlan::Writes { inserts, updates } = plan else {
        panic!("expected writes");
    };
    assert_eq!(inserts[0].rank, 1);
    assert_eq!(updates[0].rank, 2);
    assert_eq!(updates[1].rank, 3);
}

#[test]
fn before_anchor_inserts_at_the_reference_rank() {
    let existing = vec![stored(10, Some(1)), stored(11, Some(2))];
    let pending_items = vec![pending("new", None)];
    let before = plan_custom_order(
        &existing,
        &pending_items,
        InsertionPosition::Before,
        Some(11),
    );
    assert_eq!(inserted_ids(&before, &pending_items), ["new"]);
    let CustomOrderPlan::Writes { inserts, .. } = before else {
        panic!("expected writes");
    };
    assert_eq!(inserts[0].rank, 2);
}

#[test]
fn after_anchor_inserts_after_the_reference_rank() {
    let existing = vec![stored(10, Some(1)), stored(11, Some(2))];
    let pending_items = vec![pending("new", None)];
    let after = plan_custom_order(
        &existing,
        &pending_items,
        InsertionPosition::After,
        Some(11),
    );
    let CustomOrderPlan::Writes { inserts, .. } = after else {
        panic!("expected writes");
    };
    assert_eq!(inserts[0].rank, 3);
}

#[test]
fn missing_reference_is_invalid() {
    let existing = vec![stored(10, Some(1)), stored(12, None)];
    let pending_items = vec![pending("new", None)];
    assert!(matches!(
        plan_custom_order(
            &existing,
            &pending_items,
            InsertionPosition::Before,
            Some(99)
        ),
        CustomOrderPlan::InvalidReference {
            reference_item_id: Some(99)
        }
    ));
}

#[test]
fn unranked_reference_is_invalid() {
    let existing = vec![stored(10, Some(1)), stored(12, None)];
    let pending_items = vec![pending("new", None)];
    assert!(matches!(
        plan_custom_order(
            &existing,
            &pending_items,
            InsertionPosition::After,
            Some(12)
        ),
        CustomOrderPlan::InvalidReference {
            reference_item_id: Some(12)
        }
    ));
}

#[test]
fn siblings_keep_release_order_at_the_end_and_skip_duplicates() {
    let existing = vec![stored(10, Some(1))];
    let pending_items = vec![
        pending("later", Some("2024-05-01")),
        pending("earlier", Some("2020-01-01")),
        pending("existing-10", None),
    ];
    let plan = plan_custom_order(&existing, &pending_items, InsertionPosition::End, None);
    assert_eq!(inserted_ids(&plan, &pending_items), ["earlier", "later"]);
}

#[test]
fn repeated_beginning_splices_put_the_later_release_first() {
    let pending_items = vec![
        pending("earlier", Some("2020-01-01")),
        pending("later", Some("2024-05-01")),
    ];
    let plan = plan_custom_order(&[], &pending_items, InsertionPosition::Beginning, None);
    assert_eq!(inserted_ids(&plan, &pending_items), ["later", "earlier"]);
}
