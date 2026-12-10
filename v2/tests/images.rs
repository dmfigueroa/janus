use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use janus_v2::images::{
    AllowedUrl, FetchPoster, Fetched, ImageProxy, ImgError, ResolveHost, ThumbSize, display_url,
    image_router,
};
use std::{
    net::IpAddr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
use tower::ServiceExt;

const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0xDA, 0x63, 0xFC, 0xCF, 0xC0, 0x50,
    0x0F, 0x00, 0x04, 0x85, 0x01, 0x80, 0x84, 0xA9, 0x8C, 0x21, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];
const TMDB_W500: &str = "/img?s=w500&u=https%3A%2F%2Fimage.tmdb.org%2Ft%2Fp%2Fw500%2Fposter.jpg";
const CACHE_CONTROL: &str = "public, max-age=86400, s-maxage=604800";

#[derive(Clone)]
struct Probe {
    lookups: Arc<AtomicUsize>,
    fetches: Arc<AtomicUsize>,
    ips: Result<Vec<IpAddr>, ImgError>,
    fetched: Arc<Result<Fetched, ImgError>>,
}

impl Probe {
    fn new(ips: Result<Vec<IpAddr>, ImgError>, fetched: Result<Fetched, ImgError>) -> Self {
        Self {
            lookups: Arc::new(AtomicUsize::new(0)),
            fetches: Arc::new(AtomicUsize::new(0)),
            ips,
            fetched: Arc::new(fetched),
        }
    }

    fn lookups(&self) -> usize {
        self.lookups.load(Ordering::SeqCst)
    }

    fn fetches(&self) -> usize {
        self.fetches.load(Ordering::SeqCst)
    }
}

impl ResolveHost for Probe {
    async fn lookup(&self, _: &str) -> Result<Vec<IpAddr>, ImgError> {
        self.lookups.fetch_add(1, Ordering::SeqCst);
        self.ips.clone()
    }
}

impl FetchPoster for Probe {
    async fn fetch(&self, _: &AllowedUrl) -> Result<Fetched, ImgError> {
        self.fetches.fetch_add(1, Ordering::SeqCst);
        match &*self.fetched {
            Ok(fetched) => Ok(fetched.clone()),
            Err(error) => Err(*error),
        }
    }
}

fn png_ok() -> Fetched {
    Fetched {
        status: StatusCode::OK,
        content_type: "image/png".into(),
        body: PNG.to_vec(),
    }
}

fn public_probe() -> Probe {
    Probe::new(Ok(vec![ip("1.1.1.1")]), Ok(png_ok()))
}

fn ip(value: &str) -> IpAddr {
    value.parse().unwrap()
}

