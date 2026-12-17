use crate::features::search::destination::ListChoice;
use crate::features::search::{
    DEPRECATED_MEDIA_MESSAGE, MediaSearchOutcome, SearchableMediaType, UnifiedMedia,
};

pub(super) struct HitView {
    pub(super) provider: String,
    pub(super) provider_id: String,
    pub(super) media_type: String,
    pub(super) title: String,
    pub(super) year: String,
    pub(super) authors_label: String,
    pub(super) overview: String,
    pub(super) poster: String,
    pub(super) backdrop: String,
    pub(super) release_date: String,
    pub(super) rating_label: String,
    pub(super) has_poster: bool,
    pub(super) has_rating: bool,
    pub(super) high_rating: bool,
}

pub(super) struct TabView {
    pub(super) value: String,
    pub(super) label: String,
    pub(super) selected: bool,
}

pub(in crate::features::search::web) struct SearchView {
    pub(super) query: String,
    pub(super) media_type: String,
    pub(super) next_page: u32,
    pub(super) has_next: bool,
    pub(super) notice: String,
    pub(super) status_message: String,
    pub(super) empty_hint: String,
    pub(super) status_role: String,
    pub(super) hits: Vec<HitView>,
    pub(super) tabs: Vec<TabView>,
    pub(super) active_watchlist: Option<ListChoice>,
}

impl SearchView {
    pub(super) fn active_watchlist_id(&self) -> Option<i64> {
        self.active_watchlist.as_ref().map(|list| list.id)
    }
}

pub(in crate::features::search::web) fn search_view(
    query: &str,
    media_type: SearchableMediaType,
    outcome: &MediaSearchOutcome,
    active_watchlist: Option<ListChoice>,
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
        active_watchlist,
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
