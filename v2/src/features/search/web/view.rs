use super::super::destination::{ListChoice, last_added_choices};
use super::DetailQuery;
use super::watchlists::{WatchlistChoices, watchlist_choices};
use crate::features::search::{
    DEPRECATED_MEDIA_MESSAGE, MediaSearchOutcome, SearchableMediaType, UnifiedMedia,
};
use crate::features::watchlists::WatchlistSummary;
use askama::Template;
use serde_json::{Value, json};

struct HitView {
    provider: String,
    provider_id: String,
    media_type: String,
    title: String,
    year: String,
    authors_label: String,
    overview: String,
    poster: String,
    backdrop: String,
    release_date: String,
    rating_label: String,
    has_poster: bool,
    has_rating: bool,
    high_rating: bool,
}

struct TabView {
    value: String,
    label: String,
    selected: bool,
}

pub(super) struct SearchView {
    query: String,
    media_type: String,
    next_page: u32,
    has_next: bool,
    notice: String,
    status_message: String,
    empty_hint: String,
    status_role: String,
    hits: Vec<HitView>,
    tabs: Vec<TabView>,
}

pub(super) struct CustomFormView {
    pub(super) title: String,
    pub(super) media_type: String,
    pub(super) year: String,
    pub(super) overview: String,
    pub(super) title_error: String,
    pub(super) year_error: String,
    pub(super) form_error: String,
}

impl Default for CustomFormView {
    fn default() -> Self {
        Self {
            title: String::new(),
            media_type: "movie".to_owned(),
            year: String::new(),
            overview: String::new(),
            title_error: String::new(),
            year_error: String::new(),
            form_error: String::new(),
        }
    }
}

pub(super) struct DetailView {
    provider: String,
    provider_id: String,
    media_type: String,
    type_label: String,
    title: String,
    year_label: String,
    release_date: String,
    overview: String,
    poster: String,
    backdrop: String,
    rating_label: String,
    has_poster: bool,
    has_backdrop: bool,
    notice_media: String,
    notice_items: String,
    has_notice: bool,
    selected: Option<ListChoice>,
    matches: Vec<ListChoice>,
    no_matches: bool,
    has_lists: bool,
}

#[derive(Template)]
#[template(path = "search.html")]
pub(super) struct SearchPage<'a> {
    pub(super) view: &'a SearchView,
    pub(super) custom_form: &'a CustomFormView,
    pub(super) nav: crate::features::PrimaryNav,
}

#[derive(Template)]
#[template(path = "search-screen.html")]
pub(super) struct SearchScreen<'a> {
    pub(super) view: &'a SearchView,
    pub(super) custom_form: &'a CustomFormView,
}

#[derive(Template)]
#[template(path = "custom-item-form.html")]
pub(super) struct CustomItemFormTemplate<'a> {
    pub(super) custom_form: &'a CustomFormView,
}

#[derive(Template)]
#[template(path = "search-results.html")]
pub(super) struct SearchResults<'a> {
    pub(super) view: &'a SearchView,
}

#[derive(Template)]
#[template(path = "search-detail.html")]
pub(super) struct SearchDetail<'a> {
    pub(super) view: &'a DetailView,
}

pub(super) fn search_view(
    query: &str,
    media_type: SearchableMediaType,
    outcome: &MediaSearchOutcome,
) -> SearchView {
    let (hits, total_pages, status_message, empty_hint) = match outcome {
        MediaSearchOutcome::Results {
            results,
            total_pages,
            ..
        } if results.is_empty() => (
            Vec::new(),
            *total_pages,
            "No results found".to_owned(),
            "Try adjusting your search terms".to_owned(),
        ),
        MediaSearchOutcome::Results {
            results,
            total_pages,
            ..
        } => (
            results.iter().map(hit_view).collect(),
            *total_pages,
            String::new(),
            String::new(),
        ),
        other => (
            Vec::new(),
            1,
            other.message().unwrap_or("").to_owned(),
            String::new(),
        ),
    };
    let page = outcome.page();
    let results = matches!(outcome, MediaSearchOutcome::Results { .. });
    SearchView {
        query: query.to_owned(),
        media_type: media_type.as_str().to_owned(),
        next_page: page.saturating_add(1),
        has_next: results && page < total_pages,
        notice: deprecation_notice(media_type),
        status_message,
        empty_hint,
        status_role: if matches!(outcome, MediaSearchOutcome::ProviderUnavailable { .. }) {
            "alert".to_owned()
        } else {
            "status".to_owned()
        },
        hits,
        tabs: tab_views(media_type),
    }
}

fn deprecation_notice(media_type: SearchableMediaType) -> String {
    if media_type.is_deprecated() {
        format!("{DEPRECATED_MEDIA_MESSAGE} Please switch to Movies, TV, Games, Books, or Comics.")
    } else {
        DEPRECATED_MEDIA_MESSAGE.to_owned()
    }
}

fn tab_views(selected: SearchableMediaType) -> Vec<TabView> {
    let active = if SearchableMediaType::tabs().contains(&selected) {
        selected
    } else {
        SearchableMediaType::Movie
    };
    SearchableMediaType::tabs()
        .iter()
        .copied()
        .map(|tab| TabView {
            value: tab.as_str().to_owned(),
            label: tab.label().to_owned(),
            selected: tab == active,
        })
        .collect()
}

fn hit_view(hit: &UnifiedMedia) -> HitView {
    let rating = hit.rating.filter(|rating| *rating > 0.0);
    let rating_label = rating
        .map(|rating| format!("{rating:.1}"))
        .unwrap_or_default();
    HitView {
        provider: hit.provider.as_str().to_owned(),
        provider_id: hit.id.clone(),
        media_type: hit.media_type.as_str().to_owned(),
        title: hit.title.clone(),
        year: hit.year.clone().unwrap_or_default(),
        authors_label: hit
            .authors
            .as_ref()
            .map(|authors| authors.join(", "))
            .unwrap_or_default(),
        overview: hit.overview.clone().unwrap_or_default(),
        poster: hit.poster.clone().unwrap_or_default(),
        backdrop: hit.backdrop.clone().unwrap_or_default(),
        release_date: hit.release_date.clone().unwrap_or_default(),
        rating_label,
        has_poster: hit.poster.as_ref().is_some_and(|poster| !poster.is_empty()),
        has_rating: rating.is_some(),
        high_rating: rating.is_some_and(|rating| rating >= 7.5),
    }
}

pub(super) fn detail_view(query: &DetailQuery, summaries: &[WatchlistSummary]) -> DetailView {
    let rating = query
        .rating
        .parse::<f64>()
        .ok()
        .filter(|rating| *rating > 0.0);
    let choices = last_added_choices(summaries);
    let has_lists = !choices.is_empty();
    let WatchlistChoices {
        selected,
        matches,
        no_matches,
    } = watchlist_choices(choices, "", None);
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
        selected,
        matches,
        no_matches,
        has_lists,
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

pub(super) fn detail_json(view: &DetailView) -> Value {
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
