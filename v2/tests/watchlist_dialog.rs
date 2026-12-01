use janus_v2::dialog::{
    DialogFailure, DialogRejection, DialogTarget, NewWatchlist, WatchlistChanges,
    WatchlistDialogInput, WatchlistMutation, rejected, submit,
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

fn submit_create(input: &WatchlistDialogInput) -> Result<WatchlistMutation, DialogRejection> {
    submit(DialogTarget::Create, input)
}

fn submit_edit(input: &WatchlistDialogInput) -> Result<WatchlistMutation, DialogRejection> {
    let record = stored_watchlist();
    submit(DialogTarget::Edit(&record), input)
}

fn created(input: &WatchlistDialogInput) -> NewWatchlist {
    let Ok(WatchlistMutation::Create(new_watchlist)) = submit_create(input) else {
        panic!("expected a create mutation");
    };
    new_watchlist
}

fn updated(input: &WatchlistDialogInput) -> WatchlistChanges {
    let Ok(WatchlistMutation::Update(changes)) = submit_edit(input) else {
        panic!("expected an update mutation");
    };
    changes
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
    assert_eq!(rejection.form.action, "/v2/watchlists");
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
fn create_omits_an_absent_description() {
    let new_watchlist = created(&input(Some(Some("Name")), None, Some(None)));
    assert_eq!(new_watchlist.description, None);
}

#[test]
fn create_keeps_the_untrimmed_name_for_storage() {
    let new_watchlist = created(&input(
        Some(Some("  Spaced  ")),
        None,
        Some(Some("release")),
    ));
    assert_eq!(new_watchlist.name, "  Spaced  ");
}

#[test]
fn edit_updates_only_submitted_fields() {
    let changes = updated(&input(None, Some(Some("New description")), None));
    assert_eq!(changes.watchlist_id, 41);
    assert_eq!(changes.name, None);
    assert_eq!(changes.description, Some(Some("New description".into())));
    assert_eq!(changes.item_order_mode, None);
}

#[test]
fn edit_accepts_clearing_the_description() {
    let changes = updated(&input(None, Some(None), None));
    assert_eq!(changes.description, Some(None));
}

#[test]
fn edit_rejects_an_empty_body() {
    let rejection = submit_edit(&input(None, None, None)).unwrap_err();
    assert_eq!(
        rejection.failure,
        DialogFailure::Validation("No fields to update.")
    );
}

#[test]
fn edit_rejection_retains_stored_values() {
    let rejection = submit_edit(&input(None, None, None)).unwrap_err();
    assert_eq!(rejection.form.name, "Stored");
    assert_eq!(rejection.form.description, "Stored description");
    assert_eq!(rejection.form.item_order_mode, "release");
    assert_eq!(rejection.form.action, "/v2/watchlists/41");
}

#[test]
fn edit_rejects_a_whitespace_name() {
    let rejection = submit_edit(&input(Some(Some("  ")), None, None)).unwrap_err();
    assert_eq!(
        rejection.failure,
        DialogFailure::Validation("Name is required")
    );
    assert_eq!(rejection.form.name, "  ");
}

#[test]
fn edit_rejects_null_and_unknown_order_modes() {
    let cases = [("null", Some(None)), ("unknown", Some(Some("shuffled")))];
    for (label, item_order_mode) in cases {
        let rejection = submit_edit(&input(None, None, item_order_mode)).unwrap_err();
        assert_eq!(
            rejection.failure,
            DialogFailure::Validation("Invalid order mode."),
            "{label}"
        );
    }
}

#[test]
fn edit_rejection_falls_back_to_record_values_for_unsubmitted_fields() {
    let rejection = submit_edit(&input(Some(Some("")), Some(None), None)).unwrap_err();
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
        rejection.form.error.as_deref(),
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
    assert_eq!(
        rejection.form.error.as_deref(),
        Some("Watchlist not found.")
    );
    assert_eq!(rejection.form.watchlist_id, Some(41));
}

#[test]
fn missing_watchlist_rejection_renders_the_edit_dialog() {
    let rejection = DialogRejection::missing(7);
    assert_eq!(rejection.failure.code(), "not_found");
    assert_eq!(rejection.form.watchlist_id, Some(7));
    assert_eq!(rejection.form.mode, "edit");
    assert_eq!(rejection.form.action, "/v2/watchlists/7");
    assert_eq!(
        rejection.form.error.as_deref(),
        Some("Watchlist not found.")
    );
    assert!(!rejection.form.name_invalid());
}

#[test]
fn name_invalid_flags_a_whitespace_name() {
    let rejection = submit_edit(&input(Some(Some("   ")), None, None)).unwrap_err();
    assert!(rejection.form.name_invalid());
}

#[test]
fn name_invalid_ignores_an_invalid_order_mode() {
    let rejection =
        submit_edit(&input(Some(Some("Valid")), None, Some(Some("shuffled")))).unwrap_err();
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
