use janus_v2::FieldPatch::{Clear, Keep};
use janus_v2::dialog::{
    DialogFailure, DialogRejection, DialogTarget, NewWatchlist, WatchlistChanges,
    WatchlistDialogInput, WatchlistDialogMode, rejected, submit_create, submit_edit,
};
use janus_v2::{FieldPatch, ItemOrderMode, WatchlistRecord};

fn stored_watchlist() -> WatchlistRecord {
    WatchlistRecord {
        id: 41,
        name: "Stored".into(),
        description: Some("Stored description".into()),
        item_order_mode: ItemOrderMode::Release,
        created_at: "2026-01-01 00:00:00".into(),
        updated_at: None,
        last_watched_at: None,
        rotation_entry_position: None,
        last_item_added_at: None,
        paused_at: None,
    }
}

fn input(
    name: FieldPatch<String>,
    description: FieldPatch<String>,
    item_order_mode: FieldPatch<String>,
) -> WatchlistDialogInput {
    WatchlistDialogInput {
        name,
        description,
        item_order_mode,
    }
}

fn replace(value: &str) -> FieldPatch<String> {
    FieldPatch::Replace(value.to_owned())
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
        Keep,
        replace("Draft description"),
        replace("custom"),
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
        Keep,
        replace("Draft description"),
        replace("custom"),
    ))
    .unwrap_err();
    assert_eq!(rejection.form.description, "Draft description");
    assert_eq!(rejection.form.item_order_mode, "custom");
}

#[test]
fn create_omits_an_absent_description() {
    let new_watchlist = created(&input(replace("Name"), Keep, replace("release")));
    assert_eq!(new_watchlist.name, "Name");
    assert_eq!(new_watchlist.description, None);
    assert_eq!(new_watchlist.item_order_mode, Some(ItemOrderMode::Release));
}

#[test]
fn create_keeps_the_untrimmed_name_for_storage() {
    let new_watchlist = created(&input(replace("  Name  "), replace("Description"), Keep));
    assert_eq!(new_watchlist.name, "  Name  ");
    assert_eq!(new_watchlist.description.as_deref(), Some("Description"));
    assert_eq!(new_watchlist.item_order_mode, None);
}

#[test]
fn create_rejects_a_null_description() {
    let rejection = submit_create(&input(replace("Name"), Clear, Keep)).unwrap_err();
    assert_eq!(
        rejection.failure,
        DialogFailure::Validation("Invalid description.")
    );
}

#[test]
fn create_treats_a_null_order_mode_as_absent() {
    let new_watchlist = created(&input(replace("Name"), Keep, Clear));
    assert_eq!(new_watchlist.item_order_mode, None);
}

#[test]
fn edit_rejects_an_empty_body() {
    let record = stored_watchlist();
    let rejection = submit_edit(&record, &input(Keep, Keep, Keep)).unwrap_err();
    assert_eq!(
        rejection.failure,
        DialogFailure::Validation("No fields to update.")
    );
}

#[test]
fn edit_rejects_a_whitespace_name() {
    let record = stored_watchlist();
    let rejection = submit_edit(&record, &input(replace("   "), Keep, Keep)).unwrap_err();
    assert_eq!(
        rejection.failure,
        DialogFailure::Validation("Name is required")
    );
}

#[test]
fn edit_rejects_null_and_unknown_order_modes() {
    let record = stored_watchlist();
    assert_eq!(
        submit_edit(&record, &input(Keep, Keep, Clear))
            .unwrap_err()
            .failure,
        DialogFailure::Validation("Invalid order mode.")
    );
    assert_eq!(
        submit_edit(&record, &input(Keep, Keep, replace("shuffled")))
            .unwrap_err()
            .failure,
        DialogFailure::Validation("Invalid order mode.")
    );
}

#[test]
fn edit_updates_only_submitted_fields() {
    let changes = updated(&input(
        replace("Renamed"),
        replace("New description"),
        replace("custom"),
    ));
    assert_eq!(changes.watchlist_id, 41);
    assert_eq!(changes.name.as_deref(), Some("Renamed"));
    assert_eq!(
        changes.description,
        FieldPatch::Replace("New description".into())
    );
    assert_eq!(changes.item_order_mode, Some(ItemOrderMode::Custom));
}

#[test]
fn edit_accepts_clearing_the_description() {
    let changes = updated(&input(Keep, Clear, Keep));
    assert_eq!(changes.description, FieldPatch::Clear);
    assert_eq!(changes.name, None);
    assert_eq!(changes.item_order_mode, None);
}

#[test]
fn edit_rejection_retains_stored_values() {
    let record = stored_watchlist();
    let rejection = submit_edit(&record, &input(replace(""), Keep, Keep)).unwrap_err();
    assert_eq!(rejection.form.name, "");
    assert_eq!(rejection.form.description, "Stored description");
    assert_eq!(rejection.form.item_order_mode, "release");
}

#[test]
fn edit_rejection_falls_back_to_record_values_for_unsubmitted_fields() {
    let record = stored_watchlist();
    let rejection = submit_edit(&record, &input(replace(""), Clear, Keep)).unwrap_err();
    assert_eq!(rejection.form.name, "");
    assert_eq!(rejection.form.description, "Stored description");
    assert_eq!(rejection.form.item_order_mode, "release");
}

#[test]
fn rejected_uses_the_create_message_and_code() {
    let rejection = rejected(
        DialogTarget::Create,
        &input(replace("Name"), Keep, Keep),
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
        &input(Keep, Keep, Keep),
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
    assert_eq!(rejection.form.mode, WatchlistDialogMode::Edit);
    assert_eq!(rejection.form.action, "/watchlists/7");
    assert_eq!(rejection.form.error_message(), Some("Watchlist not found."));
    assert!(!rejection.form.name_invalid());
}

#[test]
fn name_invalid_flags_a_whitespace_name() {
    let record = stored_watchlist();
    let rejection = submit_edit(&record, &input(replace("   "), Keep, Keep)).unwrap_err();
    assert!(rejection.form.name_invalid());
}

#[test]
fn name_invalid_ignores_an_invalid_order_mode() {
    let record = stored_watchlist();
    let rejection =
        submit_edit(&record, &input(replace("Valid"), Keep, replace("shuffled"))).unwrap_err();
    assert!(!rejection.form.name_invalid());
}

#[test]
fn name_invalid_ignores_an_internal_failure() {
    let record = stored_watchlist();
    let rejection = rejected(
        DialogTarget::Edit(&record),
        &input(replace("Valid"), Keep, replace("custom")),
        DialogFailure::Internal,
    );
    assert!(!rejection.form.name_invalid());
}

#[test]
fn create_rejects_overlong_name_and_description() {
    let long_name = "a".repeat(121);
    let name_rejection = submit_create(&input(replace(&long_name), Keep, Keep)).unwrap_err();
    assert_eq!(
        name_rejection.failure,
        DialogFailure::Validation("Name must be 120 characters or fewer")
    );
    assert!(name_rejection.form.name_invalid());

    let long_description = "d".repeat(2001);
    let desc_rejection =
        submit_create(&input(replace("Valid"), replace(&long_description), Keep)).unwrap_err();
    assert_eq!(
        desc_rejection.failure,
        DialogFailure::Validation("Description must be 2,000 characters or fewer")
    );
}
