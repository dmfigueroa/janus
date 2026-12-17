use janus_v2::{
    CardAction, CardReceipt, FieldPatch, ItemTitle, LifecycleOutcome, Lineup, LineupChanges,
    LineupErrorField, LineupOverview, LineupReference, LineupRejectionCode, RotateCard,
    RotateOutcome, SaveCustomLineup, SetWatched, SkipOutcome, SystemLineupKey, UndoOutcome,
    WatchNowLineup, WatchlistSummary, Watchlists,
    addition::{CustomItemAddition, CustomItemKind, add_custom_item},
    create_custom_lineup, delete_lineup,
    dialog::{NewWatchlist, WatchlistChanges},
    read_lineup, read_lineup_management, read_lineup_overviews, read_lineups, read_watch_now,
    reorder_lineups, save_custom_lineup, set_lineup_watchlists, update_lineup,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use std::{
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

struct Fixture(PathBuf);

impl Fixture {
    fn empty() -> Self {
        Self(std::env::temp_dir().join(format!(
            "janus-v2-lineups-{}-{}.db",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }

    fn v1() -> Self {
        let fixture = Self::empty();
        let status = Command::new(std::env::var("JANUS_TEST_NODE").unwrap_or("node".into()))
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/create_v1_fixture.cjs"
            ))
            .arg(&fixture.0)
            .status()
            .unwrap();
        assert!(status.success(), "v1 fixture creation failed");
        fixture
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        for suffix in ["-wal", "-shm"] {
            let mut sidecar = self.0.as_os_str().to_os_string();
            sidecar.push(suffix);
            let _ = std::fs::remove_file(sidecar);
        }
    }
}

async fn lists(fixture: &Fixture) -> Watchlists {
    Watchlists(janus_v2::open_database(&fixture.0).await.unwrap())
}

async fn execute(lists: &Watchlists, sql: &str, values: Vec<Value>) {
    lists
        .0
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            sql,
            values,
        ))
        .await
        .unwrap();
}

async fn insert_watchlist(
    lists: &Watchlists,
    id: i64,
    name: &str,
    last_watched_at: Option<&str>,
    paused_at: Option<&str>,
) {
    execute(
        lists,
        "INSERT INTO watchlists(id, name, item_order_mode, created_at, last_watched_at, paused_at) \
         VALUES(?, ?, 'release', '2024-01-01 00:00:00', ?, ?)",
        vec![
            id.into(),
            name.into(),
            last_watched_at.map(str::to_owned).into(),
            paused_at.map(str::to_owned).into(),
        ],
    )
    .await;
}

async fn insert_item(
    lists: &Watchlists,
    id: i64,
    watchlist_id: i64,
    media_type: &str,
    title: &str,
    is_watched: bool,
) {
    execute(
        lists,
        "INSERT INTO watchlist_items(id, watchlist_id, tmdb_id, source, media_type, title, is_watched, added_at) \
         VALUES(?, ?, ?, 'tmdb', ?, ?, ?, '2024-01-01 00:00:00')",
        vec![
            id.into(),
            watchlist_id.into(),
            format!("ext-{id}").into(),
            media_type.into(),
            title.into(),
            i64::from(is_watched).into(),
        ],
    )
    .await;
}

#[tokio::test]
async fn starts_with_five_enabled_automatic_lineups_in_default_order_idempotently() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;

    let first = read_lineups(&lists).await.unwrap();
    let second = read_lineups(&lists).await.unwrap();
    assert_eq!(first, second);

    let summary: Vec<(LineupReference, String, bool, i64)> = first
        .iter()
        .map(|lineup| {
            let identity = lineup.identity();
            (
                lineup.reference(),
                identity.name.clone(),
                identity.enabled,
                identity.rank,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            (
                LineupReference::System(SystemLineupKey::Movie),
                "Movies".into(),
                true,
                0
            ),
            (
                LineupReference::System(SystemLineupKey::Television),
                "TV".into(),
                true,
                1
            ),
            (
                LineupReference::System(SystemLineupKey::Game),
                "Games".into(),
                true,
                2
            ),
            (
                LineupReference::System(SystemLineupKey::Book),
                "Books".into(),
                true,
                3
            ),
            (
                LineupReference::System(SystemLineupKey::Comic),
                "Comics".into(),
                true,
                4
            ),
        ]
    );
}

#[tokio::test]
async fn maps_all_seven_media_types_to_their_automatic_lineup() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    execute(&lists, "DELETE FROM watchlist_items", vec![]).await;
    execute(&lists, "DELETE FROM watchlists", vec![]).await;

    let mappings = [
        (100, "movie", SystemLineupKey::Movie),
        (101, "episode", SystemLineupKey::Television),
        (102, "anime", SystemLineupKey::Television),
        (103, "game", SystemLineupKey::Game),
        (104, "book", SystemLineupKey::Book),
        (105, "comic", SystemLineupKey::Comic),
        (106, "manga", SystemLineupKey::Comic),
    ];
    for (id, media_type, _) in mappings {
        insert_watchlist(&lists, id, &format!("List {media_type}"), None, None).await;
        insert_item(&lists, id * 10, id, media_type, "Next item", false).await;
    }

    let lineups = read_lineups(&lists).await.unwrap();
    for (watchlist_id, media_type, expected_key) in mappings {
        let lineup = lineups
            .iter()
            .find(|entry| entry.reference() == LineupReference::System(expected_key))
            .unwrap();
        let eligible_ids: Vec<i64> = lineup
            .eligible_watchlists()
            .iter()
            .map(|summary| summary.watchlist.id)
            .collect();
        assert!(
            eligible_ids.contains(&watchlist_id),
            "expected media type {media_type} (watchlist {watchlist_id}) in {expected_key:?}, got {eligible_ids:?}"
        );
    }
}