async fn send(probe: &Probe, uri: &str, etag: Option<&str>) -> axum::response::Response {
    let mut builder = Request::builder().uri(uri);
    if let Some(etag) = etag {
        builder = builder.header(header::IF_NONE_MATCH, etag);
    }
    image_router(ImageProxy::new(probe.clone(), probe.clone()))
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn body(response: axum::response::Response) -> Vec<u8> {
    response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec()
}

fn assert_no_store(response: &axum::response::Response) {
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert!(response.headers().get(header::ETAG).is_none());
}

fn assert_strong_etag(value: &str) {
    let hex = value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap();
    assert_eq!(hex.len(), 64);
    assert!(
        hex.bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    );
}

#[tokio::test]
async fn allowlisted_png_becomes_cached_webp() {
    let probe = public_probe();
    let response = send(&probe, TMDB_W500, None).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/webp");
    assert_eq!(response.headers()[header::CACHE_CONTROL], CACHE_CONTROL);
    assert_eq!(
        response.headers()[header::X_CONTENT_TYPE_OPTIONS],
        "nosniff"
    );
    assert!(response.headers().get(header::VARY).is_none());
    assert!(response.headers().get(header::SET_COOKIE).is_none());
    let etag = response.headers()[header::ETAG]
        .to_str()
        .unwrap()
        .to_owned();
    assert_strong_etag(&etag);
    let bytes = body(response).await;
    assert!(bytes.starts_with(b"RIFF"), "{bytes:?}");
    assert!(bytes.windows(4).any(|window| window == b"WEBP"));
    assert_eq!(probe.lookups(), 1);
    assert_eq!(probe.fetches(), 1);

    let not_modified = send(&probe, TMDB_W500, Some(&etag)).await;
    assert_eq!(not_modified.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(not_modified.headers()[header::CACHE_CONTROL], CACHE_CONTROL);
    assert_eq!(not_modified.headers()[header::ETAG], etag);
    assert_eq!(
        not_modified.headers()[header::X_CONTENT_TYPE_OPTIONS],
        "nosniff"
    );
    assert!(body(not_modified).await.is_empty());
    assert_eq!(probe.fetches(), 2);

    let head = Request::builder()
        .method("HEAD")
        .uri(TMDB_W500)
        .body(Body::empty())
        .unwrap();
    let head = image_router(ImageProxy::new(probe.clone(), probe.clone()))
        .oneshot(head)
        .await
        .unwrap();
    assert_eq!(head.status(), StatusCode::OK);
    assert_eq!(head.headers()[header::CONTENT_TYPE], "image/webp");
    assert_eq!(head.headers()[header::CACHE_CONTROL], CACHE_CONTROL);
    assert!(body(head).await.is_empty());
}

#[tokio::test]
async fn rejected_queries_do_not_fetch() {
    let cases = [
        "/img?s=w999&u=https%3A%2F%2Fimage.tmdb.org%2Fa.jpg",
        "/img?s=w500&u=https%3A%2F%2Fimage.tmdb.org%2Fa.jpg&extra=1",
        "/img?s=w500&u=http%3A%2F%2Fimage.tmdb.org%2Fa.jpg",
        "/img?s=w500&u=https%3A%2F%2Fuser%3Apass%40image.tmdb.org%2Fa.jpg",
        "/img?s=w500&u=https%3A%2F%2F1.1.1.1%2Fa.jpg",
        "/img?s=w500&u=https%3A%2F%2Fimage.tmdb.org%3A444%2Fa.jpg",
        "/img?s=w500&u=https%3A%2F%2Fimage.tmdb.org%2Fa.jpg%23frag",
        "/img?s=w500&u=https%3A%2F%2Fimage.tmdb.org%2Fimg",
    ];
    for uri in cases {
        let probe = public_probe();
        let response = send(&probe, uri, None).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{uri}");
        assert_no_store(&response);
        assert_eq!(probe.lookups(), 0, "{uri}");
        assert_eq!(probe.fetches(), 0, "{uri}");
    }
}

#[tokio::test]
async fn private_dns_is_rejected_without_fetch() {
    let addresses = [
        "127.0.0.1",
        "10.1.2.3",
        "172.16.0.1",
        "192.168.1.1",
        "169.254.1.1",
        "100.64.1.1",
        "0.0.0.0",
        "224.0.0.1",
        "255.255.255.255",
        "::1",
        "fc00::1",
        "fe80::1",
        "ff02::1",
        "192.0.2.1",
        "::ffff:127.0.0.1",
    ];
    for address in addresses {
        let probe = Probe::new(Ok(vec![ip(address)]), Ok(png_ok()));
        let response = send(&probe, TMDB_W500, None).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{address}");
        assert_no_store(&response);
        assert_eq!(probe.lookups(), 1, "{address}");
        assert_eq!(probe.fetches(), 0, "{address}");
    }
    let mixed = Probe::new(Ok(vec![ip("1.1.1.1"), ip("10.0.0.1")]), Ok(png_ok()));
    let response = send(&mixed, TMDB_W500, None).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(mixed.fetches(), 0);
    let failed = Probe::new(Err(ImgError::Rejected), Ok(png_ok()));
    let response = send(&failed, TMDB_W500, None).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(failed.fetches(), 0);
}

#[tokio::test]
async fn upstream_failures_are_not_stored() {
    let cases = [
        (
            "svg",
            Fetched {
                status: StatusCode::OK,
                content_type: "image/svg+xml".into(),
                body: b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_vec(),
            },
            StatusCode::BAD_GATEWAY,
        ),
        (
            "mismatched magic",
            Fetched {
                status: StatusCode::OK,
                content_type: "image/jpeg".into(),
                body: PNG.to_vec(),
            },
            StatusCode::BAD_GATEWAY,
        ),
        (
            "redirect",
            Fetched {
                status: StatusCode::FOUND,
                content_type: String::new(),
                body: b"secret".to_vec(),
            },
            StatusCode::BAD_GATEWAY,
        ),
        (
            "upstream blocked request",
            Fetched {
                status: StatusCode::FORBIDDEN,
                content_type: "text/html".into(),
                body: b"Request blocked".to_vec(),
            },
            StatusCode::BAD_GATEWAY,
        ),
        (
            "missing",
            Fetched {
                status: StatusCode::NOT_FOUND,
                content_type: String::new(),
                body: Vec::new(),
            },
            StatusCode::NOT_FOUND,
        ),
    ];
    for (label, fetched, status) in cases {
        let probe = Probe::new(Ok(vec![ip("1.1.1.1")]), Ok(fetched));
        let response = send(&probe, TMDB_W500, None).await;
        assert_eq!(response.status(), status, "{label}");
        assert_no_store(&response);
        assert_eq!(probe.fetches(), 1, "{label}");
        assert!(body(response).await.is_empty(), "{label}");
    }
}

#[tokio::test]
async fn smoke_router_serves_img_and_rejects_unknown_size() {
    let response = janus_v2::router()
        .oneshot(
            Request::builder()
                .uri("/img?s=w999&u=https%3A%2F%2Fimage.tmdb.org%2Fa.jpg")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_no_store(&response);
    let text = String::from_utf8(body(response).await).unwrap();
    assert!(!text.contains("Page not found"), "{text}");
}

#[test]
fn display_url_wraps_saved_posters_and_leaves_other_strings() {
    assert_eq!(display_url("", ThumbSize::W500), "");
    assert_eq!(
        display_url("/poster.jpg", ThumbSize::W200),
        "/img?s=w200&u=https%3A%2F%2Fimage.tmdb.org%2Ft%2Fp%2Fw200%2Fposter.jpg"
    );
    assert_eq!(
        display_url("/a/../poster.jpg", ThumbSize::W200),
        "/img?s=w200&u=https%3A%2F%2Fimage.tmdb.org%2Ft%2Fp%2Fw200%2Fposter.jpg"
    );
    assert_eq!(
        display_url("https://media.rawg.io/gta.jpg", ThumbSize::W500),
        "/img?s=w500&u=https%3A%2F%2Fmedia.rawg.io%2Fgta.jpg"
    );
    assert_eq!(
        display_url("https://image.tmdb.org/t/p/w780/x.jpg", ThumbSize::W500),
        "/img?s=w500&u=https%3A%2F%2Fimage.tmdb.org%2Ft%2Fp%2Fw780%2Fx.jpg"
    );
    assert_eq!(
        display_url("http://example.com/cover.jpg", ThumbSize::W500),
        "http://example.com/cover.jpg"
    );
    assert_eq!(
        display_url("https://images.example/poster.jpg", ThumbSize::W500),
        "/img?s=w500&u=https%3A%2F%2Fimages.example%2Fposter.jpg"
    );
    assert_eq!(
        display_url("https://cdn.example/cover.png", ThumbSize::W92),
        "/img?s=w92&u=https%3A%2F%2Fcdn.example%2Fcover.png"
    );
}

#[tokio::test]
async fn custom_https_host_is_fetched_when_dns_is_public() {
    let probe = public_probe();
    let response = send(
        &probe,
        "/img?s=w500&u=https%3A%2F%2Fimages.example%2Fposter.jpg",
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/webp");
    assert_eq!(probe.lookups(), 1);
    assert_eq!(probe.fetches(), 1);
}
