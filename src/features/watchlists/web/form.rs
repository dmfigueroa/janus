use super::super::Watchlists;
use super::super::dialog::{
    self, DialogFailure, DialogRejection, DialogTarget, WatchlistDialogInput, WatchlistDialogMode,
    WatchlistForm,
};
use super::super::write::UpdateOutcome;
use super::failure;
use crate::http::{FormOrJson, ResponseFormat, htmx_notice_response, see_other, see_other_owned};
use crate::http::{WebClient, json_response, render_api_template as render_template};
use askama::Template;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::Response,
};
use serde_json::json;

#[derive(Template)]
#[template(path = "watchlist-form.html")]
struct FormFragment<'a> {
    form: &'a WatchlistForm,
}

fn saved_response(title: &'static str, mode: WatchlistDialogMode) -> Response {
    let trigger = json!({
        "watchlist-saved": { "mode": mode.as_str(), "message": title },
        "dialog-close": "#watchlist-dialog"
    })
    .to_string();
    htmx_notice_response(Some(&trigger), title)
}

fn rejection_response(client: WebClient, rejection: DialogRejection) -> Response {
    let DialogRejection { failure, form } = rejection;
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
    if let Some(watchlist_id) = form.watchlist_id {
        body["watchlistId"] = json!(watchlist_id);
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
        Ok(new_watchlist) => new_watchlist,
        Err(rejection) => return rejection_response(client, rejection),
    };
    match lists.create_watchlist(new_watchlist).await {
        Ok(_) if client.htmx => saved_response(
            "Watchlist created successfully",
            WatchlistDialogMode::Create,
        ),
        Ok(_) if client.is_html() => see_other("/watchlists"),
        Ok(record) => json_response(
            StatusCode::OK,
            json!({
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
