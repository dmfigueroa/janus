use super::DetailQuery;
use super::form::{
    AddForm, deserialize_optional_i64, normalize_creatable_media_type, parse_custom_web_addition,
    validation,
};
use super::respond::{
    add_response, custom_saved_response, render, render_status, resolve_scoped_context, vary,
};
use super::view::{CustomFormView, CustomItemFormTemplate, detail_json, detail_view};
use crate::AppState;
use crate::features::search::SearchableMediaType;
use crate::features::search::destination::{ListChoice, last_added_choices};
use crate::features::watchlists::addition::{WatchlistWriteResult, add_custom_item, new_custom_id};
use crate::features::watchlists::{ItemTitle, ReleaseDate};
use crate::http::{FormOrJson, Representation, ResponseFormat};
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct CustomFormQuery {
    query: String,
    #[serde(rename = "type")]
    media_type: String,
    #[serde(deserialize_with = "deserialize_optional_i64")]
    watchlist: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct CustomItemFormInput {
    provider_id: String,
    title: String,
    media_type: String,
    year: String,
    overview: String,
    watchlist_id: Option<i64>,
    insertion_position: String,
}

struct ParsedCustom {
    media_type: &'static str,
    title: ItemTitle,
    release_date: Option<ReleaseDate>,
}

enum ParseError {
    MediaType,
    Title(&'static str, &'static str),
    Year(&'static str, &'static str),
}

impl CustomItemFormInput {
    fn parse(&self) -> Result<ParsedCustom, ParseError> {
        let media_type =
            normalize_creatable_media_type(&self.media_type).ok_or(ParseError::MediaType)?;
        let title = ItemTitle::parse(&self.title)
            .map_err(|error| ParseError::Title(media_type, error.message()))?;
        let trimmed_year = self.year.trim();
        let release_date = if trimmed_year.is_empty() {
            None
        } else {
            let parsed = ReleaseDate::parse(trimmed_year)
                .map_err(|error| ParseError::Year(media_type, error.message()))?;
            Some(parsed)
        };
        Ok(ParsedCustom {
            media_type,
            title,
            release_date,
        })
    }

    fn to_add_form(&self, watchlist_id: i64, parsed: &ParsedCustom) -> AddForm {
        AddForm {
            watchlist_id,
            provider: "custom".to_owned(),
            provider_id: self.provider_id.clone(),
            media_type: parsed.media_type.to_owned(),
            title: parsed.title.as_str().to_owned(),
            year: String::new(),
            release_date: parsed
                .release_date
                .as_ref()
                .map(|date| date.as_str().to_owned())
                .unwrap_or_default(),
            parent_title: String::new(),
            episode: String::new(),
            insertion_position: self.insertion_position.clone(),
            reference_item_id: None,
            quick_add: false,
        }
    }

    fn into_error_view(
        self,
        media_type: &str,
        watchlists: Vec<ListChoice>,
        errors: (&str, &str, &str),
    ) -> CustomFormView {
        let selected_id = self.watchlist_id;
        let insertion = self.insertion_position;
        CustomFormView {
            provider_id: self.provider_id,
            title: self.title,
            media_type: media_type.to_owned(),
            year: self.year,
            overview: self.overview,
            ..CustomFormView::default()
        }
        .with_errors(errors.0, errors.1, errors.2)
        .with_destinations(watchlists, selected_id, &insertion)
    }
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
    headers: HeaderMap,
    FormOrJson(mut input): FormOrJson<CustomItemFormInput>,
) -> Response {
    input.provider_id = resolve_provider_id(&input.provider_id);
    let watchlists = match load_watchlist_choices(&state).await {
        Ok(watchlists) => watchlists,
        Err(message) => return response_for_load_error(format, input, message),
    };
    let parsed = match input.parse() {
        Ok(parsed) => parsed,
        Err(error) => return parse_error_response(format, input, watchlists, error),
    };
    let Some(watchlist_id) = input.watchlist_id else {
        return missing_watchlist_response(&state, format, input, parsed, watchlists).await;
    };
    let addition = match parse_custom_web_addition(input.to_add_form(watchlist_id, &parsed)) {
        Ok(addition) => addition,
        Err(result) => return add_failure(format, input, parsed.media_type, watchlists, &result),
    };
    let result = add_custom_item(&state.lists, &addition).await;
    if format.representation() == Representation::Json {
        return add_response(format, &result, false, watchlist_id, None);
    }
    if result.success() {
        let scoped = resolve_scoped_context(&state, &headers, watchlist_id).await;
        return vary(
            format,
            custom_saved_response(result.message(), watchlist_id, scoped.as_ref()),
        );
    }
    add_failure(format, input, parsed.media_type, watchlists, &result)
}

fn resolve_provider_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        new_custom_id()
    } else {
        trimmed.to_owned()
    }
}

