//! Watchlist create/edit dialog: validation, retained values and outcomes.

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

    pub fn missing(id: i64) -> Self {
        Self {
            watchlist_id: Some(id),
            action: format!("/watchlists/{id}"),
            mode: WatchlistDialogMode::Edit,
            title: "Edit watchlist",
            help: "Update your watchlist details.",
            submit_label: "Save changes",
            failure: Some(DialogFailure::NotFound),
            ..Self::create()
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
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogFailure {
    Validation(&'static str),
    NotFound,
    Internal,
}

impl DialogFailure {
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

pub struct DialogRejection {
    pub failure: DialogFailure,
    pub form: Box<WatchlistForm>,
}

impl DialogRejection {
    pub fn missing(watchlist_id: i64) -> Self {
        Self {
            failure: DialogFailure::NotFound,
            form: Box::new(WatchlistForm::missing(watchlist_id)),
        }
    }
}

pub fn submit_create(input: &WatchlistDialogInput) -> Result<NewWatchlist, DialogRejection> {
    let parse = || -> Result<NewWatchlist, DialogFailure> {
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
    };
    parse().map_err(|failure| rejected(DialogTarget::Create, input, failure))
}

pub fn submit_edit(
    record: &WatchlistRecord,
    input: &WatchlistDialogInput,
) -> Result<WatchlistChanges, DialogRejection> {
    let parse = || -> Result<WatchlistChanges, DialogFailure> {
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
    };
    parse().map_err(|failure| rejected(DialogTarget::Edit(record), input, failure))
}

pub fn rejected(
    target: DialogTarget<'_>,
    input: &WatchlistDialogInput,
    failure: DialogFailure,
) -> DialogRejection {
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
    DialogRejection {
        failure,
        form: Box::new(form),
    }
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
