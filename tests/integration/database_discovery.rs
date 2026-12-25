use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{
    HeldWrite, TempDb, body, mark_all_watched, mcp_session, result, rpc, seed_bulk_watchlists, seeded_memory_db,
};
use serde_json::json;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use tower::ServiceExt;

async fn mcp_read_session(label: &str) -> (axum::Router, String) {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let session = mcp_session(&app, label).await;
    let _ = rpc(&app, json!({"jsonrpc":"2.0","method":"notifications/initialized"}), Some(&session)).await;
    (app, session)
}

#[tokio::test]
async fn mcp_discovery_reads_cursors_and_search() {
    let (app, session) = mcp_read_session("discovery-reads").await;

    let first = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41,"pageSize":1}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let second = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41,"pageSize":1,"cursor":first["structuredContent"]["nextCursor"]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(second["structuredContent"]["items"][0]["id"], 101);
    assert_eq!(second["structuredContent"]["items"][0]["isWatched"], false);

    let coerced = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":"41.0","pageSize":1.0}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(coerced["structuredContent"]["items"][0]["id"], 102);
    for selector in [json!("0x29"), json!(["41"]), json!(41.0)] {
        let response = result(
            rpc(
                &app,
                json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":selector,"pageSize":1,"query":false,"ignored":123}}}),
                Some(&session),
            )
            .await,
        )
        .await;
        assert_eq!(response["structuredContent"]["items"][0]["id"], 102);
    }

    let cafe = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"search_watchlists","arguments":{"query":"CAFÉ"}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(cafe["structuredContent"]["watchlists"][0]["id"], 41);

    let greek = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"search_watchlists","arguments":{"query":"ος"}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(greek["structuredContent"]["watchlists"][0]["id"], 42);

    let titles = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41,"resultView":"titles"}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(titles["structuredContent"]["titles"][0]["matchingItemCount"], 2);
    assert_eq!(titles["structuredContent"]["titles"][0]["providerId"], "show-1");

    let find = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"find_watchlist_items","arguments":{"watchlistId":41,"query":"SHOW","resultView":"titles"}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(find["structuredContent"]["titles"][0]["matchingItemCount"], 2);

    let provider = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"find_watchlist_items","arguments":{"watchlistId":41,"provider":"tmdb","providerId":"ep-1","mediaType":"episode"}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(provider["structuredContent"]["items"][0]["id"], 101);
    assert!(provider["structuredContent"].get("watchlist").is_none());
    assert!(provider["structuredContent"].get("nextCursor").is_none());

    let parent_items = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"find_watchlist_items","arguments":{"watchlistId":41,"provider":"tmdb","providerId":"show-1","mediaType":"episode"}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        parent_items["structuredContent"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        vec![102, 101]
    );

    let parent_titles = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"find_watchlist_items","arguments":{"watchlistId":41,"provider":"tmdb","providerId":"show-1","mediaType":"episode","resultView":"titles"}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        parent_titles["structuredContent"]["titles"],
        json!([{
            "provider": "tmdb",
            "providerId": "show-1",
            "mediaType": "episode",
            "title": "A Show",
            "matchingItemCount": 2
        }])
    );

    let missing = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"find_watchlist_items","arguments":{"watchlistId":999,"watchlistItemId":101}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(missing["structuredContent"]["items"], json!([]));
    assert!(missing.get("isError").is_none());
}

#[tokio::test]
async fn mcp_discovery_rejects_invalid_cursors_and_arguments() {
    let (app, session) = mcp_read_session("discovery-invalid").await;

    let first = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41,"pageSize":1}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let bad_cursor = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41,"pageSize":2,"cursor":first["structuredContent"]["nextCursor"]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(bad_cursor["isError"], true);

    for (name, arguments) in [
        ("get_watchlist", json!({"watchlistId":41,"resultView":"titles","pageSize":1})),
        ("find_watchlist_items", json!({"watchlistId":41,"query":"show","pageSize":1})),
    ] {
        let response = result(
            rpc(
                &app,
                json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":name,"arguments":arguments}}),
                Some(&session),
            )
            .await,
        )
        .await;
        let cursor = &response["structuredContent"]["nextCursor"];
        assert!(cursor.is_string(), "{response}");
        let crossed = result(
            rpc(
                &app,
                json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41,"pageSize":1,"cursor":cursor}}}),
                Some(&session),
            )
            .await,
        )
        .await;
        assert_eq!(crossed["isError"], true, "{crossed}");
    }

    for (name, arguments) in [
        ("find_watchlist_items", json!({"watchlistId":41,"watchlistItemId":101,"pageSize":1})),
        ("list_watchlists", json!({"order":123})),
        ("get_watchlist", json!({"watchlistId":41,"resultView":123})),
        ("find_watchlist_items", json!({"watchlistId":999999,"watchlistItemId":-1})),
    ] {
        let response = result(
            rpc(
                &app,
                json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":name,"arguments":arguments}}),
                Some(&session),
            )
            .await,
        )
        .await;
        assert_eq!(response["isError"], true, "{response}");
    }
}

