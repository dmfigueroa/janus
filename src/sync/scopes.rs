use super::model::Scope;
use axum::http::Method;

pub(crate) fn scopes_for_mutation(method: &Method, path: &str) -> Option<Vec<Scope>> {
    if *method != Method::POST {
        return None;
    }
    let segments = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    match segments.as_slice() {
        ["watchlists"] | ["search", "add" | "custom"] => Some(lists_and_now()),
        ["watchlists", "merge"] => Some(deleted_list()),
        ["watchlists", id, "delete"] => numeric_id(id).map(deleted_watchlist),
        ["watchlists", id, "view"] => numeric_id(id).map(|id| vec![Scope::Watchlist(id)]),
        ["watchlists", id, action] if card_action(action) => numeric_id(id).map(listed_watchlist),
        ["watchlists", id, "reorder"] => numeric_id(id).map(detail_and_now),
        ["watchlists", id] => numeric_id(id).map(listed_watchlist),
        ["watchlists", id, "items", _, "move" | "move-parent"] => {
            numeric_id(id).map(listed_watchlist)
        }
        ["watchlists", id, "items", _] | ["watchlists", id, "items", _, _] => {
            numeric_id(id).map(detail_and_now)
        }
        ["rotations"] | ["rotations", "enable" | "move" | "reorder"] => Some(lineups_and_now()),
        ["rotations", "custom", id] | ["rotations", "custom", id, "delete"] => {
            numeric_id(id).map(|id| vec![Scope::Lineups, Scope::LineupCustom(id), Scope::WatchNow])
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
        | "reorder_lineups" => Some(lineups_and_now()),
        "delete_watchlists" | "merge_watchlists" => Some(deleted_list()),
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
        | "add_custom_items_to_watchlists" => Some(lists_and_now()),
        _ => None,
    }
}

fn numeric_id(segment: &str) -> Option<i64> {
    let id = segment.parse::<i64>().ok()?;
    (id > 0).then_some(id)
}

fn lists_and_now() -> Vec<Scope> {
    vec![Scope::Watchlists, Scope::WatchNow]
}

fn lineups_and_now() -> Vec<Scope> {
    vec![Scope::Lineups, Scope::WatchNow]
}

fn deleted_list() -> Vec<Scope> {
    vec![Scope::Watchlists, Scope::WatchNow, Scope::Lineups]
}

fn detail_and_now(id: i64) -> Vec<Scope> {
    vec![Scope::Watchlist(id), Scope::WatchNow]
}

fn listed_watchlist(id: i64) -> Vec<Scope> {
    vec![Scope::Watchlists, Scope::Watchlist(id), Scope::WatchNow]
}

fn deleted_watchlist(id: i64) -> Vec<Scope> {
    vec![
        Scope::Watchlists,
        Scope::Watchlist(id),
        Scope::WatchNow,
        Scope::Lineups,
    ]
}

fn card_action(action: &str) -> bool {
    matches!(action, "pause" | "resume" | "skip" | "rotate" | "undo")
}

#[cfg(test)]
mod tests {
    use super::{scopes_for_mutation, scopes_for_tool};
    use crate::sync::model::Scope;
    use axum::http::Method;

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
                Scope::Watchlist(4),
                Scope::WatchNow,
                Scope::Lineups,
            ])
        );
        assert_eq!(
            scopes_for_mutation(&Method::POST, "/rotations/custom/3"),
            Some(vec![
                Scope::Lineups,
                Scope::LineupCustom(3),
                Scope::WatchNow,
            ])
        );
        assert_eq!(
            scopes_for_mutation(&Method::POST, "/watchlists/4/view"),
            Some(vec![Scope::Watchlist(4)])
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
}
