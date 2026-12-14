use super::super::item_dialog::{
    self, AuthorsDraft, ItemEditEncoding, ItemEditFailure, ItemEditForm, ItemEditInput,
    ItemEditRejection,
};
use super::super::write::UpdateOutcome;
use super::super::{FieldPatch, Watchlists};
use super::{failure, json_response};
use crate::http::{
    Representation, ResponseFormat, htmx_notice_response, is_htmx_request, see_other_owned,
    with_api_vary,
};
use askama::Template;
use axum::{
    Form, Json,
    extract::{FromRequest, Path, Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct ItemEditFormFields {
    title: FieldPatch<String>,
    parent_title: FieldPatch<String>,
    authors: FieldPatch<String>,
    season: FieldPatch<String>,
    episode: FieldPatch<String>,
    release_date: FieldPatch<String>,
    runtime: FieldPatch<String>,
    vote_average: FieldPatch<String>,
    poster_path: FieldPatch<String>,
}

impl From<ItemEditFormFields> for ItemEditInput {
    fn from(fields: ItemEditFormFields) -> Self {
        Self {
            title: fields.title,
            parent_title: fields.parent_title,
            authors: fields.authors.map(AuthorsDraft::Text),
            season: fields.season,
            episode: fields.episode,
            release_date: fields.release_date,
            runtime: fields.runtime,
            vote_average: fields.vote_average,
            poster_path: fields.poster_path,
            encoding: ItemEditEncoding::Form,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct ItemEditJsonFields {
    title: FieldPatch<String>,
    parent_title: FieldPatch<String>,
    authors: FieldPatch<Vec<String>>,
    season: FieldPatch<i64>,
    episode: FieldPatch<String>,
    release_date: FieldPatch<String>,
    runtime: FieldPatch<i64>,
    vote_average: FieldPatch<f64>,
    poster_path: FieldPatch<String>,
}

impl From<ItemEditJsonFields> for ItemEditInput {
    fn from(fields: ItemEditJsonFields) -> Self {
        Self {
            title: fields.title,
            parent_title: fields.parent_title,
            authors: fields.authors.map(AuthorsDraft::List),
            season: fields.season.map(|value| value.to_string()),
            episode: fields.episode,
            release_date: fields.release_date,
            runtime: fields.runtime.map(|value| value.to_string()),
            vote_average: fields.vote_average.map(|value| value.to_string()),
            poster_path: fields.poster_path,
            encoding: ItemEditEncoding::Json,
        }
    }
}

pub struct ItemEditBody(ItemEditInput);

impl<S: Send + Sync> FromRequest<S> for ItemEditBody {
    type Rejection = Response;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        if is_json_content_type(request.headers()) {
            Json::<ItemEditJsonFields>::from_request(request, state)
                .await
                .map(|Json(fields)| Self(fields.into()))
                .map_err(IntoResponse::into_response)
        } else {
            Form::<ItemEditFormFields>::from_request(request, state)
                .await
                .map(|Form(fields)| Self(fields.into()))
                .map_err(IntoResponse::into_response)
        }
    }
}

#[derive(Template)]
#[template(path = "item-edit-form.html")]
struct ItemEditFormFragment<'a> {
    form: &'a ItemEditForm,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PosterPreviewQuery {
    poster_path: String,
}

#[derive(Template)]
#[template(path = "item-poster-preview.html")]
struct PosterPreviewFragment {
    poster_preview_url: Option<String>,
}

pub async fn poster_preview(Query(query): Query<PosterPreviewQuery>) -> Response {
    let poster_preview_url = item_dialog::preview_url_for(&query.poster_path);
    let response = match (PosterPreviewFragment { poster_preview_url }).render() {
        Ok(html) => Html(html).into_response(),
        Err(error) => {
            eprintln!("Poster preview render failed: {error}");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Unable to render poster preview.",
            )
                .into_response()
        }
    };
    with_api_vary(response)
}

fn is_json_content_type(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("application/json"))
}

fn item_saved_response(watchlist_id: i64, item_id: i64) -> Response {
    let message = "Changes saved successfully";
    let trigger = serde_json::json!({
        "watchlist-item-saved": {
            "watchlistId": watchlist_id,
            "watchlistItemId": item_id,
            "message": message,
        },
        "dialog-close": "#item-edit-dialog"
    })
    .to_string();
    htmx_notice_response(Some(&trigger), message)
}

fn item_form_response(form: ItemEditForm, status: StatusCode) -> Response {
    match (ItemEditFormFragment { form: &form }).render() {
        Ok(html) => with_api_vary((status, Html(html)).into_response()),
        Err(error) => with_api_vary(failure(error).into_response()),
    }
}

fn item_rejection_response(
    htmx: bool,
    format: ResponseFormat,
    rejection: ItemEditRejection,
) -> Response {
    let ItemEditRejection { failure, form } = rejection;
    let status = match failure {
        ItemEditFailure::Validation(_, _) => StatusCode::BAD_REQUEST,
        ItemEditFailure::NotFound => StatusCode::NOT_FOUND,
        ItemEditFailure::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    };
    if htmx {
        return item_form_response(*form, StatusCode::OK);
    }
    if format.representation() == Representation::Html {
        return item_form_response(*form, status);
    }
    json_response(
        status,
        serde_json::json!({
            "success": false,
            "code": failure.code(),
            "message": form.error,
            "watchlistId": form.watchlist_id,
            "watchlistItemId": form.item_id,
        }),
    )
}

pub async fn edit_item_form(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Result<Response, super::Failure> {
    let htmx = is_htmx_request(&headers);
    let Some(item) = lists.item(watchlist_id, item_id).await.map_err(failure)? else {
        return Ok(
            if !htmx && format.representation() == Representation::Json {
                json_response(
                    StatusCode::NOT_FOUND,
                    serde_json::json!({
                        "success": false,
                        "code": "not_found",
                        "message": "Watchlist item not found.",
                        "watchlistId": watchlist_id,
                        "watchlistItemId": item_id,
                    }),
                )
            } else {
                item_form_response(
                    ItemEditForm::missing(watchlist_id, item_id),
                    StatusCode::NOT_FOUND,
                )
            },
        );
    };
    if !htmx && format.representation() == Representation::Json {
        return Ok(json_response(
            StatusCode::OK,
            serde_json::json!({
                "watchlistId": item.watchlist_id,
                "watchlistItemId": item.id,
                "mediaType": item.media_type.as_str(),
                "title": item.title,
                "parentTitle": item.parent_title,
                "authors": item.authors,
                "season": item.season,
                "episode": item.episode,
                "releaseDate": item.release_date,
                "runtime": item.runtime,
                "voteAverage": item.vote_average,
                "posterPath": item.poster_path,
            }),
        ));
    }
    Ok(item_form_response(
        ItemEditForm::for_item(&item),
        StatusCode::OK,
    ))
}

pub async fn edit_item(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
    ItemEditBody(input): ItemEditBody,
) -> Result<Response, super::Failure> {
    let htmx = is_htmx_request(&headers);
    let Some(item) = lists.item(watchlist_id, item_id).await.map_err(failure)? else {
        return Ok(item_rejection_response(
            htmx,
            format,
            ItemEditRejection::missing(watchlist_id, item_id),
        ));
    };
    let changes = match item_dialog::submit(&item, &input) {
        Ok(changes) => changes,
        Err(rejection) => return Ok(item_rejection_response(htmx, format, rejection)),
    };
    match lists.edit_watchlist_item(changes).await {
        Ok(UpdateOutcome::Updated) => {
            if htmx {
                Ok(item_saved_response(watchlist_id, item_id))
            } else if format.representation() == Representation::Html {
                Ok(see_other_owned(format!("/watchlists/{watchlist_id}")))
            } else {
                Ok(json_response(
                    StatusCode::OK,
                    serde_json::json!({
                        "success": true,
                        "code": "edited",
                        "message": "Watchlist item edited.",
                        "watchlistId": watchlist_id,
                        "watchlistItemId": item_id,
                    }),
                ))
            }
        }
        Ok(UpdateOutcome::NotFound) => Ok(item_rejection_response(
            htmx,
            format,
            item_dialog::rejected(&item, &input, ItemEditFailure::NotFound),
        )),
        Err(error) => {
            eprintln!(
                "Watchlist item edit failed for watchlist {watchlist_id}, item {item_id}: {error}"
            );
            Ok(item_rejection_response(
                htmx,
                format,
                item_dialog::rejected(&item, &input, ItemEditFailure::Internal),
            ))
        }
    }
}
