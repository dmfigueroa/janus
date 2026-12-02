use super::{LineupReference, matches_reference, storage};
use sea_orm::{ConnectionTrait, DbErr};
use std::collections::HashSet;
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineupErrorField {
    Name,
}

impl LineupErrorField {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineupRejectionCode {
    ValidationError,
    NotFound,
    Forbidden,
}

impl LineupRejectionCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ValidationError => "validation_error",
            Self::NotFound => "not_found",
            Self::Forbidden => "forbidden",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineupRejection {
    pub code: LineupRejectionCode,
    pub field: Option<LineupErrorField>,
    pub message: String,
}

impl LineupRejection {
    pub(super) fn validation(message: impl Into<String>) -> Self {
        Self {
            code: LineupRejectionCode::ValidationError,
            field: None,
            message: message.into(),
        }
    }

    pub(super) fn name_validation(message: impl Into<String>) -> Self {
        Self {
            code: LineupRejectionCode::ValidationError,
            field: Some(LineupErrorField::Name),
            message: message.into(),
        }
    }

    pub(super) fn not_found() -> Self {
        Self {
            code: LineupRejectionCode::NotFound,
            field: None,
            message: "Lineup not found.".into(),
        }
    }

    pub(super) fn forbidden(message: impl Into<String>) -> Self {
        Self {
            code: LineupRejectionCode::Forbidden,
            field: None,
            message: message.into(),
        }
    }
}

pub(super) fn find_target(
    existing: &[storage::StoredLineup],
    reference: LineupReference,
) -> Option<&storage::StoredLineup> {
    if matches!(reference, LineupReference::Custom(id) if id <= 0) {
        return None;
    }
    existing
        .iter()
        .find(|entry| matches_reference(entry, reference))
}

pub(super) fn find_custom_target(existing: &[storage::StoredLineup], id: i64) -> Option<i64> {
    if id <= 0 {
        return None;
    }
    existing.iter().find_map(|entry| match entry {
        storage::StoredLineup::Custom { identity } if identity.id == id => Some(identity.id),
        _ => None,
    })
}

pub(super) fn validate_custom_name<'a>(
    raw_name: &'a str,
    existing: &[storage::StoredLineup],
    exclude_id: Option<i64>,
) -> Result<&'a str, LineupRejection> {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() {
        return Err(LineupRejection::name_validation(
            "Enter a name for this lineup.",
        ));
    }
    let normalized = unicode_case_fold(trimmed);
    for entry in existing {
        let identity = entry.identity();
        if Some(identity.id) == exclude_id {
            continue;
        }
        if unicode_case_fold(&identity.name) == normalized {
            if entry.is_system() {
                return Err(LineupRejection::name_validation(format!(
                    "{} is reserved for an automatic lineup.",
                    identity.name
                )));
            }
            return Err(LineupRejection::name_validation(
                "That lineup name is already used.",
            ));
        }
    }
    Ok(trimmed)
}

fn unicode_case_fold(value: &str) -> String {
    value.nfc().collect::<String>().to_lowercase()
}

pub(super) async fn valid_watchlists<C: ConnectionTrait>(
    connection: &C,
    watchlist_ids: &[i64],
) -> Result<bool, DbErr> {
    if watchlist_ids.is_empty() {
        return Ok(true);
    }
    let mut distinct = HashSet::with_capacity(watchlist_ids.len());
    for &id in watchlist_ids {
        if id <= 0 || !distinct.insert(id) {
            return Ok(false);
        }
    }
    let count = storage::existing_watchlist_count(connection, watchlist_ids).await?;
    Ok(count == watchlist_ids.len())
}

pub(super) fn resolve_complete_order(
    existing: &[storage::StoredLineup],
    references: &[LineupReference],
) -> Option<Vec<i64>> {
    if references.len() != existing.len() {
        return None;
    }
    let mut seen = HashSet::with_capacity(existing.len());
    let mut ordered = Vec::with_capacity(existing.len());
    for &reference in references {
        let target = find_target(existing, reference)?;
        let id = target.identity().id;
        if !seen.insert(id) {
            return None;
        }
        ordered.push(id);
    }
    Some(ordered)
}
