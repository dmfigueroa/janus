use super::{Contract, LineupOperation};
use crate::features::lineups::SystemLineupKey;
use crate::features::watchlists::discovery::media_type_strings;
use crate::features::watchlists::mcp::paged::summary_schema;
use crate::features::watchlists::mcp::schema::{
    annotations, batch_input, batch_output, build_tool, obj, obj_all_required, output,
};
use serde_json::{Value, json};

const LIST_FIELDS: &[&str] = &[];
const GET_FIELDS: &[&str] = &["reference"];
const LINEUPS_FIELDS: &[&str] = &["lineups"];
const SET_WATCHLISTS_FIELDS: &[&str] = &["reference", "watchlistIds"];

pub(super) fn build_contracts() -> Vec<Contract> {
    let media = json!({"type": "string", "enum": media_type_strings()});
    let reference = reference_schema();
    let lineup = lineup_schema(&media, &reference);
    let list_output = output(
        json!({"lineups": {"type": "array", "items": lineup}}),
        Some(json!(["lineups"])),
    );
    let get_output = output(
        json!({"success": {"type": "boolean"}, "lineup": lineup, "code": {"type": "string"}, "message": {"type": "string"}}),
        Some(json!(["success"])),
    );
    let batch_out = batch_output(&[
        ("id", json!({"type": "number"})),
        ("field", json!({"type": "string"})),
    ]);
    let cmd_out = output(
        json!({"success": {"type": "boolean"}, "code": {"type": "string"}, "message": {"type": "string"}, "field": {"type": "string"}}),
        Some(json!(["success"])),
    );

    [
        ("list_lineups", "List lineups", "List all lineups in configured order.", obj(json!({}), None), list_output, annotations(true, false, None), LIST_FIELDS, LineupOperation::List),
        ("get_lineup", "Get lineup", "Read configured and eligible watchlists in a lineup.", obj(json!({"reference": reference}), Some(json!(["reference"]))), get_output, annotations(true, false, None), GET_FIELDS, LineupOperation::Get),
        ("create_lineups", "Create lineups", "Create custom lineups in order.", batch_input("lineups", json!({"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]})), batch_out.clone(), annotations(false, false, None), LINEUPS_FIELDS, LineupOperation::Create),
        ("update_lineups", "Update lineups", "Rename or enable lineups.", batch_input("lineups", json!({"type": "object", "properties": {"reference": reference, "name": {"type": "string"}, "enabled": {"type": "boolean"}}, "required": ["reference"]})), batch_out.clone(), annotations(false, false, None), LINEUPS_FIELDS, LineupOperation::Update),
        ("delete_lineups", "Delete lineups", "Delete custom lineups without deleting watchlists.", batch_input("lineups", reference.clone()), batch_out, annotations(false, true, None), LINEUPS_FIELDS, LineupOperation::Delete),
        ("set_lineup_watchlists", "Set lineup watchlists", "Replace all configured watchlists in a custom lineup.", obj(json!({"reference": reference, "watchlistIds": {"type": "array", "items": {"type": "integer", "minimum": 1}}}), Some(json!(["reference", "watchlistIds"]))), cmd_out.clone(), annotations(false, true, Some(true)), SET_WATCHLISTS_FIELDS, LineupOperation::SetWatchlists),
        ("reorder_lineups", "Reorder lineups", "Replace the complete order of all lineups.", obj(json!({"lineups": {"type": "array", "items": reference}}), Some(json!(["lineups"]))), cmd_out, annotations(false, false, Some(true)), LINEUPS_FIELDS, LineupOperation::Reorder),
    ]
    .into_iter()
    .map(|(name, title, description, input, out, ann, accepted, operation)| Contract {
        name,
        tool: build_tool(name, title, description, input, out, ann),
        accepted,
        operation,
    })
    .collect()
}

fn reference_schema() -> Value {
    json!({
        "anyOf": [
            obj_all_required(json!({"kind": {"type": "string", "const": "system"}, "key": {"type": "string", "enum": SystemLineupKey::all_as_str()}})),
            obj_all_required(json!({"kind": {"type": "string", "const": "custom"}, "id": {"type": "integer", "minimum": 1}})),
        ]
    })
}

fn lineup_schema(media: &Value, reference: &Value) -> Value {
    let summaries = json!({"type": "array", "items": summary_schema(media)});
    let base = json!({
        "id": {"type": "number"}, "name": {"type": "string"}, "enabled": {"type": "boolean"},
        "rank": {"type": "number"}, "reference": reference,
        "eligibleWatchlists": summaries, "eligibleCount": {"type": "number"},
    });
    let mut system = base.clone();
    system["kind"] = json!({"type": "string", "const": "system"});
    system["systemKey"] = json!({"type": "string", "enum": SystemLineupKey::all_as_str()});
    let mut custom = base;
    custom["kind"] = json!({"type": "string", "const": "custom"});
    custom["systemKey"] = json!({"type": "null"});
    custom["configuredWatchlists"] = summaries;
    custom["configuredCount"] = json!({"type": "number"});
    json!({ "anyOf": [obj_all_required(system), obj_all_required(custom)] })
}
