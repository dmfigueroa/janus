mod hub;
mod sse;

pub(crate) use hub::InvalidationHub;
pub(crate) use sse::events;

use axum::{http::Method, response::Response};
use serde::Serialize;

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
    pub(crate) fn id(&self) -> u64 {
        match self {
            Self::Invalidate(event) => event.id,
            Self::Refresh { id } => *id,
        }
    }
}

pub(crate) async fn publish_mutations(
    axum::extract::State(hub): axum::extract::State<InvalidationHub>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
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
    let id = |segment: &str| segment.parse::<i64>().ok().filter(|id| *id > 0);
    let segments: Vec<_> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect();
    match segments.as_slice() {
        ["watchlists"] | ["search", "add" | "custom"] => {
            Some(vec![Scope::Watchlists, Scope::WatchNow])
        }
        ["watchlists", "merge"] => Some(vec![Scope::Watchlists, Scope::WatchNow, Scope::Lineups]),
        ["watchlists", seg, "delete"] => id(seg).map(|id| {
            vec![
                Scope::Watchlists,
                Scope::Watchlist { id },
                Scope::WatchNow,
                Scope::Lineups,
            ]
        }),
        ["watchlists", seg, "view"] => id(seg).map(|id| vec![Scope::Watchlist { id }]),
        ["watchlists", seg, "reorder"] | ["watchlists", seg, "items", _] => {
            id(seg).map(|id| vec![Scope::Watchlist { id }, Scope::WatchNow])
        }
        ["watchlists", seg]
        | [
            "watchlists",
            seg,
            "pause" | "resume" | "skip" | "rotate" | "undo",
        ]
        | ["watchlists", seg, "items", _, "move" | "move-parent"] => {
            id(seg).map(|id| vec![Scope::Watchlists, Scope::Watchlist { id }, Scope::WatchNow])
        }
        ["watchlists", seg, "items", _, _] => {
            id(seg).map(|id| vec![Scope::Watchlist { id }, Scope::WatchNow])
        }
        ["rotations"] | ["rotations", "enable" | "move" | "reorder"] => {
            Some(vec![Scope::Lineups, Scope::WatchNow])
        }
        ["rotations", "custom", seg] | ["rotations", "custom", seg, "delete"] => {
            id(seg).map(|id| vec![Scope::Lineups, Scope::LineupCustom { id }, Scope::WatchNow])
        }
        _ => None,
    }
}

pub(crate) fn scopes_for_tool(name: &str) -> Option<Vec<Scope>> {
    match name {
        "create_lineups"
        | "update_lineups"
        | "delete_lineups"
        | "set_lineup_watchlists"
        | "reorder_lineups" => Some(vec![Scope::Lineups, Scope::WatchNow]),
        "delete_watchlists" | "merge_watchlists" => {
            Some(vec![Scope::Watchlists, Scope::WatchNow, Scope::Lineups])
        }
        "create_watchlists"
        | "update_watchlists"
        | "reorder_watchlist_items"
        | "edit_watchlist_items"
        | "set_watchlist_items_watched"
        | "skip_watchlists"
        | "remove_watchlist_items"
        | "remove_watchlist_parents"
        | "move_watchlist_items"
        | "move_watchlist_parents"
        | "add_media_to_watchlists"
        | "add_custom_items_to_watchlists" => Some(vec![Scope::Watchlists, Scope::WatchNow]),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        body::Body,
        http::{Request, StatusCode},
        routing::post,
    };
    use futures::StreamExt;
    use std::time::Duration;
    use tower::ServiceExt;

    #[test]
    fn post_routes_that_change_watchlists_or_lineups_publish_scopes() {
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
    }

    #[test]
    fn reads_and_unknown_posts_do_not_publish() {
        assert!(scopes_for_mutation(&Method::GET, "/watchlists").is_none());
        assert!(scopes_for_mutation(&Method::POST, "/watchlists/0").is_none());
        assert!(scopes_for_mutation(&Method::POST, "/health/live").is_none());
        assert!(scopes_for_tool("list_watchlists").is_none());
        assert!(scopes_for_tool("search_media").is_none());
    }

    #[test]
    fn delete_and_lineup_membership_name_the_affected_scopes() {
        assert_eq!(
            scopes_for_mutation(&Method::POST, "/watchlists/4/delete"),
            Some(vec![
                Scope::Watchlists,
                Scope::Watchlist { id: 4 },
                Scope::WatchNow,
                Scope::Lineups
            ])
        );
        assert_eq!(
            scopes_for_mutation(&Method::POST, "/rotations/custom/3"),
            Some(vec![
                Scope::Lineups,
                Scope::LineupCustom { id: 3 },
                Scope::WatchNow
            ])
        );
        assert_eq!(
            scopes_for_mutation(&Method::POST, "/watchlists/4/view"),
            Some(vec![Scope::Watchlist { id: 4 }])
        );
        assert_eq!(
            scopes_for_tool("merge_watchlists"),
            Some(vec![Scope::Watchlists, Scope::WatchNow, Scope::Lineups])
        );
        assert_eq!(
            scopes_for_tool("reorder_lineups"),
            Some(vec![Scope::Lineups, Scope::WatchNow])
        );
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
        assert!(
            tokio::time::timeout(
                Duration::from_millis(50),
                std::pin::pin!(hub.subscribe(Some(0))).next()
            )
            .await
            .is_err()
        );
    }
}
