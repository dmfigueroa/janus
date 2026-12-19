//! Fixture-backed Google Books client: URLs, mapping, and ID validation.

use janus_v2::integrations::google_books::{
    FixtureBody, FixtureRoute, FixtureTransport, GoogleBooksCatalog, GoogleBooksClient,
    GoogleBooksFailure,
};
use serde_json::json;

fn client(routes: Vec<FixtureRoute>) -> (GoogleBooksClient<FixtureTransport>, FixtureTransport) {
    let transport = FixtureTransport::new(routes);
    let client = GoogleBooksClient::with_key(transport.clone(), Some("test-books-key".into()));
    (client, transport)
}

fn search_page() -> serde_json::Value {
    json!({
        "totalItems": 41,
        "items": [{
            "id": "zyTCAlFPjgYC",
            "volumeInfo": {
                "title": "Test Book",
                "authors": ["Author One", "Author Two"],
                "publishedDate": "2024-02-03",
                "averageRating": 4.5,
                "description": "A book.",
                "imageLinks": {
                    "thumbnail": "http://example.com/cover.jpg&zoom=1&edge=curl"
                }
            }
        }]
    })
}

#[tokio::test]
async fn page_two_uses_start_index_twenty() {
    let (client, transport) = client(vec![FixtureRoute {
        path_contains: "/books/v1/volumes?q=".into(),
        body: FixtureBody::Json(search_page()),
    }]);
    let _ = client.search("test query", 2).await.unwrap();
    let calls = transport.calls();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].url.contains("/books/v1/volumes?q=test%20query"));
    assert!(calls[0].url.contains("startIndex=20"));
    assert!(calls[0].url.contains("maxResults=20"));
    assert_eq!(calls[0].api_key, "test-books-key");
}

#[tokio::test]
async fn search_maps_authors_and_rewrites_the_poster() {
    let (client, _) = client(vec![FixtureRoute {
        path_contains: "/books/v1/volumes?q=".into(),
        body: FixtureBody::Json(search_page()),
    }]);
    let page = client.search("test query", 1).await.unwrap();
    assert_eq!(page.total_results, 41);
    let hit = &page.hits[0];
    assert_eq!(
        hit.authors.as_deref(),
        Some(["Author One".to_owned(), "Author Two".to_owned()].as_slice())
    );
    assert_eq!(hit.title, "Test Book");
    assert_eq!(
        hit.poster.as_deref(),
        Some("https://example.com/cover.jpg&zoom=0")
    );
    assert_eq!(hit.year.as_deref(), Some("2024"));
    assert_eq!(hit.release_date.as_deref(), Some("2024-02-03"));
    assert_eq!(hit.rating, Some(9.0));
    assert_eq!(hit.overview.as_deref(), Some("A book."));
}

#[tokio::test]
async fn missing_title_falls_back_to_unknown_title() {
    let (client, _) = client(vec![FixtureRoute {
        path_contains: "/books/v1/volumes?q=".into(),
        body: FixtureBody::Json(json!({
            "totalItems": 1,
            "items": [{"id": "book-1", "volumeInfo": {}}]
        })),
    }]);
    let page = client.search("book", 1).await.unwrap();
    assert_eq!(page.hits[0].title, "Unknown Title");
    assert_eq!(page.hits[0].authors, None);
    assert_eq!(page.hits[0].poster, None);
}

#[tokio::test]
async fn details_request_a_volume_id() {
    let (client, transport) = client(vec![FixtureRoute {
        path_contains: "/books/v1/volumes/zyTCAlFPjgYC".into(),
        body: FixtureBody::Json(json!({
            "id": "zyTCAlFPjgYC",
            "volumeInfo": {"title": "Canonical Book", "authors": ["Canonical Author"]}
        })),
    }]);
    let book = client.book("zyTCAlFPjgYC").await.unwrap();
    assert_eq!(book.id, "zyTCAlFPjgYC");
    assert_eq!(book.title, "Canonical Book");
    assert_eq!(
        book.authors.as_deref(),
        Some(["Canonical Author".to_owned()].as_slice())
    );
    assert_eq!(
        transport.calls()[0].url,
        "https://www.googleapis.com/books/v1/volumes/zyTCAlFPjgYC"
    );
}

#[tokio::test]
async fn missing_key_is_not_configured_without_a_call() {
    let transport = FixtureTransport::new(vec![FixtureRoute {
        path_contains: "/books/v1/volumes/".into(),
        body: FixtureBody::Json(json!({"id": "book-1", "volumeInfo": {}})),
    }]);
    let client = GoogleBooksClient::with_key(transport.clone(), None);
    let error = client.book("book-1").await.unwrap_err();
    assert_eq!(error, GoogleBooksFailure::NotConfigured);
    assert!(transport.calls().is_empty());
}

#[tokio::test]
async fn malformed_body_is_unavailable() {
    let (client, _) = client(vec![FixtureRoute {
        path_contains: "/books/v1/volumes?q=".into(),
        body: FixtureBody::Json(json!({"items": "nope"})),
    }]);
    let error = client.search("book", 1).await.unwrap_err();
    assert_eq!(error, GoogleBooksFailure::Unavailable);
}

#[tokio::test]
async fn adversarial_ids_are_rejected_before_a_call() {
    let (client, transport) = client(vec![]);
    for id in [
        "..",
        "../foo",
        "?key=x",
        "../volumes/other-endpoint",
        "has space",
    ] {
        let error = client.book(id).await.unwrap_err();
        assert_eq!(error, GoogleBooksFailure::Unavailable, "{id}");
    }
    assert!(transport.calls().is_empty());
}

#[test]
fn boundary_messages_name_the_problem() {
    use janus_v2::integrations::google_books::validate_id;
    assert_eq!(validate_id(""), Err("Provider ID is required."));
    assert_eq!(
        validate_id("book id"),
        Err("Provider ID must be a Google Books volume id.")
    );
    assert_eq!(validate_id("zyTCAlFPjgYC"), Ok("zyTCAlFPjgYC"));
    assert_eq!(validate_id(" book-42 "), Ok("book-42"));
}
