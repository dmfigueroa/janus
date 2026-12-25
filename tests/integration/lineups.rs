use crate::common::{TempDb, empty_memory_db, seeded_memory_db};
use janus_v2::{
    CardAction, CardReceipt, FieldPatch, ItemTitle, LifecycleOutcome, Lineup, LineupChanges, LineupErrorField,
    LineupReference, LineupRejectionCode, RotateCard, RotateOutcome, SaveCustomLineup, SetWatched, SkipOutcome,
    SystemLineupKey, UndoOutcome, WatchlistSummary, Watchlists,
    addition::{CustomItemAddition, CustomItemKind, add_custom_item},
    create_custom_lineup, delete_lineup,
    dialog::NewWatchlist,
    dialog::WatchlistChanges,
    lineups::WatchNow,
    read_lineup, read_lineup_management, read_lineups, reorder_lineups, save_custom_lineup, set_lineup_watchlists,
    update_lineup,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};

async fn lists() -> Watchlists {
    Watchlists(seeded_memory_db().await)
}

async fn execute(lists: &Watchlists, sql: &str, values: Vec<Value>) {
    lists.0.execute_raw(Statement::from_sql_and_values(DbBackend::Sqlite, sql, values)).await.unwrap();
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
        "INSERT INTO watchlists(id, name, item_order_mode, created_at, last_watched_at, paused_at) VALUES(?, ?, 'release', '2024-01-01 00:00:00', ?, ?)",
        vec![id.into(), name.into(), last_watched_at.map(str::to_owned).into(), paused_at.map(str::to_owned).into()],
    )
    .await;
}

async fn insert_item(lists: &Watchlists, id: i64, watchlist_id: i64, media_type: &str, title: &str, is_watched: bool) {
    execute(
        lists,
        "INSERT INTO watchlist_items(id, watchlist_id, tmdb_id, source, media_type, title, is_watched, added_at) VALUES(?, ?, ?, 'tmdb', ?, ?, ?, '2024-01-01 00:00:00')",
        vec![id.into(), watchlist_id.into(), format!("ext-{id}").into(), media_type.into(), title.into(), i64::from(is_watched).into()],
    )
    .await;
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
        "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) VALUES (50, 'custom', NULL, 'Weekend', 1, 10)",
        vec![],
    )
    .await;
    execute(lists, "INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES (50, 1), (50, 2)", vec![]).await;
}

async fn age_rotation(lists: &Watchlists, modifier: &str) {
    execute(
        lists,
        "UPDATE watchlists SET last_watched_at = strftime('%Y-%m-%d %H:%M:%f', last_watched_at, ?), rotation_entry_position = CASE WHEN rotation_entry_position IS NOT NULL THEN strftime('%Y-%m-%d %H:%M:%f', rotation_entry_position, ?) ELSE NULL END",
        vec![modifier.into(), modifier.into()],
    )
    .await;
}

fn ids(summaries: &[WatchlistSummary]) -> Vec<i64> {
    summaries.iter().map(|summary| summary.watchlist.id).collect()
}

fn watch_now_key(reference: LineupReference) -> String {
    match reference {
        LineupReference::System(key) => format!("system-{}", key.as_str()),
        LineupReference::Custom(id) => format!("custom-{id}"),
    }
}

async fn eligible_ids(lists: &Watchlists, reference: LineupReference) -> Vec<i64> {
    let lineup = read_lineup(lists, reference).await.unwrap().unwrap();
    let eligible = ids(lineup.eligible_watchlists());
    let visible = lineup.identity().enabled && !eligible.is_empty();
    let first = |limit: usize| eligible.iter().take(limit).copied().collect::<Vec<_>>();
    let staged = match WatchNow::load(lists, Some(&watch_now_key(reference))).await.unwrap() {
        WatchNow::Stage(staged) if staged.reference == reference => Some((ids(&staged.next_up), staged.has_more)),
        _ => None,
    };
    assert_eq!(staged, visible.then(|| (first(6), eligible.len() > 6)));
    eligible
}

async fn next_item_id(lists: &Watchlists, watchlist_id: i64) -> Option<i64> {
    lists.detail(watchlist_id).await.unwrap().unwrap().watchlist.stats.next_unwatched.map(|item| item.id)
}

