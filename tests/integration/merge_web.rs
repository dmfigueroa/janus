use crate::common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::seeded_memory_db;
use http_body_util::BodyExt;
use janus_v2::Watchlists;
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use tower::ServiceExt;

async fn text(response: axum::response::Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

async fn count_named(lists: &Watchlists, name: &str) -> i64 {
    lists
        .0
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Sqlite,
            "SELECT COUNT(*) AS count FROM watchlists WHERE name = ?",
            vec![Value::from(name)],
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "count")
        .unwrap()
}

fn post(uri: &str, content_type: &str, accept: &str, htmx: bool, body: &str) -> Request<Body> {
    let mut request =
        Request::builder().method("POST").uri(uri).header("content-type", content_type).header("accept", accept);
    if htmx {
        request = request.header("hx-request", "true");
    }
    request.body(Body::from(body.to_owned())).unwrap()
}

#[tokio::test]
async fn merge_web_negotiates_dialog_and_submits_merge() {
    let lists = Watchlists(seeded_memory_db().await);
    let app = janus_v2::database_router(lists.0.clone());

    let html = text(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/watchlists/merge?ids=41&ids=42")
                    .header("hx-request", "true")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    assert!(html.contains("Merge watchlists") && html.contains("ΟΣ"));

    let json = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/merge?ids=41&ids=42")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let json: serde_json::Value = serde_json::from_str(&text(json).await).unwrap();
    assert_eq!(json["watchlists"][0]["itemOrderMode"], "custom");
    assert_eq!(json["watchlists"][1]["name"], "ΟΣ");

    let missing = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/watchlists/merge?ids=41&ids=999999")
                .header("accept", "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let unnamed = text(
        app.clone()
            .oneshot(post(
                "/watchlists/merge",
                "application/x-www-form-urlencoded",
                "text/html",
                true,
                "sourceWatchlistIds=41&sourceWatchlistIds=42&targetMode=new&newWatchlistName=%20%20",
            ))
            .await
            .unwrap(),
    )
    .await;
    assert!(unnamed.contains("Please enter a name for the new watchlist"));

    let merged = app
        .clone()
        .oneshot(post(
            "/watchlists/merge",
            "application/json",
            "application/json",
            false,
            r#"{"sourceWatchlistIds":[41,41],"targetWatchlistId":42,"targetMode":"existing"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(merged.status(), StatusCode::OK);
    assert_eq!(count_named(&lists, "Café 東京 <collection>").await, 0);

    let stale = app
        .clone()
        .oneshot(post(
            "/watchlists/merge",
            "application/x-www-form-urlencoded",
            "text/html",
            true,
            "sourceWatchlistIds=41&sourceWatchlistIds=42&targetMode=new&newWatchlistName=Again",
        ))
        .await
        .unwrap();
    assert!(stale.headers()["hx-trigger"].to_str().unwrap().contains("watchlist-saved"));
    assert!(text(stale).await.contains("One or more watchlists were not found."));

    let created = app
        .oneshot(post(
            "/watchlists/merge",
            "application/x-www-form-urlencoded",
            "text/html",
            true,
            "sourceWatchlistIds=42&targetMode=new&newWatchlistName=%20Merged%20Queue%20",
        ))
        .await
        .unwrap();
    assert!(created.headers()["hx-trigger"].to_str().unwrap().contains("merge-finished"));
    assert_eq!(count_named(&lists, "Merged Queue").await, 1);
}
