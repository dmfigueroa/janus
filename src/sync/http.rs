use super::hub::{Invalidation, InvalidationHub, LiveFrame, Scope};
use super::scopes::scopes_for_mutation;
use axum::{
    extract::{RawQuery, State},
    http::{HeaderMap, HeaderName, HeaderValue},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use futures::StreamExt;
use serde::Serialize;
use std::{convert::Infallible, time::Duration};

pub(crate) async fn events(
    State(hub): State<InvalidationHub>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let stream = hub
        .subscribe(cursor(&headers, query_last(query.as_deref())))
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

pub(crate) trait PublishWrites {
    fn publish_writes(self, hub: InvalidationHub) -> Self;
}

impl<S> PublishWrites for axum::Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    fn publish_writes(self, hub: InvalidationHub) -> Self {
        self.layer(axum::middleware::from_fn_with_state(hub, publish_mutations))
    }
}

pub(crate) async fn publish_mutations(
    State(hub): State<InvalidationHub>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let response = next.run(request).await;
    let status = response.status();
    if (status.is_success() || status.is_redirection())
        && let Some(scopes) = scopes_for_mutation(&method, &path)
    {
        hub.publish(&scopes);
    }
    response
}

// A new EventSource cannot set Last-Event-ID. `last` is that cursor in the URL.
// The header wins when the browser reconnects the same stream.
fn query_last(query: Option<&str>) -> Option<&str> {
    query?.split('&').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        (name == "last" && !value.is_empty()).then_some(value)
    })
}

fn cursor(headers: &HeaderMap, last: Option<&str>) -> Option<u64> {
    headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok())
        .or_else(|| last.and_then(|value| value.parse().ok()))
}

fn frame_event(frame: LiveFrame) -> Event {
    match frame {
        LiveFrame::Invalidate(event) => Event::default()
            .event("invalidate")
            .id(event.id.get().to_string())
            .data(invalidate_data(&event)),
        LiveFrame::Refresh { id } => Event::default()
            .event("refresh")
            .id(id.get().to_string())
            .data("{\"full\":true}"),
    }
}

fn invalidate_data(event: &Invalidation) -> String {
    let body = InvalidateBody {
        id: event.id.get(),
        scopes: event.scopes.iter().map(ScopeBody::from).collect(),
    };
    serde_json::to_string(&body).unwrap_or_else(|_| "{\"scopes\":[]}".to_owned())
}