async fn rotate(lists: &Watchlists, watchlist_id: i64, action: CardAction) -> CardReceipt {
    let item_id = next_item_id(lists, watchlist_id).await.unwrap();
    match lists.rotate_card(RotateCard { watchlist_id, item_id, action }).await.unwrap() {
        RotateOutcome::Applied(rotated) => rotated.receipt,
        outcome => panic!("rotation was not applied: {outcome:?}"),
    }
}

async fn create_movie_list(lists: &Watchlists, first_item_id: i64) -> i64 {
    let created = lists
        .create_watchlist(NewWatchlist { name: "Fresh".into(), description: None, item_order_mode: None })
        .await
        .unwrap();
    insert_item(lists, first_item_id, created.id, "movie", "Fresh A", false).await;
    insert_item(lists, first_item_id + 1, created.id, "movie", "Fresh B", false).await;
    created.id
}

#[tokio::test]
async fn automatic_lineups_seed_idempotently_and_map_all_seven_media_types() {
    let lists = lists().await;
    let first = read_lineups(&lists).await.unwrap();
    assert_eq!(first, read_lineups(&lists).await.unwrap());
    assert_eq!(
        first
            .iter()
            .map(|lineup| (
                lineup.reference(),
                lineup.identity().name.clone(),
                lineup.identity().enabled,
                lineup.identity().rank
            ))
            .collect::<Vec<_>>(),
        vec![
            (LineupReference::System(SystemLineupKey::Movie), "Movies".into(), true, 0),
            (LineupReference::System(SystemLineupKey::Television), "TV".into(), true, 1),
            (LineupReference::System(SystemLineupKey::Game), "Games".into(), true, 2),
            (LineupReference::System(SystemLineupKey::Book), "Books".into(), true, 3),
            (LineupReference::System(SystemLineupKey::Comic), "Comics".into(), true, 4),
        ]
    );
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
        let lineup = lineups.iter().find(|entry| entry.reference() == LineupReference::System(expected_key)).unwrap();
        assert!(ids(lineup.eligible_watchlists()).contains(&watchlist_id), "{media_type}");
    }
}

#[tokio::test]
async fn every_lineup_read_files_a_watchlist_under_its_next_unwatched_item() {
    let lists = lists().await;
    execute(&lists, "DELETE FROM watchlist_items", vec![]).await;
    execute(&lists, "DELETE FROM watchlists", vec![]).await;
    execute(
        &lists,
        "INSERT INTO watchlists(id, name, item_order_mode, created_at) VALUES (1, 'Dated', 'release', '2024-01-01 00:00:00'), (2, 'Undated', 'release', '2024-01-02 00:00:00'), (3, 'Ranked', 'custom', '2024-01-03 00:00:00')",
        vec![],
    )
    .await;
    execute(
        &lists,
        "INSERT INTO watchlist_items(id, watchlist_id, tmdb_id, media_type, title, is_watched, release_date, custom_rank) VALUES (10, 1, 'a', 'movie', 'Undated film', 0, NULL, NULL), (11, 1, 'b', 'episode', 'Dated episode', 0, '2020-01-01', NULL), (20, 2, 'c', 'game', 'Watched game', 1, '2019-01-01', NULL), (21, 2, 'd', 'book', 'Blank book', 0, '', NULL), (30, 3, 'e', 'movie', 'Second film', 0, '2018-01-01', 2), (31, 3, 'f', 'comic', 'First comic', 0, '2025-01-01', 1)",
        vec![],
    )
    .await;
    let managed = read_lineups(&lists).await.unwrap();
    for (key, expected) in [
        (SystemLineupKey::Movie, vec![]),
        (SystemLineupKey::Television, vec![1]),
        (SystemLineupKey::Game, vec![]),
        (SystemLineupKey::Book, vec![2]),
        (SystemLineupKey::Comic, vec![3]),
    ] {
        let reference = LineupReference::System(key);
        let lineup = managed.iter().find(|lineup| lineup.reference() == reference).unwrap();
        assert_eq!(
            (eligible_ids(&lists, reference).await, ids(lineup.eligible_watchlists())),
            (expected.clone(), expected)
        );
    }
}

