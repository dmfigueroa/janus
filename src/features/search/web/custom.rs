use super::DetailQuery;
use super::form::{
    deserialize_optional_i64, normalize_creatable_media_type, parse_position, validation,
};
use super::respond::{
    add_response, custom_saved_response, detail_json, render, render_status,
    resolve_scoped_context, vary,
};
use super::view::{CustomFormView, detail_view};
use crate::AppState;
use crate::features::search::{ListChoice, SearchableMediaType, last_added_choices};
use crate::features::watchlists::addition::{
    CustomItemAddition, CustomItemKind, CustomMediaType, InsertionIntent, add_custom_item,
    new_custom_id,
};
use crate::features::watchlists::{ItemTitle, ReleaseDate};
use crate::http::{FormOrJson, Representation, ResponseFormat};
use askama::Template;
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;

#[derive(Template)]
#[template(path = "custom-item-form.html")]
struct CustomItemFormTemplate<'a> {
    custom_form: &'a CustomFormView,
}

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

pub(crate) async fn custom_form(
    State(state): State<AppState>,
    format: ResponseFormat,
    Query(query): Query<CustomFormQuery>,
) -> Response {
    let media_type =
        SearchableMediaType::parse(&query.media_type).unwrap_or(SearchableMediaType::Movie);
    let watchlists = load_choices(&state).await.unwrap_or_default();
    let form = CustomFormView::for_context(&query.query, media_type, watchlists, query.watchlist);
    render(format, &CustomItemFormTemplate { custom_form: &form })
}

pub(crate) async fn submit_custom_item(
    State(state): State<AppState>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(mut input): FormOrJson<CustomItemFormInput>,
) -> Response {
    let trimmed_id = input.provider_id.trim();
    input.provider_id = if trimmed_id.is_empty() {
        new_custom_id()
    } else {
        trimmed_id.to_owned()
    };
    let Some(media_type) = normalize_creatable_media_type(&input.media_type) else {
        return render_error(
            &state,
            format,
            input,
            "movie",
            ("", "", "Invalid media type."),
            "Invalid custom item.",
        )
        .await;
    };
    let title = match ItemTitle::parse(&input.title) {
        Ok(title) => title,
        Err(error) => {
            return render_error(
                &state,
                format,
                input,
                media_type,
                (error.message(), "", ""),
                error.message(),
            )
            .await;
        }
    };
    let trimmed_year = input.year.trim();
    let release_date = if trimmed_year.is_empty() {
        None
    } else {
        match ReleaseDate::parse(trimmed_year) {
            Ok(date) => Some(date),
            Err(error) => {
                return render_error(
                    &state,
                    format,
                    input,
                    media_type,
                    ("", error.message(), ""),
                    error.message(),
                )
                .await;
            }
        }
    };
    let Some(watchlist_id) = input.watchlist_id else {
        if format.representation() == Representation::Json {
            let release = release_date
                .as_ref()
                .map(|d| d.as_str().to_owned())
                .unwrap_or_default();
            let year = release_date
                .as_ref()
                .map(|d| d.as_str()[..4].to_owned())
                .unwrap_or_default();
            let view = detail_view(
                &DetailQuery {
                    provider: "custom".into(),
                    provider_id: input.provider_id,
                    media_type: media_type.into(),
                    title: title.into_inner(),
                    year,
                    release_date: release,
                    overview: input.overview.trim().to_owned(),
                    ..DetailQuery::default()
                },
                &[],
            );
            return vary(format, Json(detail_json(&view)).into_response());
        }
        return match load_choices(&state).await {
            Ok(watchlists) => {
                let message = if watchlists.is_empty() {
                    "Create a watchlist before adding media."
                } else {
                    "Choose a watchlist."
                };
                let form = error_view(input, media_type, watchlists, ("", "", message));
                render(format, &CustomItemFormTemplate { custom_form: &form })
            }
            Err(_) => load_error_response(format, input),
        };
    };
    let build = (|| -> Result<CustomItemAddition, _> {
        if watchlist_id <= 0 {
            return Err(validation("Invalid custom item addition."));
        }
        let position = parse_position(&input.insertion_position, "Invalid custom item addition.")?;
        let insertion = InsertionIntent::from_parts(position, None).map_err(validation)?;
        let kind = match CustomMediaType::parse(media_type)
            .ok_or_else(|| validation("Invalid custom item addition."))?
        {
            CustomMediaType::Movie => CustomItemKind::Movie,
            CustomMediaType::Book => CustomItemKind::Book,
            CustomMediaType::Game => CustomItemKind::Game,
            CustomMediaType::Comic => CustomItemKind::Comic,
            CustomMediaType::Tv => CustomItemKind::UnsupportedTelevision,
            CustomMediaType::Episode => return Err(validation("Series title is required.")),
        };
        Ok(CustomItemAddition {
            watchlist_id,
            title,
            kind,
            release_date,
            draft_id: Some(input.provider_id.clone()),
            insertion,
        })
    })();
    let result = match build {
        Ok(addition) => add_custom_item(&state.lists, &addition).await,
        Err(result) => result,
    };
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
    match load_choices(&state).await {
        Ok(watchlists) => {
            let form = error_view(input, media_type, watchlists, ("", "", result.message()));
            render(format, &CustomItemFormTemplate { custom_form: &form })
        }
        Err(_) => load_error_response(format, input),
    }
}

async fn render_error(
    state: &AppState,
    format: ResponseFormat,
    input: CustomItemFormInput,
    media_type: &str,
    errors: (&str, &str, &str),
    json_message: &str,
) -> Response {
    if format.representation() == Representation::Json {
        return add_response(format, &validation(json_message), false, 0, None);
    }
    match load_choices(state).await {
        Ok(watchlists) => {
            let form = error_view(input, media_type, watchlists, errors);
            render(format, &CustomItemFormTemplate { custom_form: &form })
        }
        Err(_) => load_error_response(format, input),
    }
}

fn error_view(
    input: CustomItemFormInput,
    media_type: &str,
    watchlists: Vec<ListChoice>,
    errors: (&str, &str, &str),
) -> CustomFormView {
    let (selected_id, insertion) = (input.watchlist_id, input.insertion_position);
    CustomFormView {
        provider_id: input.provider_id,
        title: input.title,
        media_type: media_type.to_owned(),
        year: input.year,
        overview: input.overview,
        title_error: errors.0.to_owned(),
        year_error: errors.1.to_owned(),
        form_error: errors.2.to_owned(),
        ..CustomFormView::default()
    }
    .with_destinations(watchlists, selected_id, &insertion)
}

fn load_error_response(format: ResponseFormat, input: CustomItemFormInput) -> Response {
    if format.representation() == Representation::Json {
        return vary(
            format,
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to load watchlists. Please try again.",
            )
                .into_response(),
        );
    }
    let media_type = normalize_creatable_media_type(&input.media_type).unwrap_or("movie");
    let form = error_view(
        input,
        media_type,
        Vec::new(),
        ("", "", "Unable to create custom item. Please try again."),
    );
    render_status(
        format,
        StatusCode::INTERNAL_SERVER_ERROR,
        &CustomItemFormTemplate { custom_form: &form },
    )
}

async fn load_choices(state: &AppState) -> Result<Vec<ListChoice>, ()> {
    state
        .lists
        .records()
        .await
        .map(|records| last_added_choices(&records))
        .map_err(|error| {
            eprintln!("Custom item watchlist load failed: {error}");
        })
}
