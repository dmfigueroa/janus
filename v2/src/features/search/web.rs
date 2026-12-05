//! `/v2/search` page, result fragment, detail sheet, and add form.
//!
//! The sheet is the search hit the browser already has. Adding a title calls
//! the addition operation, which finishes provider HTTP before the write.

use super::destination::{ListChoice, last_added_choices};
use crate::features::watchlists::addition::{
    CustomItemAddition, CustomItemKind, CustomMediaType, InsertionIntent, InsertionPosition,
    MediaAddition, WatchlistWriteResult, WriteFailure, add_custom_item, add_provider_media,
    new_custom_id,
};
use crate::features::watchlists::{ItemTitle, ReleaseDate, WatchlistSummary};
use crate::http::{FormOrJson, Representation, ResponseFormat};
use crate::integrations::{comicvine, google_books, rawg};
use crate::{AppState, features::search};
use askama::Template;
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use search::{DEPRECATED_MEDIA_MESSAGE, MediaSearchOutcome, SearchableMediaType, UnifiedMedia};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize, Default)]
pub(crate) struct SearchQuery {
    #[serde(default)]
    query: String,
    #[serde(default, rename = "type")]
    media_type: String,
    #[serde(default)]
    page: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DetailQuery {
    #[serde(default)]
    provider: String,
    #[serde(default)]
    provider_id: String,
    #[serde(default)]
    media_type: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    year: String,
    #[serde(default)]
    release_date: String,
    #[serde(default)]
    overview: String,
    #[serde(default)]
    poster: String,
    #[serde(default)]
    backdrop: String,
    #[serde(default)]
    rating: String,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CustomItemFormInput {
    #[serde(default)]
    title: String,
    #[serde(default)]
    media_type: String,
    #[serde(default)]
    year: String,
    #[serde(default)]
    overview: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AddForm {
    watchlist_id: i64,
    provider: String,
    #[serde(default)]
    provider_id: String,
    media_type: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    year: String,
    #[serde(default)]
    release_date: String,
    #[serde(default)]
    parent_title: String,
    #[serde(default)]
    episode: String,
    #[serde(default)]
    insertion_position: String,
    #[serde(default)]
    reference_item_id: Option<i64>,
}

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

struct SearchView {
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

struct CustomFormView {
    title: String,
    media_type: String,
    year: String,
    overview: String,
    title_error: String,
    year_error: String,
    form_error: String,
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

struct DetailView {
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
    watchlists: Vec<ListChoice>,
    has_lists: bool,
}

#[derive(Template)]
#[template(path = "search.html")]
struct SearchPage<'a> {
    view: &'a SearchView,
    custom_form: &'a CustomFormView,
    nav: crate::features::PrimaryNav,
}

#[derive(Template)]
#[template(path = "search-screen.html")]
struct SearchScreen<'a> {
    view: &'a SearchView,
    custom_form: &'a CustomFormView,
}

#[derive(Template)]
#[template(path = "custom-item-form.html")]
struct CustomItemFormTemplate<'a> {
    custom_form: &'a CustomFormView,
}

#[derive(Template)]
#[template(path = "search-results.html")]
struct SearchResults<'a> {
    view: &'a SearchView,
}

#[derive(Template)]
#[template(path = "search-detail.html")]
struct SearchDetail<'a> {
    view: &'a DetailView,
}

#[derive(Template)]
#[template(path = "search-add-alert.html")]
struct SearchAlert<'a> {
    message: &'a str,
}

