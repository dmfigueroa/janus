use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::{Fixture, HeldWrite, body, change_v1, mcp_session, result, rpc};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use tower::ServiceExt;

async fn mcp_read_session(label: &str) -> (Fixture, axum::Router, String) {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let session = mcp_session(&app, label).await;
    let _ = rpc(
        &app,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        Some(&session),
    )
    .await;
    (fixture, app, session)
}

#[tokio::test]
async fn mcp_tools_list_includes_item_and_parent_movement() {
    let (_fixture, app, session) = mcp_read_session("tools-list").await;
    let tools = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            Some(&session),
        )
        .await,
    )
    .await;
    let tools = tools["tools"].as_array().unwrap();
    for name in [
        "merge_watchlists",
        "move_watchlist_items",
        "move_watchlist_parents",
    ] {
        assert!(tools.iter().any(|tool| tool["name"] == name));
    }
}

#[tokio::test]
async fn mcp_get_watchlist_first_page_matches_stored_envelope() {
    let (_fixture, app, session) = mcp_read_session("get-first-page").await;
    let read = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41,"pageSize":1}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert!(read.get("resultType").is_none());
    assert!(read.get("isError").is_none());
    let data = &read["structuredContent"];
    assert_eq!(data["items"][0]["id"], 102);
    assert_eq!(data["watchlist"]["stats"]["watchedItems"], 1);
    assert_eq!(data["watchlist"]["createdAt"], "2020-01-01 12:30:00");
    assert_eq!(data["watchlist"]["updatedAt"], "2020-01-01T12:30:00.000Z");
    assert_eq!(
        data["watchlist"]["stats"]["nextUnwatched"]["authors"],
        json!(["Écrivain", "著者"])
    );
    assert!(data["items"][0].get("authors").is_none());
    assert!(data["items"][0].get("posterPath").is_none());
    assert!(data["items"][0].get("releaseDate").is_none());
    assert!(
        data["watchlist"]["stats"]["nextUnwatched"]
            .get("posterPath")
            .is_some()
    );
    assert!(data["watchlist"]["stats"]["coverImage"].is_null());
    assert_eq!(data["watchlist"]["stats"]["coverMediaType"], "episode");
    assert_eq!(
        serde_json::from_str::<Value>(read["content"][0]["text"].as_str().unwrap()).unwrap(),
        *data
    );
    assert!(data["orderToken"].as_str().unwrap().starts_with("sha256:"));
}

#[tokio::test]
async fn mcp_get_watchlist_cursor_returns_next_item() {
    let (_fixture, app, session) = mcp_read_session("get-cursor-page").await;
    let first = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41,"pageSize":1}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let second = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41,"pageSize":1,"cursor":first["structuredContent"]["nextCursor"]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(second["structuredContent"]["items"][0]["id"], 101);
    assert_eq!(second["structuredContent"]["items"][0]["isWatched"], false);
}

#[tokio::test]
async fn mcp_search_watchlists_accent_folds_cafe() {
    let (_fixture, app, session) = mcp_read_session("search-cafe").await;
    let search = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"search_watchlists","arguments":{"query":"CAFÉ"}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(search["structuredContent"]["watchlists"][0]["id"], 41);
}

#[tokio::test]
async fn mcp_get_watchlist_titles_view_groups_show() {
    let (_fixture, app, session) = mcp_read_session("get-titles").await;
    let titles = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41,"resultView":"titles"}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        titles["structuredContent"]["titles"][0]["matchingItemCount"],
        2
    );
    assert_eq!(
        titles["structuredContent"]["titles"][0]["providerId"],
        "show-1"
    );
}

#[tokio::test]
async fn mcp_get_watchlist_rejects_cursor_when_page_size_changes() {
    let (_fixture, app, session) = mcp_read_session("bad-cursor-size").await;
    let first = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41,"pageSize":1}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    let bad_cursor = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41,"pageSize":2,"cursor":first["structuredContent"]["nextCursor"]}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(bad_cursor["isError"], true);
}

#[tokio::test]
async fn mcp_find_watchlist_items_query_in_titles_view() {
    let (_fixture, app, session) = mcp_read_session("find-titles").await;
    let find = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"find_watchlist_items","arguments":{"watchlistId":41,"query":"SHOW","resultView":"titles"}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(
        find["structuredContent"]["titles"][0]["matchingItemCount"],
        2
    );
}

