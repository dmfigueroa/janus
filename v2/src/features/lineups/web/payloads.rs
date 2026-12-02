use crate::features::lineups::manage_view::{
    LineupEditorDraft, LineupEditorSurface, parse_reference_token,
};
use crate::features::lineups::{LineupReference, SystemLineupKey};
use axum::body::Bytes;
use axum::http::{HeaderMap, header};
use serde_json::Value;
use std::collections::HashSet;

fn is_json_content_type(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(';')
                .next()
                .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
        })
}

pub(super) fn parse_editor_payload(
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<LineupEditorDraft, String> {
    if is_json_content_type(headers) {
        let value: Value =
            serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.".to_owned())?;
        let object = value
            .as_object()
            .ok_or_else(|| "Expected a JSON object.".to_owned())?;
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let mut selected_ids = Vec::new();
        if let Some(raw_ids) = object.get("watchlistIds") {
            let ids = raw_ids
                .as_array()
                .ok_or_else(|| "watchlistIds must be an array.".to_owned())?;
            for raw_id in ids {
                let id = raw_id
                    .as_i64()
                    .ok_or_else(|| "watchlistIds must contain integers.".to_owned())?;
                selected_ids.push(id);
            }
        }
        let search = object
            .get("search")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let selected_only = object
            .get("selectedOnly")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let surface = LineupEditorSurface::parse(object.get("surface").and_then(Value::as_str));
        return Ok(LineupEditorDraft {
            name,
            selected_ids,
            search,
            selected_only,
            surface,
        });
    }

    let pairs = parse_form_pairs(body);
    let mut name = String::new();
    let mut selected_ids = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut search = String::new();
    let mut selected_only = false;
    let mut surface = LineupEditorSurface::Manage;
    for (key, value) in pairs {
        match key.as_str() {
            "name" => name = value,
            "watchlistIds" => {
                if value.is_empty() {
                    continue;
                }
                let id = value
                    .parse::<i64>()
                    .map_err(|_| "Invalid watchlist identifier.".to_owned())?;
                if seen_ids.insert(id) {
                    selected_ids.push(id);
                }
            }
            "search" => search = value,
            "selectedOnly" => selected_only = matches!(value.as_str(), "true" | "1" | "on"),
            "surface" => surface = LineupEditorSurface::parse(Some(value.as_str())),
            _ => {}
        }
    }
    Ok(LineupEditorDraft {
        name,
        selected_ids,
        search,
        selected_only,
        surface,
    })
}

pub(super) fn parse_enable_payload(
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<(LineupReference, bool), String> {
    if is_json_content_type(headers) {
        let value: Value =
            serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.".to_owned())?;
        let object = value
            .as_object()
            .ok_or_else(|| "Expected a JSON object.".to_owned())?;
        let reference = object
            .get("reference")
            .and_then(parse_json_reference)
            .ok_or_else(|| "Invalid lineup reference.".to_owned())?;
        let enabled = object
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or_else(|| "enabled must be a boolean.".to_owned())?;
        return Ok((reference, enabled));
    }

    let pairs = parse_form_pairs(body);
    let mut reference = None;
    let mut enabled = None;
    for (key, value) in pairs {
        match key.as_str() {
            "reference" => reference = parse_reference_token(&value),
            "enabled" => {
                enabled = match value.as_str() {
                    "true" | "1" | "on" => Some(true),
                    "false" | "0" => Some(false),
                    _ => None,
                };
            }
            _ => {}
        }
    }
    let reference = reference.ok_or_else(|| "Invalid lineup reference.".to_owned())?;
    let enabled = enabled.ok_or_else(|| "Invalid enabled state.".to_owned())?;
    Ok((reference, enabled))
}

pub(super) fn parse_reorder_payload(
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<Vec<LineupReference>, String> {
    if is_json_content_type(headers) {
        let value: Value =
            serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.".to_owned())?;
        let object = value
            .as_object()
            .ok_or_else(|| "Expected a JSON object.".to_owned())?;
        let list = object
            .get("references")
            .or_else(|| object.get("lineups"))
            .and_then(Value::as_array)
            .ok_or_else(|| "references must be an array.".to_owned())?;
        let mut references = Vec::with_capacity(list.len());
        for entry in list {
            let reference = parse_json_reference(entry)
                .ok_or_else(|| "Invalid lineup reference.".to_owned())?;
            references.push(reference);
        }
        return Ok(references);
    }

    let pairs = parse_form_pairs(body);
    let mut references = Vec::new();
    for (key, value) in pairs {
        match key.as_str() {
            "reference" => {
                let reference = parse_reference_token(&value)
                    .ok_or_else(|| "Invalid lineup reference.".to_owned())?;
                references.push(reference);
            }
            "references" => {
                for token in value.split(',').filter(|part| !part.trim().is_empty()) {
                    let reference = parse_reference_token(token)
                        .ok_or_else(|| "Invalid lineup reference.".to_owned())?;
                    references.push(reference);
                }
            }
            _ => {}
        }
    }
    Ok(references)
}

fn parse_json_reference(value: &Value) -> Option<LineupReference> {
    if let Some(token) = value.as_str() {
        return parse_reference_token(token);
    }
    let object = value.as_object()?;
    match object.get("kind").and_then(Value::as_str)? {
        "system" => object
            .get("key")
            .and_then(Value::as_str)
            .and_then(SystemLineupKey::parse)
            .map(LineupReference::System),
        "custom" => object
            .get("id")
            .and_then(Value::as_i64)
            .filter(|id| *id > 0)
            .map(LineupReference::Custom),
        _ => None,
    }
}

fn parse_form_pairs(body: &Bytes) -> Vec<(String, String)> {
    let raw = String::from_utf8_lossy(body);
    raw.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((key, value)) => (percent_decode_form(key), percent_decode_form(value)),
            None => (percent_decode_form(pair), String::new()),
        })
        .collect()
}

fn percent_decode_form(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                output.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                if let (Some(high), Some(low)) =
                    (hex_digit(bytes[index + 1]), hex_digit(bytes[index + 2]))
                {
                    output.push((high << 4) | low);
                    index += 3;
                } else {
                    output.push(b'%');
                    index += 1;
                }
            }
            byte => {
                output.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&output).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