#[tokio::test]
async fn preserves_custom_membership_enabled_state_names_display_order_and_eligibility() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    execute(&lists, "DELETE FROM watchlist_items", vec![]).await;
    execute(&lists, "DELETE FROM watchlists", vec![]).await;

    insert_watchlist(&lists, 1, "Active Older", Some("2024-01-02 00:00:00"), None).await;
    insert_watchlist(&lists, 2, "Active Newer", Some("2024-01-05 00:00:00"), None).await;
    insert_watchlist(
        &lists,
        3,
        "Paused Member",
        Some("2024-01-01 00:00:00"),
        Some("2024-02-01 00:00:00"),
    )
    .await;
    insert_watchlist(
        &lists,
        4,
        "Completed Member",
        Some("2024-01-01 00:00:00"),
        None,
    )
    .await;
    insert_watchlist(&lists, 5, "Empty Member", None, None).await;

    insert_item(&lists, 10, 1, "movie", "Film A", false).await;
    insert_item(&lists, 20, 2, "game", "Game B", false).await;
    insert_item(&lists, 30, 3, "book", "Paused Book", false).await;
    insert_item(&lists, 40, 4, "movie", "Done Film", true).await;

    let _ = read_lineups(&lists).await.unwrap();
    execute(&lists, "UPDATE lineups SET rank = rank + 2", vec![]).await;
    execute(
        &lists,
        "UPDATE lineups SET rank = 10 WHERE system_key = 'movie'",
        vec![],
    )
    .await;
    execute(
        &lists,
        "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) \
         VALUES (50, 'custom', NULL, 'Weekend Binge', 1, 0), \
                (51, 'custom', NULL, 'Archived Shelf', 0, 1)",
        vec![],
    )
    .await;
    for watchlist_id in [1_i64, 2, 3, 4, 5] {
        execute(
            &lists,
            "INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES(50, ?)",
            vec![watchlist_id.into()],
        )
        .await;
    }
    execute(
        &lists,
        "INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES(51, 1)",
        vec![],
    )
    .await;

    let lineups = read_lineups(&lists).await.unwrap();
    let watch_now = read_watch_now(&lists).await.unwrap();
    assert_eq!(lineups[0].identity().name, "Weekend Binge");
    assert!(lineups[0].identity().enabled);
    assert_eq!(watch_now[0].reference, LineupReference::Custom(50));

    let Lineup::Custom(weekend) = &lineups[0] else {
        panic!("expected custom lineup at rank 0");
    };
    let configured_ids: Vec<i64> = weekend
        .configured_watchlists
        .iter()
        .map(|summary| summary.watchlist.id)
        .collect();
    assert_eq!(configured_ids, vec![5, 3, 4, 1, 2]);
    let eligible_ids: Vec<i64> = weekend
        .eligible_watchlists
        .iter()
        .map(|summary| summary.watchlist.id)
        .collect();
    assert_eq!(eligible_ids, vec![1, 2]);

    assert_eq!(lineups[1].identity().name, "Archived Shelf");
    assert!(!lineups[1].identity().enabled);
    assert!(
        watch_now
            .iter()
            .all(|lineup| lineup.reference != LineupReference::Custom(51))
    );
    let Lineup::Custom(archived) = &lineups[1] else {
        panic!("expected custom lineup at rank 1");
    };
    assert_eq!(archived.configured_watchlists.len(), 1);
    assert_eq!(archived.eligible_watchlists.len(), 1);

    assert_eq!(
        lineups.last().unwrap().reference(),
        LineupReference::System(SystemLineupKey::Movie)
    );
    let movies = read_lineup(&lists, LineupReference::System(SystemLineupKey::Movie))
        .await
        .unwrap()
        .unwrap();
    let movie_ids: Vec<i64> = movies
        .eligible_watchlists()
        .iter()
        .map(|summary| summary.watchlist.id)
        .collect();
    assert_eq!(movie_ids, vec![1]);

    assert_eq!(lists.skip_watchlist(1).await.unwrap(), SkipOutcome::Skipped);
    let after_skip = read_lineup(&lists, LineupReference::Custom(50))
        .await
        .unwrap()
        .unwrap();
    let after_skip_ids: Vec<i64> = after_skip
        .eligible_watchlists()
        .iter()
        .map(|summary| summary.watchlist.id)
        .collect();
    assert_eq!(after_skip_ids, vec![2]);

    assert_eq!(
        lists.pause_watchlist(2).await.unwrap(),
        LifecycleOutcome::Updated
    );
    let after_pause = read_lineup(&lists, LineupReference::Custom(50))
        .await
        .unwrap()
        .unwrap();
    let Lineup::Custom(after_pause) = after_pause else {
        panic!("expected custom lineup");
    };
    assert_eq!(after_pause.configured_watchlists.len(), 5);
    assert_eq!(
        after_pause
            .eligible_watchlists
            .iter()
            .map(|summary| summary.watchlist.id)
            .collect::<Vec<_>>(),
        Vec::<i64>::new()
    );

    assert_eq!(
        lists.resume_watchlist(2).await.unwrap(),
        LifecycleOutcome::Updated
    );
    let _ = lists
        .set_watched(SetWatched {
            item_id: 40,
            is_watched: false,
            update_watchlist_recency: false,
            expect_watchlist_id: Some(4),
        })
        .await
        .unwrap();
    let reopened = read_lineup(&lists, LineupReference::Custom(50))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        reopened
            .eligible_watchlists()
            .iter()
            .map(|summary| summary.watchlist.id)
            .collect::<Vec<_>>(),
        vec![4, 2]
    );
}

