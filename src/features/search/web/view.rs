use super::DetailQuery;
use crate::features::search::{
    DEPRECATED_MEDIA_MESSAGE, ListChoice, MediaSearchOutcome, SearchableMediaType, UnifiedMedia,
    last_added_choices,
};
use crate::features::watchlists::WatchlistRecord;
use crate::features::watchlists::addition::new_custom_id;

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

pub(super) struct SearchView {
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

pub(super) fn search_view(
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
    let active = if SearchableMediaType::tabs().contains(&media_type) {
        media_type
    } else {
        SearchableMediaType::Movie
    };
    SearchView {
        query: query.to_owned(),
        media_type: media_type.as_str().to_owned(),
        next_page: page.saturating_add(1),
        has_next: matches!(outcome, MediaSearchOutcome::Results { .. }) && page < total_pages,
        notice: if media_type.is_deprecated() {
            format!(
                "{DEPRECATED_MEDIA_MESSAGE} Please switch to Movies, TV, Games, Books, or Comics."
            )
        } else {
            DEPRECATED_MEDIA_MESSAGE.to_owned()
        },
        status_message,
        empty_hint,
        status_role: if matches!(outcome, MediaSearchOutcome::ProviderUnavailable { .. }) {
            "alert"
        } else {
            "status"
        }
        .into(),
        hits,
        tabs: SearchableMediaType::tabs()
            .iter()
            .copied()
            .map(|tab| TabView {
                value: tab.as_str().into(),
                label: tab.label().into(),
                selected: tab == active,
            })
            .collect(),
        active_watchlist,
    }
}

fn hit_view(h: &UnifiedMedia) -> HitView {
    let rating = h.rating.filter(|r| *r > 0.0);
    HitView {
        provider: h.provider.as_str().into(),
        provider_id: h.id.clone(),
        media_type: h.media_type.as_str().into(),
        title: h.title.clone(),
        year: h.year.clone().unwrap_or_default(),
        authors_label: h.authors.as_ref().map(|a| a.join(", ")).unwrap_or_default(),
        overview: h.overview.clone().unwrap_or_default(),
        poster: h.poster.clone().unwrap_or_default(),
        backdrop: h.backdrop.clone().unwrap_or_default(),
        release_date: h.release_date.clone().unwrap_or_default(),
        rating_label: rating.map(|r| format!("{r:.1}")).unwrap_or_default(),
        has_poster: h.poster.as_ref().is_some_and(|p| !p.is_empty()),
        has_rating: rating.is_some(),
        high_rating: rating.is_some_and(|r| r >= 7.5),
    }
}

fn resolve_destinations(
    watchlists: &[ListChoice],
    preferred: Option<i64>,
) -> (Option<i64>, String, bool, bool) {
    let anticipated = preferred
        .and_then(|id| watchlists.iter().find(|list| list.id == id))
        .or_else(|| watchlists.first());
    (
        anticipated.map(|list| list.id),
        anticipated
            .map(|list| list.name.clone())
            .unwrap_or_default(),
        !watchlists.is_empty(),
        watchlists.len() > 1,
    )
}

#[derive(Default)]
pub(super) struct CustomFormView {
    pub(super) provider_id: String,
    pub(super) title: String,
    pub(super) media_type: String,
    pub(super) year: String,
    pub(super) overview: String,
    pub(super) title_error: String,
    pub(super) year_error: String,
    pub(super) form_error: String,
    pub(super) watchlists: Vec<ListChoice>,
    pub(super) selected_id: Option<i64>,
    pub(super) anticipated_id: Option<i64>,
    pub(super) selected_name: String,
    pub(super) insertion_position: String,
    pub(super) has_lists: bool,
    pub(super) has_multiple_lists: bool,
}

impl CustomFormView {
    pub(super) fn for_context(
        query: &str,
        media_type: SearchableMediaType,
        watchlists: Vec<ListChoice>,
        preferred: Option<i64>,
    ) -> Self {
        let default_type = match media_type {
            SearchableMediaType::Book => "book",
            SearchableMediaType::Game => "game",
            SearchableMediaType::Comic => "comic",
            _ => "movie",
        };
        Self {
            provider_id: new_custom_id(),
            title: query.trim().to_owned(),
            media_type: default_type.to_owned(),
            ..Self::default()
        }
        .with_destinations(watchlists, preferred, "end")
    }

    pub(super) fn with_destinations(
        mut self,
        watchlists: Vec<ListChoice>,
        preferred: Option<i64>,
        insertion: &str,
    ) -> Self {
        let (selected_id, selected_name, has_lists, has_multiple_lists) =
            resolve_destinations(&watchlists, preferred);
        self.watchlists = watchlists;
        self.selected_id = selected_id;
        self.anticipated_id = selected_id;
        self.selected_name = selected_name;
        self.has_lists = has_lists;
        self.has_multiple_lists = has_multiple_lists;
        self.insertion_position = if insertion == "beginning" {
            "beginning"
        } else {
            "end"
        }
        .to_owned();
        self
    }

    pub(super) fn beginning_selected(&self) -> bool {
        self.insertion_position == "beginning"
    }
}

pub(super) struct DetailView {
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

pub(super) fn detail_view(query: &DetailQuery, records: &[WatchlistRecord]) -> DetailView {
    let watchlists = last_added_choices(records);
    let (selected_id, selected_name, has_lists, has_multiple_lists) =
        resolve_destinations(&watchlists, query.watchlist);
    let (notice_media, notice_items) = match query.media_type.as_str() {
        "tv" => ("a TV show", "episodes"),
        "anime" => ("an anime", "episodes"),
        "comic" => ("a comic", "issues/volumes"),
        "manga" => ("a manga", "issues/volumes"),
        _ => ("", ""),
    };
    let rating = query.rating.parse::<f64>().ok().filter(|r| *r > 0.0);
    let type_label = if query.media_type == "tv" {
        "TV Series"
    } else {
        &query.media_type
    };
    let year_label = if query.year.trim().is_empty() {
        "TBA"
    } else {
        &query.year
    };
    let release = if query.release_date.trim().is_empty() {
        query.year.trim()
    } else {
        query.release_date.trim()
    };
    DetailView {
        provider: query.provider.clone(),
        provider_id: query.provider_id.clone(),
        media_type: query.media_type.clone(),
        type_label: type_label.into(),
        title: query.title.clone(),
        year_label: year_label.into(),
        release_date: release.into(),
        overview: query.overview.clone(),
        poster: query.poster.clone(),
        backdrop: query.backdrop.clone(),
        rating_label: rating.map_or_else(|| "N/A".into(), |r| format!("{r:.1}")),
        has_poster: !query.poster.trim().is_empty(),
        has_backdrop: !query.backdrop.trim().is_empty(),
        has_notice: !notice_media.is_empty(),
        notice_media: notice_media.into(),
        notice_items: notice_items.into(),
        watchlists,
        selected_id,
        anticipated_id: selected_id,
        selected_name,
        has_lists,
        has_multiple_lists,
    }
}
