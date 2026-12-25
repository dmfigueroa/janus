use janus_v2::integrations::google_books::{
    FixtureBody, FixtureRoute, FixtureTransport, GoogleBooksCatalog, GoogleBooksClient, GoogleBooksFailure, validate_id,
};
use serde_json::json;

fn client(routes: Vec<FixtureRoute>) -> (GoogleBooksClient<FixtureTransport>, FixtureTransport) {
    let transport = FixtureTransport::new(routes);
    let client = GoogleBooksClient::with_key(transport.clone(), Some("test-books-key".into()));
    (client, transport)
}

#[tokio::test]
async fn search_requests_page_offset_maps_authors_and_handles_missing_title() {
    let (client, transport) = client(vec![
        FixtureRoute {
            path_contains: "q=test".into(),
            body: FixtureBody::Json(json!({
                "totalItems": 41,
                "items": [{
                    "id": "zyTCAlFPjgYC",
                    "volumeInfo": {
                        "title": "Test Book",
                        "authors": ["Author One", "Author Two"],
                        "publishedDate": "2024-02-03",
                        "averageRating": 4.5,
                        "description": "A book.",
                        "imageLinks": {"thumbnail": "http://example.com/cover.jpg&zoom=1&edge=curl"}
                    }
                }]
            })),
        },
        FixtureRoute {
            path_contains: "q=blank".into(),
            body: FixtureBody::Json(json!({"totalItems": 1, "items": [{"id": "book-1", "volumeInfo": {}}]})),
        },
    ]);
    let page = client.search("test query", 2).await.unwrap();
    assert_eq!(page.total_results, 41);
    let hit = &page.hits[0];
    assert_eq!(hit.authors.as_deref(), Some(["Author One".to_owned(), "Author Two".to_owned()].as_slice()));
    assert_eq!(hit.poster.as_deref(), Some("https://example.com/cover.jpg&zoom=0"));
    assert_eq!(
        (hit.year.as_deref(), hit.release_date.as_deref(), hit.rating),
        (Some("2024"), Some("2024-02-03"), Some(9.0))
    );
    let call = &transport.calls()[0];
    assert!(
        call.url.contains("startIndex=20") && call.url.contains("maxResults=20") && call.api_key == "test-books-key"
    );

    let fallback = client.search("blank", 1).await.unwrap();
    assert_eq!(
        (fallback.hits[0].title.as_str(), fallback.hits[0].authors.as_deref(), fallback.hits[0].poster.as_deref()),
        ("Unknown Title", None, None)
    );
}

#[tokio::test]
async fn details_request_volume_id_and_missing_key_skips_transport() {
    let (client, transport) = client(vec![FixtureRoute {
        path_contains: "/books/v1/volumes/zyTCAlFPjgYC".into(),
        body: FixtureBody::Json(
            json!({"id": "zyTCAlFPjgYC", "volumeInfo": {"title": "Canonical Book", "authors": ["Canonical Author"]}}),
        ),
    }]);
    let book = client.book("zyTCAlFPjgYC").await.unwrap();
    assert_eq!((book.id.as_str(), book.title.as_str()), ("zyTCAlFPjgYC", "Canonical Book"));
    assert_eq!(transport.calls()[0].url, "https://www.googleapis.com/books/v1/volumes/zyTCAlFPjgYC");

    let unconfigured_transport = FixtureTransport::new(vec![]);
    let unconfigured = GoogleBooksClient::with_key(unconfigured_transport.clone(), None);
    assert_eq!(unconfigured.book("book-1").await.unwrap_err(), GoogleBooksFailure::NotConfigured);
    assert!(unconfigured_transport.calls().is_empty());
}

#[tokio::test]
async fn malformed_body_and_adversarial_ids_fail_without_calling_provider() {
    let (client, transport) = client(vec![FixtureRoute {
        path_contains: "/books/v1/volumes?q=".into(),
        body: FixtureBody::Json(json!({"items": "nope"})),
    }]);
    assert_eq!(client.search("book", 1).await.unwrap_err(), GoogleBooksFailure::Unavailable);
    let before = transport.calls().len();
    for id in ["..", "../foo", "?key=x", "../volumes/other-endpoint", "has space"] {
        assert_eq!(client.book(id).await.unwrap_err(), GoogleBooksFailure::Unavailable, "{id}");
    }
    assert_eq!(transport.calls().len(), before);
    assert_eq!(validate_id(""), Err("Provider ID is required."));
    assert_eq!(validate_id("book id"), Err("Provider ID must be a Google Books volume id."));
    assert_eq!(validate_id(" book-42 "), Ok("book-42"));
}
