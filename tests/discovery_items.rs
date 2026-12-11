use janus_v2::{
    DiscoveryError, ExactSelector, FindDiscoveryRequest, FindQuery, GetDiscoveryRequest, GetQuery,
    ItemQuery, ProviderIdentity,
};

fn find_request() -> FindDiscoveryRequest {
    FindDiscoveryRequest {
        watchlist_id: Some(41),
        ..Default::default()
    }
}

fn validate_find(request: FindDiscoveryRequest) -> Result<ItemQuery, DiscoveryError> {
    ItemQuery::validate_find(request)
}

#[test]
fn selector_accepts_an_item_id() {
    let by_id = validate_find(FindDiscoveryRequest {
        watchlist_item_id: Some(101),
        ..find_request()
    })
    .unwrap();
    assert!(matches!(
        by_id,
        ItemQuery::Find(FindQuery::Exact {
            selector: ExactSelector::Id(101),
            ..
        })
    ));
}

#[test]
fn selector_accepts_a_provider_identity() {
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
}

#[test]
fn selector_accepts_a_text_query() {
    let by_text = validate_find(FindDiscoveryRequest {
        query: Some("show".into()),
        ..find_request()
    })
    .unwrap();
    assert!(matches!(
        by_text,
        ItemQuery::Find(FindQuery::Text { query, .. }) if query == "show"
    ));
}

#[test]
fn selector_rejects_conflicting_shapes() {
    for request in [
        FindDiscoveryRequest {
            watchlist_item_id: Some(101),
            query: Some("show".into()),
            ..find_request()
        },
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
    ] {
        assert!(
            matches!(validate_find(request), Err(DiscoveryError::InvalidInput(_))),
            "expected a selector conflict"
        );
    }
}

#[test]
fn provider_selector_requires_every_identity_field() {
    for request in [
        FindDiscoveryRequest {
            provider: Some("tmdb".into()),
            ..find_request()
        },
        FindDiscoveryRequest {
            provider: Some("tmdb".into()),
            provider_id: Some("ep-1".into()),
            ..find_request()
        },
        FindDiscoveryRequest {
            provider_id: Some("ep-1".into()),
            media_type: Some("episode".into()),
            ..find_request()
        },
    ] {
        assert!(matches!(
            validate_find(request),
            Err(DiscoveryError::InvalidInput(_))
        ));
    }
}

#[test]
fn exact_selector_rejects_page_requests() {
    assert!(matches!(
        validate_find(FindDiscoveryRequest {
            watchlist_item_id: Some(101),
            page_size: Some(1),
            ..find_request()
        }),
        Err(DiscoveryError::InvalidInput(_))
    ));
    assert!(matches!(
        validate_find(FindDiscoveryRequest {
            provider: Some("tmdb".into()),
            provider_id: Some("ep-1".into()),
            media_type: Some("episode".into()),
            cursor: Some("cursor".into()),
            ..find_request()
        }),
        Err(DiscoveryError::InvalidInput(_))
    ));
}

#[test]
fn text_selector_allows_page_requests() {
    assert!(
        validate_find(FindDiscoveryRequest {
            query: Some("show".into()),
            page_size: Some(1),
            ..find_request()
        })
        .is_ok()
    );
}

#[test]
fn get_accepts_any_positive_watchlist_id() {
    let query = ItemQuery::validate_get(GetDiscoveryRequest {
        watchlist_id: Some(41),
        ..Default::default()
    })
    .unwrap();
    assert!(matches!(
        query,
        ItemQuery::Get(GetQuery {
            watchlist_id: 41,
            ..
        })
    ));
}