#[tokio::test]
async fn read_lineup_rejects_missing_non_positive_and_system_id_as_custom() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;

    let seeded = read_lineups(&lists).await.unwrap();
    let movie_id = seeded
        .iter()
        .find(|entry| entry.reference() == LineupReference::System(SystemLineupKey::Movie))
        .unwrap()
        .identity()
        .id;

    assert!(
        read_lineup(&lists, LineupReference::Custom(movie_id))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        read_lineup(&lists, LineupReference::Custom(0))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        read_lineup(&lists, LineupReference::Custom(-5))
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        read_lineup(&lists, LineupReference::Custom(999_999))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn database_constraints_reject_invalid_lineup_inserts() {
    let invalid_rows = [
        "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) VALUES(1, 'system', NULL, 'Broken', 1, 0)",
        "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) VALUES(1, 'custom', 'movie', 'Broken', 1, 0)",
        "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) VALUES(1, 'system', 'anime', 'Broken', 1, 0)",
        "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) VALUES(1, 'custom', NULL, 'Broken', 2, 0)",
    ];
    for sql in invalid_rows {
        let fixture = Fixture::v1();
        let database = janus_v2::open_database(&fixture.0).await.unwrap();
        assert!(
            database
                .execute_raw(Statement::from_string(DbBackend::Sqlite, sql.to_owned()))
                .await
                .is_err(),
            "invalid lineup insert must fail: {sql}"
        );
    }
}

#[tokio::test]
async fn creates_edits_toggles_sets_memberships_reorders_and_deletes_lineups() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    execute(&lists, "DELETE FROM watchlist_items", vec![]).await;
    execute(&lists, "DELETE FROM watchlists", vec![]).await;

    insert_watchlist(&lists, 1, "Active One", Some("2024-01-02 00:00:00"), None).await;
    insert_watchlist(
        &lists,
        2,
        "Paused Two",
        Some("2024-01-01 00:00:00"),
        Some("2024-02-01 00:00:00"),
    )
    .await;
    insert_watchlist(&lists, 3, "Empty Three", None, None).await;
    insert_item(&lists, 10, 1, "movie", "Film A", false).await;
    insert_item(&lists, 20, 2, "book", "Book B", false).await;

    let weekend_id = create_custom_lineup(&lists, "  Weekend Binge  ")
        .await
        .unwrap();
    let initial = read_lineup_management(&lists).await.unwrap();
    assert_eq!(initial.lineups.len(), 6);
    assert_eq!(initial.watchlists.len(), 3);
    assert_eq!(initial.lineups[5].identity().id, weekend_id);
    assert_eq!(initial.lineups[5].identity().name, "Weekend Binge");
    assert_eq!(initial.lineups[5].identity().rank, 5);
    assert!(initial.lineups[5].identity().enabled);

    let empty_err = create_custom_lineup(&lists, "   ")
        .await
        .unwrap_err()
        .into_rejection()
        .unwrap();
    assert_eq!(empty_err.code, LineupRejectionCode::ValidationError);
    assert_eq!(empty_err.field, Some(LineupErrorField::Name));
    assert_eq!(empty_err.message, "Enter a name for this lineup.");

    let reserved_err = create_custom_lineup(&lists, "movies")
        .await
        .unwrap_err()
        .into_rejection()
        .unwrap();
    assert_eq!(reserved_err.code, LineupRejectionCode::ValidationError);
    assert_eq!(reserved_err.field, Some(LineupErrorField::Name));
    assert_eq!(
        reserved_err.message,
        "Movies is reserved for an automatic lineup."
    );

    let duplicate_err = create_custom_lineup(&lists, "WEEKEND BINGE")
        .await
        .unwrap_err()
        .into_rejection()
        .unwrap();
    assert_eq!(duplicate_err.code, LineupRejectionCode::ValidationError);
    assert_eq!(duplicate_err.field, Some(LineupErrorField::Name));
    assert_eq!(duplicate_err.message, "That lineup name is already used.");

    let cafe_id = create_custom_lineup(&lists, "Caf\u{00E9}").await.unwrap();
    let nfd_duplicate = create_custom_lineup(&lists, "CAFE\u{0301}")
        .await
        .unwrap_err()
        .into_rejection()
        .unwrap();
    assert_eq!(nfd_duplicate.code, LineupRejectionCode::ValidationError);
    assert_eq!(nfd_duplicate.field, Some(LineupErrorField::Name));
    assert_eq!(nfd_duplicate.message, "That lineup name is already used.");

    update_lineup(
        &lists,
        LineupReference::Custom(weekend_id),
        LineupChanges {
            name: Some("weekend binge".into()),
            enabled: Some(false),
        },
    )
    .await
    .unwrap();
    let updated = read_lineup(&lists, LineupReference::Custom(weekend_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(updated.identity().name, "weekend binge");
    assert!(!updated.identity().enabled);

    set_lineup_watchlists(&lists, LineupReference::Custom(weekend_id), &[1, 2, 3])
        .await
        .unwrap();
    let with_members = read_lineup(&lists, LineupReference::Custom(weekend_id))
        .await
        .unwrap()
        .unwrap();
    let Lineup::Custom(custom) = with_members else {
        panic!("expected custom lineup");
    };
    assert_eq!(custom.configured_watchlists.len(), 3);
    assert_eq!(custom.eligible_watchlists.len(), 1);
    assert_eq!(custom.eligible_watchlists[0].watchlist.id, 1);

    let edited_id = save_custom_lineup(
        &lists,
        SaveCustomLineup {
            id: Some(weekend_id),
            name: "  Weekend Picks ".into(),
            watchlist_ids: vec![2, 3],
        },
    )
    .await
    .unwrap();
    assert_eq!(edited_id, weekend_id);
    let after_edit = read_lineup(&lists, LineupReference::Custom(weekend_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after_edit.identity().name, "Weekend Picks");
    assert!(!after_edit.identity().enabled);
    assert_eq!(after_edit.identity().rank, 5);
    let Lineup::Custom(after_edit_custom) = after_edit else {
        panic!("expected custom lineup");
    };
    assert_eq!(after_edit_custom.configured_watchlists.len(), 2);
    assert!(after_edit_custom.eligible_watchlists.is_empty());

    update_lineup(
        &lists,
        LineupReference::System(SystemLineupKey::Movie),
        LineupChanges {
            name: None,
            enabled: Some(false),
        },
    )
    .await
    .unwrap();
    let movies = read_lineup(&lists, LineupReference::System(SystemLineupKey::Movie))
        .await
        .unwrap()
        .unwrap();
    assert!(!movies.identity().enabled);

    let rename_system = update_lineup(
        &lists,
        LineupReference::System(SystemLineupKey::Movie),
        LineupChanges {
            name: Some("Films".into()),
            enabled: Some(true),
        },
    )
    .await
    .unwrap_err()
    .into_rejection()
    .unwrap();
    assert_eq!(rename_system.code, LineupRejectionCode::Forbidden);
    assert_eq!(
        rename_system.message,
        "Automatic lineups cannot be renamed."
    );
    let still_disabled = read_lineup(&lists, LineupReference::System(SystemLineupKey::Movie))
        .await
        .unwrap()
        .unwrap();
    assert!(!still_disabled.identity().enabled);

    let atomic_custom = update_lineup(
        &lists,
        LineupReference::Custom(weekend_id),
        LineupChanges {
            name: Some("TV".into()),
            enabled: Some(true),
        },
    )
    .await
    .unwrap_err()
    .into_rejection()
    .unwrap();
    assert_eq!(atomic_custom.code, LineupRejectionCode::ValidationError);
    assert_eq!(atomic_custom.field, Some(LineupErrorField::Name));
    assert_eq!(
        atomic_custom.message,
        "TV is reserved for an automatic lineup."
    );
    let weekend_still_disabled = read_lineup(&lists, LineupReference::Custom(weekend_id))
        .await
        .unwrap()
        .unwrap();
    assert!(!weekend_still_disabled.identity().enabled);

    let no_fields = update_lineup(
        &lists,
        LineupReference::System(SystemLineupKey::Movie),
        LineupChanges {
            name: None,
            enabled: None,
        },
    )
    .await
    .unwrap_err()
    .into_rejection()
    .unwrap();
    assert_eq!(no_fields.code, LineupRejectionCode::ValidationError);
    assert_eq!(no_fields.message, "Provide a name or enabled state.");

    let system_members = set_lineup_watchlists(
        &lists,
        LineupReference::System(SystemLineupKey::Movie),
        &[1],
    )
    .await
    .unwrap_err()
    .into_rejection()
    .unwrap();
    assert_eq!(system_members.code, LineupRejectionCode::Forbidden);
    assert_eq!(
        system_members.message,
        "Automatic lineup membership is dynamic."
    );

    let dup_members = set_lineup_watchlists(&lists, LineupReference::Custom(weekend_id), &[1, 1])
        .await
        .unwrap_err()
        .into_rejection()
        .unwrap();
    assert_eq!(dup_members.code, LineupRejectionCode::ValidationError);
    assert_eq!(
        dup_members.message,
        "Watchlist IDs must be distinct and exist."
    );

    let missing_member_save = save_custom_lineup(
        &lists,
        SaveCustomLineup {
            id: Some(weekend_id),
            name: "Weekend Picks".into(),
            watchlist_ids: vec![999],
        },
    )
    .await
    .unwrap_err()
    .into_rejection()
    .unwrap();
    assert_eq!(
        missing_member_save.code,
        LineupRejectionCode::ValidationError
    );
    assert_eq!(
        missing_member_save.message,
        "One or more watchlists no longer exist."
    );

    let system_delete = delete_lineup(&lists, LineupReference::System(SystemLineupKey::Movie))
        .await
        .unwrap_err()
        .into_rejection()
        .unwrap();
    assert_eq!(system_delete.code, LineupRejectionCode::Forbidden);
    assert_eq!(
        system_delete.message,
        "Automatic lineups cannot be deleted."
    );

    let incomplete_reorder = reorder_lineups(&lists, &[LineupReference::Custom(weekend_id)])
        .await
        .unwrap_err()
        .into_rejection()
        .unwrap();
    assert_eq!(
        incomplete_reorder.code,
        LineupRejectionCode::ValidationError
    );
    assert_eq!(
        incomplete_reorder.message,
        "Provide every lineup exactly once."
    );

    let desired_order = vec![
        LineupReference::Custom(weekend_id),
        LineupReference::System(SystemLineupKey::Comic),
        LineupReference::Custom(cafe_id),
        LineupReference::System(SystemLineupKey::Book),
        LineupReference::System(SystemLineupKey::Game),
        LineupReference::System(SystemLineupKey::Television),
        LineupReference::System(SystemLineupKey::Movie),
    ];
    reorder_lineups(&lists, &desired_order).await.unwrap();
    let reordered = read_lineups(&lists).await.unwrap();
    let actual_refs: Vec<LineupReference> = reordered.iter().map(Lineup::reference).collect();
    assert_eq!(actual_refs, desired_order);
    let ranks: Vec<i64> = reordered.iter().map(|l| l.identity().rank).collect();
    assert_eq!(ranks, vec![0, 1, 2, 3, 4, 5, 6]);

    delete_lineup(&lists, LineupReference::Custom(weekend_id))
        .await
        .unwrap();
    assert!(
        read_lineup(&lists, LineupReference::Custom(weekend_id))
            .await
            .unwrap()
            .is_none()
    );
    let remaining = read_lineup_management(&lists).await.unwrap();
    assert_eq!(remaining.watchlists.len(), 3);
    assert_eq!(remaining.lineups[0].identity().rank, 1);

    let violations = lists
        .0
        .query_all_raw(Statement::from_string(
            DbBackend::Sqlite,
            "PRAGMA foreign_key_check",
        ))
        .await
        .unwrap();
    assert!(violations.is_empty());
    drop(lists);
    janus_v2::open_database(&fixture.0).await.unwrap();
}

const WEEKEND: LineupReference = LineupReference::Custom(50);
const MOVIES: LineupReference = LineupReference::System(SystemLineupKey::Movie);
const TELEVISION: LineupReference = LineupReference::System(SystemLineupKey::Television);

async fn seed_two_movie_lists(lists: &Watchlists) {
    execute(lists, "DELETE FROM watchlist_items", vec![]).await;
    execute(lists, "DELETE FROM watchlists", vec![]).await;
    insert_watchlist(lists, 1, "Older", Some("2024-01-02 00:00:00"), None).await;
    insert_watchlist(lists, 2, "Newer", Some("2024-01-05 00:00:00"), None).await;
    insert_item(lists, 10, 1, "movie", "Film A", false).await;
    insert_item(lists, 11, 1, "movie", "Film B", false).await;
    insert_item(lists, 20, 2, "movie", "Film C", false).await;
    insert_item(lists, 21, 2, "movie", "Film D", false).await;
    let _ = read_lineups(lists).await.unwrap();
    execute(
        lists,
        "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) \
         VALUES (50, 'custom', NULL, 'Weekend', 1, 10)",
        vec![],
    )
    .await;
    execute(
        lists,
        "INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES (50, 1), (50, 2)",
        vec![],
    )
    .await;
}

async fn age_rotation(lists: &Watchlists, modifier: &str) {
    execute(
        lists,
        "UPDATE watchlists \
         SET last_watched_at = strftime('%Y-%m-%d %H:%M:%f', last_watched_at, ?), \
             rotation_entry_position = CASE \
                 WHEN rotation_entry_position IS NOT NULL \
                 THEN strftime('%Y-%m-%d %H:%M:%f', rotation_entry_position, ?) \
                 ELSE NULL \
             END",
        vec![modifier.into(), modifier.into()],
    )
    .await;
}

fn ids(summaries: &[WatchlistSummary]) -> Vec<i64> {
    summaries
        .iter()
        .map(|summary| summary.watchlist.id)
        .collect()
}

async fn eligible_ids(lists: &Watchlists, reference: LineupReference) -> Vec<i64> {
    ids(read_lineup(lists, reference)
        .await
        .unwrap()
        .unwrap()
        .eligible_watchlists())
}

async fn next_item_id(lists: &Watchlists, watchlist_id: i64) -> Option<i64> {
    lists
        .detail(watchlist_id)
        .await
        .unwrap()
        .unwrap()
        .watchlist
        .stats
        .next_unwatched
        .map(|item| item.id)
}

async fn rotate(lists: &Watchlists, watchlist_id: i64, action: CardAction) -> CardReceipt {
    let item_id = next_item_id(lists, watchlist_id).await.unwrap();
    match lists
        .rotate_card(RotateCard {
            watchlist_id,
            item_id,
            action,
        })
        .await
        .unwrap()
    {
        RotateOutcome::Applied(receipt) => receipt,
        outcome => panic!("rotation was not applied: {outcome:?}"),
    }
}

async fn create_movie_list(lists: &Watchlists, first_item_id: i64) -> i64 {
    let created = lists
        .create_watchlist(NewWatchlist {
            name: "Fresh".into(),
            description: None,
            item_order_mode: None,
        })
        .await
        .unwrap();
    insert_item(lists, first_item_id, created.id, "movie", "Fresh A", false).await;
    insert_item(
        lists,
        first_item_id + 1,
        created.id,
        "movie",
        "Fresh B",
        false,
    )
    .await;
    created.id
}

#[tokio::test]
async fn skip_hides_the_watchlist_from_its_lineups() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_two_movie_lists(&lists).await;
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![1, 2]);

    assert_eq!(lists.skip_watchlist(1).await.unwrap(), SkipOutcome::Skipped);

    let Lineup::Custom(weekend) = read_lineup(&lists, WEEKEND).await.unwrap().unwrap() else {
        panic!("expected custom lineup");
    };
    assert_eq!(ids(&weekend.configured_watchlists), vec![2, 1]);
    assert_eq!(ids(&weekend.eligible_watchlists), vec![2]);
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![2]);
}

