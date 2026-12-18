//! Watchlist create/edit dialog: validation, retained values and outcomes.
//!
//! Web renders these outcomes through its own transport. MCP keeps a separate
//! normalization and message vocabulary because its externally observable
//! contract is intentionally distinct.

use super::FieldPatch;
use super::format::{MAX_WATCHLIST_DESCRIPTION_CHARS, MAX_WATCHLIST_NAME_CHARS};
pub use super::write::{NewWatchlist, WatchlistChanges};
use super::{ItemOrderMode, WatchlistRecord};
use serde::Deserialize;

const NAME_REQUIRED: &str = "Name is required";
const NAME_TOO_LONG: &str = "Name must be 120 characters or fewer";
const DESCRIPTION_TOO_LONG: &str = "Description must be 2,000 characters or fewer";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchlistDialogMode {
    Create,
    Edit,
}

impl WatchlistDialogMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Edit => "edit",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchlistForm {
    pub mode: WatchlistDialogMode,
    pub watchlist_id: Option<i64>,
    pub action: String,
    pub title: &'static str,
    pub help: &'static str,
    pub submit_label: &'static str,
    pub name: String,
    pub description: String,
    pub item_order_mode: String,
    pub failure: Option<DialogFailure>,
}

impl WatchlistForm {
    pub fn create() -> Self {
        Self {
            mode: WatchlistDialogMode::Create,
            watchlist_id: None,
            action: "/watchlists".into(),
            title: "Create watchlist",
            help: "Create a new watchlist to track your movies and shows.",
            submit_label: "Create watchlist",
            name: String::new(),
            description: String::new(),
            item_order_mode: "release".into(),
            failure: None,
        }
    }

    pub fn name_invalid(&self) -> bool {
        matches!(
            self.failure,
            Some(DialogFailure::Validation(NAME_REQUIRED | NAME_TOO_LONG))
        )
    }

    pub fn error_message(&self) -> Option<&'static str> {
        self.failure
            .map(|failure| failure.message(self.mode == WatchlistDialogMode::Create))
    }

    pub fn release_selected(&self) -> bool {
        self.item_order_mode == "release"
    }

    pub fn custom_selected(&self) -> bool {
        self.item_order_mode == "custom"
    }

    pub fn missing(id: i64) -> Self {
        Self {
            watchlist_id: Some(id),
            action: format!("/watchlists/{id}"),
            mode: WatchlistDialogMode::Edit,
            title: "Edit watchlist",
            help: "Update your watchlist details.",
            submit_label: "Save changes",
            name: String::new(),
            description: String::new(),
            item_order_mode: "release".into(),
            failure: Some(DialogFailure::NotFound),
        }
    }

    pub fn edit(record: &WatchlistRecord) -> Self {
        Self {
            mode: WatchlistDialogMode::Edit,
            watchlist_id: Some(record.id),
            action: format!("/watchlists/{}", record.id),
            title: "Edit watchlist",
            help: "Update your watchlist details.",
            submit_label: "Save changes",
            name: record.name.clone(),
            description: record.description.clone().unwrap_or_default(),
            item_order_mode: record.item_order_mode.as_str().into(),
            failure: None,
        }
    }
}

/// The dialog a submission belongs to.
#[derive(Clone, Copy)]
pub enum DialogTarget<'a> {
    Create,
    Edit(&'a WatchlistRecord),
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct WatchlistDialogInput {
    pub name: FieldPatch<String>,
    pub description: FieldPatch<String>,
    pub item_order_mode: FieldPatch<String>,
}

/// Why a dialog submission was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogFailure {
    /// The submitted fields are invalid; carries the message shown to the user.
    Validation(&'static str),
    /// The targeted watchlist no longer exists.
    NotFound,
    /// The write failed unexpectedly.
    Internal,
}

impl DialogFailure {
    /// Stable error code shared with API callers.
    pub fn code(self) -> &'static str {
        match self {
            Self::Validation(_) => "validation_error",
            Self::NotFound => "not_found",
            Self::Internal => "internal_error",
        }
    }

    fn message(self, create: bool) -> &'static str {
        match self {
            Self::Validation(message) => message,
            Self::NotFound => "Watchlist not found.",
            Self::Internal if create => "Unable to create watchlist. Please try again.",
            Self::Internal => "Unable to update watchlist. Please try again.",
        }
    }
}

/// A rejected submission together with the values the dialog shows again.
///
/// The form is boxed because rejections are the rare path while holding one
/// would otherwise enlarge every successful submission.
pub struct DialogRejection {
    pub failure: DialogFailure,
    pub form: Box<WatchlistForm>,
}