#[tokio::test]
async fn preserves_custom_membership_enabled_state_names_display_order_and_eligibility() {
    let lists = lists().await;
    execute(&lists, "DELETE FROM watchlist_items", vec![]).await;
    execute(&lists, "DELETE FROM watchlists", vec![]).await;
    insert_watchlist(&lists, 1, "Active Older", Some("2024-01-02 00:00:00"), None).await;
    insert_watchlist(&lists, 2, "Active Newer", Some("2024-01-05 00:00:00"), None).await;
    insert_watchlist(&lists, 3, "Paused Member", Some("2024-01-01 00:00:00"), Some("2024-02-01 00:00:00")).await;
    insert_watchlist(&lists, 4, "Completed Member", Some("2024-01-01 00:00:00"), None).await;
    insert_watchlist(&lists, 5, "Empty Member", None, None).await;
    insert_item(&lists, 10, 1, "movie", "Film A", false).await;
    insert_item(&lists, 20, 2, "game", "Game B", false).await;
    insert_item(&lists, 30, 3, "book", "Paused Book", false).await;
    insert_item(&lists, 40, 4, "movie", "Done Film", true).await;
    let _ = read_lineups(&lists).await.unwrap();
    execute(&lists, "UPDATE lineups SET rank = rank + 2", vec![]).await;
    execute(&lists, "UPDATE lineups SET rank = 10 WHERE system_key = 'movie'", vec![]).await;
    execute(&lists, "INSERT INTO lineups(id, kind, system_key, name, enabled, rank) VALUES (50, 'custom', NULL, 'Weekend Binge', 1, 0), (51, 'custom', NULL, 'Archived Shelf', 0, 1)", vec![]).await;
    for watchlist_id in [1_i64, 2, 3, 4, 5] {
        execute(
            &lists,
            "INSERT INTO lineup_watchlists(lineup_id, watchlist_id) VALUES(50, ?)",
            vec![watchlist_id.into()],
        )
        .await;
    }
    let lineups = read_lineups(&lists).await.unwrap();
    assert_eq!(lineups[0].identity().name, "Weekend Binge");
    let Lineup::Custom(weekend) = &lineups[0] else { panic!("expected custom") };
    assert_eq!(ids(&weekend.configured_watchlists), vec![5, 3, 4, 1, 2]);
    assert_eq!(ids(&weekend.eligible_watchlists), vec![1, 2]);
    assert!(!lineups[1].is_visible_on_watch_now());
    assert_eq!(lists.skip_watchlist(1).await.unwrap(), SkipOutcome::Skipped);
    assert_eq!(eligible_ids(&lists, LineupReference::Custom(50)).await, vec![2]);
    assert_eq!(lists.pause_watchlist(2).await.unwrap(), LifecycleOutcome::Updated);
    assert!(eligible_ids(&lists, LineupReference::Custom(50)).await.is_empty());
    assert_eq!(lists.resume_watchlist(2).await.unwrap(), LifecycleOutcome::Updated);
    lists
        .set_watched(SetWatched {
            item_id: 40,
            is_watched: false,
            update_watchlist_recency: false,
            expect_watchlist_id: Some(4),
        })
        .await
        .unwrap();
    assert_eq!(eligible_ids(&lists, LineupReference::Custom(50)).await, vec![4, 2]);
}

