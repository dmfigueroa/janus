use super::*;
use proptest::prelude::*;

fn summary_binding_strategy() -> impl Strategy<Value = CursorBinding> {
    (
        prop::sample::select(vec!["createdAt", "lastWatched", "lastAdded"]),
        prop::sample::select(vec!["asc", "desc"]),
        prop::option::of("[a-z0-9 ]{1,12}"),
    )
        .prop_map(|(order_by, order, search)| CursorBinding::Summaries {
            order_by,
            order,
            search,
        })
}

fn item_binding_strategy() -> impl Strategy<Value = CursorBinding> {
    (
        1_i64..10_000,
        1_usize..=Page::MAX_SIZE,
        prop::option::of("[a-z0-9 ]{1,12}"),
        any::<bool>(),
    )
        .prop_map(
            |(watchlist_id, page_size, query, titles)| CursorBinding::Items {
                watchlist_id,
                page_size,
                query,
                titles,
            },
        )
}

fn binding_strategy() -> impl Strategy<Value = CursorBinding> {
    prop_oneof![summary_binding_strategy(), item_binding_strategy()]
}

#[test]
fn page_size_defaults_and_rejects_out_of_range_values() {
    assert_eq!(Page::new(None, None).unwrap().size(), Page::DEFAULT_SIZE);
    assert_eq!(Page::new(Some(1), None).unwrap().size(), 1);
    assert_eq!(
        Page::new(Some(Page::MAX_SIZE as i64), None).unwrap().size(),
        Page::MAX_SIZE
    );
    assert!(Page::new(Some(0), None).is_err());
    assert!(Page::new(Some(-5), None).is_err());
    assert!(Page::new(Some(Page::MAX_SIZE as i64 + 1), None).is_err());
}

#[test]
fn folded_normalizes_nfc_and_case_equivalently() {
    assert_eq!(folded("Cafe\u{0301}"), folded("CAFÉ"));
    assert_eq!(folded("ΟΣ"), folded("ος"));
}

#[test]
fn trimmed_text_and_positive_id_reject_empty_and_non_positive_values() {
    assert_eq!(trimmed_text(None, "query").unwrap(), None);
    assert_eq!(
        trimmed_text(Some("  hello  ".into()), "query").unwrap(),
        Some("hello".into())
    );
    assert!(trimmed_text(Some("   ".into()), "query").is_err());
    assert_eq!(positive_id(Some(42), "watchlistId").unwrap(), Some(42));
    assert!(positive_id(Some(0), "watchlistId").is_err());
    assert!(positive_id(Some(-1), "watchlistId").is_err());
}

proptest! {
    #[test]
    fn cursor_round_trips_offset_for_matching_binding(
        binding in binding_strategy(),
        offset in 0_usize..100_000,
    ) {
        let encoded = encode_cursor(&binding, offset).unwrap();
        let page = Page::new(None, Some(encoded)).unwrap();
        prop_assert_eq!(page.offset(&binding).unwrap(), offset);
    }

    #[test]
    fn cursor_rejects_any_distinct_binding(
        left in binding_strategy(),
        right in binding_strategy(),
        offset in 0_usize..10_000,
    ) {
        prop_assume!(left != right);
        let encoded = encode_cursor(&left, offset).unwrap();
        let page = Page::new(None, Some(encoded)).unwrap();
        prop_assert!(page.offset(&right).is_err());
    }

    #[test]
    fn arbitrary_garbage_cursors_are_rejected(
        garbage in "[^\\x00]{1,64}",
        binding in binding_strategy(),
    ) {
        let page = Page::new(None, Some(garbage)).unwrap();
        prop_assert!(page.offset(&binding).is_err());
    }
}