#[tokio::test]
async fn card_watch_hides_a_watchlist_that_still_has_unwatched_items() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_two_movie_lists(&lists).await;

    rotate(&lists, 1, CardAction::Watched).await;

    assert_eq!(next_item_id(&lists, 1).await, Some(11));
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![2]);
}

#[tokio::test]
async fn marking_watched_with_recency_hides_and_quiet_watch_does_not() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_two_movie_lists(&lists).await;
    let watch = |item_id, watchlist_id, update_watchlist_recency| SetWatched {
        item_id,
        is_watched: true,
        update_watchlist_recency,
        expect_watchlist_id: Some(watchlist_id),
    };

    lists.set_watched(watch(10, 1, false)).await.unwrap();
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2]);

    lists.set_watched(watch(20, 2, true)).await.unwrap();
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1]);
}

#[tokio::test]
async fn a_cooling_watchlist_returns_at_the_back_after_a_full_day() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_two_movie_lists(&lists).await;
    assert_eq!(lists.skip_watchlist(1).await.unwrap(), SkipOutcome::Skipped);

    age_rotation(&lists, "-23 hours").await;
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![2]);

    age_rotation(&lists, "-2 hours").await;
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![2, 1]);
}

#[tokio::test]
async fn a_new_watchlist_is_immediately_eligible_at_the_back_and_cools_after_first_turn() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_two_movie_lists(&lists).await;

    let fresh = create_movie_list(&lists, 30).await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2, fresh]);

    rotate(&lists, fresh, CardAction::Watched).await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2]);

    age_rotation(&lists, "-23 hours").await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2]);

    age_rotation(&lists, "-2 hours").await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2, fresh]);
}

