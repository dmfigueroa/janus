//! Single Condition coverage for stored item order modes.

use janus_v2::ItemOrderMode;

#[test]
fn item_order_mode_decodes_release_and_custom() {
    for (stored, expected) in [
        ("release", ItemOrderMode::Release),
        ("custom", ItemOrderMode::Custom),
    ] {
        assert_eq!(ItemOrderMode::from_stored(stored).unwrap(), expected);
    }
}

#[test]
fn item_order_mode_rejects_unknown_stored_values() {
    let error = ItemOrderMode::from_stored("sideways").unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Unsupported watchlist item order mode: sideways"),
        "{error}"
    );
}

#[test]
fn custom_order_keeps_null_ranks_last_and_falls_back_to_release_date_and_id() {
    let order = ItemOrderMode::Custom.order_sql();
    assert!(
        order.starts_with("custom_rank IS NULL,custom_rank"),
        "{order}"
    );
    assert!(order.ends_with("release_date,id"), "{order}");
}
