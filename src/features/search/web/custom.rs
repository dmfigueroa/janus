use super::DetailQuery;
use super::form::{AddForm, normalize_creatable_media_type, parse_custom_web_addition, validation};
use super::respond::{add_response, custom_saved_response, render, render_status, vary};
use super::view::{CustomFormView, CustomItemFormTemplate, detail_json, detail_view};
use crate::AppState;
use crate::features::search::SearchableMediaType;
use crate::features::search::destination::{ListChoice, last_added_choices};
use crate::features::watchlists::addition::{add_custom_item, new_custom_id};
use crate::features::watchlists::{ItemTitle, ReleaseDate};
use crate::http::{FormOrJson, Representation, ResponseFormat};
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct CustomFormQuery {
    query: String,
    #[serde(rename = "type")]
    media_type: String,
    watchlist: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct CustomItemFormInput {
    title: String,
    media_type: String,
    year: String,
    overview: String,
    watchlist_id: Option<i64>,
    insertion_position: String,
}

pub(crate) async fn custom_form(
    State(state): State<AppState>,
    format: ResponseFormat,
    Query(query): Query<CustomFormQuery>,
) -> Response {
    let media_type =
        SearchableMediaType::parse(&query.media_type).unwrap_or(SearchableMediaType::Movie);
    let watchlists = load_watchlist_choices(&state).await.unwrap_or_default();
    let custom_form =
        CustomFormView::for_context(&query.query, media_type, watchlists, query.watchlist);
    render(
        format,
        CustomItemFormTemplate {
            custom_form: &custom_form,
        },
    )
}

pub(crate) async fn submit_custom_item(
    State(state): State<AppState>,
    format: ResponseFormat,
    FormOrJson(input): FormOrJson<CustomItemFormInput>,
) -> Response {
    let watchlists = match load_watchlist_choices(&state).await {
        Ok(watchlists) => watchlists,
        Err(response) => return response_for_load_error(format, input, response),
    };
    let Some(media_type) = normalize_creatable_media_type(&input.media_type) else {
        return custom_form_error(
            format,
            input,
            "movie",
            watchlists,
            ("", "", "Invalid media type."),
            "Invalid custom item.",
        );
    };
    let title = match ItemTitle::parse(&input.title) {
        Ok(title) => title,
        Err(error) => {
            return custom_form_error(
                format,
                input,
                media_type,
                watchlists,
                (error.message(), "", ""),
                error.message(),
            );
        }
    };
    let trimmed_year = input.year.trim();
    let release_date = if trimmed_year.is_empty() {
        None
    } else {
        match ReleaseDate::parse(trimmed_year) {
            Ok(date) => Some(date),
            Err(error) => {
                return custom_form_error(
                    format,
                    input,
                    media_type,
                    watchlists,
                    ("", error.message(), ""),
                    error.message(),
                );
            }
        }
    };
    let release_date_text = release_date
        .as_ref()
        .map(|date| date.as_str().to_owned())
        .unwrap_or_default();
    let Some(watchlist_id) = input.watchlist_id else {
        let draft = CustomDraft {
            media_type,
            title: title.into_inner(),
            release_date,
        };
        return handle_missing_watchlist(&state, format, input, draft, watchlists).await;
    };
    let add_form = AddForm {
        watchlist_id,
        provider: "custom".to_owned(),
        provider_id: new_custom_id(),
        media_type: media_type.to_owned(),
        title: title.into_inner(),
        year: String::new(),
        release_date: release_date_text,
        parent_title: String::new(),
        episode: String::new(),
        insertion_position: input.insertion_position.clone(),
        reference_item_id: None,
        quick_add: false,
    };
    let addition = match parse_custom_web_addition(add_form) {
        Ok(addition) => addition,
        Err(result) => {
            return custom_add_failure(format, input, media_type, watchlists, &result);
        }
    };
    let result = add_custom_item(&state.lists, &addition).await;
    if format.representation() == Representation::Json {
        return add_response(format, &result, false);
    }
    if result.success() {
        return vary(format, custom_saved_response(result.message()));
    }
    custom_add_failure(format, input, media_type, watchlists, &result)
}

struct CustomDraft<'a> {
    media_type: &'a str,
    title: String,
    release_date: Option<ReleaseDate>,
}

