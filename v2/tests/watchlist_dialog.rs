use janus_v2::dialog::{
    DialogFailure, DialogRejection, DialogTarget, NewWatchlist, WatchlistChanges,
    WatchlistDialogInput, rejected, submit_create, submit_edit,
};
use janus_v2::{ItemOrderMode, WatchlistRecord};

fn stored_watchlist() -> WatchlistRecord {
    WatchlistRecord {
        id: 41,
        name: "Stored".into(),
        description: Some("Stored description".into()),
        item_order_mode: ItemOrderMode::Release,
        created_at: "2026-01-01 00:00:00".into(),
        updated_at: None,
        last_watched_at: None,
        last_item_added_at: None,
        paused_at: None,
    }
}

fn input(
    name: Option<Option<&str>>,
    description: Option<Option<&str>>,
    item_order_mode: Option<Option<&str>>,
) -> WatchlistDialogInput {
    let owned = |value: Option<&str>| value.map(str::to_owned);
    WatchlistDialogInput {
        name: name.map(owned),
        description: description.map(owned),
        item_order_mode: item_order_mode.map(owned),
    }
}

fn created(input: &WatchlistDialogInput) -> NewWatchlist {
    match submit_create(input) {
        Ok(new_watchlist) => new_watchlist,
        Err(_) => panic!("expected a create mutation"),
    }
}

fn updated(input: &WatchlistDialogInput) -> WatchlistChanges {
    let record = stored_watchlist();
    match submit_edit(&record, input) {
        Ok(changes) => changes,
        Err(_) => panic!("expected an update mutation"),
    }
}

#[test]
fn create_rejects_a_missing_name() {
    let rejection = submit_create(&input(
        None,
        Some(Some("Draft description")),
        Some(Some("custom")),
    ))
    .unwrap_err();
    assert_eq!(
        rejection.failure,
        DialogFailure::Validation("Name is required")
    );
}

#[test]
fn create_rejection_retains_submitted_values() {
    let rejection = submit_create(&input(
        None,
        Some(Some("Draft description")),
        Some(Some("custom")),
    ))
    .unwrap_err();
    assert_eq!(rejection.form.description, "Draft description");
    assert_eq!(rejection.form.item_order_mode, "custom");
}

#[test]
fn create_omits_an_absent_description() {
    let new_watchlist = created(&input(Some(Some("Name")), None, Some(Some("release"))));
    assert_eq!(new_watchlist.name, "Name");
    assert_eq!(new_watchlist.description, None);
    assert_eq!(new_watchlist.item_order_mode, Some(ItemOrderMode::Release));
}

#[test]
fn create_keeps_the_untrimmed_name_for_storage() {
    let new_watchlist = created(&input(
        Some(Some("  Name  ")),
        Some(Some("Description")),
        None,
    ));
    assert_eq!(new_watchlist.name, "  Name  ");
    assert_eq!(new_watchlist.description.as_deref(), Some("Description"));
    assert_eq!(new_watchlist.item_order_mode, None);
}

#[test]
fn create_rejects_a_null_description() {
    let rejection = submit_create(&input(Some(Some("Name")), Some(None), None)).unwrap_err();
    assert_eq!(
        rejection.failure,
        DialogFailure::Validation("Invalid description.")
    );
}

#[test]
fn create_treats_a_null_order_mode_as_absent() {
    let new_watchlist = created(&input(Some(Some("Name")), None, Some(None)));
    assert_eq!(new_watchlist.item_order_mode, None);
}

#[test]
fn edit_rejects_an_empty_body() {
    let record = stored_watchlist();
    let rejection = submit_edit(&record, &input(None, None, None)).unwrap_err();
    assert_eq!(
        rejection.failure,
        DialogFailure::Validation("No fields to update.")
    );
}

#[test]
fn edit_rejects_a_whitespace_name() {
    let record = stored_watchlist();
    let rejection = submit_edit(&record, &input(Some(Some("   ")), None, None)).unwrap_err();
    assert_eq!(
        rejection.failure,
        DialogFailure::Validation("Name is required")
    );
}

#[test]
fn edit_rejects_null_and_unknown_order_modes() {
    let record = stored_watchlist();
    assert_eq!(
        submit_edit(&record, &input(None, None, Some(None)))
            .unwrap_err()
            .failure,
        DialogFailure::Validation("Invalid order mode.")
    );
    assert_eq!(
        submit_edit(&record, &input(None, None, Some(Some("shuffled"))))
            .unwrap_err()
            .failure,
        DialogFailure::Validation("Invalid order mode.")
    );
}