/// Full search document, a screen or results fragment, or the JSON envelope.
pub(crate) async fn search(
    State(state): State<AppState>,
    format: ResponseFormat,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Response {
    let media_type =
        SearchableMediaType::parse(&query.media_type).unwrap_or(SearchableMediaType::Movie);
    let page = query.page.unwrap_or(1);
    let outcome = search::search_media(&state.providers, &query.query, media_type, page).await;
    let view = search_view(query.query.trim(), media_type, &outcome);
    let custom_form = CustomFormView::default();
    match format.representation() {
        Representation::Json => vary(format, Json(search_json(&outcome)).into_response()),
        Representation::Page => render(
            format,
            SearchPage {
                view: &view,
                custom_form: &custom_form,
                nav: crate::features::PrimaryNav::search(),
            },
        ),
        Representation::Html
            if headers
                .get("hx-target")
                .and_then(|value| value.to_str().ok())
                == Some("search-screen") =>
        {
            render(
                format,
                SearchScreen {
                    view: &view,
                    custom_form: &custom_form,
                },
            )
        }
        Representation::Html => render(format, SearchResults { view: &view }),
    }
}

/// Detail sheet for one search hit. The hit fields are the sheet; TMDB is not called again.
pub(crate) async fn detail(
    State(state): State<AppState>,
    format: ResponseFormat,
    Query(query): Query<DetailQuery>,
) -> Response {
    if query.title.trim().is_empty() || query.provider_id.trim().is_empty() {
        return vary(
            format,
            (StatusCode::BAD_REQUEST, "Invalid media.").into_response(),
        );
    }
    let summaries = match state.lists.all_summaries().await {
        Ok(summaries) => summaries,
        Err(error) => {
            eprintln!("Search watchlist load failed: {error}");
            return vary(
                format,
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to load watchlists. Please try again.",
                )
                    .into_response(),
            );
        }
    };
    let view = detail_view(&query, &summaries);
    match format.representation() {
        Representation::Json => vary(format, Json(detail_json(&view)).into_response()),
        Representation::Page | Representation::Html => render(format, SearchDetail { view: &view }),
    }
}

pub(crate) async fn prepare_custom_item(
    State(state): State<AppState>,
    format: ResponseFormat,
    FormOrJson(input): FormOrJson<CustomItemFormInput>,
) -> Response {
    let media_type = match normalize_creatable_media_type(&input.media_type) {
        Some(media_type) => media_type,
        None => {
            if format.representation() == Representation::Json {
                return add_response(format, &validation("Invalid custom item."));
            }
            let form = CustomFormView {
                title: input.title,
                media_type: "movie".to_owned(),
                year: input.year,
                overview: input.overview,
                title_error: String::new(),
                year_error: String::new(),
                form_error: "Invalid media type.".to_owned(),
            };
            return render(format, CustomItemFormTemplate { custom_form: &form });
        }
    };
    let title = match ItemTitle::parse(&input.title) {
        Ok(title) => title,
        Err(error) => {
            if format.representation() == Representation::Json {
                return add_response(format, &validation(error.message()));
            }
            let form = CustomFormView {
                title: input.title,
                media_type: media_type.to_owned(),
                year: input.year,
                overview: input.overview,
                title_error: error.message().to_owned(),
                year_error: String::new(),
                form_error: String::new(),
            };
            return render(format, CustomItemFormTemplate { custom_form: &form });
        }
    };
    let trimmed_year = input.year.trim();
    let release_date = if trimmed_year.is_empty() {
        None
    } else {
        match ReleaseDate::parse(trimmed_year) {
            Ok(date) => Some(date),
            Err(error) => {
                if format.representation() == Representation::Json {
                    return add_response(format, &validation(error.message()));
                }
                let form = CustomFormView {
                    title: input.title,
                    media_type: media_type.to_owned(),
                    year: input.year,
                    overview: input.overview,
                    title_error: String::new(),
                    year_error: error.message().to_owned(),
                    form_error: String::new(),
                };
                return render(format, CustomItemFormTemplate { custom_form: &form });
            }
        }
    };
    let summaries = match state.lists.all_summaries().await {
        Ok(summaries) => summaries,
        Err(error) => {
            eprintln!("Custom item watchlist load failed: {error}");
            return vary(
                format,
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to load watchlists. Please try again.",
                )
                    .into_response(),
            );
        }
    };
    let release_date_text = release_date
        .as_ref()
        .map(|date| date.as_str().to_owned())
        .unwrap_or_default();
    let display_year = release_date
        .as_ref()
        .map(|date| date.as_str()[..4].to_owned())
        .unwrap_or_default();
    let detail_query = DetailQuery {
        provider: "custom".to_owned(),
        provider_id: new_custom_id(),
        media_type: media_type.to_owned(),
        title: title.into_inner(),
        year: display_year,
        release_date: release_date_text,
        overview: input.overview.trim().to_owned(),
        poster: String::new(),
        backdrop: String::new(),
        rating: String::new(),
    };
    let view = detail_view(&detail_query, &summaries);
    if format.representation() == Representation::Json {
        return vary(format, Json(detail_json(&view)).into_response());
    }
    let mut response = render(format, SearchDetail { view: &view });
    response.headers_mut().insert(
        HeaderName::from_static("hx-retarget"),
        HeaderValue::from_static("#search-dialog"),
    );
    response.headers_mut().insert(
        HeaderName::from_static("hx-reswap"),
        HeaderValue::from_static("innerHTML"),
    );
    response.headers_mut().insert(
        HeaderName::from_static("hx-trigger"),
        HeaderValue::from_static("{\"custom-item-created\":{}}"),
    );
    response
}

