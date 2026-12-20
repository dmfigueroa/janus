use super::{
    CustomFormView, DetailQuery, add_response, custom_saved_response, detail_json, detail_view, render, render_status,
    resolve_scoped_context,
};
use crate::AppState;
use crate::features::search::{ListChoice, SearchableMediaType, last_added_choices};
use crate::features::watchlists::addition::{
    CustomItemAddition, CustomItemKind, CustomMediaType, InsertionIntent, InsertionPosition, MediaAddition,
    WatchlistWriteResult, WriteFailure, add_custom_item, new_custom_id,
};
use crate::features::watchlists::{ItemTitle, ReleaseDate};
use crate::http::{FormOrJson, Representation, ResponseFormat, tpl, vary_response};
use crate::integrations::{comicvine, google_books, rawg};
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Deserializer};

tpl!(CustomItemFormTemplate<'a>, "custom-item-form.html", custom_form: &'a CustomFormView);

pub(super) fn deserialize_optional_i64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<i64>, D::Error> {
    match Option::<String>::deserialize(deserializer)?.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(text) => text.parse::<i64>().map(Some).map_err(serde::de::Error::custom),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AddForm {
    pub(super) watchlist_id: i64,
    pub(super) provider: String,
    #[serde(default)]
    pub(super) provider_id: String,
    pub(super) media_type: String,
    #[serde(default)]
    pub(super) title: String,
    #[serde(default)]
    pub(super) year: String,
    #[serde(default)]
    pub(super) release_date: String,
    #[serde(default)]
    pub(super) parent_title: String,
    #[serde(default)]
    pub(super) episode: String,
    #[serde(default)]
    pub(super) insertion_position: String,
    #[serde(default)]
    pub(super) reference_item_id: Option<i64>,
    #[serde(default)]
    pub(super) quick_add: bool,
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
fn build_custom_kind(
    media_type: CustomMediaType,
    parent_title: Option<String>,
    episode: Option<String>,
) -> Result<CustomItemKind, WatchlistWriteResult> {
    Ok(match media_type {
        CustomMediaType::Movie => CustomItemKind::Movie,
        CustomMediaType::Book => CustomItemKind::Book,
        CustomMediaType::Game => CustomItemKind::Game,
        CustomMediaType::Comic => CustomItemKind::Comic,
        CustomMediaType::Tv => CustomItemKind::UnsupportedTelevision,
        CustomMediaType::Episode => CustomItemKind::Episode {
            parent_title: parent_title.ok_or_else(|| validation("Series title is required."))?,
            episode: episode.ok_or_else(|| validation("Episode label is required."))?,
        },
    })
}
fn parse_position(value: &str, message: &str) -> Result<Option<InsertionPosition>, WatchlistWriteResult> {
    match value.trim() {
        "" => Ok(None),
        trimmed => InsertionPosition::parse(trimmed).map(Some).ok_or_else(|| validation(message)),
    }
}
fn validation(message: &str) -> WatchlistWriteResult {
    WatchlistWriteResult::failed(WriteFailure::ValidationError, message)
}

pub(super) fn parse_custom_web_addition(form: AddForm) -> Result<CustomItemAddition, WatchlistWriteResult> {
    let invalid = "Invalid custom item addition.";
    if form.watchlist_id <= 0 {
        return Err(validation(invalid));
    }
    let title = ItemTitle::parse(&form.title).map_err(|error| validation(error.message()))?;
    let media_type = CustomMediaType::parse(form.media_type.trim()).ok_or_else(|| validation(invalid))?;
    let parse_date = |raw: &str| match raw.trim() {
        "" => Ok(None),
        text => ReleaseDate::parse(text).map(Some).map_err(|error| validation(error.message())),
    };
    let (year, release_date) = (parse_date(&form.year)?, parse_date(&form.release_date)?);
    let position = parse_position(&form.insertion_position, invalid)?;
    let reference = match form.reference_item_id {
        Some(id) if id <= 0 => return Err(validation(invalid)),
        other => other,
    };
    match (position.is_some_and(InsertionPosition::is_anchor), reference) {
        (true, None) => {
            return Err(validation("referenceItemId is required when insertionPosition is before or after."));
        }
        (false, Some(_)) => {
            return Err(validation("referenceItemId may only be set when insertionPosition is before or after."));
        }
        _ => {}
    }
    let trim_opt = |raw: &str| (!raw.trim().is_empty()).then(|| raw.trim().to_owned());
    let kind = build_custom_kind(media_type, trim_opt(&form.parent_title), trim_opt(&form.episode))?;
    Ok(CustomItemAddition {
        watchlist_id: form.watchlist_id,
        title,
        kind,
        release_date: release_date.or(year),
        draft_id: trim_opt(&form.provider_id),
        insertion: InsertionIntent::from_parts(position, reference).map_err(validation)?,
    })
}

pub(super) fn parse_addition(form: AddForm) -> Result<MediaAddition, WatchlistWriteResult> {
    if form.watchlist_id <= 0 {
        return Err(validation("Invalid media addition."));
    }
    let insertion =
        InsertionIntent::from_parts(parse_position(&form.insertion_position, "Invalid media addition.")?, None)
            .map_err(|msg| WatchlistWriteResult::failed(WriteFailure::InvalidReference, msg));
    let tmdb_id = || -> Result<u64, WatchlistWriteResult> {
        if form.provider_id.is_empty() || !form.provider_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(validation("Provider ID must be a TMDB numeric ID."));
        }
        form.provider_id.parse().map_err(|_| validation("Provider ID must be a TMDB numeric ID."))
    };
    let valid_id = |res: Result<&str, &'static str>| res.map(str::to_owned).map_err(validation);
    let watchlist_id = form.watchlist_id;
    match (form.provider.as_str(), form.media_type.as_str()) {
        ("tmdb", "movie") => Ok(MediaAddition::Movie { watchlist_id, tmdb_id: tmdb_id()?, insertion: insertion? }),
        ("tmdb", "tv") => Ok(MediaAddition::Television {
            watchlist_id,
            show_id: tmdb_id()?,
            title: form.title,
            insertion: insertion?,
        }),
        ("rawg", "game") => Ok(MediaAddition::Game {
            watchlist_id,
            rawg_id: valid_id(rawg::validate_id(&form.provider_id))?,
            insertion: insertion?,
        }),
        ("google_books", "book") => Ok(MediaAddition::Book {
            watchlist_id,
            google_books_id: valid_id(google_books::validate_id(&form.provider_id))?,
            insertion: insertion?,
        }),
        ("comicvine", "comic") => Ok(MediaAddition::ComicVolume {
            watchlist_id,
            volume_id: valid_id(comicvine::validate_id(&form.provider_id))?,
            title: form.title,
            insertion: insertion?,
        }),
        ("comicvine", "comic_issue") => Ok(MediaAddition::ComicIssue {
            watchlist_id,
            issue_id: valid_id(comicvine::validate_id(&form.provider_id))?,
            parent: None,
            insertion: insertion?,
        }),
        ("anilist", "anime" | "manga") => {
            if form.provider_id.trim().is_empty() {
                return Err(validation("Provider ID is required."));
            }
            Ok(MediaAddition::Deprecated { watchlist_id, insertion: insertion? })
        }
        _ => Err(validation("Invalid media addition.")),
    }
}

pub(crate) async fn custom_form(
    State(state): State<AppState>,
    format: ResponseFormat,
    Query(query): Query<CustomFormQuery>,
) -> Response {
    let media_type = SearchableMediaType::parse(&query.media_type).unwrap_or(SearchableMediaType::Movie);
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
    input.provider_id = match input.provider_id.trim() {
        "" => new_custom_id(),
        id => id.to_owned(),
    };
    let Some(media_type) = normalize_creatable_media_type(&input.media_type) else {
        return render_error(&state, format, input, "movie", ("", "", "Invalid media type."), "Invalid custom item.")
            .await;
    };
    let title = match ItemTitle::parse(&input.title) {
        Ok(title) => title,
        Err(error) => {
            return render_error(&state, format, input, media_type, (error.message(), "", ""), error.message()).await;
        }
    };
    let release_date = match input.year.trim() {
        "" => None,
        year => match ReleaseDate::parse(year) {
            Ok(date) => Some(date),
            Err(error) => {
                return render_error(&state, format, input, media_type, ("", error.message(), ""), error.message())
                    .await;
            }
        },
    };
    let Some(watchlist_id) = input.watchlist_id else {
        if format.representation() == Representation::Json {
            let release = release_date.as_ref().map(|date| date.as_str().to_owned()).unwrap_or_default();
            let year = release_date.as_ref().map(|date| date.as_str()[..4].to_owned()).unwrap_or_default();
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
            return vary_response(format, Json(detail_json(&view)).into_response());
        }
        return match load_choices(&state).await {
            Ok(watchlists) => {
                let message = if watchlists.is_empty() {
                    "Create a watchlist before adding media."
                } else {
                    "Choose a watchlist."
                };
                render(
                    format,
                    &CustomItemFormTemplate {
                        custom_form: &error_view(input, media_type, watchlists, ("", "", message)),
                    },
                )
            }
            Err(()) => load_error_response(format, input),
        };
    };
    let build = (|| -> Result<CustomItemAddition, _> {
        if watchlist_id <= 0 {
            return Err(validation("Invalid custom item addition."));
        }
        let position = parse_position(&input.insertion_position, "Invalid custom item addition.")?;
        let insertion = InsertionIntent::from_parts(position, None).map_err(validation)?;
        let kind = build_custom_kind(
            CustomMediaType::parse(media_type).ok_or_else(|| validation("Invalid custom item addition."))?,
            None,
            None,
        )?;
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
        Err(rejection) => rejection,
    };
    if format.representation() == Representation::Json {
        return add_response(format, &result, false, watchlist_id, None);
    }
    if result.success() {
        let scoped = resolve_scoped_context(&state, &headers, watchlist_id).await;
        return vary_response(format, custom_saved_response(result.message(), watchlist_id, scoped.as_ref()));
    }
    match load_choices(&state).await {
        Ok(watchlists) => render(
            format,
            &CustomItemFormTemplate {
                custom_form: &error_view(input, media_type, watchlists, ("", "", result.message())),
            },
        ),
        Err(()) => load_error_response(format, input),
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
            render(format, &CustomItemFormTemplate { custom_form: &error_view(input, media_type, watchlists, errors) })
        }
        Err(()) => load_error_response(format, input),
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
        return vary_response(
            format,
            (StatusCode::INTERNAL_SERVER_ERROR, "Unable to load watchlists. Please try again.").into_response(),
        );
    }
    let media_type = normalize_creatable_media_type(&input.media_type).unwrap_or("movie");
    let form = error_view(input, media_type, Vec::new(), ("", "", "Unable to create custom item. Please try again."));
    render_status(format, StatusCode::INTERNAL_SERVER_ERROR, &CustomItemFormTemplate { custom_form: &form })
}
async fn load_choices(state: &AppState) -> Result<Vec<ListChoice>, ()> {
    state
        .lists
        .records()
        .await
        .map(|records| last_added_choices(&records))
        .map_err(|error| eprintln!("Custom item watchlist load failed: {error}"))
}