#[tokio::test]
async fn creates_edits_toggles_sets_memberships_reorders_and_deletes_lineups() {
    let fixture = TempDb::seeded().await;
    let lists = Watchlists(fixture.open().await);
    let movie_id =
        read_lineups(&lists).await.unwrap().iter().find(|entry| entry.reference() == MOVIES).unwrap().identity().id;
    assert!(read_lineup(&lists, LineupReference::Custom(movie_id)).await.unwrap().is_none());
    assert!(read_lineup(&lists, LineupReference::Custom(0)).await.unwrap().is_none());
    execute(&lists, "DELETE FROM watchlist_items", vec![]).await;
    execute(&lists, "DELETE FROM watchlists", vec![]).await;
    insert_watchlist(&lists, 1, "Active One", Some("2024-01-02 00:00:00"), None).await;
    insert_watchlist(&lists, 2, "Paused Two", Some("2024-01-01 00:00:00"), Some("2024-02-01 00:00:00")).await;
    insert_item(&lists, 10, 1, "movie", "Film A", false).await;

    let weekend_id = create_custom_lineup(&lists, "  Weekend Binge  ").await.unwrap();
    assert_eq!(
        create_custom_lineup(&lists, "   ").await.unwrap_err().into_rejection().unwrap().field,
        Some(LineupErrorField::Name)
    );
    assert_eq!(
        create_custom_lineup(&lists, "movies").await.unwrap_err().into_rejection().unwrap().message,
        "Movies is reserved for an automatic lineup."
    );
    assert_eq!(
        create_custom_lineup(&lists, "WEEKEND BINGE").await.unwrap_err().into_rejection().unwrap().message,
        "That lineup name is already used."
    );
    let cafe_id = create_custom_lineup(&lists, "Caf\u{00E9}").await.unwrap();
    assert_eq!(
        create_custom_lineup(&lists, "CAFE\u{0301}").await.unwrap_err().into_rejection().unwrap().code,
        LineupRejectionCode::ValidationError
    );

    update_lineup(
        &lists,
        LineupReference::Custom(weekend_id),
        LineupChanges { name: Some("weekend binge".into()), enabled: Some(false) },
    )
    .await
    .unwrap();
    set_lineup_watchlists(&lists, LineupReference::Custom(weekend_id), &[1, 2]).await.unwrap();
    assert_eq!(
        save_custom_lineup(
            &lists,
            SaveCustomLineup { id: Some(weekend_id), name: "Weekend Picks".into(), watchlist_ids: vec![2] }
        )
        .await
        .unwrap(),
        weekend_id
    );
    assert_eq!(
        update_lineup(&lists, MOVIES, LineupChanges { name: Some("Films".into()), enabled: Some(true) })
            .await
            .unwrap_err()
            .into_rejection()
            .unwrap()
            .code,
        LineupRejectionCode::Forbidden
    );
    assert_eq!(
        set_lineup_watchlists(&lists, MOVIES, &[1]).await.unwrap_err().into_rejection().unwrap().code,
        LineupRejectionCode::Forbidden
    );
    assert_eq!(
        delete_lineup(&lists, MOVIES).await.unwrap_err().into_rejection().unwrap().code,
        LineupRejectionCode::Forbidden
    );
    assert_eq!(
        reorder_lineups(&lists, &[LineupReference::Custom(weekend_id)])
            .await
            .unwrap_err()
            .into_rejection()
            .unwrap()
            .message,
        "Provide every lineup exactly once."
    );

    let desired_order = vec![
        LineupReference::Custom(weekend_id),
        LineupReference::System(SystemLineupKey::Comic),
        LineupReference::Custom(cafe_id),
        LineupReference::System(SystemLineupKey::Book),
        LineupReference::System(SystemLineupKey::Game),
        TELEVISION,
        MOVIES,
    ];
    reorder_lineups(&lists, &desired_order).await.unwrap();
    assert_eq!(read_lineups(&lists).await.unwrap().iter().map(Lineup::reference).collect::<Vec<_>>(), desired_order);
    delete_lineup(&lists, LineupReference::Custom(weekend_id)).await.unwrap();
    assert!(read_lineup(&lists, LineupReference::Custom(weekend_id)).await.unwrap().is_none());
    assert_eq!(read_lineup_management(&lists).await.unwrap().lineups[0].identity().rank, 1);
    drop(lists);
    janus_v2::open_database(&fixture.0).await.unwrap();
}

#[tokio::test]
async fn turns_and_quiet_watch_control_lineup_visibility() {
    let lists = lists().await;
    seed_two_movie_lists(&lists).await;
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![1, 2]);
    assert_eq!(lists.skip_watchlist(1).await.unwrap(), SkipOutcome::Skipped);
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![2]);
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![2]);

    lists
        .set_watched(SetWatched {
            item_id: 20,
            is_watched: true,
            update_watchlist_recency: false,
            expect_watchlist_id: Some(2),
        })
        .await
        .unwrap();
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![2]);

    rotate(&lists, 2, CardAction::Watched).await;
    assert_eq!(next_item_id(&lists, 2).await, None);
    let lists_two = lists.clone();
    insert_item(&lists_two, 22, 2, "movie", "Film D2", false).await;
    assert!(eligible_ids(&lists_two, WEEKEND).await.is_empty());
}

