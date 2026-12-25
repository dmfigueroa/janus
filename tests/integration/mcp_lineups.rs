use crate::common;

use common::mcp_contract::{assert_accepted_matches_declared, assert_output_matches};
use common::{mcp_session, result, rpc, seeded_memory_db};
use janus_v2::mcp::lineups::{
    batch_created_entry, batch_envelope, batch_invalid_entry, batch_rejection_entry, batch_success_entry,
    command_envelope, contract, contracts, get_envelope, list_envelope,
};
use janus_v2::{
    CustomLineup, ItemOrderMode, Lineup, LineupErrorField, LineupRejection, LineupRejectionCode, MediaType,
    SystemLineup, SystemLineupKey, WatchlistItem, WatchlistRecord, WatchlistStats, WatchlistSummary,
};
use serde_json::{Value, json};

fn summary() -> WatchlistSummary {
    let item = WatchlistItem {
        id: 7,
        watchlist_id: 3,
        tmdb_id: "tmdb-7".into(),
        source: "tmdb".into(),
        media_type: MediaType::Movie,
        title: "Film".into(),
        parent_id: None,
        parent_title: None,
        season: None,
        episode: None,
        poster_path: Some("/film.jpg".into()),
        release_date: Some("2020-01-01".into()),
        vote_average: Some(7.5),
        runtime: Some(120),
        custom_rank: None,
        is_watched: false,
        authors: None,
        added_at: "2020-01-02 00:00:00".into(),
    };
    WatchlistSummary {
        watchlist: WatchlistRecord {
            id: 3,
            name: "Films".into(),
            description: None,
            item_order_mode: ItemOrderMode::Release,
            created_at: "2020-01-01 00:00:00".into(),
            updated_at: None,
            last_watched_at: None,
            rotation_entry_position: None,
            last_item_added_at: None,
            paused_at: None,
        },
        stats: WatchlistStats {
            total_items: 1,
            watched_items: 0,
            progress: 0,
            next_unwatched: Some(item),
            cover_image: Some("/film.jpg".into()),
            cover_media_type: Some(MediaType::Movie),
        },
    }
}

fn assert_lineup_output(name: &str, value: &Value) {
    let contract = contract(name).unwrap_or_else(|| panic!("{name} is not a lineup contract"));
    assert_output_matches(contract.name, &contract.tool, value);
}

#[test]
fn lineup_contracts_and_envelopes_satisfy_schemas() {
    for contract in contracts() {
        assert_accepted_matches_declared(contract.name, &contract.tool, contract.accepted);
    }

    let system = Lineup::System(SystemLineup {
        identity: janus_v2::LineupModel {
            id: 1,
            kind: janus_v2::LineupKind::System,
            system_key: Some(SystemLineupKey::Movie),
            name: "Movies".into(),
            enabled: true,
            rank: 0,
        },
        system_key: SystemLineupKey::Movie,
        eligible_watchlists: vec![summary()],
    });
    let custom = Lineup::Custom(CustomLineup {
        identity: janus_v2::LineupModel {
            id: 6,
            kind: janus_v2::LineupKind::Custom,
            system_key: None,
            name: "Weekend".into(),
            enabled: false,
            rank: 5,
        },
        configured_watchlists: vec![summary()],
        eligible_watchlists: vec![summary()],
    });

    assert_lineup_output("list_lineups", &list_envelope(&[system.clone(), custom.clone()]));
    assert_lineup_output("get_lineup", &get_envelope(Some(&system)));
    assert_lineup_output("get_lineup", &get_envelope(Some(&custom)));
    assert_lineup_output("get_lineup", &get_envelope(None));

    let name_rejection = LineupRejection {
        code: LineupRejectionCode::ValidationError,
        field: Some(LineupErrorField::Name),
        message: "Enter a name for this lineup.".into(),
    };
    let forbidden_rejection = LineupRejection {
        code: LineupRejectionCode::Forbidden,
        field: None,
        message: "Automatic lineups cannot be deleted.".into(),
    };

    assert_lineup_output(
        "create_lineups",
        &batch_envelope(vec![
            batch_created_entry(0, 6),
            batch_rejection_entry(1, name_rejection.clone()),
            batch_invalid_entry(2),
        ]),
    );
    assert_lineup_output(
        "update_lineups",
        &batch_envelope(vec![batch_success_entry(0, "updated"), batch_rejection_entry(1, name_rejection)]),
    );
    assert_lineup_output(
        "delete_lineups",
        &batch_envelope(vec![batch_success_entry(0, "deleted"), batch_rejection_entry(1, forbidden_rejection.clone())]),
    );
    assert_lineup_output("set_lineup_watchlists", &command_envelope(Ok(())));
    assert_lineup_output("set_lineup_watchlists", &command_envelope(Err(forbidden_rejection.clone())));
    assert_lineup_output("reorder_lineups", &command_envelope(Ok(())));
    assert_lineup_output("reorder_lineups", &command_envelope(Err(forbidden_rejection)));
}

#[tokio::test]
async fn lineup_envelopes_omit_cooling_watchlists() {
    let app = janus_v2::database_router(seeded_memory_db().await);
    let session = mcp_session(&app, "lineup-cool-down").await;
    let call = |tool: &'static str, arguments: Value| {
        let app = &app;
        let session = &session;
        async move {
            result(rpc(app, json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}), Some(session)).await).await
        }
    };
    let tv = |response: &Value| {
        response["structuredContent"]["lineups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|lineup| lineup["systemKey"] == "television")
            .unwrap()
            .clone()
    };
    let before = tv(&call("list_lineups", json!({})).await);
    let count = before["eligibleCount"].as_i64().unwrap();
    let skipped = call("skip_watchlists", json!({"watchlistIds": [41]})).await;
    assert_eq!(skipped["structuredContent"]["results"][0]["code"], "skipped");
    let after = tv(&call("list_lineups", json!({})).await);
    assert_eq!(after["eligibleCount"], count - 1);
    assert!(after["eligibleWatchlists"].as_array().unwrap().iter().all(|summary| summary["id"] != 41));
}
