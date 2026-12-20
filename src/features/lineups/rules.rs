use super::{LineupReference, storage};
use crate::features::watchlists::format::MAX_LINEUP_NAME_CHARS;
use sea_orm::{ConnectionTrait, DbErr};
use serde::Serialize;
use std::{collections::HashSet, fmt};
use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineupErrorField {
    Name,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineupRejectionCode {
    ValidationError,
    NotFound,
    Forbidden,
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

impl fmt::Display for LineupRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for LineupRejection {}

#[derive(Debug)]
pub enum LineupError {
    Rejected(LineupRejection),
    Database(DbErr),
}

impl LineupError {
    pub fn into_rejection(self) -> Result<LineupRejection, DbErr> {
        match self {
            Self::Rejected(r) => Ok(r),
            Self::Database(e) => Err(e),
        }
    }
}
impl From<LineupRejection> for LineupError {
    fn from(r: LineupRejection) -> Self {
        Self::Rejected(r)
    }
}
impl From<DbErr> for LineupError {
    fn from(e: DbErr) -> Self {
        Self::Database(e)
    }
}
impl fmt::Display for LineupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rejected(r) => r.fmt(f),
            Self::Database(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for LineupError {}

pub(super) fn find_target(
    existing: &[storage::StoredLineup],
    reference: LineupReference,
) -> Option<&storage::StoredLineup> {
    if matches!(reference, LineupReference::Custom(id) if id <= 0) {
        return None;
    }
    existing.iter().find(|entry| entry.reference() == reference)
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
    if trimmed.chars().count() > MAX_LINEUP_NAME_CHARS {
        return Err(LineupRejection::name_validation(
            "Lineup name must be 120 characters or fewer.",
        ));
    }
    let fold = |text: &str| text.nfc().collect::<String>().to_lowercase();
    let normalized = fold(trimmed);
    match existing
        .iter()
        .filter(|e| Some(e.identity().id) != exclude_id)
        .find(|e| fold(&e.identity().name) == normalized)
    {
        Some(e) if e.is_system() => Err(LineupRejection::name_validation(format!(
            "{} is reserved for an automatic lineup.",
            e.identity().name
        ))),
        Some(_) => Err(LineupRejection::name_validation(
            "That lineup name is already used.",
        )),
        None => Ok(trimmed),
    }
}

pub(super) async fn valid_watchlists<C: ConnectionTrait>(
    connection: &C,
    ids: &[i64],
) -> Result<bool, DbErr> {
    if ids.is_empty() {
        return Ok(true);
    }
    let mut distinct = HashSet::with_capacity(ids.len());
    if !ids.iter().all(|&id| id > 0 && distinct.insert(id)) {
        return Ok(false);
    }
    Ok(storage::existing_watchlist_count(connection, ids).await? == ids.len() as u64)
}

pub(super) fn resolve_complete_order(
    existing: &[storage::StoredLineup],
    references: &[LineupReference],
) -> Option<Vec<i64>> {
    if references.len() != existing.len() {
        return None;
    }
    let mut seen = HashSet::with_capacity(existing.len());
    references
        .iter()
        .map(|&r| {
            let id = find_target(existing, r)?.identity().id;
            seen.insert(id).then_some(id)
        })
        .collect()
}

pub(crate) fn parse_json_reference(
    value: &serde_json::Value,
) -> Result<LineupReference, &'static str> {
    if let Some(token) = value.as_str() {
        return token.parse();
    }
    let map = value.as_object().ok_or("Invalid lineup reference.")?;
    match map.get("kind").and_then(|v| v.as_str()) {
        Some("system") => map
            .get("key")
            .and_then(|v| v.as_str())
            .and_then(super::SystemLineupKey::parse)
            .map(LineupReference::System),
        Some("custom") => map
            .get("id")
            .and_then(|v| v.as_i64())
            .filter(|&id| id > 0)
            .map(LineupReference::Custom),
        _ => None,
    }
    .ok_or("Invalid lineup reference.")
}

#[cfg(test)]
#[path = "rules_tests.rs"]
mod tests;