#[tokio::test]
async fn mcp_session_lifecycle_and_public_host_headers() {
    let database = seeded_memory_db().await;
    let app = janus_v2::database_router(database);
    let host = "janus.dmfigueroa.com";

    let unknown = rpc(&app, json!({"jsonrpc":"2.0","id":10,"method":"tools/list"}), Some("missing-session")).await;
    assert_eq!(unknown.status(), StatusCode::NOT_FOUND);

    let initialized = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("host", host)
                .body(Body::from(
                    json!({
                        "jsonrpc": "2.0",
                        "id": 1,
                        "method": "initialize",
                        "params": {
                            "protocolVersion": "2025-03-26",
                            "capabilities": {},
                            "clientInfo": {"name": "chatgpt-probe", "version": "1"}
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(initialized.status(), StatusCode::OK);
    let session = initialized.headers()["mcp-session-id"].to_str().unwrap().to_owned();
    assert_eq!(result(initialized).await["serverInfo"]["name"], "janus");

    let notified = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mcp")
                .header("content-type", "application/json")
                .header("accept", "application/json, text/event-stream")
                .header("host", host)
                .header("mcp-session-id", &session)
                .body(Body::from(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(notified.status(), StatusCode::ACCEPTED);

    let tools = result(
        app.clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/mcp")
                    .header("content-type", "application/json")
                    .header("accept", "application/json, text/event-stream")
                    .header("host", host)
                    .header("mcp-session-id", &session)
                    .body(Body::from(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(tools["tools"].as_array().unwrap().iter().any(|tool| tool["name"] == "list_watchlists"));

    let probe_get = app
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/mcp")
                .header("accept", "text/event-stream")
                .header("host", host)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(probe_get.status(), StatusCode::BAD_REQUEST);

    let terminated = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/mcp")
                .header("host", host)
                .header("mcp-session-id", &session)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(terminated.status(), StatusCode::OK);
    assert_eq!(
        rpc(&app, json!({"jsonrpc":"2.0","id":11,"method":"tools/list"}), Some(&session)).await.status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn mcp_discovery_reports_database_failures_without_internal_details() {
    let database = seeded_memory_db().await;
    let app = janus_v2::database_router(database.clone());
    let session = mcp_session(&app, "failure-test").await;
    database.close().await.unwrap();
    for (id, name, arguments, message) in [
        (2, "list_watchlists", json!({}), "Unable to load watchlists."),
        (3, "search_watchlists", json!({"query":"cafe"}), "Unable to load watchlists."),
        (4, "get_watchlist", json!({"watchlistId":41}), "Unable to load watchlist."),
        (5, "find_watchlist_items", json!({"watchlistId":41,"query":"show"}), "Unable to load watchlist."),
    ] {
        let response = result(
            rpc(
                &app,
                json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}}),
                Some(&session),
            )
            .await,
        )
        .await;
        assert_eq!(response["isError"], true, "{response}");
        assert_eq!(response["content"][0]["text"], message, "{response}");
    }
}

#[tokio::test]
async fn feature_discovery_queries_cursors_and_validation() {
    use janus_v2::{
        DiscoveryError, DiscoveryOperation as Operation, FindDiscoveryRequest as FindRequest,
        GetDiscoveryRequest as GetRequest, ItemResults, SummaryDiscoveryRequest as Request, Watchlists,
    };
    let lists = Watchlists(seeded_memory_db().await);

    let page = lists.summaries(Operation::List, Request { page_size: Some(1), ..Default::default() }).await.unwrap();
    assert_eq!(page.watchlists[0].watchlist.id, 42);
    let cursor = page.next_cursor.unwrap();
    assert!(matches!(
        lists
            .summaries(
                Operation::Search,
                Request { query: Some("Café".into()), cursor: Some(cursor), ..Default::default() }
            )
            .await,
        Err(DiscoveryError::InvalidInput(_))
    ));
    assert!(matches!(
        lists.summaries(Operation::List, Request { order: Some("sideways".into()), ..Default::default() }).await,
        Err(DiscoveryError::InvalidInput(_))
    ));

    let searched = lists
        .summaries(Operation::Search, Request { query: Some("CAFE\u{301}".into()), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(searched.watchlists[0].watchlist.id, 41);

    let titles = lists
        .get_page(GetRequest {
            watchlist_id: Some(41),
            result_view: Some("titles".into()),
            page_size: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    let ItemResults::Titles(grouped) = titles.results() else {
        panic!("expected grouped titles");
    };
    assert_eq!(grouped[0].matching_item_count, 2);
    assert_eq!(grouped[0].provider_id, "show-1");
    let title_cursor = titles.next_cursor().cloned().unwrap();
    assert!(matches!(
        lists
            .get_page(GetRequest {
                watchlist_id: Some(41),
                page_size: Some(1),
                cursor: Some(title_cursor),
                ..Default::default()
            })
            .await,
        Err(DiscoveryError::InvalidInput(_))
    ));

    let exact = lists
        .find_page(FindRequest { watchlist_id: Some(41), watchlist_item_id: Some(101), ..Default::default() })
        .await
        .unwrap();
    let ItemResults::Items(items) = exact.results() else {
        panic!("expected selected items");
    };
    assert_eq!(items[0].id, 101);
    assert!(exact.watchlist().is_none());
    assert!(exact.next_cursor().is_none());

    let provider = lists
        .find_page(FindRequest {
            watchlist_id: Some(41),
            provider: Some("tmdb".into()),
            provider_id: Some("ep-1".into()),
            media_type: Some("episode".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    let ItemResults::Items(provider_items) = provider.results() else {
        panic!("expected provider-selected items");
    };
    assert_eq!(provider_items.iter().map(|item| item.id).collect::<Vec<_>>(), vec![101]);

    let missing = lists
        .find_page(FindRequest { watchlist_id: Some(999), watchlist_item_id: Some(101), ..Default::default() })
        .await
        .unwrap();
    assert!(missing.watchlist().is_none());
    assert!(matches!(missing.results(), ItemResults::Items(items) if items.is_empty()));

    assert!(matches!(
        lists
            .find_page(FindRequest { watchlist_id: Some(999), query: Some("show".into()), ..Default::default() })
            .await,
        Err(DiscoveryError::InvalidInput(_))
    ));
    assert!(matches!(
        lists
            .find_page(FindRequest {
                watchlist_id: Some(999),
                watchlist_item_id: Some(101),
                page_size: Some(1),
                ..Default::default()
            })
            .await,
        Err(DiscoveryError::InvalidInput(_))
    ));
}

#[tokio::test]
async fn typed_reads_decode_stored_values_and_preserve_order_token_semantics() {
    use janus_v2::{GetDiscoveryRequest as GetRequest, ItemOrderMode, ItemResults, Watchlists};
    let lists = Watchlists(seeded_memory_db().await);
    let detail = lists.detail(41).await.unwrap().unwrap();
    let record = &detail.watchlist.watchlist;
    assert_eq!(record.name, "Café 東京 <collection>");
    assert_eq!(record.description.as_deref(), Some("Existing collection"));
    assert_eq!(record.item_order_mode, ItemOrderMode::Custom);
    assert_eq!(record.created_at, "2020-01-01 12:30:00");
    assert_eq!(record.updated_at.as_deref(), Some("2020-01-01T12:30:00.000Z"));
    assert!(record.paused_at.is_none());
    assert_eq!(detail.items.iter().map(|item| item.id).collect::<Vec<_>>(), vec![102, 101, 103]);
    assert_eq!(detail.items[0].custom_rank, Some(1));
    assert_eq!(detail.items[1].custom_rank, Some(2));
    assert_eq!(detail.items[2].custom_rank, None);
    assert!(detail.items[0].is_watched);
    assert!(!detail.items[1].is_watched);
    assert_eq!(detail.items[1].parent_title.as_deref(), Some("A Show"));
    assert_eq!(detail.items[2].parent_title, None);
    assert_eq!(detail.items[2].authors, Some(Vec::new().into()));
    assert_eq!(detail.items[1].authors.as_deref(), Some(&["Écrivain".to_owned(), "著者".to_owned()][..]));
    let stats = &detail.watchlist.stats;
    assert_eq!(stats.total_items, 3);
    assert_eq!(stats.watched_items, 1);
    assert_eq!(stats.progress, 33);
    assert_eq!(stats.next_unwatched.as_ref().unwrap().id, 101);
    assert_eq!(
        stats.next_unwatched.as_ref().unwrap().authors.as_deref(),
        Some(&["Écrivain".to_owned(), "著者".to_owned()][..])
    );
    assert_eq!(stats.cover_image, None);
    assert_eq!(stats.cover_media_type, Some(janus_v2::MediaType::Episode));
    assert_eq!(detail.order_token, "sha256:ce9b1d84c7ca0623380b8e2cb789f812334604e53245204fd25c9214d3fd1a7b");

    let read = lists.get_page(GetRequest { watchlist_id: Some(41), ..Default::default() }).await.unwrap();
    let ItemResults::Items(items) = read.results() else {
        panic!("expected typed items");
    };
    assert_eq!(items.iter().map(|item| item.id).collect::<Vec<_>>(), vec![102, 101, 103]);
    assert_eq!(items[1].source, "tmdb");
    assert_eq!(items[1].tmdb_id, "ep-1");
    assert_eq!(items[1].parent_id.as_deref(), Some("show-1"));
    assert_eq!(read.order_token().map(String::as_str), Some(detail.order_token.as_str()));
    assert!(read.next_cursor().is_none());

    let completed_db = seeded_memory_db().await;
    mark_all_watched(&completed_db, 41).await;
    let completed = Watchlists(completed_db).detail(41).await.unwrap().unwrap().watchlist.stats;
    assert_eq!(completed.progress, 100);
    assert!(completed.next_unwatched.is_none());
    assert_eq!(completed.cover_image.as_deref(), Some("/poster.jpg"));
    assert_eq!(completed.cover_media_type, Some(janus_v2::MediaType::Episode));
}

const HOME_SUMMARY_STATEMENT_BUDGET: usize = 4;

struct StatementCounter(Arc<AtomicUsize>);

impl StatementCounter {
    fn new() -> Self {
        Self(Arc::new(AtomicUsize::new(0)))
    }

    fn install(&self, database: &mut sea_orm::DatabaseConnection) {
        let statements = Arc::clone(&self.0);
        database.set_metric_callback(move |_| {
            statements.fetch_add(1, Ordering::Relaxed);
        });
    }

    fn count(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }
}

async fn counted_home_summaries(mut database: sea_orm::DatabaseConnection) -> (usize, Vec<janus_v2::WatchlistSummary>) {
    let counter = StatementCounter::new();
    counter.install(&mut database);
    let summaries = janus_v2::Watchlists(database).all_summaries().await.unwrap();
    (counter.count(), summaries)
}

#[tokio::test]
async fn home_summary_statement_budget_stays_constant() {
    let (two_watchlists, _) = counted_home_summaries(seeded_memory_db().await).await;
    assert!(
        two_watchlists <= HOME_SUMMARY_STATEMENT_BUDGET,
        "home summary read used {two_watchlists} statements, budget is {HOME_SUMMARY_STATEMENT_BUDGET}"
    );

    let completed_db = seeded_memory_db().await;
    mark_all_watched(&completed_db, 41).await;
    let (completed_watchlists, completed) = counted_home_summaries(completed_db).await;
    assert_eq!(completed_watchlists, two_watchlists, "completing a watchlist must not change statement count");
    let completed_list = completed.iter().find(|summary| summary.watchlist.id == 41).unwrap();
    assert_eq!(completed_list.stats.progress, 100);
    assert!(completed_list.stats.next_unwatched.is_none());

    let bulk = seeded_memory_db().await;
    seed_bulk_watchlists(&bulk, 30).await;
    let (bulk_watchlists, bulk_summaries) = counted_home_summaries(bulk).await;
    assert_eq!(bulk_summaries.len(), 32);
    assert!(bulk_summaries.iter().any(|summary| summary.stats.total_items == 0));
    assert!(
        bulk_summaries.iter().any(|summary| {
            summary.stats.total_items > summary.stats.watched_items && summary.stats.watched_items > 0
        })
    );
    assert!(
        bulk_summaries.iter().any(|summary| {
            summary.stats.total_items > 0 && summary.stats.total_items == summary.stats.watched_items
        })
    );
    assert_eq!(
        bulk_watchlists, two_watchlists,
        "the home summary read must not issue more statements as watchlists are added"
    );
}

#[tokio::test]
async fn summary_discovery_hydrates_only_the_selected_page() {
    use janus_v2::{DiscoveryOperation as Operation, SummaryDiscoveryRequest as Request, Watchlists};
    let lists = Watchlists(seeded_memory_db().await);
    let expected = lists.all_summaries().await.unwrap();
    let full_page = lists.summaries(Operation::List, Request::default()).await.unwrap();
    assert_eq!(full_page.watchlists.len(), expected.len());
    for summary in &full_page.watchlists {
        let matches = expected.iter().find(|candidate| candidate.watchlist.id == summary.watchlist.id).unwrap();
        assert_eq!(summary, matches);
    }

    let first = lists.summaries(Operation::List, Request { page_size: Some(1), ..Default::default() }).await.unwrap();
    assert_eq!(first.watchlists.len(), 1);
    assert_eq!(first.watchlists[0].watchlist.id, 42);
    assert_eq!(first.watchlists[0].stats.total_items, 0);
    assert!(first.watchlists[0].stats.next_unwatched.is_none());

    let second = lists
        .summaries(Operation::List, Request { page_size: Some(1), cursor: first.next_cursor, ..Default::default() })
        .await
        .unwrap();
    assert_eq!(second.watchlists.len(), 1);
    let partial = &second.watchlists[0];
    assert_eq!(partial.watchlist.id, 41);
    assert_eq!(partial.stats.total_items, 3);
    assert_eq!(partial.stats.watched_items, 1);
    assert_eq!(partial.stats.next_unwatched.as_ref().unwrap().id, 101);
    assert!(second.next_cursor.is_none());
}

#[tokio::test]
async fn summary_discovery_transaction_isolates_concurrent_write_until_next_read() {
    use janus_v2::{DiscoveryOperation as Operation, SummaryDiscoveryRequest as Request, Watchlists};

    // summaries_for reads headers, then counts, then cover/next selections.
    // Commit after counts so selections would see the post-write state if the
    // transaction were removed (watched=1 with cover set / no next_unwatched).
    const COMMIT_AFTER_STATEMENTS: usize = 2;

    let fixture = TempDb::seeded().await;
    let mut database = fixture.open().await;
    let held = Arc::new(Mutex::new(Some(HeldWrite::watch_all(&fixture.0))));
    let statements = Arc::new(AtomicUsize::new(0));
    let held_callback = Arc::clone(&held);
    let statements_callback = Arc::clone(&statements);
    database.set_metric_callback(move |_| {
        let count = statements_callback.fetch_add(1, Ordering::SeqCst) + 1;
        if count == COMMIT_AFTER_STATEMENTS
            && let Some(write) = held_callback.lock().unwrap().take()
        {
            write.commit();
        }
    });
    let lists = Watchlists(database);
    let during = lists.summaries(Operation::List, Request::default()).await.unwrap();
    assert!(held.lock().unwrap().is_none(), "writer must commit between summary queries");
    assert!(
        statements.load(Ordering::SeqCst) > COMMIT_AFTER_STATEMENTS,
        "summary read must continue after the mid-flight commit"
    );
    let during_stats = &during.watchlists.iter().find(|summary| summary.watchlist.id == 41).unwrap().stats;
    assert_eq!(during_stats.total_items, 3);
    assert_eq!(during_stats.watched_items, 1);
    assert_eq!(during_stats.progress, 33);
    assert_eq!(during_stats.next_unwatched.as_ref().unwrap().id, 101);
    assert!(during_stats.cover_image.is_none());

    let after = lists.summaries(Operation::List, Request::default()).await.unwrap();
    let after_stats = &after.watchlists.iter().find(|summary| summary.watchlist.id == 41).unwrap().stats;
    assert_eq!(after_stats.total_items, 3);
    assert_eq!(after_stats.watched_items, 3);
    assert_eq!(after_stats.progress, 100);
    assert!(after_stats.next_unwatched.is_none());
    assert_eq!(after_stats.cover_image.as_deref(), Some("/poster.jpg"));
}

#[tokio::test]
async fn web_discovery_invalid_cursor_and_closed_pool_errors() {
    let database = seeded_memory_db().await;
    let app = janus_v2::database_router(database.clone());
    let invalid = app
        .clone()
        .oneshot(Request::builder().uri("/watchlists?cursor=invalid").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(invalid.status(), StatusCode::BAD_REQUEST);

    database.close().await.unwrap();
    let closed = app.oneshot(Request::builder().uri("/watchlists").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(closed.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!body(closed).await.contains("pool"));
}
