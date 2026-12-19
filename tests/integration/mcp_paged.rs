use crate::common;

use common::mcp_contract::{assert_accepted_matches_declared, assert_output_matches};
use janus_v2::mcp::paged::{contract, contracts, item_envelope, summary_envelope};
use janus_v2::{
    GroupedTitle, ItemOrderMode, ItemPage, ItemResults, MediaType, SummaryPage, WatchlistItem,
    WatchlistRecord, WatchlistStats, WatchlistSummary,
};
use serde_json::Value;

fn item() -> WatchlistItem {
    WatchlistItem {
        id: 7,
        watchlist_id: 3,
        tmdb_id: "tmdb-7".into(),
        source: "tmdb".into(),
        media_type: MediaType::Episode,
        title: "Pilot".into(),
        parent_id: Some("tmdb-1".into()),
        parent_title: Some("Show".into()),
        season: Some(1),
        episode: Some("S01E01".into()),
        poster_path: Some("/pilot.jpg".into()),
        release_date: Some("2020-01-01".into()),
        vote_average: Some(7.5),
        runtime: Some(42),
        custom_rank: None,
        is_watched: false,
        authors: None,
        added_at: "2020-01-02 00:00:00".into(),
    }
}

fn summary() -> WatchlistSummary {
    WatchlistSummary {
        watchlist: WatchlistRecord {
            id: 3,
            name: "Shows".into(),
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
            next_unwatched: Some(item()),
            cover_image: Some("/pilot.jpg".into()),
            cover_media_type: Some(MediaType::Episode),
        },
    }
}

fn assert_page_output(name: &str, value: &Value) {
    let contract = contract(name).unwrap_or_else(|| panic!("{name} is not a page contract"));
    assert_output_matches(contract.name, &contract.tool, value);
}

#[test]
fn every_page_contract_accepts_exactly_its_declared_fields() {
    for contract in contracts() {
        assert_accepted_matches_declared(contract.name, &contract.tool, contract.accepted);
    }
}

#[test]
fn summary_pages_satisfy_the_list_and_search_schema() {
    let page = summary_envelope(SummaryPage {
        watchlists: vec![summary()],
        next_cursor: Some("cursor".into()),
    });
    assert_page_output("list_watchlists", &page);
    assert_page_output("search_watchlists", &page);
}

#[test]
fn item_pages_satisfy_the_get_schema() {
    let page = item_envelope(ItemPage::Get {
        watchlist: Box::new(summary()),
        results: ItemResults::Items(vec![item()]),
        next_cursor: None,
        order_token: Some("token".into()),
    });
    assert_page_output("get_watchlist", &page);
}

#[test]
fn title_pages_satisfy_the_find_schema() {
    let page = item_envelope(ItemPage::Find {
        results: ItemResults::Titles(vec![GroupedTitle {
            source: "tmdb".into(),
            provider_id: "tmdb-1".into(),
            media_type: MediaType::Episode,
            title: "Show".into(),
            matching_item_count: 1,
        }]),
        next_cursor: None,
    });
    assert_page_output("find_watchlist_items", &page);
}