impl DialogRejection {
    /// Rejection for a watchlist found missing before its form was validated.
    pub fn missing(watchlist_id: i64) -> Self {
        Self {
            failure: DialogFailure::NotFound,
            form: Box::new(WatchlistForm::missing(watchlist_id)),
        }
    }
}

/// Validates a create dialog submission.
///
/// # Errors
/// Returns the rejection whose form retains the submitted values.
pub fn submit_create(input: &WatchlistDialogInput) -> Result<NewWatchlist, DialogRejection> {
    create_mutation(input).map_err(|failure| rejected(DialogTarget::Create, input, failure))
}

/// Validates an edit dialog submission against the loaded record.
///
/// # Errors
/// Returns the rejection whose form retains the submitted values.
pub fn submit_edit(
    record: &WatchlistRecord,
    input: &WatchlistDialogInput,
) -> Result<WatchlistChanges, DialogRejection> {
    update_mutation(record, input)
        .map_err(|failure| rejected(DialogTarget::Edit(record), input, failure))
}

/// Builds the rejection for a failure discovered after validation, such as a
/// database error or a watchlist removed between the read and the write.
pub fn rejected(
    target: DialogTarget<'_>,
    input: &WatchlistDialogInput,
    failure: DialogFailure,
) -> DialogRejection {
    DialogRejection {
        failure,
        form: Box::new(retained_form(target, input, failure)),
    }
}

fn create_mutation(input: &WatchlistDialogInput) -> Result<NewWatchlist, DialogFailure> {
    let name = match &input.name {
        FieldPatch::Replace(name) if !name.trim().is_empty() => validate_name_len(name)?,
        _ => return Err(DialogFailure::Validation(NAME_REQUIRED)),
    };
    let description = match &input.description {
        FieldPatch::Keep => None,
        FieldPatch::Replace(description) => Some(validate_description_len(description)?),
        FieldPatch::Clear => return Err(DialogFailure::Validation("Invalid description.")),
    };
    let item_order_mode = parse_mode(input.item_order_mode.value().map(String::as_str))?;
    Ok(NewWatchlist {
        name,
        description,
        item_order_mode,
    })
}

fn update_mutation(
    record: &WatchlistRecord,
    input: &WatchlistDialogInput,
) -> Result<WatchlistChanges, DialogFailure> {
    if input.name.is_keep() && input.description.is_keep() && input.item_order_mode.is_keep() {
        return Err(DialogFailure::Validation("No fields to update."));
    }
    let name = match &input.name {
        FieldPatch::Keep => None,
        FieldPatch::Replace(name) if !name.trim().is_empty() => Some(validate_name_len(name)?),
        _ => return Err(DialogFailure::Validation(NAME_REQUIRED)),
    };
    let description = input
        .description
        .as_ref()
        .try_map(|value| validate_description_len(value))?;
    if matches!(input.item_order_mode, FieldPatch::Clear) {
        return Err(DialogFailure::Validation("Invalid order mode."));
    }
    let item_order_mode = parse_mode(input.item_order_mode.value().map(String::as_str))?;
    Ok(WatchlistChanges {
        watchlist_id: record.id,
        name,
        description,
        item_order_mode,
    })
}

fn validate_name_len(name: &str) -> Result<String, DialogFailure> {
    if name.trim().chars().count() > MAX_WATCHLIST_NAME_CHARS {
        return Err(DialogFailure::Validation(NAME_TOO_LONG));
    }
    Ok(name.to_owned())
}

fn validate_description_len(description: &str) -> Result<String, DialogFailure> {
    if description.chars().count() > MAX_WATCHLIST_DESCRIPTION_CHARS {
        return Err(DialogFailure::Validation(DESCRIPTION_TOO_LONG));
    }
    Ok(description.to_owned())
}

fn parse_mode(value: Option<&str>) -> Result<Option<ItemOrderMode>, DialogFailure> {
    value
        .map(|mode| {
            ItemOrderMode::parse(mode).ok_or(DialogFailure::Validation("Invalid order mode."))
        })
        .transpose()
}

fn retained_form(
    target: DialogTarget<'_>,
    input: &WatchlistDialogInput,
    failure: DialogFailure,
) -> WatchlistForm {
    let mut form = match target {
        DialogTarget::Create => WatchlistForm::create(),
        DialogTarget::Edit(record) => WatchlistForm::edit(record),
    };
    form.name = input.name.value().cloned().unwrap_or(form.name);
    form.description = input
        .description
        .value()
        .cloned()
        .unwrap_or(form.description);
    form.item_order_mode = input
        .item_order_mode
        .value()
        .cloned()
        .unwrap_or(form.item_order_mode);
    form.failure = Some(failure);
    form
}
