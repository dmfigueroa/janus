use super::*;
use crate::database::entities::{
    lineup_kind::LineupKind, lineups, system_lineup_key::SystemLineupKey,
};
use proptest::prelude::*;

fn sample_existing() -> Vec<storage::StoredLineup> {
    let sys = |id, key, name: &str, rank| storage::StoredLineup::System {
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
    let custom = |id, name: &str, enabled, rank| storage::StoredLineup::Custom {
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
fn validate_custom_name_rejects_blank_and_overlong_names() {
    let existing = sample_existing();
    assert_eq!(
        validate_custom_name("   ", &existing, None)
            .unwrap_err()
            .field,
        Some(LineupErrorField::Name)
    );
    assert!(validate_custom_name(&"a".repeat(MAX_LINEUP_NAME_CHARS + 1), &existing, None).is_err());
    let exact = "a".repeat(MAX_LINEUP_NAME_CHARS);
    assert_eq!(
        validate_custom_name(&exact, &existing, None).unwrap(),
        exact.as_str()
    );
}

#[test]
fn validate_custom_name_rejects_reserved_and_unicode_folded_duplicates() {
    let existing = sample_existing();
    assert!(
        validate_custom_name("  movies  ", &existing, None)
            .unwrap_err()
            .message
            .contains("reserved")
    );
    assert_eq!(
        validate_custom_name("Cafe\u{0301} nights", &existing, None)
            .unwrap_err()
            .message,
        "That lineup name is already used."
    );
    assert_eq!(
        validate_custom_name("  CAFE\u{0301} NIGHTS ", &existing, Some(10)).unwrap(),
        "CAFE\u{0301} NIGHTS"
    );
}

#[test]
fn resolve_complete_order_rejects_duplicates_and_incomplete_lists() {
    let existing = sample_existing();
    let (m, t, c10, c11) = (
        LineupReference::System(SystemLineupKey::Movie),
        LineupReference::System(SystemLineupKey::Television),
        LineupReference::Custom(10),
        LineupReference::Custom(11),
    );
    assert!(resolve_complete_order(&existing, &[m, m, c10, c11]).is_none());
    assert!(resolve_complete_order(&existing, &[m, m, c10]).is_none());
    assert!(resolve_complete_order(&existing, &[m, t, LineupReference::Custom(0), c11]).is_none());
}

proptest! {
    #[test]
    fn resolve_complete_order_accepts_every_permutation_of_existing_lineups(
        order in Just(vec![
            LineupReference::System(SystemLineupKey::Movie),
            LineupReference::System(SystemLineupKey::Television),
            LineupReference::Custom(10),
            LineupReference::Custom(11),
        ]).prop_shuffle(),
    ) {
        let existing = sample_existing();
        let resolved = resolve_complete_order(&existing, &order).unwrap();
        prop_assert_eq!(resolved.len(), existing.len());
        let unique: HashSet<i64> = resolved.iter().copied().collect();
        prop_assert_eq!(unique.len(), existing.len());
    }
}