#[tokio::test]
async fn undo_returns_the_watchlist_to_its_place() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_two_movie_lists(&lists).await;
    let receipt = rotate(&lists, 1, CardAction::Watched).await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![2]);

    assert_eq!(
        lists.undo_card(receipt).await.unwrap(),
        UndoOutcome::Restored
    );

    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2]);
}

#[tokio::test]
async fn undo_of_a_second_turn_keeps_the_first_cool_down() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_two_movie_lists(&lists).await;
    assert_eq!(lists.skip_watchlist(1).await.unwrap(), SkipOutcome::Skipped);
    age_rotation(&lists, "-1 hour").await;
    let receipt = rotate(&lists, 1, CardAction::Skip).await;

    assert_eq!(
        lists.undo_card(receipt).await.unwrap(),
        UndoOutcome::Restored
    );
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![2]);

    age_rotation(&lists, "-23 hours").await;
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![2, 1]);
}

#[tokio::test]
async fn undo_of_a_first_turn_on_a_new_watchlist_restores_immediate_eligibility() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_two_movie_lists(&lists).await;
    let fresh = create_movie_list(&lists, 30).await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2, fresh]);

    let receipt = rotate(&lists, fresh, CardAction::Watched).await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2]);

    assert_eq!(
        lists.undo_card(receipt).await.unwrap(),
        UndoOutcome::Restored
    );

    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2, fresh]);
}

