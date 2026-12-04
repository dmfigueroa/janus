mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::Fixture;
use http_body_util::BodyExt;
use janus_v2::Watchlists;
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use tower::ServiceExt;

async fn open(fixture: &Fixture) -> Watchlists {
    Watchlists(janus_v2::open_database(&fixture.0).await.unwrap())
}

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

fn get(uri: &str, accept: &str, htmx: bool) -> Request<Body> {
    let mut request = Request::builder().uri(uri).header("accept", accept);
    if htmx {
        request = request.header("hx-request", "true");
    }
    request.body(Body::empty()).unwrap()
}

fn post(uri: &str, content_type: &str, accept: &str, htmx: bool, body: &str) -> Request<Body> {
    let mut request = Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", content_type)
        .header("accept", accept);
    if htmx {
        request = request.header("hx-request", "true");
    }
    request.body(Body::from(body.to_owned())).unwrap()
}

#[tokio::test]
async fn merge_dialog_negotiates_html_and_json() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());

    let html = app
        .clone()
        .oneshot(get("/v2/watchlists/merge?ids=41&ids=42", "text/html", true))
        .await
        .unwrap();
    let html_status = html.status();
    let html = text(html).await;
    assert_eq!(html_status, StatusCode::OK, "{html}");
    assert!(html.contains("Merge watchlists"));
    assert!(html.contains("Custom order"));
    assert!(html.contains("Release order"));
    assert!(html.contains("Create a new watchlist"));
    assert!(html.contains("Merge into existing watchlist"));
    assert!(html.contains("New watchlist name"));
    assert!(html.contains("Target watchlist"));
    assert!(html.contains("Move "));
    assert!(html.contains("ΟΣ"));

    let json = app
        .clone()
        .oneshot(get(
            "/v2/watchlists/merge?ids=41&ids=42",
            "application/json",
            false,
        ))
        .await
        .unwrap();
    assert_eq!(json.status(), StatusCode::OK);
    let json: serde_json::Value = serde_json::from_str(&text(json).await).unwrap();
    assert_eq!(json["watchlists"][0]["itemOrderMode"], "custom");
    assert_eq!(json["watchlists"][1]["name"], "ΟΣ");
    assert_eq!(json["watchlists"][1]["itemOrderMode"], "release");

    let missing = app
        .oneshot(get(
            "/v2/watchlists/merge?ids=41&ids=999999",
            "application/json",
            false,
        ))
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    let missing: serde_json::Value = serde_json::from_str(&text(missing).await).unwrap();
    assert_eq!(missing["code"], "not_found");
    assert_eq!(count_named(&lists, "Café 東京 <collection>").await, 1);
}

#[tokio::test]
async fn merge_submit_reports_validation_success_and_not_found() {
    let fixture = Fixture::v1().await;
    let lists = open(&fixture).await;
    let app = janus_v2::database_router(lists.0.clone());

    let unnamed = app
        .clone()
        .oneshot(post(
            "/v2/watchlists/merge",
            "application/x-www-form-urlencoded",
            "text/html",
            true,
            "sourceWatchlistIds=41&sourceWatchlistIds=42&targetMode=new&newWatchlistName=%20%20",
        ))
        .await
        .unwrap();
    let unnamed_status = unnamed.status();
    let unnamed = text(unnamed).await;
    assert_eq!(unnamed_status, StatusCode::OK, "{unnamed}");
    assert!(unnamed.contains("Please enter a name for the new watchlist"));
    assert!(unnamed.contains("ΟΣ"));
    assert_eq!(count_named(&lists, "ΟΣ").await, 1);

    let missing_target = app
        .clone()
        .oneshot(post(
            "/v2/watchlists/merge",
            "application/json",
            "application/json",
            false,
            r#"{"sourceWatchlistIds":[41],"targetMode":"existing"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(missing_target.status(), StatusCode::BAD_REQUEST);
    let missing_target: serde_json::Value =
        serde_json::from_str(&text(missing_target).await).unwrap();
    assert_eq!(
        missing_target["message"],
        "Please select a target watchlist"
    );

    let merged = app
        .clone()
        .oneshot(post(
            "/v2/watchlists/merge",
            "application/json",
            "application/json",
            false,
            r#"{"sourceWatchlistIds":[41,41],"targetWatchlistId":42,"targetMode":"existing"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(merged.status(), StatusCode::OK);
    let merged: serde_json::Value = serde_json::from_str(&text(merged).await).unwrap();
    assert_eq!(merged["code"], "merged");
    assert_eq!(merged["targetWatchlistId"], 42);
    assert_eq!(merged["deletedSourceWatchlistIds"], serde_json::json!([41]));
    assert_eq!(count_named(&lists, "Café 東京 <collection>").await, 0);

    let stale = app
        .clone()
        .oneshot(post(
            "/v2/watchlists/merge",
            "application/x-www-form-urlencoded",
            "text/html",
            true,
            "sourceWatchlistIds=41&sourceWatchlistIds=42&targetMode=new&newWatchlistName=Again",
        ))
        .await
        .unwrap();
    assert_eq!(stale.status(), StatusCode::OK);
    assert!(
        stale.headers()["hx-trigger"]
            .to_str()
            .unwrap()
            .contains("watchlist-saved")
    );
    let stale = text(stale).await;
    assert!(stale.contains("One or more watchlists were not found."));
    assert!(stale.contains("value=\"Again\""));

    let created = app
        .oneshot(post(
            "/v2/watchlists/merge",
            "application/x-www-form-urlencoded",
            "text/html",
            true,
            "sourceWatchlistIds=42&targetMode=new&newWatchlistName=%20Merged%20Queue%20",
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::OK);
    assert!(
        created.headers()["hx-trigger"]
            .to_str()
            .unwrap()
            .contains("merge-finished")
    );
    let created = text(created).await;
    assert!(created.contains("Watchlists merged successfully"));
    assert_eq!(count_named(&lists, "Merged Queue").await, 1);
    assert_eq!(count_named(&lists, "ΟΣ").await, 0);
}
