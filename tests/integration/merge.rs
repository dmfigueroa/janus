use crate::common;

use common::Fixture;
use janus_v2::{
    LineupReference, MergeInput, MergeInputTarget, MergeOutcome, MergeRejectionCode, MergeRequest,
    SkipOutcome, SystemLineupKey, Watchlists, read_lineup,
};
use sea_orm::{ConnectionTrait, DbBackend, QueryResult, Statement, Value};

async fn open(fixture: &Fixture) -> Watchlists {
    Watchlists(janus_v2::open_database(&fixture.0).await.unwrap())
}

async fn query(lists: &Watchlists, sql: &str, values: Vec<Value>) -> Vec<QueryResult> {
    lists
        .0
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            sql,
            values,
        ))
        .await
        .unwrap()
}

async fn one(lists: &Watchlists, sql: &str, values: Vec<Value>) -> QueryResult {
    query(lists, sql, values).await.into_iter().next().unwrap()
}

fn integer(row: &QueryResult, column: &str) -> i64 {
    row.try_get("", column).unwrap()
}

fn text(row: &QueryResult, column: &str) -> Option<String> {
    row.try_get("", column).unwrap()
}

async fn snapshot(lists: &Watchlists) -> String {
    let row = one(
        lists,
        "SELECT \
           (SELECT json_group_array(json_object(\
              'id', id, 'name', name, 'description', description, \
              'item_order_mode', item_order_mode, 'created_at', created_at, \
              'updated_at', updated_at, 'last_watched_at', last_watched_at, \
              'last_item_added_at', last_item_added_at, 'paused_at', paused_at)) \
            FROM (SELECT * FROM watchlists ORDER BY id)) AS watchlists, \
           (SELECT json_group_array(json_object(\
              'id', id, 'watchlist_id', watchlist_id, 'tmdb_id', tmdb_id, 'title', title, \
              'media_type', media_type, 'is_watched', is_watched, 'custom_rank', custom_rank, \
              'added_at', added_at, 'authors', authors, 'release_date', release_date)) \
            FROM (SELECT * FROM watchlist_items ORDER BY id)) AS items, \
           (SELECT json_group_array(json_object(\
              'lineup_id', lineup_id, 'watchlist_id', watchlist_id)) \
            FROM (SELECT * FROM lineup_watchlists ORDER BY lineup_id, watchlist_id)) AS memberships",
        vec![],
    )
    .await;
    format!(
        "{}\n{}\n{}",
        text(&row, "watchlists").unwrap_or_default(),
        text(&row, "items").unwrap_or_default(),
        text(&row, "memberships").unwrap_or_default()
    )
}

async fn assert_foreign_keys(lists: &Watchlists) {
    assert!(
        query(lists, "PRAGMA foreign_key_check", vec![])
            .await
            .is_empty()
    );
}

async fn insert_watchlist(
    lists: &Watchlists,
    name: &str,
    mode: &str,
    paused_at: Option<&str>,
    last_watched_at: Option<&str>,
) -> i64 {
    integer(
        &one(
            lists,
            "INSERT INTO watchlists (name, item_order_mode, paused_at, last_watched_at) \
             VALUES (?, ?, ?, ?) RETURNING id",
            vec![
                name.into(),
                mode.into(),
                paused_at.map(str::to_owned).into(),
                last_watched_at.map(str::to_owned).into(),
            ],
        )
        .await,
        "id",
    )
}

struct Seed<'a> {
    tmdb_id: &'a str,
    media_type: &'a str,
    title: &'a str,
    release_date: Option<&'a str>,
    custom_rank: Option<i64>,
    is_watched: i64,
    authors: Option<&'a str>,
    added_at: &'a str,
}

impl<'a> Seed<'a> {
    fn new(tmdb_id: &'a str, media_type: &'a str, title: &'a str, added_at: &'a str) -> Self {
        Self {
            tmdb_id,
            media_type,
            title,
            release_date: None,
            custom_rank: None,
            is_watched: 0,
            authors: None,
            added_at,
        }
    }

    fn release(mut self, release_date: Option<&'a str>) -> Self {
        self.release_date = release_date;
        self
    }

    fn rank(mut self, custom_rank: Option<i64>) -> Self {
        self.custom_rank = custom_rank;
        self
    }

    fn watched(mut self, is_watched: i64) -> Self {
        self.is_watched = is_watched;
        self
    }