#[tokio::test]
async fn newly_created_watchlists_on_an_empty_database_appear_immediately_in_creation_order() {
    let fixture = Fixture::empty();
    let lists = lists(&fixture).await;

    let first = create_movie_list(&lists, 10).await;
    let second = create_movie_list(&lists, 20).await;
    let third = create_movie_list(&lists, 30).await;

    assert_eq!(
        eligible_ids(&lists, MOVIES).await,
        vec![first, second, third]
    );
    assert_eq!(
        lists.skip_watchlist(first).await.unwrap(),
        SkipOutcome::Skipped
    );
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![second, third]);
}

#[tokio::test]
async fn pause_and_resume_do_not_end_a_cool_down() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_two_movie_lists(&lists).await;
    assert_eq!(lists.skip_watchlist(1).await.unwrap(), SkipOutcome::Skipped);

    assert_eq!(
        lists.pause_watchlist(1).await.unwrap(),
        LifecycleOutcome::Updated
    );
    assert_eq!(
        lists.resume_watchlist(1).await.unwrap(),
        LifecycleOutcome::Updated
    );

    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![2]);
}

#[tokio::test]
async fn a_watched_mixed_list_is_hidden_from_every_automatic_lineup() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_two_movie_lists(&lists).await;
    insert_watchlist(&lists, 3, "Mixed", Some("2024-01-01 00:00:00"), None).await;
    insert_item(&lists, 30, 3, "movie", "Mixed Film", false).await;
    insert_item(&lists, 31, 3, "episode", "Mixed Episode", false).await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![3, 1, 2]);

    rotate(&lists, 3, CardAction::Watched).await;

    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2]);
    assert_eq!(eligible_ids(&lists, TELEVISION).await, Vec::<i64>::new());
    age_rotation(&lists, "-25 hours").await;
    assert_eq!(eligible_ids(&lists, TELEVISION).await, vec![3]);
}

