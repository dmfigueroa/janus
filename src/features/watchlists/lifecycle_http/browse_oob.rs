use super::super::browse::{BrowseCard, BrowseView};
use askama::Template;

#[derive(Template)]
#[template(path = "watchlist-browse-rotate-oob.html")]
struct BrowseRotateOob<'a> {
    watchlist_id: i64,
    updated_card: Option<&'a BrowseCard>,
    update_lifecycle: bool,
    view: &'a BrowseView,
}

pub(super) fn render_browse_rotate_oob(
    watchlist_id: i64,
    view: &BrowseView,
    action: &str,
) -> Result<String, askama::Error> {
    let updated_card = view
        .primary_cards()
        .iter()
        .find(|card| card.id == watchlist_id);
    let update_lifecycle = updated_card.is_none() && !view.is_search() && action == "watched";
    BrowseRotateOob {
        watchlist_id,
        updated_card,
        update_lifecycle,
        view,
    }
    .render()
}