    fn authors(mut self, authors: Option<&'a str>) -> Self {
        self.authors = authors;
        self
    }
}

async fn insert_item(lists: &Watchlists, watchlist_id: i64, seed: Seed<'_>) -> i64 {
    integer(
        &one(
            lists,
            "INSERT INTO watchlist_items (\
                watchlist_id, tmdb_id, media_type, title, release_date, custom_rank, \
                is_watched, authors, added_at\
             ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
            vec![
                watchlist_id.into(),
                seed.tmdb_id.into(),
                seed.media_type.into(),
                seed.title.into(),
                seed.release_date.map(str::to_owned).into(),
                seed.custom_rank.into(),
                seed.is_watched.into(),
                seed.authors.map(str::to_owned).into(),
                seed.added_at.into(),
            ],
        )
        .await,
        "id",
    )
}

async fn merge(
    lists: &Watchlists,
    source_watchlist_ids: Vec<i64>,
    target: MergeInputTarget,
) -> MergeOutcome {
    let request = MergeRequest::try_from(MergeInput {
        source_watchlist_ids,
        target,
    })
    .unwrap();
    lists.merge(request).await.unwrap()
}

fn merged_id(outcome: MergeOutcome) -> (i64, Vec<i64>) {
    match outcome {
        MergeOutcome::Merged {
            target_id,
            deleted_source_ids,
        } => (target_id, deleted_source_ids),
        MergeOutcome::Rejected(rejection) => panic!("{}", rejection.message),
    }
}

async fn watchlist_row(lists: &Watchlists, id: i64) -> QueryResult {
    one(
        lists,
        "SELECT * FROM watchlists WHERE id = ?",
        vec![id.into()],
    )
    .await
}

async fn item_rows(lists: &Watchlists, watchlist_id: i64) -> Vec<QueryResult> {
    query(
        lists,
        "SELECT * FROM watchlist_items WHERE watchlist_id = ? \
         ORDER BY custom_rank IS NULL, custom_rank, tmdb_id",
        vec![watchlist_id.into()],
    )
    .await
}

#[tokio::test]
async fn validation_and_missing_watchlists_write_nothing() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let before = snapshot(&lists).await;
    let empty = MergeRequest::try_from(MergeInput {
        source_watchlist_ids: vec![],
        target: MergeInputTarget::New("Should Not Exist".into()),
    });
    assert_eq!(empty.unwrap_err().code, MergeRejectionCode::ValidationError);
    assert_eq!(empty_message(&lists).await, None);
    let blank = MergeRequest::try_from(MergeInput {
        source_watchlist_ids: vec![41],
        target: MergeInputTarget::New("   ".into()),
    });
    assert_eq!(blank.unwrap_err().message, "Name is required");
    let negative = MergeRequest::try_from(MergeInput {
        source_watchlist_ids: vec![0, 41],
        target: MergeInputTarget::Existing(41),
    });
    assert_eq!(
        negative.unwrap_err().message,
        "Number must be greater than 0"
    );
    let missing = merge(
        &lists,
        vec![41, 9_999_999],
        MergeInputTarget::New("Must Not Exist".into()),
    )
    .await;
    assert_eq!(
        missing,
        MergeOutcome::Rejected(janus_v2::MergeRejection {
            code: MergeRejectionCode::NotFound,
            message: janus_v2::MergeRejection::NOT_FOUND_MESSAGE.to_owned(),
        })
    );
    assert_eq!(snapshot(&lists).await, before);
    assert_foreign_keys(&lists).await;
}

async fn empty_message(lists: &Watchlists) -> Option<String> {
    query(
        lists,
        "SELECT name FROM watchlists WHERE name = 'Should Not Exist'",
        vec![],
    )
    .await
    .into_iter()
    .next()
    .and_then(|row| text(&row, "name"))
}