#[tokio::test]
async fn routine_edits_leave_a_ready_watchlist_on_watch_now() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    seed_two_movie_lists(&lists).await;

    lists
        .update_watchlist(WatchlistChanges {
            watchlist_id: 1,
            name: Some("Renamed".into()),
            description: FieldPatch::Keep,
            item_order_mode: None,
        })
        .await
        .unwrap();
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![1, 2]);

    let added = add_custom_item(
        &lists,
        &CustomItemAddition {
            watchlist_id: 1,
            title: ItemTitle::parse("Film E").unwrap(),
            kind: CustomItemKind::Movie,
            release_date: None,
            draft_id: None,
            insertion: None,
        },
    )
    .await;
    assert!(added.success(), "{added:?}");
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![1, 2]);

    assert_eq!(
        lists.pause_watchlist(1).await.unwrap(),
        LifecycleOutcome::Updated
    );
    assert_eq!(
        lists.resume_watchlist(1).await.unwrap(),
        LifecycleOutcome::Updated
    );
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![1, 2]);
}

async fn assert_lean_reads_match_full_read(lists: &Watchlists) {
    let full = read_lineups(lists).await.unwrap();
    let expected_watch_now = full
        .iter()
        .filter(|lineup| lineup.identity().enabled && !lineup.eligible_watchlists().is_empty())
        .map(|lineup| WatchNowLineup {
            reference: lineup.reference(),
            name: lineup.identity().name.clone(),
            eligible_count: lineup.eligible_watchlists().len(),
            first_eligible: lineup
                .eligible_watchlists()
                .iter()
                .take(6)
                .cloned()
                .collect(),
        })
        .collect::<Vec<_>>();
    assert_eq!(read_watch_now(lists).await.unwrap(), expected_watch_now);
    let expected_overviews = full
        .into_iter()
        .map(|lineup| match lineup {
            Lineup::System(system) => LineupOverview::System {
                identity: system.identity,
                system_key: system.system_key,
            },
            Lineup::Custom(custom) => LineupOverview::Custom {
                configured_count: custom.configured_watchlists.len(),
                eligible_count: custom.eligible_watchlists.len(),
                identity: custom.identity,
            },
        })
        .collect::<Vec<_>>();
    assert_eq!(
        read_lineup_overviews(lists).await.unwrap(),
        expected_overviews
    );
}