#[tokio::test]
async fn mcp_find_by_provider_item_id_omits_watchlist_and_cursor() {
    let (_fixture, app, session) = mcp_read_session("find-provider").await;
    let provider = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":26,"method":"tools/call","params":{"name":"find_watchlist_items","arguments":{"watchlistId":41,"provider":"tmdb","providerId":"ep-1","mediaType":"episode"}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(provider["structuredContent"]["items"][0]["id"], 101);
    assert!(provider["structuredContent"].get("watchlist").is_none());
    assert!(provider["structuredContent"].get("nextCursor").is_none());
}

#[tokio::test]
async fn mcp_find_by_parent_id_returns_both_episodes() {
    let (_fixture, app, session) = mcp_read_session("find-parent-items").await;
    let parent_items = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":28,"method":"tools/call","params":{"name":"find_watchlist_items","arguments":{"watchlistId":41,"provider":"tmdb","providerId":"show-1","mediaType":"episode"}}}),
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
}

#[tokio::test]
async fn mcp_find_parent_titles_view() {
    let (_fixture, app, session) = mcp_read_session("find-parent-titles").await;
    let parent_titles = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":29,"method":"tools/call","params":{"name":"find_watchlist_items","arguments":{"watchlistId":41,"provider":"tmdb","providerId":"show-1","mediaType":"episode","resultView":"titles"}}}),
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
}

#[tokio::test]
async fn mcp_find_missing_watchlist_is_empty_success() {
    let (_fixture, app, session) = mcp_read_session("find-missing").await;
    let missing = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":27,"method":"tools/call","params":{"name":"find_watchlist_items","arguments":{"watchlistId":999,"watchlistItemId":101}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(missing["structuredContent"]["items"], json!([]));
    assert!(missing.get("isError").is_none());
}

#[tokio::test]
async fn mcp_find_item_id_with_page_size_is_tool_error() {
    let (_fixture, app, session) = mcp_read_session("find-invalid-selector").await;
    let invalid_selector = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"find_watchlist_items","arguments":{"watchlistId":41,"watchlistItemId":101,"pageSize":1}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(invalid_selector["isError"], true);
}

#[tokio::test]
async fn mcp_discovery_rejects_invalid_argument_types() {
    let (_fixture, app, session) = mcp_read_session("invalid-arg-types").await;
    for (name, arguments) in [
        ("list_watchlists", json!({"order":123})),
        ("get_watchlist", json!({"watchlistId":41,"resultView":123})),
        (
            "find_watchlist_items",
            json!({"watchlistId":999999,"watchlistItemId":-1}),
        ),
    ] {
        let response = result(
            rpc(
                &app,
                json!({"jsonrpc":"2.0","id":20,"method":"tools/call","params":{"name":name,"arguments":arguments}}),
                Some(&session),
            )
            .await,
        )
        .await;
        assert_eq!(response["isError"], true, "{response}");
    }
}

#[tokio::test]
async fn mcp_get_watchlist_coerces_numeric_ids() {
    let (_fixture, app, session) = mcp_read_session("coerce-ids").await;
    let coerced = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":24,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":"41.0","pageSize":1.0}}}),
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
                json!({"jsonrpc":"2.0","id":25,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":selector,"pageSize":1,"query":false,"ignored":123}}}),
                Some(&session),
            )
            .await,
        )
        .await;
        assert_eq!(response["structuredContent"]["items"][0]["id"], 102);
    }
}

#[tokio::test]
async fn mcp_search_watchlists_greek_query_returns_list_42() {
    let (_fixture, app, session) = mcp_read_session("search-greek").await;
    let greek = result(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":21,"method":"tools/call","params":{"name":"search_watchlists","arguments":{"query":"ος"}}}),
            Some(&session),
        )
        .await,
    )
    .await;
    assert_eq!(greek["structuredContent"]["watchlists"][0]["id"], 42);
}

