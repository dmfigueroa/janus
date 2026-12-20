use super::super::dialog::{
    self, DialogFailure, DialogRejection, DialogTarget, WatchlistDialogInput, WatchlistDialogMode,
    WatchlistForm,
};
use super::super::write::UpdateOutcome;
use super::super::{DeleteOutcome, WatchlistSurface, Watchlists};
use super::failure;
use crate::http::{
    FormOrJson, ResponseFormat, WebClient, htmx_notice_response, htmx_oob_error, json_response,
    render_api_template as render_template, see_other, see_other_owned, set_header, tpl,
    with_api_vary,
};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::json;

const DELETED_NOTICE: &str = "Watchlist deleted";
const NOT_FOUND_MESSAGE: &str = "Watchlist not found.";
const DELETE_FAILED_MESSAGE: &str = "Failed to delete watchlist. Please try again.";

tpl!(FormFragment<'a>, "watchlist-form.html", form: &'a WatchlistForm);
tpl!(DeleteFormFragment<'a>, "watchlist-delete-form.html", form: &'a DeleteWatchlistForm);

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
    let trigger = json!({ "watchlist-saved": { "mode": mode.as_str(), "message": title }, "dialog-close": "#watchlist-dialog" }).to_string();
    htmx_notice_response(Some(&trigger), title)
}

fn rejection_response(
    client: WebClient,
    DialogRejection { failure, form }: DialogRejection,
) -> Response {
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
    let mut body =
        json!({ "success": false, "code": failure.code(), "message": form.error_message() });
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
        Ok(_) if client.htmx => saved_response(
            "Watchlist created successfully",
            WatchlistDialogMode::Create,
        ),
        Ok(_) if client.is_html() => see_other("/watchlists"),
        Ok(r) => json_response(
            StatusCode::OK,
            json!({
                "success": true, "code": "created", "message": "Watchlist created.",
                "watchlist": { "id": r.id, "name": r.name, "description": r.description, "itemOrderMode": r.item_order_mode.as_str() },
            }),
        ),
        Err(error) => {
            eprintln!("Watchlist create failed: {error}");
            rejection_response(
                client,
                dialog::rejected(DialogTarget::Create, &input, DialogFailure::Internal),
            )
        }
    }
}

pub async fn update(
    State(lists): State<Watchlists>,
    Path(id): Path<i64>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(input): FormOrJson<WatchlistDialogInput>,
) -> Result<Response, super::Failure> {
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
        Ok(UpdateOutcome::Updated) if client.is_html() => {
            see_other_owned(format!("/watchlists/{id}"))
        }
        Ok(UpdateOutcome::Updated) => json_response(
            StatusCode::OK,
            json!({ "success": true, "code": "updated", "message": "Watchlist updated.", "watchlistId": id }),
        ),
        Ok(UpdateOutcome::NotFound) => rejection_response(
            client,
            dialog::rejected(target, &input, DialogFailure::NotFound),
        ),
        Err(error) => {
            eprintln!("Watchlist update failed for {id}: {error}");
            rejection_response(
                client,
                dialog::rejected(target, &input, DialogFailure::Internal),
            )
        }
    })
}

fn delete_failure(
    client: WebClient,
    status: StatusCode,
    code: &'static str,
    message: &'static str,
) -> Response {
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
        Ok(None) => {
            return delete_failure(
                client,
                StatusCode::NOT_FOUND,
                "not_found",
                NOT_FOUND_MESSAGE,
            );
        }
        Err(error) => {
            eprintln!("Delete dialog read failed for watchlist {watchlist_id}: {error}");
            return delete_failure(
                client,
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                DELETE_FAILED_MESSAGE,
            );
        }
    };
    if client.is_json() {
        return json_response(
            StatusCode::OK,
            json!({ "watchlistId": record.id, "name": record.name }),
        );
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
    render_template(
        StatusCode::OK,
        DeleteFormFragment { form: &form },
        "Unable to load delete dialog.",
    )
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
        Ok(DeleteOutcome::NotFound) => delete_failure(
            client,
            StatusCode::NOT_FOUND,
            "not_found",
            NOT_FOUND_MESSAGE,
        ),
        Err(error) => {
            eprintln!("Delete failed for watchlist {watchlist_id}: {error}");
            delete_failure(
                client,
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                DELETE_FAILED_MESSAGE,
            )
        }
    }
}