fn parse_error_response(
    format: ResponseFormat,
    input: CustomItemFormInput,
    watchlists: Vec<ListChoice>,
    error: ParseError,
) -> Response {
    let (media_type, errors, json_message) = match error {
        ParseError::MediaType => (
            "movie",
            ("", "", "Invalid media type."),
            "Invalid custom item.",
        ),
        ParseError::Title(media_type, message) => (media_type, (message, "", ""), message),
        ParseError::Year(media_type, message) => (media_type, ("", message, ""), message),
    };
    if format.representation() == Representation::Json {
        return add_response(format, &validation(json_message), false, 0, None);
    }
    let form = input.into_error_view(media_type, watchlists, errors);
    render(format, CustomItemFormTemplate { custom_form: &form })
}

async fn missing_watchlist_response(
    state: &AppState,
    format: ResponseFormat,
    input: CustomItemFormInput,
    parsed: ParsedCustom,
    watchlists: Vec<ListChoice>,
) -> Response {
    if format.representation() == Representation::Json {
        return json_draft_response(state, format, input, parsed).await;
    }
    let message = if watchlists.is_empty() {
        "Create a watchlist before adding media."
    } else {
        "Choose a watchlist."
    };
    let form = input.into_error_view(parsed.media_type, watchlists, ("", "", message));
    render(format, CustomItemFormTemplate { custom_form: &form })
}

async fn json_draft_response(
    state: &AppState,
    format: ResponseFormat,
    input: CustomItemFormInput,
    parsed: ParsedCustom,
) -> Response {
    let summaries = match state.lists.all_summaries().await {
        Ok(summaries) => summaries,
        Err(error) => {
            eprintln!("Custom item watchlist load failed: {error}");
            let body = "Unable to load watchlists. Please try again.";
            return vary(
                format,
                (StatusCode::INTERNAL_SERVER_ERROR, body).into_response(),
            );
        }
    };
    let release_date_text = parsed
        .release_date
        .as_ref()
        .map(|date| date.as_str().to_owned())
        .unwrap_or_default();
    let display_year = parsed
        .release_date
        .as_ref()
        .map(|date| date.as_str()[..4].to_owned())
        .unwrap_or_default();
    let detail_query = DetailQuery {
        provider: "custom".to_owned(),
        provider_id: input.provider_id,
        media_type: parsed.media_type.to_owned(),
        title: parsed.title.into_inner(),
        year: display_year,
        release_date: release_date_text,
        overview: input.overview.trim().to_owned(),
        ..DetailQuery::default()
    };
    let view = detail_view(&detail_query, &summaries);
    vary(format, Json(detail_json(&view)).into_response())
}

fn add_failure(
    format: ResponseFormat,
    input: CustomItemFormInput,
    media_type: &str,
    watchlists: Vec<ListChoice>,
    result: &WatchlistWriteResult,
) -> Response {
    if format.representation() == Representation::Json {
        return add_response(format, result, false, 0, None);
    }
    let form = input.into_error_view(media_type, watchlists, ("", "", result.message()));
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
    let form = input.into_error_view(
        media_type,
        Vec::new(),
        ("", "", "Unable to create custom item. Please try again."),
    );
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