async fn handle_missing_watchlist(
    state: &AppState,
    format: ResponseFormat,
    input: CustomItemFormInput,
    draft: CustomDraft<'_>,
    watchlists: Vec<ListChoice>,
) -> Response {
    if format.representation() == Representation::Json {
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
        let release_date_text = draft
            .release_date
            .as_ref()
            .map(|date| date.as_str().to_owned())
            .unwrap_or_default();
        let display_year = draft
            .release_date
            .as_ref()
            .map(|date| date.as_str()[..4].to_owned())
            .unwrap_or_default();
        let detail_query = DetailQuery {
            provider: "custom".to_owned(),
            provider_id: new_custom_id(),
            media_type: draft.media_type.to_owned(),
            title: draft.title,
            year: display_year,
            release_date: release_date_text,
            overview: input.overview.trim().to_owned(),
            poster: String::new(),
            backdrop: String::new(),
            rating: String::new(),
            watchlist: None,
        };
        let view = detail_view(&detail_query, &summaries);
        return vary(format, Json(detail_json(&view)).into_response());
    }
    let message = if watchlists.is_empty() {
        "Create a watchlist before adding media."
    } else {
        "Choose a watchlist."
    };
    custom_form_error(
        format,
        input,
        draft.media_type,
        watchlists,
        ("", "", message),
        message,
    )
}

fn custom_add_failure(
    format: ResponseFormat,
    input: CustomItemFormInput,
    media_type: &str,
    watchlists: Vec<ListChoice>,
    result: &crate::features::watchlists::addition::WatchlistWriteResult,
) -> Response {
    if format.representation() == Representation::Json {
        return add_response(format, result, false);
    }
    let message = result.message().to_owned();
    let form = CustomFormView {
        title: input.title,
        media_type: media_type.to_owned(),
        year: input.year,
        overview: input.overview,
        form_error: message,
        ..CustomFormView::default()
    }
    .with_destinations(watchlists, input.watchlist_id, &input.insertion_position);
    render(format, CustomItemFormTemplate { custom_form: &form })
}

fn custom_form_error(
    format: ResponseFormat,
    input: CustomItemFormInput,
    media_type: &str,
    watchlists: Vec<ListChoice>,
    field_error: (&str, &str, &str),
    json_message: &str,
) -> Response {
    if format.representation() == Representation::Json {
        return add_response(format, &validation(json_message), false);
    }
    let form = CustomFormView {
        title: input.title,
        media_type: media_type.to_owned(),
        year: input.year,
        overview: input.overview,
        title_error: field_error.0.to_owned(),
        year_error: field_error.1.to_owned(),
        form_error: field_error.2.to_owned(),
        ..CustomFormView::default()
    }
    .with_destinations(watchlists, input.watchlist_id, &input.insertion_position);
    render(format, CustomItemFormTemplate { custom_form: &form })
}

fn response_for_load_error(
    format: ResponseFormat,
    input: CustomItemFormInput,
    error_message: &'static str,
) -> Response {
    if format.representation() == Representation::Json {
        return vary(
            format,
            (StatusCode::INTERNAL_SERVER_ERROR, error_message).into_response(),
        );
    }
    let media_type = normalize_creatable_media_type(&input.media_type).unwrap_or("movie");
    let form = CustomFormView {
        title: input.title,
        media_type: media_type.to_owned(),
        year: input.year,
        overview: input.overview,
        form_error: "Unable to create custom item. Please try again.".to_owned(),
        ..CustomFormView::default()
    };
    render_status(
        format,
        StatusCode::INTERNAL_SERVER_ERROR,
        CustomItemFormTemplate { custom_form: &form },
    )
}

async fn load_watchlist_choices(state: &AppState) -> Result<Vec<ListChoice>, &'static str> {
    state
        .lists
        .records()
        .await
        .map(|records| last_added_choices(&records))
        .map_err(|error| {
            eprintln!("Custom item watchlist load failed: {error}");
            "Unable to load watchlists. Please try again."
        })
}
