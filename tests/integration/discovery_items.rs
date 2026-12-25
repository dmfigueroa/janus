use janus_v2::{
    DiscoveryError, ExactSelector, FindDiscoveryRequest, FindQuery, GetDiscoveryRequest, GetQuery, ItemQuery,
    ProviderIdentity,
};

fn find_request() -> FindDiscoveryRequest {
    FindDiscoveryRequest { watchlist_id: Some(41), ..Default::default() }
}

fn validate_find(request: FindDiscoveryRequest) -> Result<ItemQuery, DiscoveryError> {
    ItemQuery::validate_find(request)
}

#[test]
fn item_query_selector_validation() {
    let by_id = validate_find(FindDiscoveryRequest { watchlist_item_id: Some(101), ..find_request() }).unwrap();
    assert!(matches!(by_id, ItemQuery::Find(FindQuery::Exact { selector: ExactSelector::Id(101), .. })));

    let by_provider = validate_find(FindDiscoveryRequest {
        provider: Some("tmdb".into()),
        provider_id: Some("ep-1".into()),
        media_type: Some("episode".into()),
        ..find_request()
    })
    .unwrap();
    assert!(matches!(
        by_provider,
        ItemQuery::Find(FindQuery::Exact {
            selector: ExactSelector::Provider(ProviderIdentity { provider, .. }),
            ..
        }) if provider == "tmdb"
    ));

    let by_text = validate_find(FindDiscoveryRequest { query: Some("show".into()), ..find_request() }).unwrap();
    assert!(matches!(
        by_text,
        ItemQuery::Find(FindQuery::Text { query, .. }) if query == "show"
    ));
    assert!(
        validate_find(FindDiscoveryRequest { query: Some("show".into()), page_size: Some(1), ..find_request() })
            .is_ok()
    );

    let get_query =
        ItemQuery::validate_get(GetDiscoveryRequest { watchlist_id: Some(41), ..Default::default() }).unwrap();
    assert!(matches!(get_query, ItemQuery::Get(GetQuery { watchlist_id: 41, .. })));

    for invalid in [
        FindDiscoveryRequest { watchlist_item_id: Some(101), query: Some("show".into()), ..find_request() },
        FindDiscoveryRequest {
            watchlist_item_id: Some(101),
            provider: Some("tmdb".into()),
            provider_id: Some("ep-1".into()),
            media_type: Some("episode".into()),
            ..find_request()
        },
        FindDiscoveryRequest {
            provider: Some("tmdb".into()),
            provider_id: Some("ep-1".into()),
            media_type: Some("episode".into()),
            query: Some("show".into()),
            ..find_request()
        },
        find_request(),
        FindDiscoveryRequest { provider: Some("tmdb".into()), ..find_request() },
        FindDiscoveryRequest { provider: Some("tmdb".into()), provider_id: Some("ep-1".into()), ..find_request() },
        FindDiscoveryRequest { provider_id: Some("ep-1".into()), media_type: Some("episode".into()), ..find_request() },
        FindDiscoveryRequest { watchlist_item_id: Some(101), page_size: Some(1), ..find_request() },
        FindDiscoveryRequest {
            provider: Some("tmdb".into()),
            provider_id: Some("ep-1".into()),
            media_type: Some("episode".into()),
            cursor: Some("cursor".into()),
            ..find_request()
        },
    ] {
        assert!(matches!(validate_find(invalid), Err(DiscoveryError::InvalidInput(_))));
    }
}
