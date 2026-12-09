use crate::features::lineups::manage_view::{LineupEditorDraft, LineupEditorSurface};
use crate::features::lineups::{LineupReference, SystemLineupKey};
use axum::body::Bytes;
use axum::http::{HeaderMap, header};
use serde::Deserialize;
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(untagged)]
enum ReferenceInput {
    Token(String),
    Tagged(TaggedReference),
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum TaggedReference {
    System { key: SystemLineupKey },
    Custom { id: i64 },
}

impl TryFrom<ReferenceInput> for LineupReference {
    type Error = &'static str;

    fn try_from(input: ReferenceInput) -> Result<Self, Self::Error> {
        match input {
            ReferenceInput::Token(token) => token.parse(),
            ReferenceInput::Tagged(TaggedReference::System { key }) => Ok(Self::System(key)),
            ReferenceInput::Tagged(TaggedReference::Custom { id }) if id > 0 => {
                Ok(Self::Custom(id))
            }
            ReferenceInput::Tagged(TaggedReference::Custom { .. }) => {
                Err("Invalid lineup reference.")
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EditorJsonPayload {
    #[serde(default)]
    name: String,
    #[serde(default)]
    watchlist_ids: Vec<i64>,
    #[serde(default)]
    search: String,
    #[serde(default)]
    selected_only: bool,
    #[serde(default)]
    surface: Option<String>,
}

#[derive(Deserialize)]
struct EnableJsonPayload {
    reference: ReferenceInput,
    enabled: bool,
}

#[derive(Deserialize)]
struct ReorderJsonPayload {
    #[serde(alias = "lineups")]
    references: Vec<ReferenceInput>,
}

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

fn parse_form_bool(value: &str) -> Option<bool> {
    match value {
        "true" | "1" | "on" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

pub(super) fn parse_editor_payload(
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<LineupEditorDraft, &'static str> {
    if is_json_content_type(headers) {
        let payload: EditorJsonPayload =
            serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.")?;
        return Ok(LineupEditorDraft {
            name: payload.name,
            selected_ids: payload.watchlist_ids,
            search: payload.search,
            selected_only: payload.selected_only,
            surface: LineupEditorSurface::parse(payload.surface.as_deref()),
        });
    }

    let mut draft = LineupEditorDraft {
        name: String::new(),
        selected_ids: Vec::new(),
        search: String::new(),
        selected_only: false,
        surface: LineupEditorSurface::Manage,
    };
    let mut seen_ids = HashSet::new();
    for (key, value) in form_urlencoded::parse(body) {
        match key.as_ref() {
            "name" => draft.name = value.into_owned(),
            "watchlistIds" if !value.is_empty() => {
                let id = value
                    .parse::<i64>()
                    .map_err(|_| "Invalid watchlist identifier.")?;
                if seen_ids.insert(id) {
                    draft.selected_ids.push(id);
                }
            }
            "search" => draft.search = value.into_owned(),
            "selectedOnly" => draft.selected_only = parse_form_bool(&value).unwrap_or(false),
            "surface" => draft.surface = LineupEditorSurface::parse(Some(&value)),
            _ => {}
        }
    }
    Ok(draft)
}

pub(super) fn parse_enable_payload(
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<(LineupReference, bool), &'static str> {
    if is_json_content_type(headers) {
        let payload: EnableJsonPayload =
            serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.")?;
        return Ok((
            LineupReference::try_from(payload.reference)?,
            payload.enabled,
        ));
    }

    let mut reference = None;
    let mut enabled = None;
    for (key, value) in form_urlencoded::parse(body) {
        match key.as_ref() {
            "reference" => reference = value.parse::<LineupReference>().ok(),
            "enabled" => enabled = parse_form_bool(&value),
            _ => {}
        }
    }
    let reference = reference.ok_or("Invalid lineup reference.")?;
    let enabled = enabled.ok_or("Invalid enabled state.")?;
    Ok((reference, enabled))
}

pub(super) fn parse_reorder_payload(
    headers: &HeaderMap,
    body: &Bytes,
) -> Result<(Vec<LineupReference>, Option<String>), &'static str> {
    if is_json_content_type(headers) {
        let payload: ReorderJsonPayload =
            serde_json::from_slice(body).map_err(|_| "Invalid JSON payload.")?;
        let references = payload
            .references
            .into_iter()
            .map(LineupReference::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        return Ok((references, None));
    }

    let mut references = Vec::new();
    let mut moved = None;
    for (key, value) in form_urlencoded::parse(body) {
        match key.as_ref() {
            "reference" => references.push(value.parse()?),
            "references" => {
                for token in value.split(',').filter(|part| !part.trim().is_empty()) {
                    references.push(token.parse()?);
                }
            }
            "moved" if !value.trim().is_empty() => moved = Some(value.into_owned()),
            _ => {}
        }
    }
    Ok((references, moved))
}