/// HTMX success is `204` plus `search-added`; failures swap an alert.
pub(crate) async fn add(
    State(state): State<AppState>,
    format: ResponseFormat,
    FormOrJson(form): FormOrJson<AddForm>,
) -> Response {
    if form.provider == "custom" {
        let addition = match parse_custom_web_addition(form) {
            Ok(addition) => addition,
            Err(result) => return add_response(format, &result),
        };
        let result = add_custom_item(&state.lists, &addition).await;
        return add_response(format, &result);
    }
    let addition = match parse_addition(form) {
        Ok(addition) => addition,
        Err(result) => return add_response(format, &result),
    };
    let result = add_provider_media(&state.lists, &state.providers, &addition).await;
    add_response(format, &result)
}

fn search_view(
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

fn detail_view(query: &DetailQuery, summaries: &[WatchlistSummary]) -> DetailView {
    let rating = query
        .rating
        .parse::<f64>()
        .ok()
        .filter(|rating| *rating > 0.0);
    let watchlists = last_added_choices(summaries);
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
        has_lists: !watchlists.is_empty(),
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

fn search_json(outcome: &MediaSearchOutcome) -> Value {
    match outcome {
        MediaSearchOutcome::Results {
            results,
            page,
            total_pages,
            total_results,
        } => json!({
            "success": true,
            "results": results.iter().map(hit_json).collect::<Vec<_>>(),
            "page": page,
            "totalPages": total_pages,
            "totalResults": total_results,
        }),
        rejected => json!({
            "success": false,
            "code": rejected.status(),
            "message": rejected.message().unwrap_or(""),
        }),
    }
}

fn hit_json(hit: &UnifiedMedia) -> Value {
    let mut value = json!({
        "provider": hit.provider.as_str(),
        "providerId": hit.id,
        "mediaType": hit.media_type.as_str(),
        "title": hit.title,
        "posterImage": hit.poster,
    });
    if let Some(release_date) = &hit.release_date {
        value["releaseDate"] = Value::String(release_date.clone());
    }
    if let Some(year) = &hit.year {
        value["year"] = Value::String(year.clone());
    }
    if let Some(overview) = &hit.overview {
        value["overview"] = Value::String(overview.clone());
    }
    if let Some(authors) = &hit.authors {
        value["authors"] = json!(authors);
    }
    value
}

fn detail_json(view: &DetailView) -> Value {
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

fn normalize_creatable_media_type(value: &str) -> Option<&'static str> {
    match value.trim() {
        "" | "movie" => Some("movie"),
        "tv" => Some("tv"),
        "book" => Some("book"),
        "game" => Some("game"),
        "comic" => Some("comic"),
        _ => None,
    }
}

fn parse_custom_web_addition(form: AddForm) -> Result<CustomItemAddition, WatchlistWriteResult> {
    if form.watchlist_id <= 0 {
        return Err(validation("Invalid custom item addition."));
    }
    let title = ItemTitle::parse(&form.title).map_err(|error| validation(error.message()))?;
    let media_type = CustomMediaType::parse(form.media_type.trim())
        .ok_or_else(|| validation("Invalid custom item addition."))?;
    let year = parse_optional_release_date(&form.year)?;
    let release_date = parse_optional_release_date(&form.release_date)?;
    let position =
        parse_position_with_message(&form.insertion_position, "Invalid custom item addition.")?;
    let reference_item_id = match form.reference_item_id {
        Some(id) if id <= 0 => return Err(validation("Invalid custom item addition.")),
        other => other,
    };
    if position.is_some_and(InsertionPosition::is_anchor) && reference_item_id.is_none() {
        return Err(validation(
            "referenceItemId is required when insertionPosition is before or after.",
        ));
    }
    if !position.is_some_and(InsertionPosition::is_anchor) && reference_item_id.is_some() {
        return Err(validation(
            "referenceItemId may only be set when insertionPosition is before or after.",
        ));
    }
    let parent_title = non_empty_trimmed(&form.parent_title);
    let episode = non_empty_trimmed(&form.episode);
    let kind = match media_type {
        CustomMediaType::Movie => CustomItemKind::Movie,
        CustomMediaType::Book => CustomItemKind::Book,
        CustomMediaType::Game => CustomItemKind::Game,
        CustomMediaType::Comic => CustomItemKind::Comic,
        CustomMediaType::Tv => CustomItemKind::UnsupportedTelevision,
        CustomMediaType::Episode => CustomItemKind::Episode {
            parent_title: parent_title.ok_or_else(|| validation("Series title is required."))?,
            episode: episode.ok_or_else(|| validation("Episode label is required."))?,
        },
    };
    Ok(CustomItemAddition {
        watchlist_id: form.watchlist_id,
        title,
        kind,
        release_date: release_date.or(year),
        draft_id: non_empty_trimmed(&form.provider_id),
        insertion: InsertionIntent {
            position,
            reference_item_id,
        },
    })
}

fn parse_optional_release_date(value: &str) -> Result<Option<ReleaseDate>, WatchlistWriteResult> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    ReleaseDate::parse(trimmed)
        .map(Some)
        .map_err(|error| validation(error.message()))
}

fn non_empty_trimmed(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn parse_addition(form: AddForm) -> Result<MediaAddition, WatchlistWriteResult> {
    if form.watchlist_id <= 0 {
        return Err(validation("Invalid media addition."));
    }
    let insertion = InsertionIntent {
        position: parse_position(&form.insertion_position)?,
        reference_item_id: None,
    };
    let provider = form.provider.as_str();
    let media_type = form.media_type.as_str();
    let addition = match (provider, media_type) {
        ("tmdb", "movie") => MediaAddition::Movie {
            watchlist_id: form.watchlist_id,
            tmdb_id: tmdb_id(&form.provider_id)?,
            insertion,
        },
        ("tmdb", "tv") => MediaAddition::Television {
            watchlist_id: form.watchlist_id,
            show_id: tmdb_id(&form.provider_id)?,
            title: form.title,
            insertion,
        },
        ("rawg", "game") => MediaAddition::Game {
            watchlist_id: form.watchlist_id,
            rawg_id: valid_rawg_id(&form.provider_id)?,
            insertion,
        },
        ("google_books", "book") => MediaAddition::Book {
            watchlist_id: form.watchlist_id,
            google_books_id: valid_google_books_id(&form.provider_id)?,
            insertion,
        },
        ("comicvine", "comic") => MediaAddition::ComicVolume {
            watchlist_id: form.watchlist_id,
            volume_id: valid_comicvine_id(&form.provider_id)?,
            title: form.title,
            insertion,
        },
        ("comicvine", "comic_issue") => MediaAddition::ComicIssue {
            watchlist_id: form.watchlist_id,
            issue_id: valid_comicvine_id(&form.provider_id)?,
            parent: None,
            insertion,
        },
        ("anilist", "anime" | "manga") => {
            required_id(&form.provider_id)?;
            MediaAddition::Deprecated {
                watchlist_id: form.watchlist_id,
                insertion,
            }
        }
        _ => return Err(validation("Invalid media addition.")),
    };
    Ok(addition)
}

fn parse_position(value: &str) -> Result<Option<InsertionPosition>, WatchlistWriteResult> {
    parse_position_with_message(value, "Invalid media addition.")
}

fn parse_position_with_message(
    value: &str,
    message: &str,
) -> Result<Option<InsertionPosition>, WatchlistWriteResult> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    InsertionPosition::parse(trimmed)
        .map(Some)
        .ok_or_else(|| validation(message))
}

fn tmdb_id(value: &str) -> Result<u64, WatchlistWriteResult> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(validation("Provider ID must be a TMDB numeric ID."));
    }
    value
        .parse()
        .map_err(|_| validation("Provider ID must be a TMDB numeric ID."))
}

