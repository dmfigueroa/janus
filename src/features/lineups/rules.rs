use super::{LineupReference, StoredLineup, existing_watchlist_count};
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
    fn new(code: LineupRejectionCode, field: Option<LineupErrorField>, message: impl Into<String>) -> Self {
        Self { code, field, message: message.into() }
    }

    pub(super) fn validation(message: impl Into<String>) -> Self {
        Self::new(LineupRejectionCode::ValidationError, None, message)
    }

    pub(super) fn name_validation(message: impl Into<String>) -> Self {
        Self::new(LineupRejectionCode::ValidationError, Some(LineupErrorField::Name), message)
    }

    pub(super) fn not_found() -> Self {
        Self::new(LineupRejectionCode::NotFound, None, "Lineup not found.")
    }

    pub(super) fn forbidden(message: impl Into<String>) -> Self {
        Self::new(LineupRejectionCode::Forbidden, None, message)
    }
}

impl fmt::Display for LineupRejection {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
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
            Self::Rejected(rejection) => Ok(rejection),
            Self::Database(error) => Err(error),
        }
    }
}

impl From<LineupRejection> for LineupError {
    fn from(rejection: LineupRejection) -> Self {
        Self::Rejected(rejection)
    }
}

impl From<DbErr> for LineupError {
    fn from(error: DbErr) -> Self {
        Self::Database(error)
    }
}

impl fmt::Display for LineupError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rejected(rejection) => rejection.fmt(formatter),
            Self::Database(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for LineupError {}

pub(super) fn find_target(existing: &[StoredLineup], reference: LineupReference) -> Option<&StoredLineup> {
    if matches!(reference, LineupReference::Custom(id) if id <= 0) {
        return None;
    }
    existing.iter().find(|entry| entry.reference() == reference)
}

pub(super) fn validate_custom_name<'a>(
    raw_name: &'a str,

    existing: &[StoredLineup],

    exclude_id: Option<i64>,
) -> Result<&'a str, LineupRejection> {
    let trimmed = raw_name.trim();
    if trimmed.is_empty() {
        return Err(LineupRejection::name_validation("Enter a name for this lineup."));
    }
    if trimmed.chars().count() > MAX_LINEUP_NAME_CHARS {
        return Err(LineupRejection::name_validation("Lineup name must be 120 characters or fewer."));
    }
    let fold = |text: &str| text.nfc().collect::<String>().to_lowercase();
    let normalized = fold(trimmed);
    match existing
        .iter()
        .filter(|entry| Some(entry.identity().id) != exclude_id)
        .find(|entry| fold(&entry.identity().name) == normalized)
    {
        Some(entry) if entry.is_system() => Err(LineupRejection::name_validation(format!(
            "{} is reserved for an automatic lineup.",
            entry.identity().name
        ))),
        Some(_) => Err(LineupRejection::name_validation("That lineup name is already used.")),
        None => Ok(trimmed),
    }
}

pub(super) async fn valid_watchlists<C: ConnectionTrait>(connection: &C, ids: &[i64]) -> Result<bool, DbErr> {
    if ids.is_empty() {
        return Ok(true);
    }
    let mut distinct = HashSet::with_capacity(ids.len());
    if !ids.iter().all(|&id| id > 0 && distinct.insert(id)) {
        return Ok(false);
    }
    Ok(existing_watchlist_count(connection, ids).await? == ids.len() as u64)
}

pub(super) fn resolve_complete_order(existing: &[StoredLineup], references: &[LineupReference]) -> Option<Vec<i64>> {
    if references.len() != existing.len() {
        return None;
    }
    let mut seen = HashSet::with_capacity(existing.len());
    references
        .iter()
        .map(|&reference| {
            let id = find_target(existing, reference)?.identity().id;
            seen.insert(id).then_some(id)
        })
        .collect()
}

pub(crate) fn parse_json_reference(value: &serde_json::Value) -> Result<LineupReference, &'static str> {
    if let Some(token) = value.as_str() {
        return token.parse();
    }
    let map = value.as_object().ok_or("Invalid lineup reference.")?;
    match map.get("kind").and_then(|value| value.as_str()) {
        Some("system") => map
            .get("key")
            .and_then(|value| value.as_str())
            .and_then(super::SystemLineupKey::parse)
            .map(LineupReference::System),
        Some("custom") => {
            map.get("id").and_then(|value| value.as_i64()).filter(|&id| id > 0).map(LineupReference::Custom)
        }
        _ => None,
    }
    .ok_or("Invalid lineup reference.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::entities::{lineup_kind::LineupKind, lineups, system_lineup_key::SystemLineupKey};
    use proptest::prelude::*;

    fn sample_existing() -> Vec<StoredLineup> {
        let sys = |id, key, name: &str, rank| StoredLineup::System {
            identity: lineups::Model {
                id,
                kind: LineupKind::System,
                system_key: Some(key),
                name: name.into(),
                enabled: true,
                rank,
            },
            system_key: key,
        };
        let custom = |id, name: &str, enabled, rank| StoredLineup::Custom {
            identity: lineups::Model {
                id,
                kind: LineupKind::Custom,
                system_key: None,
                name: name.into(),
                enabled,
                rank,
            },
        };
        vec![
            sys(1, SystemLineupKey::Movie, "Movies", 0),
            sys(2, SystemLineupKey::Television, "TV", 1),
            custom(10, "Café Nights", true, 2),
            custom(11, "Sci-Fi", false, 3),
        ]
    }

    #[test]
    fn lineup_rules_validation_and_order() {
        let existing = sample_existing();
        assert_eq!(validate_custom_name("   ", &existing, None).unwrap_err().field, Some(LineupErrorField::Name));
        assert!(validate_custom_name(&"a".repeat(MAX_LINEUP_NAME_CHARS + 1), &existing, None).is_err());
        let exact = "a".repeat(MAX_LINEUP_NAME_CHARS);
        assert_eq!(validate_custom_name(&exact, &existing, None).unwrap(), exact.as_str());
        assert!(validate_custom_name("  movies  ", &existing, None).unwrap_err().message.contains("reserved"));
        assert_eq!(
            validate_custom_name("Cafe\u{0301} nights", &existing, None).unwrap_err().message,
            "That lineup name is already used."
        );
        assert_eq!(validate_custom_name("  CAFE\u{0301} NIGHTS ", &existing, Some(10)).unwrap(), "CAFE\u{0301} NIGHTS");
        let (m, t, c10, c11) = (
            LineupReference::System(SystemLineupKey::Movie),
            LineupReference::System(SystemLineupKey::Television),
            LineupReference::Custom(10),
            LineupReference::Custom(11),
        );
        assert!(
            resolve_complete_order(&existing, &[m, m, c10, c11]).is_none()
                && resolve_complete_order(&existing, &[m, m, c10]).is_none()
        );
        assert!(resolve_complete_order(&existing, &[m, t, LineupReference::Custom(0), c11]).is_none());
    }

    proptest! {
        #[test]
        fn resolve_complete_order_accepts_every_permutation_of_existing_lineups(
            order in Just(vec![
                LineupReference::System(SystemLineupKey::Movie), LineupReference::System(SystemLineupKey::Television),
                LineupReference::Custom(10), LineupReference::Custom(11),
            ]).prop_shuffle(),
        ) {
            let existing = sample_existing();
            let resolved = resolve_complete_order(&existing, &order).unwrap();
            prop_assert_eq!(resolved.len(), existing.len());
            prop_assert_eq!(resolved.iter().copied().collect::<HashSet<i64>>().len(), existing.len());
        }
    }
}