#[tokio::test]
async fn watch_now_and_manage_reads_match_the_full_lineup_read() {
    let fixture = Fixture::v1();
    let lists = lists(&fixture).await;
    execute(&lists, "DELETE FROM watchlist_items", vec![]).await;
    execute(&lists, "DELETE FROM watchlists", vec![]).await;
    for id in 1..=8_i64 {
        let rested_at = format!("2024-01-0{id} 00:00:00");
        insert_watchlist(&lists, id, "Movies", Some(&rested_at), None).await;
        insert_item(&lists, id * 10, id, "movie", "Film", false).await;
        if id % 2 == 0 {
            insert_item(&lists, id * 10 + 1, id, "movie", "Seen Film", true).await;
        }
    }
    execute(
        &lists,
        "INSERT INTO watchlists(id, name, item_order_mode, created_at, last_watched_at) \
         VALUES (9, 'Hand Ordered', 'custom', '2024-01-01 00:00:00', '2023-12-01 00:00:00')",
        vec![],
    )
    .await;
    insert_watchlist(&lists, 10, "Mixed", Some("2023-12-02 00:00:00"), None).await;
    execute(
        &lists,
        "INSERT INTO watchlist_items(id, watchlist_id, tmdb_id, source, media_type, title, \
         is_watched, added_at, release_date, custom_rank) VALUES \
         (90, 9, 'ext-90', 'tmdb', 'movie', 'Ranked Film', 0, '2024-01-01 00:00:00', NULL, 2), \
         (91, 9, 'ext-91', 'tmdb', 'episode', 'Ranked Episode', 0, '2024-01-01 00:00:00', NULL, 1), \
         (100, 10, 'ext-100', 'tmdb', 'episode', 'Seen Episode', 1, '2024-01-01 00:00:00', '2019-01-01', NULL), \
         (101, 10, 'ext-101', 'tmdb', 'movie', 'Dated Film', 0, '2024-01-01 00:00:00', '2021-01-01', NULL), \
         (102, 10, 'ext-102', 'tmdb', 'game', 'Undated Game', 0, '2024-01-01 00:00:00', '', NULL)",
        vec![],
    )
    .await;
    insert_watchlist(
        &lists,
        11,
        "Paused",
        Some("2023-11-01 00:00:00"),
        Some("2024-02-01 00:00:00"),
    )
    .await;
    insert_item(&lists, 110, 11, "movie", "Paused Film", false).await;
    insert_watchlist(&lists, 12, "Completed", Some("2023-11-01 00:00:00"), None).await;
    insert_item(&lists, 120, 12, "movie", "Done Film", true).await;
    insert_watchlist(&lists, 13, "Empty", None, None).await;
    insert_watchlist(&lists, 14, "Cooling", None, None).await;
    insert_item(&lists, 140, 14, "movie", "Cooling Film", false).await;
    execute(
        &lists,
        "UPDATE watchlists SET last_watched_at = strftime('%Y-%m-%d %H:%M:%f', 'now') WHERE id = 14",
        vec![],
    )
    .await;
    let _ = read_lineups(&lists).await.unwrap();
    execute(
        &lists,
        "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) VALUES \
         (50, 'custom', NULL, 'Weekend', 1, 10), (51, 'custom', NULL, 'Archived', 0, 11), \
         (52, 'custom', NULL, 'Resting', 1, 12), (53, 'custom', NULL, 'Blank', 1, 13)",
        vec![],
    )
    .await;
    for watchlist_id in 1..=14_i64 {
        execute(
            &lists,
            "INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES (50, ?)",
            vec![watchlist_id.into()],
        )
        .await;
    }
    execute(
        &lists,
        "INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES \
         (51, 1), (52, 11), (52, 12), (52, 13)",
        vec![],
    )
    .await;

    let watch_now = read_watch_now(&lists).await.unwrap();
    assert_eq!(
        watch_now
            .iter()
            .map(|lineup| (
                lineup.reference,
                lineup.eligible_count,
                ids(&lineup.first_eligible)
            ))
            .collect::<Vec<_>>(),
        vec![
            (MOVIES, 9, vec![10, 1, 2, 3, 4, 5]),
            (TELEVISION, 1, vec![9]),
            (WEEKEND, 10, vec![9, 10, 1, 2, 3, 4]),
        ]
    );
    let custom_counts = read_lineup_overviews(&lists)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|lineup| match lineup {
            LineupOverview::Custom {
                configured_count,
                eligible_count,
                ..
            } => Some((configured_count, eligible_count)),
            LineupOverview::System { .. } => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(custom_counts, vec![(14, 10), (1, 1), (3, 0), (0, 0)]);
    assert_lean_reads_match_full_read(&lists).await;

    assert_eq!(
        lists.skip_watchlist(10).await.unwrap(),
        SkipOutcome::Skipped
    );
    assert_lean_reads_match_full_read(&lists).await;

    let _ = lists
        .set_watched(SetWatched {
            item_id: 91,
            is_watched: true,
            update_watchlist_recency: false,
            expect_watchlist_id: Some(9),
        })
        .await
        .unwrap();
    assert_lean_reads_match_full_read(&lists).await;
}
