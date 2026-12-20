use super::super::dialog::{
    self, DialogFailure, DialogRejection, DialogTarget, WatchlistDialogInput, WatchlistDialogMode, WatchlistForm,
};
use super::super::item_dialog::{
    self, AuthorsDraft, ItemEditEncoding, ItemEditFailure, ItemEditForm, ItemEditInput, ItemEditRejection,
};
use super::super::timeline::TimelineView;
use super::super::write::{SetWatched, SetWatchedOutcome, UpdateOutcome};
use super::super::{DeleteOutcome, FieldPatch, WatchedPatchSnapshot, WatchlistSurface, Watchlists};
use super::{Failure, Filters, failure, load_timeline};
use crate::http::{
    FormOrJson, Representation, ResponseFormat, WebClient, htmx_notice_response, htmx_oob_error, is_json_content_type,
    json_response, render_api_template as render_template, see_other, see_other_owned, set_header, tpl, with_api_vary,
};
use axum::{
    Form, Json,
    extract::{FromRequest, Path, Query, Request, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

const DELETED_NOTICE: &str = "Watchlist deleted";
const NOT_FOUND_MESSAGE: &str = "Watchlist not found.";
const DELETE_FAILED_MESSAGE: &str = "Failed to delete watchlist. Please try again.";

tpl!(FormFragment<'a>, "watchlist-form.html", form: &'a WatchlistForm);
tpl!(DeleteFormFragment<'a>, "watchlist-delete-form.html", form: &'a DeleteWatchlistForm);
tpl!(ItemEditFormFragment<'a>, "item-edit-form.html", form: &'a ItemEditForm);
tpl!(PosterPreviewFragment, "item-poster-preview.html", poster_preview_url: Option<String>);

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct DeleteFields {
    surface: String,
    #[serde(rename = "lineupId")]
    lineup_id: String,
}
struct DeleteWatchlistForm {
    action: String,
    name: String,
    confirm_pattern: String,
    surface: WatchlistSurface,
    lineup_id: String,
}

fn saved_response(title: &'static str, mode: WatchlistDialogMode) -> Response {
    let trigger =
        json!({ "watchlist-saved": { "mode": mode.as_str(), "message": title }, "dialog-close": "#watchlist-dialog" })
            .to_string();
    htmx_notice_response(Some(&trigger), title)
}
fn rejection_response(client: WebClient, DialogRejection { failure, form }: DialogRejection) -> Response {
    if client.htmx || client.is_html() {
        return render_template(
            StatusCode::OK,
            FormFragment { form: &form },
            "Unable to load watchlist. Please try again.",
        );
    }
    let status = match failure {
        DialogFailure::Validation(_) => StatusCode::BAD_REQUEST,
        DialogFailure::NotFound => StatusCode::NOT_FOUND,
        DialogFailure::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let mut body = json!({ "success": false, "code": failure.code(), "message": form.error_message() });
    if let Some(id) = form.watchlist_id {
        body["watchlistId"] = json!(id);
    }
    json_response(status, body)
}

pub async fn create(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(input): FormOrJson<WatchlistDialogInput>,
) -> Response {
    let client = WebClient::from(&headers, format);
    let new_watchlist = match dialog::submit_create(&input) {
        Ok(value) => value,
        Err(rejection) => return rejection_response(client, rejection),
    };
    match lists.create_watchlist(new_watchlist).await {
        Ok(_) if client.htmx => saved_response("Watchlist created successfully", WatchlistDialogMode::Create),
        Ok(_) if client.is_html() => see_other("/watchlists"),
        Ok(record) => json_response(
            StatusCode::OK,
            json!({
                "success": true, "code": "created", "message": "Watchlist created.",
                "watchlist": { "id": record.id, "name": record.name, "description": record.description, "itemOrderMode": record.item_order_mode.as_str() },
            }),
        ),
        Err(error) => {
            eprintln!("Watchlist create failed: {error}");
            rejection_response(client, dialog::rejected(DialogTarget::Create, &input, DialogFailure::Internal))
        }
    }
}

pub async fn update(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(input): FormOrJson<WatchlistDialogInput>,
) -> Result<Response, Failure> {
    let client = WebClient::from(&headers, format);
    let Some(record) = lists.record(id).await.map_err(failure)? else {
        return Ok(rejection_response(client, DialogRejection::missing(id)));
    };
    let target = DialogTarget::Edit(&record);
    let changes = match dialog::submit_edit(&record, &input) {
        Ok(changes) => changes,
        Err(rejection) => return Ok(rejection_response(client, rejection)),
    };
    Ok(match lists.update_watchlist(changes).await {
        Ok(UpdateOutcome::Updated) if client.htmx => {
            saved_response("Changes saved successfully", WatchlistDialogMode::Edit)
        }
        Ok(UpdateOutcome::Updated) if client.is_html() => see_other_owned(format!("/watchlists/{id}")),
        Ok(UpdateOutcome::Updated) => json_response(
            StatusCode::OK,
            json!({ "success": true, "code": "updated", "message": "Watchlist updated.", "watchlistId": id }),
        ),
        Ok(UpdateOutcome::NotFound) => {
            rejection_response(client, dialog::rejected(target, &input, DialogFailure::NotFound))
        }
        Err(error) => {
            eprintln!("Watchlist update failed for {id}: {error}");
            rejection_response(client, dialog::rejected(target, &input, DialogFailure::Internal))
        }
    })
}

fn delete_failure(client: WebClient, status: StatusCode, code: &'static str, message: &'static str) -> Response {
    htmx_oob_error(
        client,
        status,
        json!({ "success": false, "code": code, "message": message }),
        "watchlist-delete-error",
        "data-watchlist-delete-error",
        message,
        None,
    )
}

pub async fn delete_watchlist_form(
    State(lists): State<Watchlists>,
    Path(watchlist_id): Path<i64>,
    Query(fields): Query<DeleteFields>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Response {
    let client = WebClient::from(&headers, format);
    let record = match lists.record(watchlist_id).await {
        Ok(Some(record)) => record,
        Ok(None) => return delete_failure(client, StatusCode::NOT_FOUND, "not_found", NOT_FOUND_MESSAGE),
        Err(error) => {
            eprintln!("Delete dialog read failed for watchlist {watchlist_id}: {error}");
            return delete_failure(client, StatusCode::INTERNAL_SERVER_ERROR, "internal_error", DELETE_FAILED_MESSAGE);
        }
    };
    if client.is_json() {
        return json_response(StatusCode::OK, json!({ "watchlistId": record.id, "name": record.name }));
    }
    let mut confirm_pattern = String::from(r"\s*");
    for ch in record.name.trim().chars() {
        if r"\^$.|?*+()[]{}".contains(ch) {
            confirm_pattern.push('\\');
        }
        confirm_pattern.push(ch);
    }
    confirm_pattern.push_str(r"\s*");
    let form = DeleteWatchlistForm {
        action: format!("/watchlists/{watchlist_id}/delete"),
        confirm_pattern,
        name: record.name,
        surface: WatchlistSurface::from_delete(&fields.surface),
        lineup_id: fields.lineup_id,
    };
    render_template(StatusCode::OK, DeleteFormFragment { form: &form }, "Unable to load delete dialog.")
}

pub async fn delete_watchlist_submit(
    State(lists): State<Watchlists>,
    Path(watchlist_id): Path<i64>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(fields): FormOrJson<DeleteFields>,
) -> Response {
    let client = WebClient::from(&headers, format);
    match lists.delete_watchlist(watchlist_id).await {
        Ok(DeleteOutcome::Deleted) if client.htmx => {
            let surface = WatchlistSurface::from_delete(&fields.surface);
            if surface == WatchlistSurface::Detail {
                let mut response = StatusCode::OK.into_response();
                set_header(&mut response, "hx-redirect", "/watchlists");
                return with_api_vary(response);
            }
            let mut trigger = json!({ "watchlist-deleted": { "message": DELETED_NOTICE }, "dialog-close": "#watchlist-delete-dialog" });
            if surface == WatchlistSurface::Home {
                trigger["watchlist-saved"] = json!({ "message": DELETED_NOTICE });
            }
            htmx_notice_response(Some(&trigger.to_string()), DELETED_NOTICE)
        }
        Ok(DeleteOutcome::Deleted) if client.is_html() => with_api_vary(see_other("/watchlists")),
        Ok(DeleteOutcome::Deleted) => json_response(
            StatusCode::OK,
            json!({ "success": true, "code": "deleted", "message": "Watchlist deleted.", "watchlistId": watchlist_id }),
        ),
        Ok(DeleteOutcome::NotFound) => delete_failure(client, StatusCode::NOT_FOUND, "not_found", NOT_FOUND_MESSAGE),
        Err(error) => {
            eprintln!("Delete failed for watchlist {watchlist_id}: {error}");
            delete_failure(client, StatusCode::INTERNAL_SERVER_ERROR, "internal_error", DELETE_FAILED_MESSAGE)
        }
    }
}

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
    fn into_input(self, authors: impl FnOnce(A) -> AuthorsDraft, encoding: ItemEditEncoding) -> ItemEditInput {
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
            let Json(fields) = Json::<RawFields<Vec<String>, i64, i64, f64>>::from_request(request, state)
                .await
                .map_err(IntoResponse::into_response)?;
            Ok(Self(fields.into_input(AuthorsDraft::List, ItemEditEncoding::Json)))
        } else {
            let Form(fields) = Form::<RawFields<String, String, String, String>>::from_request(request, state)
                .await
                .map_err(IntoResponse::into_response)?;
            Ok(Self(fields.into_input(AuthorsDraft::Text, ItemEditEncoding::Form)))
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PosterPreviewQuery {
    poster_path: String,
}

pub async fn poster_preview(Query(query): Query<PosterPreviewQuery>) -> Response {
    render_template(
        StatusCode::OK,
        PosterPreviewFragment { poster_preview_url: item_dialog::preview_url_for(&query.poster_path) },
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
        json!({ "success": success, "code": code, "message": message, "watchlistId": watchlist_id, "watchlistItemId": item_id }),
    )
}
fn render_item_form(status: StatusCode, form: &ItemEditForm) -> Response {
    render_template(status, ItemEditFormFragment { form }, "Unable to load watchlist. Please try again.")
}
fn item_rejection_response(client: WebClient, ItemEditRejection { failure, form }: ItemEditRejection) -> Response {
    let status = match failure {
        ItemEditFailure::Validation(_, _) => StatusCode::BAD_REQUEST,
        ItemEditFailure::NotFound => StatusCode::NOT_FOUND,
        ItemEditFailure::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    };
    if client.htmx || client.is_html() {
        return render_item_form(if client.htmx { StatusCode::OK } else { status }, &form);
    }
    item_json(status, false, failure.code(), &form.error, form.watchlist_id, form.item_id)
}

pub async fn edit_item_form(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
) -> Result<Response, Failure> {
    let client = WebClient::from(&headers, format);
    let Some(item) = lists.item(watchlist_id, item_id).await.map_err(failure)? else {
        return Ok(if client.is_json() {
            item_json(StatusCode::NOT_FOUND, false, "not_found", "Watchlist item not found.", watchlist_id, item_id)
        } else {
            render_item_form(StatusCode::NOT_FOUND, &ItemEditForm::missing(watchlist_id, item_id))
        });
    };
    if client.is_json() {
        return Ok(json_response(
            StatusCode::OK,
            json!({
                "watchlistId": item.watchlist_id, "watchlistItemId": item.id, "mediaType": item.media_type.as_str(),
                "title": item.title, "parentTitle": item.parent_title, "authors": item.authors, "season": item.season,
                "episode": item.episode, "releaseDate": item.release_date, "runtime": item.runtime, "voteAverage": item.vote_average, "posterPath": item.poster_path,
            }),
        ));
    }
    Ok(render_item_form(StatusCode::OK, &ItemEditForm::for_item(&item)))
}

pub async fn edit_item(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    format: ResponseFormat,
    headers: HeaderMap,
    ItemEditBody(input): ItemEditBody,
) -> Result<Response, Failure> {
    let client = WebClient::from(&headers, format);
    let Some(item) = lists.item(watchlist_id, item_id).await.map_err(failure)? else {
        return Ok(item_rejection_response(client, ItemEditRejection::missing(watchlist_id, item_id)));
    };
    let changes = match item_dialog::submit(&item, &input) {
        Ok(changes) => changes,
        Err(rejection) => return Ok(item_rejection_response(client, rejection)),
    };
    Ok(match lists.edit_watchlist_item(changes).await {
        Ok(UpdateOutcome::Updated) if client.htmx => {
            let message = "Changes saved successfully";
            let trigger = json!({ "watchlist-item-saved": { "watchlistId": watchlist_id, "watchlistItemId": item_id, "message": message }, "dialog-close": "#item-edit-dialog" }).to_string();
            htmx_notice_response(Some(&trigger), message)
        }
        Ok(UpdateOutcome::Updated) if client.is_html() => see_other_owned(format!("/watchlists/{watchlist_id}")),
        Ok(UpdateOutcome::Updated) => {
            item_json(StatusCode::OK, true, "edited", "Watchlist item edited.", watchlist_id, item_id)
        }
        Ok(UpdateOutcome::NotFound) => {
            item_rejection_response(client, item_dialog::rejected(&item, &input, ItemEditFailure::NotFound))
        }
        Err(error) => {
            eprintln!("Watchlist item edit failed for watchlist {watchlist_id}, item {item_id}: {error}");
            item_rejection_response(client, item_dialog::rejected(&item, &input, ItemEditFailure::Internal))
        }
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchedFields {
    is_watched: bool,
    #[serde(default = "recency_enabled")]
    update_watchlist_recency: bool,
    focus: Option<i64>,
}
fn recency_enabled() -> bool {
    true
}

pub async fn set_item_watched(
    State(lists): State<Watchlists>,
    Path((watchlist_id, item_id)): Path<(i64, i64)>,
    headers: HeaderMap,
    Query(filters): Query<Filters>,
    format: ResponseFormat,
    FormOrJson(fields): FormOrJson<WatchedFields>,
) -> Result<Response, Failure> {
    let outcome = lists
        .set_watched(SetWatched {
            item_id,
            is_watched: fields.is_watched,
            update_watchlist_recency: fields.update_watchlist_recency,
            expect_watchlist_id: Some(watchlist_id),
        })
        .await;
    match outcome {
        Ok(SetWatchedOutcome::Updated { .. } | SetWatchedOutcome::Unchanged { .. }) => {
            if format.representation() == Representation::Json {
                return Ok(item_json(
                    StatusCode::OK,
                    true,
                    "watched_updated",
                    "Watchlist item watched state updated.",
                    watchlist_id,
                    item_id,
                ));
            }
            let changed = matches!(outcome, Ok(SetWatchedOutcome::Updated { .. }));
            let mut timeline_filters = filters.timeline(&headers);
            let old_focus = fields.focus.or(timeline_filters.focus);
            timeline_filters.focus = old_focus;
            if timeline_filters.unwatched && fields.is_watched && timeline_filters.focus == Some(item_id) {
                timeline_filters.focus = None;
            }
            let patch = lists
                .watched_patch_snapshot(watchlist_id, item_id, &timeline_filters, old_focus, changed)
                .await
                .map_err(failure)?
                .ok_or((StatusCode::NOT_FOUND, "Watchlist not found"))?;
            let response = match patch {
                WatchedPatchSnapshot::Surgical(snapshot) => {
                    Html(TimelineView::render_watched_patch(&snapshot, &timeline_filters).map_err(failure)?)
                        .into_response()
                }
                WatchedPatchSnapshot::FullReload => {
                    let html = load_timeline(&lists, watchlist_id, timeline_filters, &[])
                        .await?
                        .render_watched_full_reload("")
                        .map_err(failure)?;
                    let mut response = Html(html).into_response();
                    set_header(&mut response, "hx-retarget", ".timeline");
                    set_header(&mut response, "hx-reswap", "innerHTML");
                    response
                }
            };
            Ok(with_api_vary(response))
        }
        Ok(SetWatchedOutcome::NotFound) => {
            Ok(item_json(StatusCode::NOT_FOUND, false, "not_found", "Item not found.", watchlist_id, item_id))
        }
        Err(error) => {
            eprintln!("Watched state update failed for watchlist {watchlist_id}, item {item_id}: {error}");
            Ok(item_json(
                StatusCode::INTERNAL_SERVER_ERROR,
                false,
                "internal_error",
                "Unable to update watched state.",
                watchlist_id,
                item_id,
            ))
        }
    }
}
