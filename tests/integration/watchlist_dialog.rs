use janus_v2::FieldPatch::{Clear, Keep};
use janus_v2::dialog::{
    DialogFailure, DialogRejection, DialogTarget, WatchlistDialogInput, WatchlistDialogMode, rejected, submit_create,
    submit_edit,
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
    WatchlistDialogInput { name, description, item_order_mode }
}

fn replace(value: &str) -> FieldPatch<String> {
    FieldPatch::Replace(value.to_owned())
}

#[test]
fn create_validation_bounds_and_untrimmed_name() {
    let missing = submit_create(&input(Keep, replace("Draft description"), replace("custom"))).unwrap_err();
    assert_eq!(missing.failure, DialogFailure::Validation("Name is required"));
    assert_eq!(missing.form.description, "Draft description");
    assert_eq!(missing.form.item_order_mode, "custom");

    let null_desc = submit_create(&input(replace("Name"), Clear, Keep)).unwrap_err();
    assert_eq!(null_desc.failure, DialogFailure::Validation("Invalid description."));

    let long_name = "a".repeat(121);
    let name_rejection = submit_create(&input(replace(&long_name), Keep, Keep)).unwrap_err();
    assert_eq!(name_rejection.failure, DialogFailure::Validation("Name must be 120 characters or fewer"));
    assert!(name_rejection.form.name_invalid());

    let long_description = "d".repeat(2001);
    let desc_rejection = submit_create(&input(replace("Valid"), replace(&long_description), Keep)).unwrap_err();
    assert_eq!(desc_rejection.failure, DialogFailure::Validation("Description must be 2,000 characters or fewer"));

    let Ok(new_watchlist) = submit_create(&input(replace("  Name  "), replace("Description"), Clear)) else {
        panic!("expected valid create submission");
    };
    assert_eq!(new_watchlist.name, "  Name  ");
    assert_eq!(new_watchlist.description.as_deref(), Some("Description"));
    assert_eq!(new_watchlist.item_order_mode, None);
}

#[test]
fn edit_validation_and_order_mode_rejection() {
    let record = stored_watchlist();
    assert_eq!(
        submit_edit(&record, &input(Keep, Keep, Keep)).unwrap_err().failure,
        DialogFailure::Validation("No fields to update.")
    );
    let blank_name = submit_edit(&record, &input(replace("   "), Keep, Keep)).unwrap_err();
    assert_eq!(blank_name.failure, DialogFailure::Validation("Name is required"));
    assert!(blank_name.form.name_invalid());

    for bad_mode in [Clear, replace("shuffled")] {
        let rejection = submit_edit(&record, &input(replace("Valid"), Keep, bad_mode)).unwrap_err();
        assert_eq!(rejection.failure, DialogFailure::Validation("Invalid order mode."));
        assert!(!rejection.form.name_invalid());
    }

    let Ok(changes) = submit_edit(&record, &input(Keep, Clear, replace("custom"))) else {
        panic!("expected valid edit submission");
    };
    assert_eq!(changes.description, FieldPatch::Clear);
    assert_eq!(changes.item_order_mode, Some(ItemOrderMode::Custom));
}

#[test]
fn dialog_rejection_retains_draft_and_error_flags() {
    let record = stored_watchlist();
    let fallback = submit_edit(&record, &input(replace(""), Clear, Keep)).unwrap_err();
    assert_eq!(fallback.form.name, "");
    assert_eq!(fallback.form.description, "Stored description");
    assert_eq!(fallback.form.item_order_mode, "release");

    let create_internal = rejected(DialogTarget::Create, &input(replace("Name"), Keep, Keep), DialogFailure::Internal);
    assert_eq!(create_internal.failure.code(), "internal_error");
    assert_eq!(create_internal.form.error_message(), Some("Unable to create watchlist. Please try again."));

    let edit_internal = rejected(
        DialogTarget::Edit(&record),
        &input(replace("Valid"), Keep, replace("custom")),
        DialogFailure::Internal,
    );
    assert!(!edit_internal.form.name_invalid());

    let missing = DialogRejection::missing(7);
    assert_eq!(missing.failure.code(), "not_found");
    assert_eq!(missing.form.watchlist_id, Some(7));
    assert_eq!(missing.form.mode, WatchlistDialogMode::Edit);
    assert_eq!(missing.form.action, "/watchlists/7");
    assert_eq!(missing.form.error_message(), Some("Watchlist not found."));
    assert!(!missing.form.name_invalid());
}