#[derive(Serialize)]
struct InvalidateBody {
    id: u64,
    scopes: Vec<ScopeBody>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum ScopeBody {
    Watchlists,
    Watchlist { id: i64 },
    Lineups,
    LineupCustom { id: i64 },
    WatchNow,
}

impl From<&Scope> for ScopeBody {
    fn from(scope: &Scope) -> Self {
        match scope {
            Scope::Watchlists => Self::Watchlists,
            Scope::Watchlist(id) => Self::Watchlist { id: *id },
            Scope::Lineups => Self::Lineups,
            Scope::LineupCustom(id) => Self::LineupCustom { id: *id },
            Scope::WatchNow => Self::WatchNow,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::hub::{InvalidationHub, RING_CAPACITY, Scope};
    use super::events;
    use super::publish_mutations;
    use axum::{
        Router,
        body::Body,
        http::{Request, StatusCode, header},
        routing::{get, post},
    };
    use futures::StreamExt;
    use http_body_util::BodyExt;
    use std::time::Duration;
    use tower::ServiceExt;

    fn router(hub: InvalidationHub) -> Router {
        Router::new().route("/sync", get(events)).with_state(hub)
    }

    async fn open(app: Router, uri: &str, last_event_id: Option<&str>) -> axum::response::Response {
        let mut request = Request::builder().uri(uri);
        if let Some(last_event_id) = last_event_id {
            request = request.header("last-event-id", last_event_id);
        }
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
                .expect("timed out waiting for an SSE frame")
                .expect("SSE body closed")
                .expect("SSE frame");
            if let Ok(bytes) = frame.into_data() {
                collected.push_str(std::str::from_utf8(&bytes).unwrap());
            }
        }
        collected
    }

    #[tokio::test]
    async fn client_receives_a_later_invalidation_when_last_event_id_is_not_a_number() {
        let hub = InvalidationHub::new();
        let response = open(router(hub.clone()), "/sync", Some("later")).await;
        hub.publish(&[Scope::WatchNow]);
        let body = next_event(&mut response.into_body()).await;

        assert!(body.contains("event: invalidate\n"), "{body}");
        assert!(body.contains("id: 1\n"), "{body}");
        assert!(
            body.contains(r#"{"id":1,"scopes":[{"kind":"watch-now"}]}"#),
            "{body}"
        );
    }

    #[tokio::test]
    async fn client_replays_events_after_its_last_event_id() {
        let hub = InvalidationHub::new();
        hub.publish(&[Scope::Watchlists]);
        hub.publish(&[Scope::LineupCustom(9)]);
        let response = open(router(hub), "/sync", Some("1")).await;
        let body = next_event(&mut response.into_body()).await;

        assert!(body.contains("event: invalidate\n"), "{body}");
        assert!(body.contains("id: 2\n"), "{body}");
        assert!(
            body.contains(r#"{"id":2,"scopes":[{"kind":"lineup-custom","id":9}]}"#),
            "{body}"
        );
        assert!(!body.contains("watchlists"), "{body}");
    }

    #[tokio::test]
    async fn client_receives_a_full_refresh_when_its_last_event_id_is_behind_the_ring() {
        let hub = InvalidationHub::new();
        let published = RING_CAPACITY + 10;
        for _ in 0..published {
            hub.publish(&[Scope::Watchlists]);
        }
        let response = open(router(hub), "/sync", Some("1")).await;
        let body = next_event(&mut response.into_body()).await;
        let latest = published as u64;

        assert!(body.contains("event: refresh\n"), "{body}");
        assert!(body.contains(&format!("id: {latest}\n")), "{body}");
        assert!(body.contains("data: {\"full\":true}\n"), "{body}");
        assert!(!body.contains("event: invalidate"), "{body}");
    }

    #[tokio::test]
    async fn query_last_replays_when_the_header_is_absent_and_the_header_wins() {
        let hub = InvalidationHub::new();
        hub.publish(&[Scope::Watchlists]);
        hub.publish(&[Scope::Lineups]);
        hub.publish(&[Scope::WatchNow]);

        let query_only = open(router(hub.clone()), "/sync?last=1", None).await;
        let query_body = next_event(&mut query_only.into_body()).await;
        assert!(query_body.contains("id: 2\n"), "{query_body}");
        assert!(query_body.contains("lineups"), "{query_body}");
        assert!(!query_body.contains("watch-now"), "{query_body}");

        let header_wins = open(router(hub), "/sync?last=0", Some("2")).await;
        let header_body = next_event(&mut header_wins.into_body()).await;
        assert!(header_body.contains("id: 3\n"), "{header_body}");
        assert!(header_body.contains("watch-now"), "{header_body}");
        assert!(!header_body.contains("lineups"), "{header_body}");
    }

    #[tokio::test]
    async fn a_non_numeric_last_query_tails_new_events() {
        let hub = InvalidationHub::new();
        let response = open(router(hub.clone()), "/sync?last=later", None).await;
        hub.publish(&[Scope::WatchNow]);
        let body = next_event(&mut response.into_body()).await;

        assert!(body.contains("event: invalidate\n"), "{body}");
        assert!(body.contains("id: 1\n"), "{body}");
        assert!(!body.contains("event: refresh"), "{body}");
    }

    #[tokio::test]
    async fn a_cursor_ahead_of_this_process_receives_a_full_refresh() {
        let hub = InvalidationHub::new();
        hub.publish(&[Scope::Watchlists]);
        let response = open(router(hub), "/sync", Some("40")).await;
        let body = next_event(&mut response.into_body()).await;

        assert!(body.contains("event: refresh\n"), "{body}");
        assert!(body.contains("id: 1\n"), "{body}");
        assert!(body.contains("data: {\"full\":true}\n"), "{body}");
        assert!(!body.contains("event: invalidate"), "{body}");
    }

    #[tokio::test]
    async fn a_rejected_post_does_not_publish() {
        let hub = InvalidationHub::new();
        let app = Router::new()
            .route("/watchlists", post(|| async { StatusCode::BAD_REQUEST }))
            .layer(axum::middleware::from_fn_with_state(
                hub.clone(),
                publish_mutations,
            ));
        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/watchlists")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let pending = tokio::time::timeout(
            Duration::from_millis(50),
            std::pin::pin!(hub.subscribe(Some(0))).next(),
        )
        .await;
        assert!(pending.is_err());
    }
}