#[tokio::test]
async fn release_merge_keeps_target_rows_and_ors_watched_state() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let target = insert_watchlist(
        &lists,
        "Paused target",
        "release",
        Some("2001-01-01 00:00:00"),
        Some("2000-01-01 00:00:00.000"),
    )
    .await;
    let source = insert_watchlist(&lists, "Source", "release", None, None).await;
    let untouched = insert_watchlist(&lists, "Untouched", "release", None, None).await;
    let kept = insert_item(
        &lists,
        target,
        Seed::new("shared", "movie", "Shared", "2020-01-01 00:00:00")
            .release(Some("2024-01-01"))
            .rank(None)
            .watched(0)
            .authors(Some("[\"Ada\"]")),
    )
    .await;
    insert_item(
        &lists,
        source,
        Seed::new("shared", "movie", "Source title", "2021-01-01 00:00:00")
            .release(Some("2024-01-01"))
            .rank(None)
            .watched(1)
            .authors(Some("[\"Grace\"]")),
    )
    .await;
    insert_item(
        &lists,
        source,
        Seed::new("source-only", "movie", "Source Only", "2021-02-02 00:00:00")
            .release(Some("2024-02-01"))
            .rank(None)
            .watched(0)
            .authors(None),
    )
    .await;
    insert_item(
        &lists,
        source,
        Seed::new("shared", "episode", "Episode", "2021-03-03 00:00:00")
            .release(None)
            .rank(None)
            .watched(0)
            .authors(None),
    )
    .await;
    insert_item(
        &lists,
        untouched,
        Seed::new("untouched", "movie", "Untouched", "2022-01-01 00:00:00")
            .release(None)
            .rank(None)
            .watched(0)
            .authors(None),
    )
    .await;

    let (target_id, deleted) = merged_id(
        merge(
            &lists,
            vec![target, source, source],
            MergeInputTarget::Existing(target),
        )
        .await,
    );
    assert_eq!(target_id, target);
    assert_eq!(deleted, vec![source]);
    let header = watchlist_row(&lists, target).await;
    assert_eq!(
        text(&header, "paused_at").as_deref(),
        Some("2001-01-01 00:00:00")
    );
    assert_eq!(
        text(&header, "last_watched_at").as_deref(),
        Some("2000-01-01 00:00:00.000")
    );
    assert!(text(&header, "last_item_added_at").is_some());
    assert!(text(&header, "updated_at").is_some());
    let items = item_rows(&lists, target).await;
    assert_eq!(items.len(), 3);
    let shared = items
        .iter()
        .find(|row| {
            text(row, "tmdb_id").as_deref() == Some("shared")
                && text(row, "media_type").as_deref() == Some("movie")
        })
        .unwrap();
    assert_eq!(integer(shared, "id"), kept);
    assert_eq!(integer(shared, "is_watched"), 1);
    assert_eq!(text(shared, "title").as_deref(), Some("Shared"));
    assert_eq!(text(shared, "authors").as_deref(), Some("[\"Ada\"]"));
    assert_eq!(
        text(shared, "added_at").as_deref(),
        Some("2020-01-01 00:00:00")
    );
    assert!(
        items
            .iter()
            .any(|row| text(row, "tmdb_id").as_deref() == Some("source-only"))
    );
    assert!(
        items
            .iter()
            .any(|row| text(row, "media_type").as_deref() == Some("episode"))
    );
    assert!(
        query(
            &lists,
            "SELECT id FROM watchlists WHERE id = ?",
            vec![source.into()]
        )
        .await
        .is_empty()
    );
    assert_eq!(item_rows(&lists, untouched).await.len(), 1);
    assert_foreign_keys(&lists).await;
}