#[test]
fn edit_updates_only_submitted_fields() {
    let changes = updated(&input(
        Some(Some("Renamed")),
        Some(Some("New description")),
        Some(Some("custom")),
    ));
    assert_eq!(changes.watchlist_id, 41);
    assert_eq!(changes.name.as_deref(), Some("Renamed"));
    assert_eq!(changes.description, Some(Some("New description".into())));
    assert_eq!(changes.item_order_mode, Some(ItemOrderMode::Custom));
}

#[test]
fn edit_accepts_clearing_the_description() {
    let changes = updated(&input(None, Some(None), None));
    assert_eq!(changes.description, Some(None));
    assert_eq!(changes.name, None);
    assert_eq!(changes.item_order_mode, None);
}

#[test]
fn edit_rejection_retains_stored_values() {
    let record = stored_watchlist();
    let rejection = submit_edit(&record, &input(Some(Some("")), None, None)).unwrap_err();
    assert_eq!(rejection.form.name, "");
    assert_eq!(rejection.form.description, "Stored description");
    assert_eq!(rejection.form.item_order_mode, "release");
}

#[test]
fn edit_rejection_falls_back_to_record_values_for_unsubmitted_fields() {
    let record = stored_watchlist();
    let rejection = submit_edit(&record, &input(Some(Some("")), Some(None), None)).unwrap_err();
    assert_eq!(rejection.form.name, "");
    assert_eq!(rejection.form.description, "Stored description");
    assert_eq!(rejection.form.item_order_mode, "release");
}

#[test]
fn rejected_uses_the_create_message_and_code() {
    let rejection = rejected(
        DialogTarget::Create,
        &input(Some(Some("Name")), None, None),
        DialogFailure::Internal,
    );
    assert_eq!(rejection.failure.code(), "internal_error");
    assert_eq!(
        rejection.form.error_message(),
        Some("Unable to create watchlist. Please try again.")
    );
}

#[test]
fn rejected_uses_the_edit_message_for_a_missing_watchlist() {
    let record = stored_watchlist();
    let rejection = rejected(
        DialogTarget::Edit(&record),
        &input(None, None, None),
        DialogFailure::NotFound,
    );
    assert_eq!(rejection.failure.code(), "not_found");
    assert_eq!(rejection.form.error_message(), Some("Watchlist not found."));
    assert_eq!(rejection.form.watchlist_id, Some(41));
}

#[test]
fn missing_watchlist_rejection_renders_the_edit_dialog() {
    let rejection = DialogRejection::missing(7);
    assert_eq!(rejection.failure.code(), "not_found");
    assert_eq!(rejection.form.watchlist_id, Some(7));
    assert_eq!(rejection.form.mode, "edit");
    assert_eq!(rejection.form.action, "/watchlists/7");
    assert_eq!(rejection.form.error_message(), Some("Watchlist not found."));
    assert!(!rejection.form.name_invalid());
}

#[test]
fn name_invalid_flags_a_whitespace_name() {
    let record = stored_watchlist();
    let rejection = submit_edit(&record, &input(Some(Some("   ")), None, None)).unwrap_err();
    assert!(rejection.form.name_invalid());
}

#[test]
fn name_invalid_ignores_an_invalid_order_mode() {
    let record = stored_watchlist();
    let rejection = submit_edit(
        &record,
        &input(Some(Some("Valid")), None, Some(Some("shuffled"))),
    )
    .unwrap_err();
    assert!(!rejection.form.name_invalid());
}

#[test]
fn name_invalid_ignores_an_internal_failure() {
    let record = stored_watchlist();
    let rejection = rejected(
        DialogTarget::Edit(&record),
        &input(Some(Some("Valid")), None, Some(Some("custom"))),
        DialogFailure::Internal,
    );
    assert!(!rejection.form.name_invalid());
}

#[test]
fn create_rejects_overlong_name_and_description() {
    let long_name = "a".repeat(121);
    let name_rejection = submit_create(&input(Some(Some(&long_name)), None, None)).unwrap_err();
    assert_eq!(
        name_rejection.failure,
        DialogFailure::Validation("Name must be 120 characters or fewer")
    );
    assert!(name_rejection.form.name_invalid());

    let long_description = "d".repeat(2001);
    let desc_rejection = submit_create(&input(
        Some(Some("Valid")),
        Some(Some(&long_description)),
        None,
    ))
    .unwrap_err();
    assert_eq!(
        desc_rejection.failure,
        DialogFailure::Validation("Description must be 2,000 characters or fewer")
    );
}
