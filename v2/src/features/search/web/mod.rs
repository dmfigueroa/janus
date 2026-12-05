//! `/search` page, result fragment, detail sheet, and add form.
//!
//! The sheet is the search hit the browser already has. Adding a title calls
//! the addition operation, which finishes provider HTTP before the write.

mod form;
mod json;
mod respond;
mod view;

use form::{
    AddForm, normalize_creatable_media_type, parse_addition, parse_custom_web_addition, validation,
};
use json::search_json;
use respond::{add_response, render, vary};
use view::{
    CustomFormView, CustomItemFormTemplate, SearchDetail, SearchPage, SearchResults, SearchScreen,
    detail_json, detail_view, search_view,
};

use crate::features::watchlists::addition::{add_custom_item, add_provider_media, new_custom_id};
use crate::features::watchlists::{ItemTitle, ReleaseDate};
use crate::http::{FormOrJson, Representation, ResponseFormat};
use crate::{AppState, features::search};
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, HeaderName, HeaderValue, StatusCode},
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