#[tokio::test]
async fn custom_merge_orders_participants_and_dedupes() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let target = insert_watchlist(
        &lists,
        "Custom target",
        "custom",
        Some("2002-02-02 00:00:00"),
        Some("2000-02-02 00:00:00.000"),
    )
    .await;
    let release = insert_watchlist(&lists, "Release source", "release", None, None).await;
    let custom = insert_watchlist(&lists, "Custom source", "custom", None, None).await;
    insert_item(
        &lists,
        target,
        Seed::new("beta", "movie", "Beta", "2020-01-01 00:00:00")
            .release(Some("2024-05-01"))
            .rank(Some(1))
            .watched(0)
            .authors(None),
    )
    .await;
    insert_item(
        &lists,
        target,
        Seed::new("alpha", "movie", "Alpha", "2020-01-02 00:00:00")
            .release(Some("2024-01-01"))
            .rank(Some(2))
            .watched(0)
            .authors(None),
    )
    .await;
    insert_item(
        &lists,
        release,
        Seed::new("early", "movie", "Early", "2020-03-01 00:00:00")
            .release(Some("2024-02-01"))
            .rank(None)
            .watched(0)
            .authors(None),
    )
    .await;
    insert_item(
        &lists,
        release,
        Seed::new("gamma", "movie", "Gamma", "2020-03-02 00:00:00")
            .release(Some("2024-06-01"))
            .rank(None)
            .watched(0)
            .authors(None),
    )
    .await;
    insert_item(
        &lists,
        custom,
        Seed::new("delta", "movie", "Delta", "2020-04-01 00:00:00")
            .release(None)
            .rank(Some(1))
            .watched(0)
            .authors(Some("[\"Lin\"]")),
    )
    .await;
    insert_item(
        &lists,
        custom,
        Seed::new("gamma", "movie", "Gamma later", "2020-04-02 00:00:00")
            .release(None)
            .rank(Some(2))
            .watched(1)
            .authors(None),
    )
    .await;

    let (target_id, deleted) = merged_id(
        merge(
            &lists,
            vec![release, custom],
            MergeInputTarget::Existing(target),
        )
        .await,
    );
    assert_eq!(target_id, target);
    assert_eq!(deleted, vec![release, custom]);
    let header = watchlist_row(&lists, target).await;
    assert_eq!(text(&header, "item_order_mode").as_deref(), Some("custom"));
    assert_eq!(
        text(&header, "paused_at").as_deref(),
        Some("2002-02-02 00:00:00")
    );
    assert_eq!(
        text(&header, "last_watched_at").as_deref(),
        Some("2000-02-02 00:00:00.000")
    );
    let titles: Vec<_> = item_rows(&lists, target)
        .await
        .iter()
        .map(|row| {
            (
                text(row, "tmdb_id").unwrap(),
                integer(row, "custom_rank"),
                integer(row, "is_watched"),
                text(row, "title").unwrap(),
            )
        })
        .collect();
    assert_eq!(
        titles,
        vec![
            ("beta".into(), 1, 0, "Beta".into()),
            ("alpha".into(), 2, 0, "Alpha".into()),
            ("early".into(), 3, 0, "Early".into()),
            ("gamma".into(), 4, 1, "Gamma".into()),
            ("delta".into(), 5, 0, "Delta".into()),
        ]
    );
    assert_foreign_keys(&lists).await;
}

#[tokio::test]
async fn target_position_in_the_source_list_is_kept() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let target = insert_watchlist(&lists, "Middle", "custom", None, None).await;
    let first = insert_watchlist(&lists, "First", "release", None, None).await;
    insert_item(
        &lists,
        first,
        Seed::new("first", "movie", "First item", "2020-01-01 00:00:00")
            .release(Some("2024-01-01"))
            .rank(None)
            .watched(0)
            .authors(None),
    )
    .await;
    insert_item(
        &lists,
        target,
        Seed::new("target", "movie", "Target item", "2020-02-01 00:00:00")
            .release(None)
            .rank(Some(1))
            .watched(0)
            .authors(None),
    )
    .await;
    let (target_id, deleted) = merged_id(
        merge(
            &lists,
            vec![first, target, first],
            MergeInputTarget::Existing(target),
        )
        .await,
    );
    assert_eq!(target_id, target);
    assert_eq!(deleted, vec![first]);
    let titles: Vec<_> = item_rows(&lists, target)
        .await
        .iter()
        .map(|row| text(row, "tmdb_id").unwrap())
        .collect();
    assert_eq!(titles, vec!["first".to_owned(), "target".to_owned()]);
}

