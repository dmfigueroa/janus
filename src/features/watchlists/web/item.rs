use super::super::item_dialog::{
    self, AuthorsDraft, ItemEditEncoding, ItemEditFailure, ItemEditForm, ItemEditInput,
    ItemEditRejection,
};
use super::super::write::UpdateOutcome;
use super::super::{FieldPatch, Watchlists};
use super::failure;
use crate::http::{ResponseFormat, htmx_notice_response, see_other_owned};
use crate::http::{
    WebClient, is_json_content_type, json_response, render_api_template as render_template,
};
use askama::Template;
use axum::{
    Form, Json,
    extract::{FromRequest, Path, Query, Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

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

pub struct ItemEditBody(ItemEditInput);

impl<S: Send + Sync> FromRequest<S> for ItemEditBody {
    type Rejection = Response;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        if is_json_content_type(request.headers()) {
            let Json(fields) = Json::<ItemEditJsonFields>::from_request(request, state)
                .await
                .map_err(IntoResponse::into_response)?;
            Ok(Self(ItemEditInput {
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
            }))
        } else {
            let Form(fields) = Form::<ItemEditFormFields>::from_request(request, state)
                .await
                .map_err(IntoResponse::into_response)?;
            Ok(Self(ItemEditInput {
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
            }))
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
    render_template(
        StatusCode::OK,
        PosterPreviewFragment {
            poster_preview_url: item_dialog::preview_url_for(&query.poster_path),
        },
        "Unable to render poster preview.",
    )
}

fn item_rejection_response(client: WebClient, rejection: ItemEditRejection) -> Response {
    let ItemEditRejection { failure, form } = rejection;
    let status = match failure {
        ItemEditFailure::Validation(_, _) => StatusCode::BAD_REQUEST,
        ItemEditFailure::NotFound => StatusCode::NOT_FOUND,
        ItemEditFailure::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    };
    if client.htmx {
        return render_template(
            StatusCode::OK,
            ItemEditFormFragment { form: &form },
            "Unable to load watchlist. Please try again.",
        );
    }
    if client.is_html() {
        return render_template(
            status,
            ItemEditFormFragment { form: &form },
            "Unable to load watchlist. Please try again.",
        );
    }
    json_response(
        status,
        json!({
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
    let client = WebClient::from(&headers, format);
    let Some(item) = lists.item(watchlist_id, item_id).await.map_err(failure)? else {
        return Ok(if client.is_json() {
            json_response(
                StatusCode::NOT_FOUND,
                json!({
                    "success": false,
                    "code": "not_found",
                    "message": "Watchlist item not found.",
                    "watchlistId": watchlist_id,
                    "watchlistItemId": item_id,
                }),
            )
        } else {
            let form = ItemEditForm::missing(watchlist_id, item_id);
            render_template(
                StatusCode::NOT_FOUND,
                ItemEditFormFragment { form: &form },
                "Unable to load watchlist. Please try again.",
            )
        });
    };
    if client.is_json() {
        return Ok(json_response(
            StatusCode::OK,
            json!({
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
    let form = ItemEditForm::for_item(&item);
    Ok(render_template(
        StatusCode::OK,
        ItemEditFormFragment { form: &form },
        "Unable to load watchlist. Please try again.",
    ))
}

pub async fn edit_item(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
    ItemEditBody(input): ItemEditBody,
) -> Result<Response, super::Failure> {
    let client = WebClient::from(&headers, format);
    let Some(item) = lists.item(watchlist_id, item_id).await.map_err(failure)? else {
        return Ok(item_rejection_response(
            client,
            ItemEditRejection::missing(watchlist_id, item_id),
        ));
    };
    let changes = match item_dialog::submit(&item, &input) {
        Ok(changes) => changes,
        Err(rejection) => return Ok(item_rejection_response(client, rejection)),
    };
    Ok(match lists.edit_watchlist_item(changes).await {
        Ok(UpdateOutcome::Updated) if client.htmx => {
            let message = "Changes saved successfully";
            let trigger = json!({
                "watchlist-item-saved": { "watchlistId": watchlist_id, "watchlistItemId": item_id, "message": message },
                "dialog-close": "#item-edit-dialog"
            })
            .to_string();
            htmx_notice_response(Some(&trigger), message)
        }
        Ok(UpdateOutcome::Updated) if client.is_html() => {
            see_other_owned(format!("/watchlists/{watchlist_id}"))
        }
        Ok(UpdateOutcome::Updated) => json_response(
            StatusCode::OK,
            json!({
                "success": true,
                "code": "edited",
                "message": "Watchlist item edited.",
                "watchlistId": watchlist_id,
                "watchlistItemId": item_id,
            }),
        ),
        Ok(UpdateOutcome::NotFound) => item_rejection_response(
            client,
            item_dialog::rejected(&item, &input, ItemEditFailure::NotFound),
        ),
        Err(error) => {
            eprintln!(
                "Watchlist item edit failed for watchlist {watchlist_id}, item {item_id}: {error}"
            );
            item_rejection_response(
                client,
                item_dialog::rejected(&item, &input, ItemEditFailure::Internal),
            )
        }
    })
}
