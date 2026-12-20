use super::{InvalidationHub, LiveFrame};
use axum::{
    extract::{RawQuery, State},
    http::{HeaderMap, HeaderName, HeaderValue},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use futures::StreamExt;
use std::{convert::Infallible, time::Duration};

pub(crate) async fn events(
    State(hub): State<InvalidationHub>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let last_query = query.as_deref().and_then(|raw| {
        raw.split('&').find_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            (name == "last" && !value.is_empty()).then_some(value)
        })
    });
    let cursor = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok())
        .or_else(|| last_query.and_then(|value| value.parse().ok()));
    let stream = hub
        .subscribe(cursor)
        .map(|frame| Ok::<_, Infallible>(frame_event(frame)));
    let mut response = Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(15))
                .text("ping"),
        )
        .into_response();
    response.headers_mut().insert(
        HeaderName::from_static("x-accel-buffering"),
        HeaderValue::from_static("no"),
    );
    response
}

fn frame_event(frame: LiveFrame) -> Event {
    match frame {
        LiveFrame::Invalidate(event) => Event::default()
            .event("invalidate")
            .id(event.id.to_string())
            .data(serde_json::to_string(&event).unwrap_or_else(|_| "{\"scopes\":[]}".to_owned())),
        LiveFrame::Refresh { id } => Event::default()
            .event("refresh")
            .id(id.to_string())
            .data("{\"full\":true}"),
    }
}

#[cfg(test)]
mod tests {
    use super::events;
    use crate::sync::{InvalidationHub, Scope, hub::RING_CAPACITY};
    use axum::{
        Router,
        body::Body,
        http::{Request, StatusCode, header},
        routing::get,
    };
    use http_body_util::BodyExt;
    use std::time::Duration;
    use tower::ServiceExt;

    async fn open(
        hub: InvalidationHub,
        uri: &str,
        last_event_id: Option<&str>,
    ) -> axum::response::Response {
        let mut request = Request::builder().uri(uri);
        if let Some(last_event_id) = last_event_id {
            request = request.header("last-event-id", last_event_id);
        }
        let app = Router::new().route("/sync", get(events)).with_state(hub);
        let response = app
            .oneshot(request.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/event-stream"
        );
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
        assert_eq!(response.headers()["x-accel-buffering"], "no");
        response
    }

    async fn next_event(body: &mut Body) -> String {
        let mut collected = String::new();
        while !collected.contains("\n\n") {
            let frame = tokio::time::timeout(Duration::from_secs(2), body.frame())
                .await
                .expect("timed out")
                .expect("closed")
                .expect("frame");
            if let Ok(bytes) = frame.into_data() {
                collected.push_str(std::str::from_utf8(&bytes).unwrap());
            }
        }
        collected
    }

    #[tokio::test]
    async fn client_receives_a_later_invalidation_when_last_event_id_is_not_a_number() {
        let hub = InvalidationHub::new();
        let response = open(hub.clone(), "/sync", Some("later")).await;
        hub.publish(&[Scope::WatchNow]);
        let body = next_event(&mut response.into_body()).await;
        assert!(
            body.contains("event: invalidate\n")
                && body.contains("id: 1\n")
                && body.contains(r#"{"id":1,"scopes":[{"kind":"watch-now"}]}"#),
            "{body}"
        );
    }

    #[tokio::test]
    async fn client_replays_events_after_its_last_event_id() {
        let hub = InvalidationHub::new();
        hub.publish(&[Scope::Watchlists]);
        hub.publish(&[Scope::LineupCustom { id: 9 }]);
        let response = open(hub, "/sync", Some("1")).await;
        let body = next_event(&mut response.into_body()).await;
        assert!(
            body.contains("event: invalidate\n")
                && body.contains("id: 2\n")
                && body.contains(r#"{"id":2,"scopes":[{"kind":"lineup-custom","id":9}]}"#)
                && !body.contains("watchlists"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn client_receives_a_full_refresh_when_its_last_event_id_is_behind_the_ring() {
        let hub = InvalidationHub::new();
        let published = RING_CAPACITY + 10;
        for _ in 0..published {
            hub.publish(&[Scope::Watchlists]);
        }
        let response = open(hub, "/sync", Some("1")).await;
        let body = next_event(&mut response.into_body()).await;
        assert!(
            body.contains("event: refresh\n")
                && body.contains(&format!("id: {published}\n"))
                && body.contains("data: {\"full\":true}\n")
                && !body.contains("event: invalidate"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn query_last_replays_when_the_header_is_absent_and_the_header_wins() {
        let hub = InvalidationHub::new();
        hub.publish(&[Scope::Watchlists]);
        hub.publish(&[Scope::Lineups]);
        hub.publish(&[Scope::WatchNow]);
        let query_body =
            next_event(&mut open(hub.clone(), "/sync?last=1", None).await.into_body()).await;
        assert!(
            query_body.contains("id: 2\n")
                && query_body.contains("lineups")
                && !query_body.contains("watch-now"),
            "{query_body}"
        );
        let header_body =
            next_event(&mut open(hub, "/sync?last=0", Some("2")).await.into_body()).await;
        assert!(
            header_body.contains("id: 3\n")
                && header_body.contains("watch-now")
                && !header_body.contains("lineups"),
            "{header_body}"
        );
    }

    #[tokio::test]
    async fn a_non_numeric_last_query_tails_new_events() {
        let hub = InvalidationHub::new();
        let response = open(hub.clone(), "/sync?last=later", None).await;
        hub.publish(&[Scope::WatchNow]);
        let body = next_event(&mut response.into_body()).await;
        assert!(
            body.contains("event: invalidate\n")
                && body.contains("id: 1\n")
                && !body.contains("event: refresh"),
            "{body}"
        );
    }

    #[tokio::test]
    async fn a_cursor_ahead_of_this_process_receives_a_full_refresh() {
        let hub = InvalidationHub::new();
        hub.publish(&[Scope::Watchlists]);
        let response = open(hub, "/sync", Some("40")).await;
        let body = next_event(&mut response.into_body()).await;
        assert!(
            body.contains("event: refresh\n")
                && body.contains("id: 1\n")
                && body.contains("data: {\"full\":true}\n")
                && !body.contains("event: invalidate"),
            "{body}"
        );
    }
}
