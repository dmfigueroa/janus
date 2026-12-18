use super::super::Watchlists;
use super::super::dialog::{
    self, DialogFailure, DialogRejection, DialogTarget, WatchlistDialogInput, WatchlistDialogMode,
    WatchlistForm,
};
use super::super::write::UpdateOutcome;
use super::{failure, json_response};
use crate::http::{
    FormOrJson, Representation, ResponseFormat, htmx_notice_response, is_htmx_request, see_other,
    see_other_owned, with_api_vary,
};
use askama::Template;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
};
#[derive(Template)]
#[template(path = "watchlist-form.html")]
struct FormFragment<'a> {
    form: &'a WatchlistForm,
}

fn saved_response(title: &'static str, mode: WatchlistDialogMode) -> Response {
    let trigger = serde_json::json!({
        "watchlist-saved": {"mode": mode.as_str(), "message": title},
        "dialog-close": "#watchlist-dialog"
    })
    .to_string();
    htmx_notice_response(Some(&trigger), title)
}

fn form_failure(form: WatchlistForm, status: StatusCode) -> Response {
    match (FormFragment { form: &form }).render() {
        Ok(html) => with_api_vary((status, Html(html)).into_response()),
        Err(error) => failure(error).into_response(),
    }
}

fn rejection_response(htmx: bool, format: ResponseFormat, rejection: DialogRejection) -> Response {
    let DialogRejection { failure, form } = rejection;
    if htmx || format.representation() == Representation::Html {
        return form_failure(*form, StatusCode::OK);
    }
    let status = match failure {
        DialogFailure::Validation(_) => StatusCode::BAD_REQUEST,
        DialogFailure::NotFound => StatusCode::NOT_FOUND,
        DialogFailure::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let mut body = serde_json::json!({
        "success": false,
        "code": failure.code(),
        "message": form.error_message(),
    });
    if let Some(watchlist_id) = form.watchlist_id {
        body["watchlistId"] = serde_json::json!(watchlist_id);
    }
    json_response(status, body)
}

pub async fn create(
    State(lists): State<Watchlists>,
    format: ResponseFormat,
    headers: HeaderMap,
    FormOrJson(input): FormOrJson<WatchlistDialogInput>,
) -> Response {
    let htmx = is_htmx_request(&headers);
    let new_watchlist = match dialog::submit_create(&input) {
        Ok(new_watchlist) => new_watchlist,
        Err(rejection) => return rejection_response(htmx, format, rejection),
    };
    match lists.create_watchlist(new_watchlist).await {
        Ok(record) => {
            if htmx {
                saved_response(
                    "Watchlist created successfully",
                    WatchlistDialogMode::Create,
                )
            } else if format.representation() == Representation::Html {
                see_other("/watchlists")
            } else {
                json_response(
                    StatusCode::OK,
                    serde_json::json!({
                        "success": true,
                        "code": "created",
                        "message": "Watchlist created.",
                        "watchlist": {
                            "id": record.id,
                            "name": record.name,
                            "description": record.description,
                            "itemOrderMode": record.item_order_mode.as_str(),
                        },
                    }),
                )
            }
        }
        Err(error) => {
            eprintln!("Watchlist create failed: {error}");
            rejection_response(
                htmx,
                format,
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
    let htmx = is_htmx_request(&headers);
    let Some(record) = lists.record(id).await.map_err(failure)? else {
        return Ok(rejection_response(
            htmx,
            format,
            DialogRejection::missing(id),
        ));
    };
    let target = DialogTarget::Edit(&record);
    let changes = match dialog::submit_edit(&record, &input) {
        Ok(changes) => changes,
        Err(rejection) => return Ok(rejection_response(htmx, format, rejection)),
    };
    match lists.update_watchlist(changes).await {
        Ok(UpdateOutcome::Updated) => {
            if htmx {
                Ok(saved_response(
                    "Changes saved successfully",
                    WatchlistDialogMode::Edit,
                ))
            } else if format.representation() == Representation::Html {
                Ok(see_other_owned(format!("/watchlists/{id}")))
            } else {
                Ok(json_response(
                    StatusCode::OK,
                    serde_json::json!({
                        "success": true,
                        "code": "updated",
                        "message": "Watchlist updated.",
                        "watchlistId": id,
                    }),
                ))
            }
        }
        Ok(UpdateOutcome::NotFound) => Ok(rejection_response(
            htmx,
            format,
            dialog::rejected(target, &input, DialogFailure::NotFound),
        )),
        Err(error) => {
            eprintln!("Watchlist update failed for {id}: {error}");
            Ok(rejection_response(
                htmx,
                format,
                dialog::rejected(target, &input, DialogFailure::Internal),
            ))
        }
    }
}
