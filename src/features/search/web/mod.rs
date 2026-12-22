mod forms;

use super::*;
use crate::AppState;
use crate::features::watchlists::addition::{WatchlistWriteResult, add_custom_item, add_provider_media, new_custom_id};
use crate::http::*;
use askama::Template;
use axum::{
    Json,
    extract::*,
    http::{HeaderMap, StatusCode},
    response::*,
};
use form_urlencoded::{Serializer, parse};
use forms::{AddForm, deserialize_optional_i64, parse_addition, parse_custom_web_addition};
pub(crate) use forms::{custom_form, submit_custom_item};
use serde::Deserialize;
use serde_json::{Value, json};

tpl!(SearchPage<'a>, "search.html", view: &'a SearchView, custom_form: &'a CustomFormView, nav: crate::features::PrimaryNav);

tpl!(SearchScreen<'a>, "search-screen.html", view: &'a SearchView, custom_form: &'a CustomFormView);

tpl!(SearchResults<'a>, "search-results.html", view: &'a SearchView);

tpl!(SearchDetail<'a>, "search-detail.html", view: &'a DetailView<'a>);

tpl!(SearchWatchlistOptions<'a>, "search-watchlist-options.html", watchlists: &'a [ListChoice], selected_id: &'a Option<i64>, anticipated_id: &'a Option<i64>, options_id: &'a str, label_id: &'a str);

tpl!(SearchAlert<'a>, "search-add-alert.html", message: &'a str);

tpl!(SearchSavedOob<'a>, "search-saved-oob.html", watchlist_id: i64, scoped_context: Option<&'a ScopedContextOob>);

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct SearchQuery {
    query: String,
    #[serde(rename = "type")]
    media_type: String,
    page: Option<i64>,
    #[serde(deserialize_with = "deserialize_optional_i64")]
    watchlist: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct DetailQuery {
    pub(super) provider: String,
    pub(super) provider_id: String,
    pub(super) media_type: String,
    pub(super) title: String,
    pub(super) year: String,
    pub(super) release_date: String,
    pub(super) overview: String,
    pub(super) poster: String,
    pub(super) backdrop: String,
    pub(super) rating: String,
    #[serde(deserialize_with = "deserialize_optional_i64")]
    pub(super) watchlist: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct WatchlistFilterQuery {
    q: String,
    watchlist_id: Option<i64>,
    anticipated_id: Option<i64>,
    scope: String,
}

#[derive(Default)]
pub(super) struct Destinations {
    pub(super) watchlists: Vec<ListChoice>,
    pub(super) selected_id: Option<i64>,
    pub(super) selected_name: String,
}

impl Destinations {
    pub(super) fn from_choices(watchlists: Vec<ListChoice>, preferred: Option<i64>) -> Self {
        let anticipated =
            preferred.and_then(|id| watchlists.iter().find(|list| list.id == id)).or_else(|| watchlists.first());
        let selected_id = anticipated.map(|list| list.id);
        let selected_name = anticipated.map(|list| list.name.clone()).unwrap_or_default();
        Self { watchlists, selected_id, selected_name }
    }

    pub(super) fn has_lists(&self) -> bool {
        !self.watchlists.is_empty()
    }

    pub(super) fn has_multiple(&self) -> bool {
        self.watchlists.len() > 1
    }
}

pub(super) struct HitView {
    provider: &'static str,
    provider_id: String,
    media_type: &'static str,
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
    value: &'static str,
    label: &'static str,
    selected: bool,
}

struct SearchView {
    query: String,
    media_type: &'static str,
    next_page: u32,
    has_next: bool,
    notice: String,
    status_message: String,
    empty_hint: &'static str,
    status_role: &'static str,
    hits: Vec<HitView>,
    tabs: Vec<TabView>,
    active_watchlist: Option<ListChoice>,
}

impl SearchView {
    fn active_watchlist_id(&self) -> Option<i64> {
        self.active_watchlist.as_ref().map(|list| list.id)
    }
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
    pub(super) destinations: Destinations,
    pub(super) insertion_position: String,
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
            destinations: Destinations::from_choices(watchlists, preferred),
            insertion_position: "end".to_owned(),
            ..Self::default()
        }
    }

    pub(super) fn beginning_selected(&self) -> bool {
        self.insertion_position == "beginning"
    }
}

pub(super) struct DetailView<'a> {
    pub(super) query: &'a DetailQuery,
    pub(super) rating_label: String,
    pub(super) destinations: Destinations,
}

impl<'a> DetailView<'a> {
    pub(super) fn new(query: &'a DetailQuery, choices: Vec<ListChoice>) -> Self {
        let rating = query.rating.parse::<f64>().ok().filter(|rating| *rating > 0.0);
        Self {
            query,
            rating_label: rating.map_or_else(|| "N/A".into(), |value| format!("{value:.1}")),
            destinations: Destinations::from_choices(choices, query.watchlist),
        }
    }

    fn has_poster(&self) -> bool {
        !self.query.poster.trim().is_empty()
    }

    fn has_backdrop(&self) -> bool {
        !self.query.backdrop.trim().is_empty()
    }

    fn type_label(&self) -> &str {
        if self.query.media_type == "tv" { "TV Series" } else { &self.query.media_type }
    }

    fn year_label(&self) -> &str {
        if self.query.year.trim().is_empty() { "TBA" } else { &self.query.year }
    }

    fn release_date(&self) -> &str {
        if self.query.release_date.trim().is_empty() { self.query.year.trim() } else { self.query.release_date.trim() }
    }

    fn notice(&self) -> Option<(&'static str, &'static str)> {
        match self.query.media_type.as_str() {
            "tv" => Some(("a TV show", "episodes")),
            "anime" => Some(("an anime", "episodes")),
            "comic" => Some(("a comic", "issues/volumes")),
            "manga" => Some(("a manga", "issues/volumes")),
            _ => None,
        }
    }
}

pub(super) struct ScopedContextOob {
    id: i64,
    name: String,
    clear_href: String,
    clear_get: String,
    replace_url: String,
}

pub(crate) async fn search(
    State(state): State<AppState>,

    format: ResponseFormat,

    headers: HeaderMap,

    Query(query): Query<SearchQuery>,
) -> Response {
    let media_type = SearchableMediaType::parse(&query.media_type).unwrap_or(SearchableMediaType::Movie);
    let page = query.page.unwrap_or(1);
    let rep = format.representation();
    if rep == Representation::Json {
        return vary_response(
            format,
            Json(search_json(&search_media(&state.providers, &query.query, media_type, page).await)).into_response(),
        );
    }
    let is_screen = rep == Representation::Page
        || headers.get("hx-target").and_then(|value| value.to_str().ok()) == Some("search-screen");
    let preferred: Vec<i64> = query.watchlist.into_iter().collect();
    let (outcome, watchlists) = tokio::join!(search_media(&state.providers, &query.query, media_type, page), async {
        if is_screen {
            load_destination_choices(&state.lists, "", &preferred, MAX_DESTINATION_CHOICES).await.unwrap_or_default()
        } else if let Some(id) = query.watchlist {
            state
                .lists
                .record(id)
                .await
                .ok()
                .flatten()
                .map(|record| vec![ListChoice::from_record(&record)])
                .unwrap_or_default()
        } else {
            Vec::new()
        }
    });
    let active = query.watchlist.and_then(|id| watchlists.iter().find(|choice| choice.id == id)).cloned();
    let view = search_view(query.query.trim(), media_type, &outcome, active);
    if !is_screen {
        return render(format, &SearchResults { view: &view });
    }
    let custom_form = CustomFormView::for_context(query.query.trim(), media_type, watchlists, query.watchlist);
    if rep == Representation::Page {
        render(
            format,
            &SearchPage { view: &view, custom_form: &custom_form, nav: crate::features::PrimaryNav::search() },
        )
    } else {
        render(format, &SearchScreen { view: &view, custom_form: &custom_form })
    }
}

pub(crate) async fn detail(
    State(state): State<AppState>,

    format: ResponseFormat,

    Query(query): Query<DetailQuery>,
) -> Response {
    if query.title.trim().is_empty() || query.provider_id.trim().is_empty() {
        return vary_response(format, (StatusCode::BAD_REQUEST, "Invalid media.").into_response());
    }
    let rep = format.representation();
    if rep == Representation::Json {
        return vary_response(format, Json(detail_json(&DetailView::new(&query, Vec::new()))).into_response());
    }
    let preferred: Vec<i64> = query.watchlist.into_iter().collect();
    let choices = match load_destination_choices(&state.lists, "", &preferred, MAX_DESTINATION_CHOICES).await {
        Ok(choices) => choices,
        Err(error) => {
            eprintln!("Search watchlist load failed: {error}");
            return vary_response(
                format,
                (StatusCode::INTERNAL_SERVER_ERROR, "Unable to load watchlists. Please try again.").into_response(),
            );
        }
    };
    let mut response = render(format, &SearchDetail { view: &DetailView::new(&query, choices) });
    if rep == Representation::Html && response.status() == StatusCode::OK {
        set_header(
            &mut response,
            "hx-trigger-after-swap",
            &ascii_json(&json!({"dialog-open": "#search-dialog"}).to_string()),
        );
    }
    response
}

pub(crate) async fn add(
    State(state): State<AppState>,

    format: ResponseFormat,

    headers: HeaderMap,

    FormOrJson(form): FormOrJson<AddForm>,
) -> Response {
    let (quick_add, watchlist_id) = (form.quick_add, form.watchlist_id);
    let result = if form.provider == "custom" {
        match parse_custom_web_addition(form) {
            Ok(addition) => add_custom_item(&state.lists, &addition).await,
            Err(rejection) => rejection,
        }
    } else {
        match parse_addition(form) {
            Ok(addition) => add_provider_media(&state.lists, &state.providers, &addition).await,
            Err(rejection) => rejection,
        }
    };
    let scoped = if result.success() && format.representation() != Representation::Json {
        resolve_scoped_context(&state, &headers, watchlist_id).await
    } else {
        None
    };
    add_response(format, &result, quick_add, watchlist_id, scoped.as_ref())
}

pub(crate) async fn watchlists(
    State(state): State<AppState>,

    format: ResponseFormat,

    Query(query): Query<WatchlistFilterQuery>,
) -> Response {
    let preferred: Vec<i64> = query.watchlist_id.into_iter().chain(query.anticipated_id).collect();
    let filtered = match load_destination_choices(&state.lists, &query.q, &preferred, MAX_DESTINATION_CHOICES).await {
        Ok(filtered) => filtered,
        Err(error) => {
            eprintln!("Search watchlist filter failed: {error}");
            return vary_response(
                format,
                (StatusCode::INTERNAL_SERVER_ERROR, "Unable to load watchlists. Please try again.").into_response(),
            );
        }
    };
    let (options_id, label_id) = if query.scope == "custom" {
        ("custom-watchlist-options", "custom-watchlist-field-label")
    } else {
        ("search-watchlist-options", "search-watchlist-field-label")
    };
    render(
        format,
        &SearchWatchlistOptions {
            watchlists: &filtered,
            selected_id: &query.watchlist_id,
            anticipated_id: &query.anticipated_id,
            options_id,
            label_id,
        },
    )
}

fn search_view(
    query: &str,

    media_type: SearchableMediaType,

    outcome: &MediaSearchOutcome,

    active_watchlist: Option<ListChoice>,
) -> SearchView {
    let (hits, total_pages, status_message, empty_hint) = match outcome {
        MediaSearchOutcome::Results { results, total_pages, .. } if results.is_empty() => {
            (Vec::new(), *total_pages, "No results found".to_owned(), "Try adjusting your search terms")
        }
        MediaSearchOutcome::Results { results, total_pages, .. } => {
            (results.iter().map(hit_view).collect(), *total_pages, String::new(), "")
        }
        other => (Vec::new(), 1, other.message().unwrap_or("").to_owned(), ""),
    };
    let page = outcome.page();
    let active =
        if SearchableMediaType::tabs().contains(&media_type) { media_type } else { SearchableMediaType::Movie };
    SearchView {
        query: query.to_owned(),
        media_type: media_type.as_str(),
        next_page: page.saturating_add(1),
        has_next: matches!(outcome, MediaSearchOutcome::Results { .. }) && page < total_pages,
        notice: if media_type.is_deprecated() {
            format!("{DEPRECATED_MEDIA_MESSAGE} Please switch to Movies, TV, Games, Books, or Comics.")
        } else {
            DEPRECATED_MEDIA_MESSAGE.to_owned()
        },
        status_message,
        empty_hint,
        status_role: if matches!(outcome, MediaSearchOutcome::ProviderUnavailable { .. }) { "alert" } else { "status" },
        hits,
        tabs: SearchableMediaType::tabs()
            .iter()
            .copied()
            .map(|tab| TabView { value: tab.as_str(), label: tab.label(), selected: tab == active })
            .collect(),
        active_watchlist,
    }
}

fn hit_view(hit: &UnifiedMedia) -> HitView {
    let rating = hit.rating.filter(|rating| *rating > 0.0);
    HitView {
        provider: hit.provider.as_str(),
        provider_id: hit.id.clone(),
        media_type: hit.media_type.as_str(),
        title: hit.title.clone(),
        year: hit.year.clone().unwrap_or_default(),
        authors_label: hit.authors.as_ref().map(|authors| authors.join(", ")).unwrap_or_default(),
        overview: hit.overview.clone().unwrap_or_default(),
        poster: hit.poster.clone().unwrap_or_default(),
        backdrop: hit.backdrop.clone().unwrap_or_default(),
        release_date: hit.release_date.clone().unwrap_or_default(),
        rating_label: rating.map(|value| format!("{value:.1}")).unwrap_or_default(),
        has_poster: hit.poster.as_ref().is_some_and(|poster| !poster.is_empty()),
        has_rating: rating.is_some(),
        high_rating: rating.is_some_and(|value| value >= 7.5),
    }
}

fn search_json(outcome: &MediaSearchOutcome) -> Value {
    match outcome {
        MediaSearchOutcome::Results { results, page, total_pages, total_results } => json!({
            "success": true,
            "results": results.iter().map(|hit| {
                let mut value = json!({"provider": hit.provider.as_str(), "providerId": hit.id, "mediaType": hit.media_type.as_str(), "title": hit.title, "posterImage": hit.poster});
                for (key, field) in [("releaseDate", &hit.release_date), ("year", &hit.year), ("overview", &hit.overview)] {
                    if let Some(text) = field { value[key] = Value::String(text.clone()); }
                }
                if let Some(authors) = &hit.authors { value["authors"] = json!(authors); }
                value
            }).collect::<Vec<_>>(),
            "page": page, "totalPages": total_pages, "totalResults": total_results,
        }),
        rejected => json!({"success": false, "code": rejected.status(), "message": rejected.message().unwrap_or("")}),
    }
}

pub(super) async fn resolve_scoped_context(
    state: &AppState,

    headers: &HeaderMap,

    watchlist_id: i64,
) -> Option<ScopedContextOob> {
    let raw = headers.get("hx-current-url")?.to_str().ok()?;
    let rel = raw.split_once("://").map_or(raw, |(_, rest)| rest.find('/').map_or("", |i| &rest[i..]));
    let (path, query) = rel.split('#').next()?.split_once('?')?;
    if path != "/search" {
        return None;
    }
    let pairs: Vec<_> = parse(query.as_bytes()).map(|(key, value)| (key.into_owned(), value.into_owned())).collect();
    if pairs.iter().find(|(key, _)| key == "watchlist")?.1.parse::<i64>().ok()? == watchlist_id {
        return None;
    }
    let record = state.lists.record(watchlist_id).await.ok()??;
    let (mut replaced, mut clear_href, mut media_type) =
        (Serializer::new(String::new()), Serializer::new(String::new()), "movie");
    for (key, value) in &pairs {
        if key == "watchlist" {
            replaced.append_pair("watchlist", &watchlist_id.to_string());
        } else {
            replaced.append_pair(key, value);
            if key == "type" && !value.is_empty() {
                media_type = value;
            }
            if key != "page" {
                clear_href.append_pair(key, value);
            }
        }
    }
    clear_href.append_pair("page", "1");
    let clear_get = Serializer::new(String::new()).append_pair("type", media_type).append_pair("page", "1").finish();
    Some(ScopedContextOob {
        id: watchlist_id,
        name: record.name,
        clear_href: format!("/search?{}", clear_href.finish()),
        clear_get: format!("/search?{clear_get}"),
        replace_url: format!("/search?{}", replaced.finish()),
    })
}

pub(super) fn add_response(
    format: ResponseFormat,

    result: &WatchlistWriteResult,

    quick_add: bool,

    watchlist_id: i64,

    scoped: Option<&ScopedContextOob>,
) -> Response {
    if format.representation() == Representation::Json {
        let status = match (result.success(), result.code()) {
            (true, _) => StatusCode::OK,
            (_, "not_found") => StatusCode::NOT_FOUND,
            (_, "provider_unavailable" | "provider_not_configured") => StatusCode::SERVICE_UNAVAILABLE,
            (_, "internal_error") => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::BAD_REQUEST,
        };
        return vary_response(format, (status, Json(json!({ "success": result.success(), "code": result.code(), "message": result.message(), "affectedCount": result.affected_count() }))).into_response());
    }
    if result.success() {
        let trigger =
            json!({"dialog-close": "#search-dialog", "search-added": {"message": result.message()}}).to_string();
        return vary_response(format, saved_with_oob(&trigger, result.message(), watchlist_id, scoped));
    }
    if quick_add {
        return vary_response(format, htmx_notice_response(None, result.message()));
    }
    render(format, &SearchAlert { message: result.message() })
}

pub(super) fn custom_saved_response(message: &str, watchlist_id: i64, scoped: Option<&ScopedContextOob>) -> Response {
    let trigger =
        json!({"dialog-close": "#custom-item-dialog", "custom-item-created": {}, "search-added": {"message": message}})
            .to_string();
    saved_with_oob(&trigger, message, watchlist_id, scoped)
}

fn saved_with_oob(
    trigger: &str,

    message: &str,

    watchlist_id: i64,

    scoped_context: Option<&ScopedContextOob>,
) -> Response {
    let Ok(notice) = render_notification_oob(message, None) else {
        return with_api_vary((StatusCode::INTERNAL_SERVER_ERROR, "Unable to render notification.").into_response());
    };
    let Ok(oob) = (SearchSavedOob { watchlist_id, scoped_context }).render() else {
        return htmx_notice_response(Some(trigger), message);
    };
    let mut response = (StatusCode::OK, Html(format!("{notice}{oob}"))).into_response();
    set_header(&mut response, "hx-reswap", "none");
    set_header(&mut response, "hx-trigger", &ascii_json(trigger));
    if let Some(scoped) = scoped_context {
        set_header(&mut response, "hx-replace-url", &scoped.replace_url);
    }
    with_api_vary(response)
}

pub(super) fn render_status(format: ResponseFormat, status: StatusCode, template: &impl Template) -> Response {
    vary_response(format, render_template(status, template, "Unable to render search."))
}

pub(super) fn render(format: ResponseFormat, template: &impl Template) -> Response {
    render_status(format, StatusCode::OK, template)
}

pub(super) fn detail_json(view: &DetailView<'_>) -> Value {
    let release = view.release_date();
    json!({
        "provider": view.query.provider, "providerId": view.query.provider_id, "mediaType": view.query.media_type, "title": view.query.title,
        "posterImage": view.has_poster().then_some(&view.query.poster), "year": view.year_label(),
        "releaseDate": (!release.is_empty()).then_some(release), "overview": view.query.overview,
    })
}
