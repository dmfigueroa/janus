mod forms;

pub(crate) use forms::{custom_form, submit_custom_item};

use super::{
    DEPRECATED_MEDIA_MESSAGE, ListChoice, MediaSearchOutcome, SearchableMediaType, UnifiedMedia, last_added_choices,
    search_media,
};
use crate::AppState;
use crate::features::watchlists::WatchlistRecord;
use crate::features::watchlists::addition::{WatchlistWriteResult, add_custom_item, add_provider_media, new_custom_id};
use crate::http::{
    FormOrJson, Representation, ResponseFormat, ascii_json, htmx_notice_response, render_notification_oob,
    render_template, tpl, vary_response, with_api_vary,
};
use askama::Template;
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{Html, IntoResponse, Response},
};
use form_urlencoded::{Serializer, parse};
use forms::{AddForm, deserialize_optional_i64, parse_addition, parse_custom_web_addition};
use serde::Deserialize;
use serde_json::{Value, json};

tpl!(SearchPage<'a>, "search.html", view: &'a SearchView, custom_form: &'a CustomFormView, nav: crate::features::PrimaryNav);
tpl!(SearchScreen<'a>, "search-screen.html", view: &'a SearchView, custom_form: &'a CustomFormView);
tpl!(SearchResults<'a>, "search-results.html", view: &'a SearchView);
tpl!(SearchDetail<'a>, "search-detail.html", view: &'a DetailView);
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
        let (selected_id, selected_name, has_lists, has_multiple_lists) = resolve_destinations(&watchlists, preferred);
        self.watchlists = watchlists;
        self.selected_id = selected_id;
        self.anticipated_id = selected_id;
        self.selected_name = selected_name;
        self.has_lists = has_lists;
        self.has_multiple_lists = has_multiple_lists;
        self.insertion_position = if insertion == "beginning" { "beginning" } else { "end" }.to_owned();
        self
    }
    pub(super) fn beginning_selected(&self) -> bool {
        self.insertion_position == "beginning"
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
    notice_media: &'static str,
    notice_items: &'static str,
    has_notice: bool,
    watchlists: Vec<ListChoice>,
    selected_id: Option<i64>,
    anticipated_id: Option<i64>,
    selected_name: String,
    has_lists: bool,
    has_multiple_lists: bool,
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
        let outcome = search_media(&state.providers, &query.query, media_type, page).await;
        return vary_response(format, Json(search_json(&outcome)).into_response());
    }
    let is_screen = rep == Representation::Page
        || headers.get("hx-target").and_then(|value| value.to_str().ok()) == Some("search-screen");
    if is_screen {
        let (outcome, watchlists) =
            tokio::join!(search_media(&state.providers, &query.query, media_type, page), async {
                state.lists.records().await.map(|records| last_added_choices(&records)).unwrap_or_default()
            });
        let active = query.watchlist.and_then(|id| watchlists.iter().find(|choice| choice.id == id)).cloned();
        let view = search_view(query.query.trim(), media_type, &outcome, active);
        let custom_form = CustomFormView::for_context(query.query.trim(), media_type, watchlists, query.watchlist);
        if rep == Representation::Page {
            render(
                format,
                &SearchPage { view: &view, custom_form: &custom_form, nav: crate::features::PrimaryNav::search() },
            )
        } else {
            render(format, &SearchScreen { view: &view, custom_form: &custom_form })
        }
    } else {
        let (outcome, active_record) =
            tokio::join!(search_media(&state.providers, &query.query, media_type, page), async {
                match query.watchlist {
                    Some(id) => state.lists.record(id).await.ok().flatten(),
                    None => None,
                }
            });
        let view =
            search_view(query.query.trim(), media_type, &outcome, active_record.as_ref().map(ListChoice::from_record));
        render(format, &SearchResults { view: &view })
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
        return vary_response(format, Json(detail_json(&detail_view(&query, &[]))).into_response());
    }
    let records = match state.lists.records().await {
        Ok(records) => records,
        Err(error) => {
            eprintln!("Search watchlist load failed: {error}");
            return vary_response(
                format,
                (StatusCode::INTERNAL_SERVER_ERROR, "Unable to load watchlists. Please try again.").into_response(),
            );
        }
    };
    let view = detail_view(&query, &records);
    if rep == Representation::Html {
        let mut response = render(format, &SearchDetail { view: &view });
        if response.status() == StatusCode::OK
            && let Ok(value) = HeaderValue::from_str(&ascii_json(&json!({"dialog-open": "#search-dialog"}).to_string()))
        {
            response.headers_mut().insert(HeaderName::from_static("hx-trigger-after-swap"), value);
        }
        response
    } else {
        render(format, &SearchDetail { view: &view })
    }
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
    let records = match state.lists.records().await {
        Ok(records) => records,
        Err(error) => {
            eprintln!("Search watchlist filter failed: {error}");
            return vary_response(
                format,
                (StatusCode::INTERNAL_SERVER_ERROR, "Unable to load watchlists. Please try again.").into_response(),
            );
        }
    };
    let needle = query.q.trim().to_lowercase();
    let filtered: Vec<_> = last_added_choices(&records)
        .into_iter()
        .filter(|choice| needle.is_empty() || choice.name.to_lowercase().contains(&needle))
        .collect();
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

fn resolve_destinations(watchlists: &[ListChoice], preferred: Option<i64>) -> (Option<i64>, String, bool, bool) {
    let anticipated =
        preferred.and_then(|id| watchlists.iter().find(|list| list.id == id)).or_else(|| watchlists.first());
    (
        anticipated.map(|list| list.id),
        anticipated.map(|list| list.name.clone()).unwrap_or_default(),
        !watchlists.is_empty(),
        watchlists.len() > 1,
    )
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
    let rating = query.rating.parse::<f64>().ok().filter(|rating| *rating > 0.0);
    DetailView {
        provider: query.provider.clone(),
        provider_id: query.provider_id.clone(),
        media_type: query.media_type.clone(),
        type_label: if query.media_type == "tv" { "TV Series" } else { &query.media_type }.into(),
        title: query.title.clone(),
        year_label: if query.year.trim().is_empty() { "TBA" } else { &query.year }.into(),
        release_date: if query.release_date.trim().is_empty() { query.year.trim() } else { query.release_date.trim() }
            .into(),
        overview: query.overview.clone(),
        poster: query.poster.clone(),
        backdrop: query.backdrop.clone(),
        rating_label: rating.map_or_else(|| "N/A".into(), |value| format!("{value:.1}")),
        has_poster: !query.poster.trim().is_empty(),
        has_backdrop: !query.backdrop.trim().is_empty(),
        has_notice: !notice_media.is_empty(),
        notice_media,
        notice_items,
        watchlists,
        selected_id,
        anticipated_id: selected_id,
        selected_name,
        has_lists,
        has_multiple_lists,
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
    let raw_url = headers.get("hx-current-url")?.to_str().ok()?;
    let without_scheme =
        raw_url.split_once("://").map_or(raw_url, |(_, rest)| rest.find('/').map_or("", |index| &rest[index..]));
    let (path, query) = without_scheme.split('#').next()?.split_once('?')?;
    if path != "/search" {
        return None;
    }
    let pairs: Vec<(String, String)> =
        parse(query.as_bytes()).map(|(key, value)| (key.into_owned(), value.into_owned())).collect();
    if pairs.iter().find(|(key, _)| key == "watchlist")?.1.parse::<i64>().ok()? == watchlist_id {
        return None;
    }
    let record = state.lists.record(watchlist_id).await.ok()??;
    let (mut replaced, mut clear_href, mut media_type) =
        (Serializer::new(String::new()), Serializer::new(String::new()), "movie".to_owned());
    for (key, value) in &pairs {
        if key == "watchlist" {
            replaced.append_pair("watchlist", &watchlist_id.to_string());
        } else {
            replaced.append_pair(key, value);
            if key == "type" && !value.is_empty() {
                media_type.clone_from(value);
            }
            if key != "page" {
                clear_href.append_pair(key, value);
            }
        }
    }
    clear_href.append_pair("page", "1");
    let mut clear_get = Serializer::new(String::new());
    clear_get.append_pair("type", &media_type).append_pair("page", "1");
    Some(ScopedContextOob {
        id: watchlist_id,
        name: record.name,
        clear_href: format!("/search?{}", clear_href.finish()),
        clear_get: format!("/search?{}", clear_get.finish()),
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
        let status = if result.success() {
            StatusCode::OK
        } else {
            match result.code() {
                "not_found" => StatusCode::NOT_FOUND,
                "provider_unavailable" | "provider_not_configured" => StatusCode::SERVICE_UNAVAILABLE,
                "internal_error" => StatusCode::INTERNAL_SERVER_ERROR,
                _ => StatusCode::BAD_REQUEST,
            }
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
    response.headers_mut().insert(HeaderName::from_static("hx-reswap"), HeaderValue::from_static("none"));
    if let Ok(value) = HeaderValue::from_str(&ascii_json(trigger)) {
        response.headers_mut().insert(HeaderName::from_static("hx-trigger"), value);
    }
    if let Some(scoped) = scoped_context
        && let Ok(value) = HeaderValue::from_str(&scoped.replace_url)
    {
        response.headers_mut().insert(HeaderName::from_static("hx-replace-url"), value);
    }
    with_api_vary(response)
}

pub(super) fn render_status(format: ResponseFormat, status: StatusCode, template: &impl Template) -> Response {
    vary_response(format, render_template(status, template, "Unable to render search."))
}
pub(super) fn render(format: ResponseFormat, template: &impl Template) -> Response {
    render_status(format, StatusCode::OK, template)
}
pub(super) fn detail_json(view: &DetailView) -> Value {
    json!({
        "provider": view.provider, "providerId": view.provider_id, "mediaType": view.media_type, "title": view.title,
        "posterImage": view.has_poster.then_some(&view.poster), "year": view.year_label,
        "releaseDate": (!view.release_date.is_empty()).then_some(&view.release_date), "overview": view.overview,
    })
}
