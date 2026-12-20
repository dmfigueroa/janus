use super::super::item_dialog::{
    self, AuthorsDraft, ItemEditEncoding, ItemEditFailure, ItemEditForm, ItemEditInput,
    ItemEditRejection,
};
use super::super::write::UpdateOutcome;
use super::super::{FieldPatch, Watchlists};
use super::failure;
use crate::http::{
    ResponseFormat, WebClient, htmx_notice_response, is_json_content_type, json_response,
    render_api_template as render_template, see_other_owned, tpl,
};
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
struct RawFields<A, S, R, V> {
    title: FieldPatch<String>,
    parent_title: FieldPatch<String>,
    authors: FieldPatch<A>,
    season: FieldPatch<S>,
    episode: FieldPatch<String>,
    release_date: FieldPatch<String>,
    runtime: FieldPatch<R>,
    vote_average: FieldPatch<V>,
    poster_path: FieldPatch<String>,
}

impl<A, S: ToString, R: ToString, V: ToString> RawFields<A, S, R, V> {
    fn into_input(
        self,
        authors: impl FnOnce(A) -> AuthorsDraft,
        encoding: ItemEditEncoding,
    ) -> ItemEditInput {
        ItemEditInput {
            title: self.title,
            parent_title: self.parent_title,
            authors: self.authors.map(authors),
            season: self.season.map(|value| value.to_string()),
            episode: self.episode,
            release_date: self.release_date,
            runtime: self.runtime.map(|value| value.to_string()),
            vote_average: self.vote_average.map(|value| value.to_string()),
            poster_path: self.poster_path,
            encoding,
        }
    }
}

pub struct ItemEditBody(ItemEditInput);

impl<S: Send + Sync> FromRequest<S> for ItemEditBody {
    type Rejection = Response;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        if is_json_content_type(request.headers()) {
            let Json(fields) =
                Json::<RawFields<Vec<String>, i64, i64, f64>>::from_request(request, state)
                    .await
                    .map_err(IntoResponse::into_response)?;
            Ok(Self(
                fields.into_input(AuthorsDraft::List, ItemEditEncoding::Json),
            ))
        } else {
            let Form(fields) =
                Form::<RawFields<String, String, String, String>>::from_request(request, state)
                    .await
                    .map_err(IntoResponse::into_response)?;
            Ok(Self(
                fields.into_input(AuthorsDraft::Text, ItemEditEncoding::Form),
            ))
        }
    }
}

tpl!(ItemEditFormFragment<'a>, "item-edit-form.html", form: &'a ItemEditForm);
tpl!(PosterPreviewFragment, "item-poster-preview.html", poster_preview_url: Option<String>);

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PosterPreviewQuery {
    poster_path: String,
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

fn item_json(
    status: StatusCode,
    success: bool,
    code: &str,
    message: impl serde::Serialize,
    watchlist_id: i64,
    item_id: i64,
) -> Response {
    json_response(
        status,
        json!({
            "success": success,
            "code": code,
            "message": message,
            "watchlistId": watchlist_id,
            "watchlistItemId": item_id,
        }),
    )
}

fn render_form(status: StatusCode, form: &ItemEditForm) -> Response {
    render_template(
        status,
        ItemEditFormFragment { form },
        "Unable to load watchlist. Please try again.",
    )
}

fn item_rejection_response(client: WebClient, rejection: ItemEditRejection) -> Response {
    let ItemEditRejection { failure, form } = rejection;
    let status = match failure {
        ItemEditFailure::Validation(_, _) => StatusCode::BAD_REQUEST,
        ItemEditFailure::NotFound => StatusCode::NOT_FOUND,
        ItemEditFailure::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    };
    if client.htmx || client.is_html() {
        return render_form(if client.htmx { StatusCode::OK } else { status }, &form);
    }
    item_json(
        status,
        false,
        failure.code(),
        &form.error,
        form.watchlist_id,
        form.item_id,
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
            item_json(
                StatusCode::NOT_FOUND,
                false,
                "not_found",
                "Watchlist item not found.",
                watchlist_id,
                item_id,
            )
        } else {
            render_form(
                StatusCode::NOT_FOUND,
                &ItemEditForm::missing(watchlist_id, item_id),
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
    Ok(render_form(StatusCode::OK, &ItemEditForm::for_item(&item)))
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
        Ok(UpdateOutcome::Updated) => item_json(
            StatusCode::OK,
            true,
            "edited",
            "Watchlist item edited.",
            watchlist_id,
            item_id,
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