#[tokio::test]
async fn mcp_get_watchlist_rejects_crossed_view_cursors() {
    let (_fixture, app, session) = mcp_read_session("crossed-cursors").await;
    for (name, arguments) in [
        (
            "get_watchlist",
            json!({"watchlistId":41,"resultView":"titles","pageSize":1}),
        ),
        (
            "find_watchlist_items",
            json!({"watchlistId":41,"query":"show","pageSize":1}),
        ),
    ] {
        let response = result(
            rpc(
                &app,
                json!({"jsonrpc":"2.0","id":22,"method":"tools/call","params":{"name":name,"arguments":arguments}}),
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
                json!({"jsonrpc":"2.0","id":23,"method":"tools/call","params":{"name":"get_watchlist","arguments":{"watchlistId":41,"pageSize":1,"cursor":cursor}}}),
                Some(&session),
            )
            .await,
        )
        .await;
        assert_eq!(crossed["isError"], true, "{crossed}");
    }
}

#[tokio::test]
async fn mcp_missing_session_is_not_found() {
    let (_fixture, app, _session) = mcp_read_session("missing-session-setup").await;
    let unknown = rpc(
        &app,
        json!({"jsonrpc":"2.0","id":10,"method":"tools/list"}),
        Some("missing-session"),
    )
    .await;
    assert_eq!(unknown.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn mcp_deleting_session_makes_later_list_not_found() {
    let (_fixture, app, session) = mcp_read_session("delete-session").await;
    let terminated = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri("/mcp")
                .header("mcp-session-id", &session)
                .header("host", "localhost:3001")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(terminated.status(), StatusCode::OK);
    assert_eq!(
        rpc(
            &app,
            json!({"jsonrpc":"2.0","id":11,"method":"tools/list"}),
            Some(&session)
        )
        .await
        .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn mcp_accepts_public_host_headers_across_session_lifecycle() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database);
    let host = "janus.dmfigueroa.com";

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
    let session = initialized.headers()["mcp-session-id"]
        .to_str()
        .unwrap()
        .to_owned();
    let init_result = result(initialized).await;
    assert_eq!(init_result["serverInfo"]["name"], "janus");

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
                .body(Body::from(
                    json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
                ))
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
                    .body(Body::from(
                        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(
        tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "list_watchlists")
    );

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
}

#[tokio::test]
async fn mcp_discovery_reports_database_failures_without_internal_details() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database.clone());
    let session = mcp_session(&app, "failure-test").await;
    database.close().await.unwrap();
    for (id, name, arguments, message) in [
        (
            2,
            "list_watchlists",
            json!({}),
            "Unable to load watchlists.",
        ),
        (
            3,
            "search_watchlists",
            json!({"query":"cafe"}),
            "Unable to load watchlists.",
        ),
        (
            4,
            "get_watchlist",
            json!({"watchlistId":41}),
            "Unable to load watchlist.",
        ),
        (
            5,
            "find_watchlist_items",
            json!({"watchlistId":41,"query":"show"}),
            "Unable to load watchlist.",
        ),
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
async fn feature_discovery_list_page_size_one_returns_watchlist_42() {
    use janus_v2::{
        DiscoveryOperation as Operation, SummaryDiscoveryRequest as Request, Watchlists,
    };
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let page = lists
        .summaries(
            Operation::List,
            Request {
                page_size: Some(1),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(page.watchlists[0].watchlist.id, 42);
}

#[tokio::test]
async fn feature_discovery_search_matches_decomposed_cafe() {
    use janus_v2::{
        DiscoveryOperation as Operation, SummaryDiscoveryRequest as Request, Watchlists,
    };
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let searched = lists
        .summaries(
            Operation::Search,
            Request {
                query: Some("CAFE\u{301}".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(searched.watchlists[0].watchlist.id, 41);
}

#[tokio::test]
async fn feature_discovery_list_cursor_is_invalid_on_search() {
    use janus_v2::{
        DiscoveryError, DiscoveryOperation as Operation, SummaryDiscoveryRequest as Request,
        Watchlists,
    };
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let page = lists
        .summaries(
            Operation::List,
            Request {
                page_size: Some(1),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let cursor = page.next_cursor.unwrap();
    assert!(matches!(
        lists
            .summaries(
                Operation::Search,
                Request {
                    query: Some("Café".into()),
                    cursor: Some(cursor),
                    ..Default::default()
                }
            )
            .await,
        Err(DiscoveryError::InvalidInput(_))
    ));
}

#[tokio::test]
async fn feature_discovery_titles_view_groups_show_one() {
    use janus_v2::{GetDiscoveryRequest as GetRequest, ItemResults, Watchlists};
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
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
}

#[tokio::test]
async fn feature_discovery_title_cursor_is_invalid_on_default_item_view() {
    use janus_v2::{DiscoveryError, GetDiscoveryRequest as GetRequest, Watchlists};
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let titles = lists
        .get_page(GetRequest {
            watchlist_id: Some(41),
            result_view: Some("titles".into()),
            page_size: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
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
}

#[tokio::test]
async fn feature_discovery_find_by_id_omits_watchlist_and_cursor() {
    use janus_v2::{FindDiscoveryRequest as FindRequest, ItemResults, Watchlists};
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let exact = lists
        .find_page(FindRequest {
            watchlist_id: Some(41),
            watchlist_item_id: Some(101),
            ..Default::default()
        })
        .await
        .unwrap();
    let ItemResults::Items(items) = exact.results() else {
        panic!("expected selected items");
    };
    assert_eq!(items[0].id, 101);
    assert!(exact.watchlist().is_none());
    assert!(exact.next_cursor().is_none());
}

#[tokio::test]
async fn feature_discovery_find_by_provider_returns_101() {
    use janus_v2::{FindDiscoveryRequest as FindRequest, ItemResults, Watchlists};
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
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
    let ItemResults::Items(items) = provider.results() else {
        panic!("expected provider-selected items");
    };
    assert_eq!(
        items.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![101]
    );
}

#[tokio::test]
async fn feature_discovery_find_on_missing_watchlist_is_empty_success() {
    use janus_v2::{FindDiscoveryRequest as FindRequest, ItemResults, Watchlists};
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let missing = lists
        .find_page(FindRequest {
            watchlist_id: Some(999),
            watchlist_item_id: Some(101),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(missing.watchlist().is_none());
    assert!(matches!(missing.results(), ItemResults::Items(items) if items.is_empty()));
}

#[tokio::test]
async fn feature_discovery_find_with_query_is_invalid() {
    use janus_v2::{DiscoveryError, FindDiscoveryRequest as FindRequest, Watchlists};
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    assert!(matches!(
        lists
            .find_page(FindRequest {
                watchlist_id: Some(999),
                query: Some("show".into()),
                ..Default::default()
            })
            .await,
        Err(DiscoveryError::InvalidInput(_))
    ));
}

#[tokio::test]
async fn feature_discovery_find_with_page_size_is_invalid() {
    use janus_v2::{DiscoveryError, FindDiscoveryRequest as FindRequest, Watchlists};
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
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
async fn feature_discovery_unknown_list_order_is_invalid() {
    use janus_v2::{
        DiscoveryError, DiscoveryOperation as Operation, SummaryDiscoveryRequest as Request,
        Watchlists,
    };
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    assert!(matches!(
        lists
            .summaries(
                Operation::List,
                Request {
                    order: Some("sideways".into()),
                    ..Default::default()
                }
            )
            .await,
        Err(DiscoveryError::InvalidInput(_))
    ));
}

#[tokio::test]
async fn discovery_summary_cursor_keeps_v1_binding_bytes() {
    use janus_v2::{
        DiscoveryOperation as Operation, SummaryDiscoveryRequest as Request, Watchlists,
    };
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let page = lists
        .summaries(
            Operation::List,
            Request {
                page_size: Some(1),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        page.next_cursor.as_deref(),
        Some("eyJvZmZzZXQiOjEsIm9yZGVyIjoiZGVzYyIsIm9yZGVyQnkiOiJjcmVhdGVkQXQifQ")
    );
}

#[tokio::test]
async fn discovery_item_cursor_keeps_v1_binding_bytes_and_continues() {
    use janus_v2::{GetDiscoveryRequest as GetRequest, ItemResults, Watchlists};
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let items = lists
        .get_page(GetRequest {
            watchlist_id: Some(41),
            page_size: Some(1),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        items.next_cursor().map(String::as_str),
        Some("eyJvZmZzZXQiOjEsInBhZ2VTaXplIjoxLCJ3YXRjaGxpc3RJZCI6NDF9")
    );
    let continued = lists
        .get_page(GetRequest {
            watchlist_id: Some(41),
            page_size: Some(1),
            cursor: items.next_cursor().cloned(),
            ..Default::default()
        })
        .await
        .unwrap();
    let ItemResults::Items(items) = continued.results() else {
        panic!("expected continued items");
    };
    assert_eq!(
        items.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![101]
    );
}

#[tokio::test]
async fn typed_reads_decode_stored_values_and_preserve_order_token_semantics() {
    use janus_v2::{ItemOrderMode, Watchlists};
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let detail = lists.detail(41).await.unwrap().unwrap();
    let record = &detail.watchlist.watchlist;
    assert_eq!(record.name, "Café 東京 <collection>");
    assert_eq!(
        record.description.as_deref(),
        Some("Existing v1 collection")
    );
    assert_eq!(record.item_order_mode, ItemOrderMode::Custom);
    assert_eq!(record.created_at, "2020-01-01 12:30:00");
    assert_eq!(
        record.updated_at.as_deref(),
        Some("2020-01-01T12:30:00.000Z")
    );
    assert!(record.paused_at.is_none());
    assert_eq!(
        detail.items.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![102, 101, 103]
    );
    assert_eq!(detail.items[0].custom_rank, Some(1));
    assert_eq!(detail.items[1].custom_rank, Some(2));
    assert_eq!(detail.items[2].custom_rank, None);
    assert!(detail.items[0].is_watched);
    assert!(!detail.items[1].is_watched);
    assert_eq!(detail.items[1].parent_title.as_deref(), Some("A Show"));
    assert_eq!(detail.items[2].parent_title, None);
    assert_eq!(detail.items[2].authors, Some(Vec::new().into()));
    assert_eq!(
        detail.items[1].authors.as_deref(),
        Some(&["Écrivain".to_owned(), "著者".to_owned()][..])
    );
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
    assert_eq!(
        detail.order_token,
        "sha256:ce9b1d84c7ca0623380b8e2cb789f812334604e53245204fd25c9214d3fd1a7b"
    );
}

#[tokio::test]
async fn watched_watchlist_stats_fall_back_to_first_ordered_cover() {
    use janus_v2::Watchlists;
    let fixture = Fixture::v1().await;
    change_v1(&fixture, "watch-all");
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let stats = lists.detail(41).await.unwrap().unwrap().watchlist.stats;
    assert_eq!(stats.total_items, 3);
    assert_eq!(stats.watched_items, 3);
    assert_eq!(stats.progress, 100);
    assert!(stats.next_unwatched.is_none());
    assert_eq!(stats.cover_image.as_deref(), Some("/poster.jpg"));
    assert_eq!(stats.cover_media_type, Some(janus_v2::MediaType::Episode));
}

#[tokio::test]
async fn empty_watchlist_stats_report_zero_progress_and_no_selection() {
    use janus_v2::Watchlists;
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let stats = lists.detail(42).await.unwrap().unwrap().watchlist.stats;
    assert_eq!(stats.total_items, 0);
    assert_eq!(stats.watched_items, 0);
    assert_eq!(stats.progress, 0);
    assert!(stats.next_unwatched.is_none());
    assert!(stats.cover_image.is_none());
    assert!(stats.cover_media_type.is_none());
}

#[tokio::test]
async fn all_summaries_partial_stats_match_individual_reads() {
    use janus_v2::Watchlists;
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let summaries = lists.all_summaries().await.unwrap();
    let partial = summaries
        .iter()
        .find(|summary| summary.watchlist.id == 41)
        .unwrap();
    assert_eq!(partial.stats.total_items, 3);
    assert_eq!(partial.stats.watched_items, 1);
    assert_eq!(partial.stats.progress, 33);
    assert_eq!(partial.stats.next_unwatched.as_ref().unwrap().id, 101);
    assert!(partial.stats.cover_image.is_none());
    assert_eq!(
        partial.stats.cover_media_type,
        Some(janus_v2::MediaType::Episode)
    );
}

#[tokio::test]
async fn all_summaries_empty_stats_match_individual_reads() {
    use janus_v2::Watchlists;
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let summaries = lists.all_summaries().await.unwrap();
    let empty = summaries
        .iter()
        .find(|summary| summary.watchlist.id == 42)
        .unwrap();
    assert_eq!(empty.stats.total_items, 0);
    assert!(empty.stats.next_unwatched.is_none());
}

#[tokio::test]
async fn all_summaries_completed_list_after_watch_all() {
    use janus_v2::Watchlists;
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    change_v1(&fixture, "watch-all");
    let completed = lists
        .all_summaries()
        .await
        .unwrap()
        .into_iter()
        .find(|summary| summary.watchlist.id == 41)
        .unwrap();
    assert_eq!(completed.stats.progress, 100);
    assert!(completed.stats.next_unwatched.is_none());
    assert_eq!(completed.stats.cover_image.as_deref(), Some("/poster.jpg"));
}

const HOME_SUMMARY_STATEMENT_BUDGET: usize = 4;

struct StatementCounter(std::sync::Arc<AtomicUsize>);

impl StatementCounter {
    fn new() -> Self {
        Self(std::sync::Arc::new(AtomicUsize::new(0)))
    }

    fn install(&self, database: &mut sea_orm::DatabaseConnection) {
        let statements = std::sync::Arc::clone(&self.0);
        database.set_metric_callback(move |_| {
            statements.fetch_add(1, Ordering::Relaxed);
        });
    }

    fn count(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }
}

async fn counted_home_summaries(fixture: &Fixture) -> (usize, Vec<janus_v2::WatchlistSummary>) {
    let mut database = janus_v2::open_database(&fixture.0).await.unwrap();
    let counter = StatementCounter::new();
    counter.install(&mut database);
    let summaries = janus_v2::Watchlists(database)
        .all_summaries()
        .await
        .unwrap();
    (counter.count(), summaries)
}

#[tokio::test]
async fn home_summary_reads_partial_and_empty_within_budget() {
    let fixture = Fixture::v1().await;
    let (two_watchlists, summaries) = counted_home_summaries(&fixture).await;
    let partial = summaries
        .iter()
        .find(|summary| summary.watchlist.id == 41)
        .unwrap();
    assert_eq!(partial.stats.total_items, 3);
    assert_eq!(partial.stats.watched_items, 1);
    assert_eq!(partial.stats.progress, 33);
    let empty = summaries
        .iter()
        .find(|summary| summary.watchlist.id == 42)
        .unwrap();
    assert_eq!(empty.stats.total_items, 0);
    assert!(
        two_watchlists <= HOME_SUMMARY_STATEMENT_BUDGET,
        "home summary read used {two_watchlists} statements for {} watchlists, budget is {HOME_SUMMARY_STATEMENT_BUDGET}",
        summaries.len()
    );
}

#[tokio::test]
async fn home_summary_completing_a_list_keeps_statement_count() {
    let fixture = Fixture::v1().await;
    let (two_watchlists, _) = counted_home_summaries(&fixture).await;
    change_v1(&fixture, "watch-all");
    let (completed_watchlists, completed) = counted_home_summaries(&fixture).await;
    let completed_list = completed
        .iter()
        .find(|summary| summary.watchlist.id == 41)
        .unwrap();
    assert_eq!(completed_list.stats.progress, 100);
    assert!(completed_list.stats.next_unwatched.is_none());
    assert_eq!(
        completed_watchlists, two_watchlists,
        "completing a watchlist must not change the statement count"
    );
}

#[tokio::test]
async fn home_summary_bulk_lists_keep_fixed_statement_budget() {
    let baseline = Fixture::v1().await;
    let (two_watchlists, _) = counted_home_summaries(&baseline).await;
    let bulk = Fixture::v1().await;
    change_v1(&bulk, "bulk");
    let (bulk_watchlists, bulk_summaries) = counted_home_summaries(&bulk).await;
    assert_eq!(bulk_summaries.len(), 32);
    assert!(
        bulk_summaries
            .iter()
            .any(|summary| summary.stats.total_items == 0)
    );
    assert!(bulk_summaries.iter().any(|summary| {
        summary.stats.total_items > summary.stats.watched_items && summary.stats.watched_items > 0
    }));
    assert!(bulk_summaries.iter().any(|summary| {
        summary.stats.total_items > 0 && summary.stats.total_items == summary.stats.watched_items
    }));
    assert_eq!(
        bulk_watchlists, two_watchlists,
        "the home summary read must not issue more statements as watchlists are added"
    );
    assert!(
        bulk_watchlists <= HOME_SUMMARY_STATEMENT_BUDGET,
        "home summary read used {bulk_watchlists} statements for {} watchlists, budget is {HOME_SUMMARY_STATEMENT_BUDGET}",
        bulk_summaries.len()
    );
}

#[tokio::test]
async fn summary_discovery_partial_stats() {
    use janus_v2::{
        DiscoveryOperation as Operation, SummaryDiscoveryRequest as Request, Watchlists,
    };
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let partial = lists
        .summaries(Operation::List, Request::default())
        .await
        .unwrap()
        .watchlists
        .into_iter()
        .find(|watchlist| watchlist.watchlist.id == 41)
        .unwrap();
    assert_eq!(partial.stats.total_items, 3);
    assert_eq!(partial.stats.watched_items, 1);
    assert_eq!(partial.stats.progress, 33);
    assert_eq!(partial.stats.next_unwatched.as_ref().unwrap().id, 101);
    assert!(partial.stats.cover_image.is_none());
    assert_eq!(
        partial.stats.cover_media_type,
        Some(janus_v2::MediaType::Episode)
    );
}

#[tokio::test]
async fn summary_discovery_completed_cover_fallback() {
    use janus_v2::{
        DiscoveryOperation as Operation, SummaryDiscoveryRequest as Request, Watchlists,
    };
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    change_v1(&fixture, "watch-all");
    let completed = lists
        .summaries(Operation::List, Request::default())
        .await
        .unwrap()
        .watchlists
        .into_iter()
        .find(|watchlist| watchlist.watchlist.id == 41)
        .unwrap();
    assert_eq!(completed.stats.progress, 100);
    assert!(completed.stats.next_unwatched.is_none());
    assert_eq!(completed.stats.cover_image.as_deref(), Some("/poster.jpg"));
    assert_eq!(
        completed.stats.cover_media_type,
        Some(janus_v2::MediaType::Episode)
    );
}

#[tokio::test]
async fn summary_discovery_hydrates_only_the_selected_page() {
    use janus_v2::{
        DiscoveryOperation as Operation, SummaryDiscoveryRequest as Request, Watchlists,
    };
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let first = lists
        .summaries(
            Operation::List,
            Request {
                page_size: Some(1),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(first.watchlists.len(), 1);
    assert_eq!(first.watchlists[0].watchlist.id, 42);
    assert_eq!(first.watchlists[0].stats.total_items, 0);
    assert!(first.watchlists[0].stats.next_unwatched.is_none());

    let second = lists
        .summaries(
            Operation::List,
            Request {
                page_size: Some(1),
                cursor: first.next_cursor,
                ..Default::default()
            },
        )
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
async fn summary_discovery_page_matches_all_summaries() {
    use janus_v2::{
        DiscoveryOperation as Operation, SummaryDiscoveryRequest as Request, Watchlists,
    };
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let expected = lists.all_summaries().await.unwrap();
    let page = lists
        .summaries(Operation::List, Request::default())
        .await
        .unwrap();
    assert_eq!(page.watchlists.len(), expected.len());
    for summary in &page.watchlists {
        let matches = expected
            .iter()
            .find(|candidate| candidate.watchlist.id == summary.watchlist.id)
            .unwrap();
        assert_eq!(summary, matches);
    }
}

#[tokio::test]
async fn summary_discovery_in_transaction_snapshot_during_concurrent_write() {
    use janus_v2::{
        DiscoveryOperation as Operation, SummaryDiscoveryRequest as Request, Watchlists,
    };
    use std::sync::{Arc, Mutex};

    // summaries_for reads headers, then counts, then cover/next selections.
    // Commit after counts so selections would see the post-write state if the
    // transaction were removed (watched=1 with cover set / no next_unwatched).
    const COMMIT_AFTER_STATEMENTS: usize = 2;

    let fixture = Fixture::v1().await;
    let mut database = janus_v2::open_database(&fixture.0).await.unwrap();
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
    let during = lists
        .summaries(Operation::List, Request::default())
        .await
        .unwrap();
    assert!(
        held.lock().unwrap().is_none(),
        "writer must commit between summary queries"
    );
    assert!(
        statements.load(Ordering::SeqCst) > COMMIT_AFTER_STATEMENTS,
        "summary read must continue after the mid-flight commit"
    );
    let during_stats = &during
        .watchlists
        .iter()
        .find(|summary| summary.watchlist.id == 41)
        .unwrap()
        .stats;
    assert_eq!(during_stats.total_items, 3);
    assert_eq!(during_stats.watched_items, 1);
    assert_eq!(during_stats.progress, 33);
    assert_eq!(during_stats.next_unwatched.as_ref().unwrap().id, 101);
    assert!(during_stats.cover_image.is_none());
}

#[tokio::test]
async fn summary_discovery_post_commit_stats_after_concurrent_write() {
    use janus_v2::{
        DiscoveryOperation as Operation, SummaryDiscoveryRequest as Request, Watchlists,
    };
    use std::sync::{Arc, Mutex};

    const COMMIT_AFTER_STATEMENTS: usize = 2;

    let fixture = Fixture::v1().await;
    let mut database = janus_v2::open_database(&fixture.0).await.unwrap();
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
    let _during = lists
        .summaries(Operation::List, Request::default())
        .await
        .unwrap();
    let after = lists
        .summaries(Operation::List, Request::default())
        .await
        .unwrap();
    let after_stats = &after
        .watchlists
        .iter()
        .find(|summary| summary.watchlist.id == 41)
        .unwrap()
        .stats;
    assert_eq!(after_stats.total_items, 3);
    assert_eq!(after_stats.watched_items, 3);
    assert_eq!(after_stats.progress, 100);
    assert!(after_stats.next_unwatched.is_none());
    assert_eq!(after_stats.cover_image.as_deref(), Some("/poster.jpg"));
}

#[tokio::test]
async fn item_discovery_returns_typed_order_and_full_next_unwatched() {
    use janus_v2::{GetDiscoveryRequest as GetRequest, ItemResults, Watchlists};
    let fixture = Fixture::v1().await;
    let lists = Watchlists(janus_v2::open_database(&fixture.0).await.unwrap());
    let read = lists
        .get_page(GetRequest {
            watchlist_id: Some(41),
            ..Default::default()
        })
        .await
        .unwrap();
    let ItemResults::Items(items) = read.results() else {
        panic!("expected typed items");
    };
    assert_eq!(
        items.iter().map(|item| item.id).collect::<Vec<_>>(),
        vec![102, 101, 103]
    );
    let item = &items[1];
    assert_eq!(item.id, 101);
    assert_eq!(item.source, "tmdb");
    assert_eq!(item.tmdb_id, "ep-1");
    assert_eq!(item.parent_id.as_deref(), Some("show-1"));
    assert_eq!(item.parent_title.as_deref(), Some("A Show"));
    assert!(!item.is_watched);
    assert_eq!(
        item.authors.as_deref(),
        Some(&["Écrivain".to_owned(), "著者".to_owned()][..])
    );
    let next = &read.watchlist().unwrap().stats.next_unwatched;
    let next = next.as_ref().unwrap();
    assert_eq!(next.id, 101);
    assert_eq!(next.poster_path, None);
    assert!(read.watchlist().unwrap().stats.cover_image.is_none());
    assert_eq!(
        read.watchlist().unwrap().stats.cover_media_type,
        Some(janus_v2::MediaType::Episode)
    );
    assert!(
        read.order_token()
            .map(String::as_str)
            .unwrap()
            .starts_with("sha256:")
    );
    assert!(read.next_cursor().is_none());
}

#[tokio::test]
async fn web_discovery_invalid_cursor_is_bad_request() {
    let fixture = Fixture::v1().await;
    let app = janus_v2::database_router(janus_v2::open_database(&fixture.0).await.unwrap());
    let response = app
        .oneshot(
            Request::builder()
                .uri("/watchlists?cursor=invalid")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn web_discovery_closed_pool_is_internal_error_without_pool_details() {
    let fixture = Fixture::v1().await;
    let database = janus_v2::open_database(&fixture.0).await.unwrap();
    let app = janus_v2::database_router(database.clone());
    database.close().await.unwrap();
    let response = app
        .oneshot(
            Request::builder()
                .uri("/watchlists")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!body(response).await.contains("pool"));
}