#[tokio::test]
async fn a_cooling_watchlist_returns_at_the_back_after_a_full_day() {
    let lists = lists().await;
    seed_two_movie_lists(&lists).await;
    assert_eq!(lists.skip_watchlist(1).await.unwrap(), SkipOutcome::Skipped);
    age_rotation(&lists, "-23 hours").await;
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![2]);
    age_rotation(&lists, "-2 hours").await;
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![2, 1]);
}

#[tokio::test]
async fn a_new_watchlist_is_immediately_eligible_at_the_back_and_cools_after_first_turn() {
    let lists = lists().await;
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
async fn undo_and_routine_edits_preserve_cooldown_and_eligibility() {
    let lists = lists().await;
    seed_two_movie_lists(&lists).await;
    let receipt = rotate(&lists, 1, CardAction::Watched).await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![2]);
    assert_eq!(lists.undo_card(receipt).await.unwrap(), UndoOutcome::Restored);
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2]);

    lists
        .update_watchlist(WatchlistChanges {
            watchlist_id: 1,
            name: Some("Renamed".into()),
            description: FieldPatch::Keep,
            item_order_mode: None,
        })
        .await
        .unwrap();
    assert!(
        add_custom_item(
            &lists,
            &CustomItemAddition {
                watchlist_id: 1,
                title: ItemTitle::parse("Film E").unwrap(),
                kind: CustomItemKind::Movie,
                release_date: None,
                draft_id: None,
                insertion: None
            }
        )
        .await
        .success()
    );
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![1, 2]);

    assert_eq!(lists.skip_watchlist(1).await.unwrap(), SkipOutcome::Skipped);
    assert_eq!(lists.pause_watchlist(1).await.unwrap(), LifecycleOutcome::Updated);
    assert_eq!(lists.resume_watchlist(1).await.unwrap(), LifecycleOutcome::Updated);
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![2]);

    age_rotation(&lists, "-1 hour").await;
    let second_receipt = rotate(&lists, 1, CardAction::Skip).await;
    assert_eq!(lists.undo_card(second_receipt).await.unwrap(), UndoOutcome::Restored);
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![2]);
    age_rotation(&lists, "-23 hours").await;
    assert_eq!(eligible_ids(&lists, WEEKEND).await, vec![2, 1]);
}

#[tokio::test]
async fn undo_of_a_first_turn_on_a_new_watchlist_restores_immediate_eligibility() {
    let lists = lists().await;
    seed_two_movie_lists(&lists).await;
    let fresh = create_movie_list(&lists, 30).await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2, fresh]);
    let receipt = rotate(&lists, fresh, CardAction::Watched).await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2]);
    assert_eq!(lists.undo_card(receipt).await.unwrap(), UndoOutcome::Restored);
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2, fresh]);
}

#[tokio::test]
async fn newly_created_watchlists_on_an_empty_database_appear_immediately_in_creation_order() {
    let lists = Watchlists(empty_memory_db().await);
    let first = create_movie_list(&lists, 10).await;
    let second = create_movie_list(&lists, 20).await;
    let third = create_movie_list(&lists, 30).await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![first, second, third]);
    assert_eq!(lists.skip_watchlist(first).await.unwrap(), SkipOutcome::Skipped);
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![second, third]);
}

#[tokio::test]
async fn a_watched_mixed_list_is_hidden_from_every_automatic_lineup() {
    let lists = lists().await;
    seed_two_movie_lists(&lists).await;
    insert_watchlist(&lists, 3, "Mixed", Some("2024-01-01 00:00:00"), None).await;
    insert_item(&lists, 30, 3, "movie", "Mixed Film", false).await;
    insert_item(&lists, 31, 3, "episode", "Mixed Episode", false).await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![3, 1, 2]);
    rotate(&lists, 3, CardAction::Watched).await;
    assert_eq!(eligible_ids(&lists, MOVIES).await, vec![1, 2]);
    assert!(eligible_ids(&lists, TELEVISION).await.is_empty());
    age_rotation(&lists, "-25 hours").await;
    assert_eq!(eligible_ids(&lists, TELEVISION).await, vec![3]);
}