fn required_id(value: &str) -> Result<(), WatchlistWriteResult> {
    if value.trim().is_empty() {
        Err(validation("Provider ID is required."))
    } else {
        Ok(())
    }
}

fn valid_rawg_id(value: &str) -> Result<String, WatchlistWriteResult> {
    valid_provider_id(rawg::validate_id(value))
}

fn valid_google_books_id(value: &str) -> Result<String, WatchlistWriteResult> {
    valid_provider_id(google_books::validate_id(value))
}

fn valid_comicvine_id(value: &str) -> Result<String, WatchlistWriteResult> {
    valid_provider_id(comicvine::validate_id(value))
}

fn valid_provider_id(result: Result<&str, &'static str>) -> Result<String, WatchlistWriteResult> {
    result.map(str::to_owned).map_err(validation)
}

fn validation(message: &str) -> WatchlistWriteResult {
    WatchlistWriteResult::failed(WriteFailure::ValidationError, message)
}

fn add_response(format: ResponseFormat, result: &WatchlistWriteResult) -> Response {
    let body = json!({
        "success": result.success(),
        "code": result.code(),
        "message": result.message(),
        "affectedCount": result.affected_count(),
    });
    if format.representation() == Representation::Json {
        return vary(format, (json_status(result), Json(body)).into_response());
    }
    if result.success() {
        return vary(format, saved(result.message()));
    }
    match (SearchAlert {
        message: result.message(),
    })
    .render()
    {
        Ok(markup) => vary(format, Html(markup).into_response()),
        Err(error) => {
            eprintln!("Search alert render failed: {error}");
            vary(
                format,
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to render search.",
                )
                    .into_response(),
            )
        }
    }
}

fn json_status(result: &WatchlistWriteResult) -> StatusCode {
    if result.success() {
        return StatusCode::OK;
    }
    match result.code() {
        "not_found" => StatusCode::NOT_FOUND,
        "provider_unavailable" | "provider_not_configured" => StatusCode::SERVICE_UNAVAILABLE,
        "internal_error" => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::BAD_REQUEST,
    }
}

fn saved(message: &str) -> Response {
    let trigger = json!({"search-added": {"message": message}}).to_string();
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Ok(header_value) = HeaderValue::from_str(&trigger) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("hx-trigger"), header_value);
    }
    response
}

fn render(format: ResponseFormat, template: impl Template) -> Response {
    match template.render() {
        Ok(markup) => vary(format, Html(markup).into_response()),
        Err(error) => {
            eprintln!("Search render failed: {error}");
            vary(
                format,
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Unable to render search.",
                )
                    .into_response(),
            )
        }
    }
}

fn vary(format: ResponseFormat, mut response: Response) -> Response {
    if let Ok(value) = HeaderValue::from_str(format.vary()) {
        response.headers_mut().insert(header::VARY, value);
    }
    response
}
