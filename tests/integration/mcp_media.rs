use crate::common;

use common::mcp_contract::assert_output_matches;
use janus_v2::addition::MediaAddition;
use janus_v2::mcp::media::{parse_addition, parse_custom_addition, tool};
use serde_json::json;

#[test]
fn search_projection_matches_its_output_schema() {
    let tool = tool("search_media").expect("search_media tool");
    let success = json!({
        "success": true,
        "results": [{
            "provider": "tmdb",
            "providerId": "550",
            "mediaType": "movie",
            "title": "Fight Club",
            "releaseDate": "1999-10-15",
            "year": "1999",
            "overview": "Club.",
            "posterImage": null
        }],
        "page": 1,
        "totalPages": 1,
        "totalResults": 1
    });
    let rejected = json!({
        "success": false,
        "code": "empty_query",
        "message": "Enter a search term to find media."
    });
    assert_output_matches("search_media", &tool, &success);
    assert_output_matches("search_media", &tool, &rejected);
}

#[test]
fn addition_projection_matches_its_output_schema() {
    let tool = tool("add_media_to_watchlists").expect("add tool");
    let added = json!({
        "results": [{
            "index": 0,
            "success": true,
            "code": "added",
            "message": "Added to watchlist",
            "watchlistId": 42,
            "provider": "tmdb",
            "providerId": "550",
            "affectedCount": 1
        }]
    });
    let rejected = json!({
        "results": [{
            "index": 1,
            "success": false,
            "code": "validation_error",
            "message": "Parent provider ID must be a TMDB numeric ID.",
            "affectedCount": 0
        }]
    });
    assert_output_matches("add_media_to_watchlists", &tool, &added);
    assert_output_matches("add_media_to_watchlists", &tool, &rejected);
}

#[test]
fn episode_parents_and_anchors_keep_v1_messages() {
    let cases = [
        (
            json!({"watchlistId": 42, "provider": "tmdb", "providerId": "1002", "mediaType": "episode", "parent": {"providerId": "1399junk"}}),
            "Parent provider ID must be a TMDB numeric ID.",
        ),
        (
            json!({"watchlistId": 42, "provider": "tmdb", "providerId": "1002", "mediaType": "episode", "parent": {"providerId": "0"}}),
            "Parent provider ID must be a positive safe integer.",
        ),
        (
            json!({"watchlistId": 42, "provider": "tmdb", "providerId": "1002", "mediaType": "episode", "parent": {"providerId": "9007199254740992"}}),
            "Parent provider ID must be a positive safe integer.",
        ),
        (
            json!({"watchlistId": 42, "provider": "tmdb", "providerId": "550", "mediaType": "movie", "insertionPosition": "before"}),
            "referenceItemId is required when insertionPosition is before or after.",
        ),
        (
            json!({"watchlistId": 42, "provider": "tmdb", "providerId": "550", "mediaType": "movie", "referenceItemId": 101}),
            "referenceItemId may only be set when insertionPosition is before or after.",
        ),
        (
            json!({"watchlistId": 42, "provider": "rawg", "providerId": "   ", "mediaType": "game"}),
            "Provider ID is required.",
        ),
    ];
    for (entry, message) in cases {
        let error = parse_addition(entry.as_object().unwrap()).unwrap_err();
        assert_eq!(error, message);
    }
}

#[test]
fn episode_parent_accepts_a_prefixed_tmdb_show_id() {
    let show = parse_addition(
        json!({"watchlistId": 42, "provider": "tmdb", "providerId": "1002", "mediaType": "episode", "parent": {"providerId": "tmdb:1399", "title": "Canonical Show"}})
            .as_object()
            .unwrap(),
    )
    .unwrap();
    assert!(matches!(
        show,
        MediaAddition::Episode {
            episode_id: 1002,
            show_id: 1399,
            ..
        }
    ));
}

#[test]
fn custom_addition_projection_matches_its_output_schema() {
    let tool = tool("add_custom_items_to_watchlists").expect("custom add tool");
    let added = json!({
        "results": [{
            "index": 0,
            "success": true,
            "code": "added",
            "message": "Added to watchlist",
            "watchlistId": 42,
            "mediaType": "movie",
            "affectedCount": 1
        }]
    });
    let internal = json!({
        "results": [{
            "index": 1,
            "success": false,
            "code": "internal_error",
            "message": "The operation failed unexpectedly. Verify its state before retrying."
        }]
    });
    assert_output_matches("add_custom_items_to_watchlists", &tool, &added);
    assert_output_matches("add_custom_items_to_watchlists", &tool, &internal);
}

#[test]
fn custom_addition_parser_keeps_v1_validation_messages() {
    let cases = [
        (
            json!({"watchlistId": 42, "title": "   ", "mediaType": "movie"}),
            "Title is required.",
        ),
        (
            json!({"watchlistId": 42, "title": "Bad", "mediaType": "movie", "year": "20x5"}),
            "Release date must be YYYY or YYYY-MM-DD.",
        ),
        (
            json!({"watchlistId": 42, "title": "Bad", "mediaType": "movie", "releaseDate": "2025-02-29"}),
            "Release date must be a valid calendar date.",
        ),
        (
            json!({"watchlistId": 42, "title": "Pilot", "mediaType": "episode"}),
            "Series title is required.",
        ),
        (
            json!({"watchlistId": 42, "title": "Pilot", "mediaType": "episode", "parentTitle": "Show"}),
            "Episode label is required.",
        ),
        (
            json!({"watchlistId": 42, "title": "Anchored", "mediaType": "movie", "insertionPosition": "before"}),
            "referenceItemId is required when insertionPosition is before or after.",
        ),
        (
            json!({"watchlistId": 42, "title": "Extra Ref", "mediaType": "movie", "referenceItemId": 101}),
            "referenceItemId may only be set when insertionPosition is before or after.",
        ),
    ];
    for (entry, message) in cases {
        let error = parse_custom_addition(entry.as_object().unwrap()).unwrap_err();
        assert_eq!(error, message);
    }
}