#[tokio::test]
async fn new_target_uses_creation_lifecycle_and_release_order() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let first = insert_watchlist(&lists, "First Source", "release", None, None).await;
    let second = insert_watchlist(&lists, "Second Source", "release", None, None).await;
    insert_item(
        &lists,
        first,
        Seed::new("march", "movie", "March", "2020-01-01 00:00:00")
            .release(Some("2024-03-01"))
            .rank(None)
            .watched(0)
            .authors(None),
    )
    .await;
    insert_item(
        &lists,
        second,
        Seed::new("january", "movie", "January", "2020-02-01 00:00:00")
            .release(Some("2024-01-01"))
            .rank(None)
            .watched(0)
            .authors(None),
    )
    .await;
    let (target_id, deleted) = merged_id(
        merge(
            &lists,
            vec![first, second],
            MergeInputTarget::New("  Merged Queue  ".into()),
        )
        .await,
    );
    assert_eq!(deleted, vec![first, second]);
    let header = watchlist_row(&lists, target_id).await;
    assert_eq!(text(&header, "name").as_deref(), Some("Merged Queue"));
    assert_eq!(
        text(&header, "description").as_deref(),
        Some("Merged watchlist")
    );
    assert_eq!(text(&header, "item_order_mode").as_deref(), Some("release"));
    assert_eq!(text(&header, "paused_at"), None);
    let watched = text(&header, "last_watched_at").unwrap();
    assert!(watched.contains('.'), "{watched}");
    assert!(text(&header, "last_item_added_at").is_some());
    let created = lists
        .create_watchlist(janus_v2::dialog::NewWatchlist {
            name: "Ordinary".into(),
            description: None,
            item_order_mode: None,
        })
        .await
        .unwrap();
    assert_eq!(created.paused_at, None);
    assert_eq!(created.item_order_mode, janus_v2::ItemOrderMode::Release);
    assert!(created.last_watched_at.as_deref().unwrap() > watched.as_str());
    let titles: Vec<_> = item_rows(&lists, target_id)
        .await
        .iter()
        .map(|row| text(row, "title").unwrap())
        .collect();
    assert_eq!(titles, vec!["January".to_owned(), "March".to_owned()]);
    assert_foreign_keys(&lists).await;
}

#[tokio::test]
async fn empty_release_merge_does_not_stamp_last_item_added() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let target = insert_watchlist(&lists, "Empty target", "release", None, None).await;
    let source = insert_watchlist(&lists, "Empty source", "release", None, None).await;
    merge(&lists, vec![source], MergeInputTarget::Existing(target)).await;
    let header = watchlist_row(&lists, target).await;
    assert_eq!(text(&header, "last_item_added_at"), None);
    assert_eq!(text(&header, "updated_at"), None);
}

#[tokio::test]
async fn lineup_memberships_move_to_the_target() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let first = insert_watchlist(&lists, "First", "release", None, None).await;
    let second = insert_watchlist(&lists, "Second", "release", None, None).await;
    let lineup_one = integer(
        &one(
            &lists,
            "INSERT INTO lineups (kind, name, enabled, rank) VALUES ('custom', 'One', 1, 80) RETURNING id",
            vec![],
        )
        .await,
        "id",
    );
    let lineup_two = integer(
        &one(
            &lists,
            "INSERT INTO lineups (kind, name, enabled, rank) VALUES ('custom', 'Two', 1, 81) RETURNING id",
            vec![],
        )
        .await,
        "id",
    );
    lists
        .0
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "INSERT INTO lineup_watchlists (lineup_id, watchlist_id) VALUES (?, ?), (?, ?)",
            vec![
                lineup_one.into(),
                first.into(),
                lineup_two.into(),
                second.into(),
            ],
        ))
        .await
        .unwrap();
    let (target_id, _) =
        merged_id(merge(&lists, vec![second], MergeInputTarget::Existing(first)).await);
    let memberships = query(
        &lists,
        "SELECT lineup_id FROM lineup_watchlists WHERE watchlist_id = ? ORDER BY lineup_id",
        vec![target_id.into()],
    )
    .await;
    let lineup_ids: Vec<_> = memberships
        .iter()
        .map(|row| integer(row, "lineup_id"))
        .collect();
    assert_eq!(lineup_ids, vec![lineup_one, lineup_two]);
    assert_foreign_keys(&lists).await;
}

#[tokio::test]
async fn deletion_failure_rolls_the_merge_back() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let target = insert_watchlist(&lists, "Rollback target", "release", None, None).await;
    let source = insert_watchlist(&lists, "Rollback source", "release", None, None).await;
    insert_item(
        &lists,
        source,
        Seed::new("rollback", "movie", "Rollback", "2020-01-01 00:00:00")
            .release(None)
            .rank(None)
            .watched(0)
            .authors(None),
    )
    .await;
    lists
        .0
        .execute_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "CREATE TRIGGER prevent_merge_delete BEFORE DELETE ON watchlists \
             WHEN OLD.name = 'Rollback source' BEGIN \
             SELECT RAISE(ABORT, 'test deletion failure'); END",
            vec![],
        ))
        .await
        .unwrap();
    let before = snapshot(&lists).await;
    let error = {
        let request = MergeRequest::try_from(MergeInput {
            source_watchlist_ids: vec![source],
            target: MergeInputTarget::Existing(target),
        })
        .unwrap();
        lists.merge(request).await.unwrap_err()
    };
    assert!(
        error.to_string().contains("test deletion failure"),
        "{error}"
    );
    assert_eq!(snapshot(&lists).await, before);
    let created = {
        let request = MergeRequest::try_from(MergeInput {
            source_watchlist_ids: vec![source],
            target: MergeInputTarget::New("Rolled back name".into()),
        })
        .unwrap();
        lists.merge(request).await
    };
    assert!(created.is_err(), "{created:?}");
    assert_eq!(snapshot(&lists).await, before);
    assert_foreign_keys(&lists).await;
}

