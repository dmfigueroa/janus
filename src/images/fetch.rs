use super::ImgError;
use super::allow::{self, AllowedUrl};
use axum::http::StatusCode;
use std::{net::SocketAddr, sync::Arc, time::Duration};

const MAX_BODY: usize = 5 * 1024 * 1024;

pub trait FetchPoster: Clone + Send + Sync + 'static {
    fn fetch(
        &self,
        url: &AllowedUrl,
    ) -> impl std::future::Future<Output = Result<Fetched, ImgError>> + Send;
}

#[derive(Clone, Debug)]
pub struct Fetched {
    pub status: StatusCode,
    pub content_type: String,
    pub body: Vec<u8>,
}

#[derive(Clone)]
pub struct ReqwestFetch {
    client: reqwest::Client,
}

impl Default for ReqwestFetch {
    fn default() -> Self {
        Self::new()
    }
}

impl ReqwestFetch {
    pub fn new() -> Self {
        Self {
            client: production_client(),
        }
    }

    #[cfg(test)]
    fn for_local_http() -> Self {
        Self {
            client: base_builder()
                .build()
                .expect("image proxy HTTP client accepts static timeout and redirect settings"),
        }
    }
}

impl FetchPoster for ReqwestFetch {
    async fn fetch(&self, url: &AllowedUrl) -> Result<Fetched, ImgError> {
        let response = self
            .client
            .get(url.as_str())
            .send()
            .await
            .map_err(|error| {
                eprintln!(
                    "Image proxy transport failed: host={} error={:?}",
                    url.host(),
                    error.without_url()
                );
                ImgError::Upstream
            })?;
        let status = response.status();
        if status != StatusCode::OK {
            return Ok(Fetched {
                status,
                content_type: String::new(),
                body: Vec::new(),
            });
        }
        let content_type = response
            .headers()
            .get(axum::http::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
            .to_owned();
        let body = read_limited(response).await?;
        Ok(Fetched {
            status,
            content_type,
            body,
        })
    }
}

fn base_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
}

fn production_client() -> reqwest::Client {
    base_builder()
        .dns_resolver(Arc::new(PublicDns))
        .build()
        .expect("image proxy HTTP client accepts static timeout, redirect, and DNS settings")
}

struct PublicDns;

impl reqwest::dns::Resolve for PublicDns {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let ips = allow::lookup_ips(&host).await.map_err(
                |_| -> Box<dyn std::error::Error + Send + Sync> {
                    "image host lookup failed".into()
                },
            )?;
            allow::ensure_public(&ips).map_err(
                |_| -> Box<dyn std::error::Error + Send + Sync> {
                    "image host is not public unicast".into()
                },
            )?;
            let addresses: reqwest::dns::Addrs =
                Box::new(ips.into_iter().map(|ip| SocketAddr::new(ip, 0)));
            Ok(addresses)
        })
    }
}

async fn read_limited(mut response: reqwest::Response) -> Result<Vec<u8>, ImgError> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_BODY as u64)
    {
        eprintln!("Image proxy body exceeds {MAX_BODY} bytes");
        return Err(ImgError::Upstream);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| {
        eprintln!("Image proxy body read failed: {:?}", error.without_url());
        ImgError::Upstream
    })? {
        if body.len().saturating_add(chunk.len()) > MAX_BODY {
            eprintln!("Image proxy body exceeds {MAX_BODY} bytes");
            return Err(ImgError::Upstream);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    async fn serve_once(payload: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let payload = payload.to_owned();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = [0_u8; 2048];
            let _ = socket.read(&mut buffer).await;
            let _ = socket.write_all(payload.as_bytes()).await;
        });
        format!("http://{address}/poster")
    }

    #[tokio::test]
    async fn redirect_is_not_followed_and_sends_no_authorization() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = [0_u8; 2048];
            let count = socket.read(&mut buffer).await.unwrap();
            let request = String::from_utf8_lossy(&buffer[..count]).into_owned();
            let body = b"secret";
            let header = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://{address}/secret\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            socket.write_all(header.as_bytes()).await.unwrap();
            socket.write_all(body).await.unwrap();
            let _ = sender.send(request);
        });
        let url = reqwest::Url::parse(&format!("http://{address}/poster")).unwrap();
        let fetched = ReqwestFetch::for_local_http()
            .fetch(&AllowedUrl::from_raw(url))
            .await
            .unwrap();
        assert_eq!(fetched.status, StatusCode::FOUND);
        assert!(fetched.body.is_empty());
        let request = receiver.await.unwrap();
        assert!(!request.to_ascii_lowercase().contains("authorization"));
    }

    #[tokio::test]
    async fn oversized_content_length_is_rejected() {
        let payload = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            MAX_BODY as u64 + 1
        );
        let url = serve_once(&payload).await;
        let parsed = reqwest::Url::parse(&url).unwrap();
        let error = ReqwestFetch::for_local_http()
            .fetch(&AllowedUrl::from_raw(parsed))
            .await
            .unwrap_err();
        assert_eq!(error, ImgError::Upstream);
    }
}
