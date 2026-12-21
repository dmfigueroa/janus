use axum::http::{HeaderMap, HeaderName, HeaderValue, Method};
use axum::{extract::*, middleware::Next, response::sse::*, response::*};
use futures::{Stream, StreamExt};
use serde::Serialize;
use std::{
    collections::VecDeque,
    convert::Infallible,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};
use tokio::sync::broadcast;

const RING_CAPACITY: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub(crate) enum Scope {
    Watchlists,
    Watchlist { id: i64 },
    Lineups,
    LineupCustom { id: i64 },
    WatchNow,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Invalidation {
    pub(crate) id: u64,
    pub(crate) scopes: Vec<Scope>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LiveFrame {
    Invalidate(Invalidation),
    Refresh { id: u64 },
}

impl LiveFrame {
    fn id(&self) -> u64 {
        match self {
            Self::Invalidate(event) => event.id,
            Self::Refresh { id } => *id,
        }
    }
}

type HubState = (u64, VecDeque<Invalidation>);

#[derive(Clone)]
pub(crate) struct InvalidationHub(Arc<(broadcast::Sender<Invalidation>, Mutex<HubState>)>);

struct Cursor {
    prelude: std::vec::IntoIter<LiveFrame>,
    receiver: broadcast::Receiver<Invalidation>,
    skip_through: u64,
    hub: InvalidationHub,
}

impl InvalidationHub {
    pub(crate) fn new() -> Self {
        let (live, _) = broadcast::channel(64);
        Self(Arc::new((live, Mutex::new((0, VecDeque::with_capacity(RING_CAPACITY))))))
    }

    pub(crate) fn publish(&self, scopes: &[Scope]) -> Option<u64> {
        if scopes.is_empty() {
            return None;
        }
        let mut state = self.lock();
        state.0 += 1;
        let event = Invalidation { id: state.0, scopes: scopes.to_vec() };
        state.1.push_back(event.clone());
        if state.1.len() > RING_CAPACITY {
            state.1.pop_front();
        }
        let _ = self.0.0.send(event);
        Some(state.0)
    }

    pub(crate) fn subscribe(&self, last_event_id: Option<u64>) -> impl Stream<Item = LiveFrame> + Send + use<> {
        let receiver = self.0.0.subscribe();
        let state = self.lock();
        let (prelude, skip_through) = replay(&state.1, state.0, last_event_id);
        drop(state);
        let cursor = Cursor { prelude: prelude.into_iter(), receiver, skip_through, hub: self.clone() };
        futures::stream::unfold(cursor, |mut cursor| async move {
            loop {
                if let Some(frame) = cursor.prelude.next() {
                    return Some((frame, cursor));
                }
                match cursor.receiver.recv().await {
                    Ok(event) if event.id > cursor.skip_through => return Some((LiveFrame::Invalidate(event), cursor)),
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        let id = cursor.hub.lock().0;
                        cursor.skip_through = id;
                        return Some((LiveFrame::Refresh { id }, cursor));
                    }
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        })
    }

    fn lock(&self) -> MutexGuard<'_, HubState> {
        self.0.1.lock().unwrap_or_else(|error| error.into_inner())
    }
}

fn replay(recent: &VecDeque<Invalidation>, latest: u64, last_event_id: Option<u64>) -> (Vec<LiveFrame>, u64) {
    let Some(last) = last_event_id else {
        return (Vec::new(), 0);
    };
    if last == latest {
        return (Vec::new(), latest);
    }
    if last > latest || recent.front().is_none_or(|oldest| oldest.id > last.saturating_add(1)) {
        return (vec![LiveFrame::Refresh { id: latest }], latest);
    }
    let prelude: Vec<_> = recent.iter().filter(|e| e.id > last).cloned().map(LiveFrame::Invalidate).collect();
    let skip_through = prelude.iter().map(LiveFrame::id).max().unwrap_or(last);
    (prelude, skip_through)
}

pub(crate) async fn events(
    State(hub): State<InvalidationHub>,

    RawQuery(query): RawQuery,

    headers: HeaderMap,
) -> Response {
    let last_query = query.as_deref().and_then(|raw| {
        raw.split('&')
            .find_map(|pair| pair.split_once('=').filter(|(k, v)| *k == "last" && !v.is_empty()).map(|(_, v)| v))
    });
    let cursor = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .or_else(|| last_query.and_then(|v| v.parse().ok()));
    let stream = hub.subscribe(cursor).map(|frame| {
        Ok::<_, Infallible>(match frame {
            LiveFrame::Invalidate(event) => Event::default()
                .event("invalidate")
                .id(event.id.to_string())
                .data(serde_json::to_string(&event).unwrap_or_else(|_| "{\"scopes\":[]}".to_owned())),
            LiveFrame::Refresh { id } => Event::default().event("refresh").id(id.to_string()).data("{\"full\":true}"),
        })
    });
    let mut response =
        Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("ping")).into_response();
    response.headers_mut().insert(HeaderName::from_static("x-accel-buffering"), HeaderValue::from_static("no"));
    response
}

pub(crate) async fn publish_mutations(State(hub): State<InvalidationHub>, request: Request, next: Next) -> Response {
    let scopes = scopes_for_mutation(request.method(), request.uri().path());
    let response = next.run(request).await;
    if let Some(scopes) = scopes
        && (response.status().is_success() || response.status().is_redirection())
    {
        hub.publish(&scopes);
    }
    response
}

pub(crate) fn scopes_for_mutation(method: &Method, path: &str) -> Option<Vec<Scope>> {
    if *method != Method::POST {
        return None;
    }
    let id = |seg: &str| seg.parse::<i64>().ok().filter(|&id| id > 0);
    let segments: Vec<_> = path.split('/').filter(|s| !s.is_empty()).collect();
    match segments.as_slice() {
        ["watchlists"] | ["search", "add" | "custom"] => Some(vec![Scope::Watchlists, Scope::WatchNow]),
        ["watchlists", "merge"] => Some(vec![Scope::Watchlists, Scope::WatchNow, Scope::Lineups]),
        ["watchlists", seg, "delete"] => {
            id(seg).map(|id| vec![Scope::Watchlists, Scope::Watchlist { id }, Scope::WatchNow, Scope::Lineups])
        }
        ["watchlists", seg, "view"] => id(seg).map(|id| vec![Scope::Watchlist { id }]),
        ["watchlists", seg, "reorder"] | ["watchlists", seg, "items", _] => {
            id(seg).map(|id| vec![Scope::Watchlist { id }, Scope::WatchNow])
        }
        ["watchlists", seg]
        | ["watchlists", seg, "pause" | "resume" | "skip" | "rotate" | "undo"]
        | ["watchlists", seg, "items", _, "move" | "move-parent"] => {
            id(seg).map(|id| vec![Scope::Watchlists, Scope::Watchlist { id }, Scope::WatchNow])
        }
        ["watchlists", seg, "items", _, _] => id(seg).map(|id| vec![Scope::Watchlist { id }, Scope::WatchNow]),
        ["rotations"] | ["rotations", "enable" | "move" | "reorder"] => Some(vec![Scope::Lineups, Scope::WatchNow]),
        ["rotations", "custom", seg] | ["rotations", "custom", seg, "delete"] => {
            id(seg).map(|id| vec![Scope::Lineups, Scope::LineupCustom { id }, Scope::WatchNow])
        }
        _ => None,
    }
}

pub(crate) fn scopes_for_tool(name: &str) -> Option<Vec<Scope>> {
    const LINEUP_TOOLS: &[&str] =
        &["create_lineups", "update_lineups", "delete_lineups", "set_lineup_watchlists", "reorder_lineups"];
    const LIST_TOOLS: &[&str] = &[
        "create_watchlists",
        "update_watchlists",
        "reorder_watchlist_items",
        "edit_watchlist_items",
        "set_watchlist_items_watched",
        "skip_watchlists",
        "remove_watchlist_items",
        "remove_watchlist_parents",
        "move_watchlist_items",
        "move_watchlist_parents",
        "add_media_to_watchlists",
        "add_custom_items_to_watchlists",
    ];
    if LINEUP_TOOLS.contains(&name) {
        Some(vec![Scope::Lineups, Scope::WatchNow])
    } else if matches!(name, "delete_watchlists" | "merge_watchlists") {
        Some(vec![Scope::Watchlists, Scope::WatchNow, Scope::Lineups])
    } else if LIST_TOOLS.contains(&name) {
        Some(vec![Scope::Watchlists, Scope::WatchNow])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        body::Body,
        http::{Request, StatusCode, header},
        routing::{get, post},
    };
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    fn invalidation(id: u64, scope: Scope) -> Option<LiveFrame> {
        Some(LiveFrame::Invalidate(Invalidation { id, scopes: vec![scope] }))
    }

    async fn open(hub: InvalidationHub, uri: &str, last_event_id: Option<&str>) -> Response {
        let mut req = Request::builder().uri(uri);
        if let Some(id) = last_event_id {
            req = req.header("last-event-id", id);
        }
        let res = Router::new()
            .route("/sync", get(events))
            .with_state(hub)
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "text/event-stream");
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-cache");
        assert_eq!(res.headers()["x-accel-buffering"], "no");
        res
    }

    async fn next_event(body: &mut Body) -> String {
        let mut out = String::new();
        while !out.contains("\n\n") {
            let frame = tokio::time::timeout(Duration::from_secs(2), body.frame())
                .await
                .expect("timeout")
                .expect("closed")
                .expect("frame");
            if let Ok(bytes) = frame.into_data() {
                out.push_str(std::str::from_utf8(&bytes).unwrap());
            }
        }
        out
    }

    #[test]
    fn mutation_and_tool_scope_routing() {
        for path in [
            "/watchlists",
            "/watchlists/merge",
            "/watchlists/4",
            "/watchlists/4/view",
            "/watchlists/4/reorder",
            "/watchlists/4/pause",
            "/watchlists/4/resume",
            "/watchlists/4/skip",
            "/watchlists/4/rotate",
            "/watchlists/4/undo",
            "/watchlists/4/delete",
            "/watchlists/4/items/8",
            "/watchlists/4/items/8/watched",
            "/watchlists/4/items/8/remove",
            "/watchlists/4/items/8/remove-parent",
            "/watchlists/4/items/8/move",
            "/watchlists/4/items/8/move-parent",
            "/search/add",
            "/search/custom",
            "/rotations",
            "/rotations/enable",
            "/rotations/move",
            "/rotations/reorder",
            "/rotations/custom/3",
            "/rotations/custom/3/delete",
        ] {
            assert!(scopes_for_mutation(&Method::POST, path).is_some(), "{path}");
        }
        assert!(scopes_for_mutation(&Method::GET, "/watchlists").is_none());
        assert!(scopes_for_mutation(&Method::POST, "/watchlists/0").is_none());
        assert!(scopes_for_mutation(&Method::POST, "/health/live").is_none());
        assert!(scopes_for_tool("list_watchlists").is_none());
        assert!(scopes_for_tool("search_media").is_none());
        assert_eq!(
            scopes_for_mutation(&Method::POST, "/watchlists/4/delete"),
            Some(vec![Scope::Watchlists, Scope::Watchlist { id: 4 }, Scope::WatchNow, Scope::Lineups])
        );
        assert_eq!(
            scopes_for_mutation(&Method::POST, "/rotations/custom/3"),
            Some(vec![Scope::Lineups, Scope::LineupCustom { id: 3 }, Scope::WatchNow])
        );
        assert_eq!(scopes_for_mutation(&Method::POST, "/watchlists/4/view"), Some(vec![Scope::Watchlist { id: 4 }]));
        assert_eq!(scopes_for_tool("merge_watchlists"), Some(vec![Scope::Watchlists, Scope::WatchNow, Scope::Lineups]));
        assert_eq!(scopes_for_tool("reorder_lineups"), Some(vec![Scope::Lineups, Scope::WatchNow]));
    }

    #[tokio::test]
    async fn rejected_post_does_not_publish() {
        let hub = InvalidationHub::new();
        let app = Router::new()
            .route("/watchlists", post(|| async { StatusCode::BAD_REQUEST }))
            .layer(axum::middleware::from_fn_with_state(hub.clone(), publish_mutations));
        let res = app
            .oneshot(Request::builder().method("POST").uri("/watchlists").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), std::pin::pin!(hub.subscribe(Some(0))).next())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn hub_publish_replay_and_refresh() {
        let hub = InvalidationHub::new();
        assert_eq!(hub.publish(&[]), None);
        assert_eq!(hub.publish(&[Scope::Watchlists]), Some(1));
        assert_eq!(hub.publish(&[Scope::Lineups]), Some(2));
        let mut live = std::pin::pin!(hub.subscribe(None));
        let id = hub.publish(&[Scope::WatchNow]).unwrap();
        assert_eq!(live.next().await, invalidation(id, Scope::WatchNow));
        let mut replayed = std::pin::pin!(hub.subscribe(Some(1)));
        assert_eq!(replayed.next().await, invalidation(2, Scope::Lineups));
        assert_eq!(replayed.next().await, invalidation(3, Scope::WatchNow));
        let mut ahead = std::pin::pin!(hub.subscribe(Some(40)));
        assert_eq!(ahead.next().await, Some(LiveFrame::Refresh { id: 3 }));
        hub.publish(&[Scope::WatchNow]);
        assert_eq!(ahead.next().await, invalidation(4, Scope::WatchNow));
        let full = InvalidationHub::new();
        let published = RING_CAPACITY + 10;
        for _ in 0..published {
            full.publish(&[Scope::Watchlists]);
        }
        let mut stale = std::pin::pin!(full.subscribe(Some(1)));
        assert_eq!(stale.next().await, Some(LiveFrame::Refresh { id: published as u64 }));
    }

    #[tokio::test]
    async fn sse_replay_query_header_and_refresh() {
        let hub = InvalidationHub::new();
        let res = open(hub.clone(), "/sync", Some("later")).await;
        hub.publish(&[Scope::WatchNow]);
        let body = next_event(&mut res.into_body()).await;
        assert!(
            body.contains("event: invalidate\n")
                && body.contains("id: 1\n")
                && body.contains(r#"{"id":1,"scopes":[{"kind":"watch-now"}]}"#)
        );
        hub.publish(&[Scope::LineupCustom { id: 9 }]);
        let body = next_event(&mut open(hub.clone(), "/sync", Some("1")).await.into_body()).await;
        assert!(body.contains("id: 2\n") && body.contains(r#"{"id":2,"scopes":[{"kind":"lineup-custom","id":9}]}"#));
        let q = next_event(&mut open(hub.clone(), "/sync?last=1", None).await.into_body()).await;
        assert!(q.contains("id: 2\n"));
        hub.publish(&[Scope::Watchlists]);
        let h = next_event(&mut open(hub.clone(), "/sync?last=0", Some("2")).await.into_body()).await;
        assert!(h.contains("id: 3\n") && h.contains("watchlists"));
        let res = open(hub.clone(), "/sync?last=later", None).await;
        hub.publish(&[Scope::WatchNow]);
        let tail = next_event(&mut res.into_body()).await;
        assert!(tail.contains("id: 4\n") && !tail.contains("event: refresh"));
        let ahead = next_event(&mut open(hub, "/sync", Some("40")).await.into_body()).await;
        assert!(
            ahead.contains("event: refresh\n")
                && ahead.contains("id: 4\n")
                && ahead.contains("data: {\"full\":true}\n")
        );
        let ring = InvalidationHub::new();
        let published = RING_CAPACITY + 10;
        for _ in 0..published {
            ring.publish(&[Scope::Watchlists]);
        }
        let body = next_event(&mut open(ring, "/sync", Some("1")).await.into_body()).await;
        assert!(body.contains("event: refresh\n") && body.contains(&format!("id: {published}\n")));
    }
}