async fn movie_lineup_ids(lists: &Watchlists) -> Vec<i64> {
    read_lineup(lists, LineupReference::System(SystemLineupKey::Movie))
        .await
        .unwrap()
        .unwrap()
        .eligible_watchlists()
        .iter()
        .map(|summary| summary.watchlist.id)
        .collect()
}

async fn insert_movie_list(lists: &Watchlists, name: &str, tmdb_id: &str) -> i64 {
    let id = insert_watchlist(lists, name, "release", None, Some("2000-01-01 00:00:00")).await;
    insert_item(
        lists,
        id,
        Seed::new(tmdb_id, "movie", name, "2020-01-01 00:00:00"),
    )
    .await;
    id
}

#[tokio::test]
async fn a_new_merge_target_is_immediately_eligible_at_the_back_and_cools_after_turn() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let older = insert_movie_list(&lists, "Older", "older").await;
    let first = insert_movie_list(&lists, "First", "first").await;
    let second = insert_movie_list(&lists, "Second", "second").await;

    let (target_id, _) = merged_id(
        merge(
            &lists,
            vec![first, second],
            MergeInputTarget::New("Merged".into()),
        )
        .await,
    );

    let header = watchlist_row(&lists, target_id).await;
    assert_eq!(
        text(&header, "rotation_entry_position"),
        text(&header, "last_watched_at")
    );
    assert_eq!(movie_lineup_ids(&lists).await, vec![older, target_id]);

    assert_eq!(
        lists.skip_watchlist(target_id).await.unwrap(),
        SkipOutcome::Skipped
    );
    assert_eq!(movie_lineup_ids(&lists).await, vec![older]);

    let _ = query(
        &lists,
        "UPDATE watchlists \
         SET last_watched_at = strftime('%Y-%m-%d %H:%M:%f', last_watched_at, '-25 hours'), \
             rotation_entry_position = CASE \
                 WHEN rotation_entry_position IS NOT NULL \
                 THEN strftime('%Y-%m-%d %H:%M:%f', rotation_entry_position, '-25 hours') \
                 ELSE NULL \
             END",
        vec![],
    )
    .await;
    assert_eq!(movie_lineup_ids(&lists).await, vec![older, target_id]);
}

#[tokio::test]
async fn merging_into_a_cooling_watchlist_keeps_it_hidden() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let target = insert_movie_list(&lists, "Target", "target").await;
    let source = insert_movie_list(&lists, "Source", "source").await;
    assert_eq!(movie_lineup_ids(&lists).await, vec![target, source]);
    assert_eq!(
        lists.skip_watchlist(target).await.unwrap(),
        SkipOutcome::Skipped
    );

    merged_id(merge(&lists, vec![source], MergeInputTarget::Existing(target)).await);

    assert_eq!(movie_lineup_ids(&lists).await, Vec::<i64>::new());
}

#[tokio::test]
async fn merging_into_a_newly_created_eligible_watchlist_keeps_it_eligible() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let source = insert_movie_list(&lists, "Source", "source").await;
    let target = lists
        .create_watchlist(janus_v2::dialog::NewWatchlist {
            name: "Fresh Target".into(),
            description: None,
            item_order_mode: None,
        })
        .await
        .unwrap()
        .id;
    insert_item(
        &lists,
        target,
        Seed::new("target", "movie", "Target Film", "2020-01-01 00:00:00"),
    )
    .await;
    assert_eq!(movie_lineup_ids(&lists).await, vec![source, target]);

    merged_id(merge(&lists, vec![source], MergeInputTarget::Existing(target)).await);

    assert_eq!(movie_lineup_ids(&lists).await, vec![target]);
}
