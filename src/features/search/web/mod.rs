mod custom;
mod form;
mod respond;
mod view;

pub(crate) use custom::{custom_form, submit_custom_item};

use super::{
    ListChoice, MediaSearchOutcome, SearchableMediaType, last_added_choices, search_media,
};
use crate::AppState;
use crate::features::watchlists::addition::{add_custom_item, add_provider_media};
use crate::http::{FormOrJson, Representation, ResponseFormat};
use askama::Template;
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use form::{AddForm, deserialize_optional_i64, parse_addition, parse_custom_web_addition};
use respond::{
    add_response, detail_json, render, render_open_dialog, resolve_scoped_context, vary,
};
use serde::Deserialize;
use serde_json::{Value, json};
use view::{CustomFormView, DetailView, SearchView, detail_view, search_view};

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
#[template(path = "search-watchlist-options.html")]
struct SearchWatchlistOptions<'a> {
    watchlists: &'a [ListChoice],
    selected_id: &'a Option<i64>,
    anticipated_id: &'a Option<i64>,
    options_id: &'a str,
    label_id: &'a str,
}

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

pub(crate) async fn search(
    State(state): State<AppState>,
    format: ResponseFormat,
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
) -> Response {
    let media_type =
        SearchableMediaType::parse(&query.media_type).unwrap_or(SearchableMediaType::Movie);
    let page = query.page.unwrap_or(1);
    let representation = format.representation();
    if representation == Representation::Json {
        let outcome = search_media(&state.providers, &query.query, media_type, page).await;
        return vary(format, Json(search_json(&outcome)).into_response());
    }
    let is_screen = representation == Representation::Page
        || headers
            .get("hx-target")
            .and_then(|value| value.to_str().ok())
            == Some("search-screen");
    if is_screen {
        let (outcome, watchlists) = tokio::join!(
            search_media(&state.providers, &query.query, media_type, page),
            async {
                state
                    .lists
                    .records()
                    .await
                    .map(|records| last_added_choices(&records))
                    .unwrap_or_default()
            }
        );
        let active = query
            .watchlist
            .and_then(|id| watchlists.iter().find(|choice| choice.id == id))
            .cloned();
        let view = search_view(query.query.trim(), media_type, &outcome, active);
        let custom_form = CustomFormView::for_context(
            query.query.trim(),
            media_type,
            watchlists,
            query.watchlist,
        );
        if representation == Representation::Page {
            render(
                format,
                &SearchPage {
                    view: &view,
                    custom_form: &custom_form,
                    nav: crate::features::PrimaryNav::search(),
                },
            )
        } else {
            render(
                format,
                &SearchScreen {
                    view: &view,
                    custom_form: &custom_form,
                },
            )
        }
    } else {
        let (outcome, active_record) = tokio::join!(
            search_media(&state.providers, &query.query, media_type, page),
            async {
                match query.watchlist {
                    Some(id) => state.lists.record(id).await.ok().flatten(),
                    None => None,
                }
            }
        );
        let view = search_view(
            query.query.trim(),
            media_type,
            &outcome,
            active_record.as_ref().map(ListChoice::from_record),
        );
        render(format, &SearchResults { view: &view })
    }
}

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
    let representation = format.representation();
    if representation == Representation::Json {
        return vary(
            format,
            Json(detail_json(&detail_view(&query, &[]))).into_response(),
        );
    }
    let records = match state.lists.records().await {
        Ok(records) => records,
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
    let view = detail_view(&query, &records);
    if representation == Representation::Html {
        render_open_dialog(format, &SearchDetail { view: &view }, "#search-dialog")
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
            Err(result) => result,
        }
    } else {
        match parse_addition(form) {
            Ok(addition) => add_provider_media(&state.lists, &state.providers, &addition).await,
            Err(result) => result,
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

fn search_json(outcome: &MediaSearchOutcome) -> Value {
    match outcome {
        MediaSearchOutcome::Results {
            results,
            page,
            total_pages,
            total_results,
        } => json!({
            "success": true,
            "results": results.iter().map(|hit| {
                let mut v = json!({ "provider": hit.provider.as_str(), "providerId": hit.id, "mediaType": hit.media_type.as_str(), "title": hit.title, "posterImage": hit.poster });
                for (k, f) in [("releaseDate", &hit.release_date), ("year", &hit.year), ("overview", &hit.overview)] {
                    if let Some(t) = f { v[k] = Value::String(t.clone()); }
                }
                if let Some(authors) = &hit.authors { v["authors"] = json!(authors); }
                v
            }).collect::<Vec<_>>(),
            "page": page, "totalPages": total_pages, "totalResults": total_results,
        }),
        rejected => {
            json!({ "success": false, "code": rejected.status(), "message": rejected.message().unwrap_or("") })
        }
    }
}
