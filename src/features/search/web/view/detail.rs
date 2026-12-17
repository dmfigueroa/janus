use super::super::DetailQuery;
use crate::features::search::destination::{ListChoice, anticipated_choice, last_added_choices};
use crate::features::watchlists::WatchlistSummary;
use serde_json::{Value, json};

pub(in crate::features::search::web) struct DetailView {
    pub(super) provider: String,
    pub(super) provider_id: String,
    pub(super) media_type: String,
    pub(super) type_label: String,
    pub(super) title: String,
    pub(super) year_label: String,
    pub(super) release_date: String,
    pub(super) overview: String,
    pub(super) poster: String,
    pub(super) backdrop: String,
    pub(super) rating_label: String,
    pub(super) has_poster: bool,
    pub(super) has_backdrop: bool,
    pub(super) notice_media: String,
    pub(super) notice_items: String,
    pub(super) has_notice: bool,
    pub(super) watchlists: Vec<ListChoice>,
    pub(super) selected_id: Option<i64>,
    pub(super) anticipated_id: Option<i64>,
    pub(super) selected_name: String,
    pub(super) has_lists: bool,
    pub(super) has_multiple_lists: bool,
}

pub(in crate::features::search::web) fn detail_view(
    query: &DetailQuery,
    summaries: &[WatchlistSummary],
) -> DetailView {
    let rating = query
        .rating
        .parse::<f64>()
        .ok()
        .filter(|rating| *rating > 0.0);
    let watchlists = last_added_choices(summaries.iter().map(|summary| &summary.watchlist));
    let anticipated = anticipated_choice(&watchlists, query.watchlist);
    let selected_id = anticipated.map(|list| list.id);
    let selected_name = anticipated
        .map(|list| list.name.clone())
        .unwrap_or_default();
    let has_lists = !watchlists.is_empty();
    let has_multiple_lists = watchlists.len() > 1;
    let (notice_media, notice_items) = addition_notice(&query.media_type);
    DetailView {
        provider: query.provider.clone(),
        provider_id: query.provider_id.clone(),
        media_type: query.media_type.clone(),
        type_label: type_label(&query.media_type).to_owned(),
        title: query.title.clone(),
        year_label: if query.year.trim().is_empty() {
            "TBA".to_owned()
        } else {
            query.year.clone()
        },
        release_date: if query.release_date.trim().is_empty() {
            query.year.trim().to_owned()
        } else {
            query.release_date.trim().to_owned()
        },
        overview: query.overview.clone(),
        poster: query.poster.clone(),
        backdrop: query.backdrop.clone(),
        rating_label: rating
            .map(|rating| format!("{rating:.1}"))
            .unwrap_or_else(|| "N/A".to_owned()),
        has_poster: !query.poster.trim().is_empty(),
        has_backdrop: !query.backdrop.trim().is_empty(),
        has_notice: notice_media.is_some(),
        notice_media: notice_media.unwrap_or("").to_owned(),
        notice_items: notice_items.unwrap_or("").to_owned(),
        has_lists,
        has_multiple_lists,
        selected_id,
        anticipated_id: selected_id,
        selected_name,
        watchlists,
    }
}

fn type_label(media_type: &str) -> &str {
    if media_type == "tv" {
        "TV Series"
    } else {
        media_type
    }
}

fn addition_notice(media_type: &str) -> (Option<&'static str>, Option<&'static str>) {
    match media_type {
        "tv" => (Some("a TV show"), Some("episodes")),
        "anime" => (Some("an anime"), Some("episodes")),
        "comic" => (Some("a comic"), Some("issues/volumes")),
        "manga" => (Some("a manga"), Some("issues/volumes")),
        _ => (None, None),
    }
}

pub(in crate::features::search::web) fn detail_json(view: &DetailView) -> Value {
    json!({
        "provider": view.provider,
        "providerId": view.provider_id,
        "mediaType": view.media_type,
        "title": view.title,
        "posterImage": if view.has_poster { Value::String(view.poster.clone()) } else { Value::Null },
        "year": view.year_label,
        "releaseDate": if view.release_date.is_empty() { Value::Null } else { Value::String(view.release_date.clone()) },
        "overview": view.overview,
    })
}
