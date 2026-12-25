use janus_v2::MediaType;
use janus_v2::addition::{
    InsertionIntent,
    order::{CustomOrderPlan, StoredOrderItem, plan_custom_order},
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

fn pending<'a>(id: &'a str, release_date: Option<&'a str>) -> (&'a str, MediaType, Option<&'a str>) {
    (id, MediaType::Movie, release_date)
}

fn inserted_ids(plan: &CustomOrderPlan, pending_items: &[(&str, MediaType, Option<&str>)]) -> Vec<String> {
    match plan {
        CustomOrderPlan::Writes { inserts, .. } => {
            let mut pairs: Vec<_> =
                inserts.iter().map(|insert| (insert.rank, pending_items[insert.pending_index].0.to_owned())).collect();
            pairs.sort_by_key(|(rank, _)| *rank);
            pairs.into_iter().map(|(_, id)| id).collect()
        }
        _ => panic!("expected writes"),
    }
}

#[test]
fn custom_order_anchor_and_beginning_insertion_planning() {
    let existing = vec![stored(10, Some(1)), stored(11, Some(2))];
    let pending_items = vec![pending("new", Some("2024-01-01"))];

    let CustomOrderPlan::Writes { inserts, updates } =
        plan_custom_order(&existing, &pending_items, InsertionIntent::Beginning)
    else {
        panic!("expected writes");
    };
    assert_eq!((inserts[0].rank, updates[0].rank, updates[1].rank), (1, 2, 3));

    let CustomOrderPlan::Writes { inserts, .. } =
        plan_custom_order(&existing, &pending_items, InsertionIntent::Before(11))
    else {
        panic!("expected writes");
    };
    assert_eq!(inserts[0].rank, 2);

    let CustomOrderPlan::Writes { inserts, .. } =
        plan_custom_order(&existing, &pending_items, InsertionIntent::After(11))
    else {
        panic!("expected writes");
    };
    assert_eq!(inserts[0].rank, 3);

    let with_unranked = vec![stored(10, Some(1)), stored(12, None)];
    assert!(matches!(
        plan_custom_order(&with_unranked, &pending_items, InsertionIntent::Before(99)),
        CustomOrderPlan::InvalidReference { reference_item_id: Some(99) }
    ));
    assert!(matches!(
        plan_custom_order(&with_unranked, &pending_items, InsertionIntent::After(12)),
        CustomOrderPlan::InvalidReference { reference_item_id: Some(12) }
    ));
}

#[test]
fn custom_order_release_sorting_and_duplicate_skipping() {
    let existing = vec![stored(10, Some(1))];
    let end_items = vec![
        pending("later", Some("2024-05-01")),
        pending("earlier", Some("2020-01-01")),
        pending("existing-10", None),
    ];
    let end_plan = plan_custom_order(&existing, &end_items, InsertionIntent::End);
    assert_eq!(inserted_ids(&end_plan, &end_items), ["earlier", "later"]);

    let begin_items = vec![pending("earlier", Some("2020-01-01")), pending("later", Some("2024-05-01"))];
    let begin_plan = plan_custom_order(&[], &begin_items, InsertionIntent::Beginning);
    assert_eq!(inserted_ids(&begin_plan, &begin_items), ["later", "earlier"]);
}
