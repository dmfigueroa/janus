use super::*;
use crate::database::entities::{
    lineup_kind::LineupKind, lineups, system_lineup_key::SystemLineupKey,
};
use proptest::prelude::*;

fn sample_existing() -> Vec<storage::StoredLineup> {
    vec![
        storage::StoredLineup::System {
            identity: lineups::Model {
                id: 1,
                kind: LineupKind::System,
                system_key: Some(SystemLineupKey::Movie),
                name: "Movies".into(),
                enabled: true,
                rank: 0,
            },
            system_key: SystemLineupKey::Movie,
        },
        storage::StoredLineup::System {
            identity: lineups::Model {
                id: 2,
                kind: LineupKind::System,
                system_key: Some(SystemLineupKey::Television),
                name: "TV".into(),
                enabled: true,
                rank: 1,
            },
            system_key: SystemLineupKey::Television,
        },
        storage::StoredLineup::Custom {
            identity: lineups::Model {
                id: 10,
                kind: LineupKind::Custom,
                system_key: None,
                name: "Café Nights".into(),
                enabled: true,
                rank: 2,
            },
        },
        storage::StoredLineup::Custom {
            identity: lineups::Model {
                id: 11,
                kind: LineupKind::Custom,
                system_key: None,
                name: "Sci-Fi".into(),
                enabled: false,
                rank: 3,
            },
        },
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
    let too_long = "a".repeat(MAX_LINEUP_NAME_CHARS + 1);
    assert!(validate_custom_name(&too_long, &existing, None).is_err());
    let exact = "a".repeat(MAX_LINEUP_NAME_CHARS);
    assert_eq!(
        validate_custom_name(&exact, &existing, None).unwrap(),
        exact.as_str()
    );
}

#[test]
fn validate_custom_name_rejects_reserved_and_unicode_folded_duplicates() {
    let existing = sample_existing();
    let reserved = validate_custom_name("  movies  ", &existing, None).unwrap_err();
    assert!(reserved.message.contains("reserved"));
    // Decomposed NFD "Cafe\u{0301} nights" collides with NFC "Café Nights".
    let duplicate = validate_custom_name("Cafe\u{0301} nights", &existing, None).unwrap_err();
    assert_eq!(duplicate.message, "That lineup name is already used.");
    // Editing the same lineup allows preserving its own name with different casing.
    assert_eq!(
        validate_custom_name("  CAFE\u{0301} NIGHTS ", &existing, Some(10)).unwrap(),
        "CAFE\u{0301} NIGHTS"
    );
}

#[test]
fn resolve_complete_order_rejects_duplicates_and_incomplete_lists() {
    let existing = sample_existing();
    let dup = [
        LineupReference::System(SystemLineupKey::Movie),
        LineupReference::System(SystemLineupKey::Movie),
        LineupReference::Custom(10),
        LineupReference::Custom(11),
    ];
    assert!(resolve_complete_order(&existing, &dup).is_none());
    assert!(resolve_complete_order(&existing, &dup[..3]).is_none());
    let invalid_id = [
        LineupReference::System(SystemLineupKey::Movie),
        LineupReference::System(SystemLineupKey::Television),
        LineupReference::Custom(0),
        LineupReference::Custom(11),
    ];
    assert!(resolve_complete_order(&existing, &invalid_id).is_none());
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
