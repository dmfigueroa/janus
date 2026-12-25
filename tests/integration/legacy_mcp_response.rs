use axum::http::{StatusCode, header};
use janus_v2::legacy_json_response;

const EIGHT_MIB: usize = 8 * 1024 * 1024;

fn event_stream(bytes: Vec<u8>) -> axum::response::Response {
    axum::response::Response::builder()
        .header(header::CONTENT_TYPE, "text/event-stream")
        .body(axum::body::Body::from(bytes))
        .expect("event stream response")
}

async fn text(response: axum::response::Response) -> String {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.expect("read test response");
    String::from_utf8(bytes.to_vec()).expect("utf-8 test response")
}

#[tokio::test]
async fn sse_body_size_limit_accepts_8_mib_and_rejects_larger() {
    let accepted = legacy_json_response(event_stream(vec![b'x'; EIGHT_MIB])).await;
    assert_ne!(accepted.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(text(accepted).await, "Missing MCP response");

    let rejected = legacy_json_response(event_stream(vec![b'x'; EIGHT_MIB + 1])).await;
    let status = rejected.status();
    let body = text(rejected).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{body}");
}
