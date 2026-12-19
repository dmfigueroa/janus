mod custom;
mod form;
mod json;
mod respond;
mod view;
mod watchlists;

pub(crate) use custom::{custom_form, submit_custom_item};
pub(crate) use watchlists::watchlists;

use form::{AddForm, deserialize_optional_i64, parse_addition, parse_custom_web_addition};
use json::search_json;
use respond::{add_response, render, render_open_dialog, resolve_scoped_context, vary};
use view::{
    CustomFormView, SearchDetail, SearchPage, SearchResults, SearchScreen, detail_json,
    detail_view, search_view,
};

use crate::features::search::destination::{ListChoice, find_choice, last_added_choices};
use crate::features::watchlists::addition::{add_custom_item, add_provider_media};
use crate::http::{FormOrJson, Representation, ResponseFormat};
use crate::{AppState, features::search};
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use search::SearchableMediaType;
use serde::Deserialize;

#[derive(Deserialize, Default)]
pub(crate) struct SearchQuery {
    #[serde(default)]
    query: String,
    #[serde(default, rename = "type")]
    media_type: String,
    #[serde(default)]
    page: Option<i64>,
    #[serde(default, deserialize_with = "deserialize_optional_i64")]
    watchlist: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DetailQuery {
    #[serde(default)]
    pub(super) provider: String,
    #[serde(default)]
    pub(super) provider_id: String,
    #[serde(default)]
    pub(super) media_type: String,
    #[serde(default)]
    pub(super) title: String,
    #[serde(default)]
    pub(super) year: String,
    #[serde(default)]
    pub(super) release_date: String,
    #[serde(default)]
    pub(super) overview: String,
    #[serde(default)]
    pub(super) poster: String,
    #[serde(default)]
    pub(super) backdrop: String,
    #[serde(default)]
    pub(super) rating: String,
    #[serde(default, deserialize_with = "deserialize_optional_i64")]
    pub(super) watchlist: Option<i64>,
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
        let outcome = search::search_media(&state.providers, &query.query, media_type, page).await;
        return vary(format, Json(search_json(&outcome)).into_response());
    }
    let is_screen = representation == Representation::Page
        || headers
            .get("hx-target")
            .and_then(|value| value.to_str().ok())
            == Some("search-screen");
    if is_screen {
        render_search_screen(&state, format, representation, &query, media_type, page).await
    } else {
        render_results_fragment(&state, format, &query, media_type, page).await
    }
}

async fn render_results_fragment(
    state: &AppState,
    format: ResponseFormat,
    query: &SearchQuery,
    media_type: SearchableMediaType,
    page: i64,
) -> Response {
    let (outcome, active_record) = tokio::join!(
        search::search_media(&state.providers, &query.query, media_type, page),
        async {
            match query.watchlist {
                Some(id) => state.lists.record(id).await.ok().flatten(),
                None => None,
            }
        }
    );
    let active_watchlist = active_record.as_ref().map(ListChoice::from_record);
    let view = search_view(query.query.trim(), media_type, &outcome, active_watchlist);
    render(format, SearchResults { view: &view })
}

async fn render_search_screen(
    state: &AppState,
    format: ResponseFormat,
    representation: Representation,
    query: &SearchQuery,
    media_type: SearchableMediaType,
    page: i64,
) -> Response {
    let (outcome, watchlists) = tokio::join!(
        search::search_media(&state.providers, &query.query, media_type, page),
        async {
            state
                .lists
                .records()
                .await
                .map(|records| last_added_choices(&records))
                .unwrap_or_default()
        }
    );
    let active_watchlist = find_choice(&watchlists, query.watchlist).cloned();
    let view = search_view(query.query.trim(), media_type, &outcome, active_watchlist);
    let custom_form =
        CustomFormView::for_context(query.query.trim(), media_type, watchlists, query.watchlist);
    if representation == Representation::Page {
        return render(
            format,
            SearchPage {
                view: &view,
                custom_form: &custom_form,
                nav: crate::features::PrimaryNav::search(),
            },
        );
    }
    render(
        format,
        SearchScreen {
            view: &view,
            custom_form: &custom_form,
        },
    )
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
        let view = detail_view(&query, &[]);
        return vary(format, Json(detail_json(&view)).into_response());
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
    match representation {
        Representation::Page => render(format, SearchDetail { view: &view }),
        Representation::Html => {
            render_open_dialog(format, SearchDetail { view: &view }, "#search-dialog")
        }
        Representation::Json => vary(format, Json(detail_json(&view)).into_response()),
    }
}

pub(crate) async fn add(
    State(state): State<AppState>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(form): FormOrJson<AddForm>,
) -> Response {
    let quick_add = form.quick_add;
    let watchlist_id = form.watchlist_id;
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
