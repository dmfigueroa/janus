//! Shared provider transport, retry policy, and API-key handling.
//!
//! Every provider client opens HTTP through [`JsonTransport`]. Tests inject
//! [`FixtureTransport`] so provider HTTP never leaves the process.

use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Why a provider call did not return usable JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderFailure {
    /// The provider's API key is missing or empty.
    NotConfigured,
    /// The provider returned an error, timed out, or sent a body this client rejects.
    Unavailable,
}

impl std::fmt::Display for ProviderFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotConfigured => write!(formatter, "provider is not configured"),
            Self::Unavailable => write!(formatter, "provider is unavailable"),
        }
    }
}

impl std::error::Error for ProviderFailure {}

/// One failed HTTP attempt: retry it or give up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attempt {
    Transient,
    Permanent,
}

const ATTEMPTS: u32 = 3;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const TOTAL_BUDGET: Duration = Duration::from_secs(20);
const RETRY_STATUS: &[u16] = &[408, 429, 500, 502, 503, 504];
const RETRY_DELAY: Duration = Duration::from_millis(300);
const RETRY_DELAY_LIMIT: Duration = Duration::from_secs(2);

/// Runs `attempt_fn` with three attempts and a 20s budget. Retry delays follow
/// v1's ky policy: 300ms, then 600ms, capped at 2s.
pub async fn with_retries<T, F, Fut>(mut attempt_fn: F) -> Result<T, ProviderFailure>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, Attempt>>,
{
    let started = Instant::now();
    let mut attempt = 0;
    loop {
        attempt += 1;
        match attempt_fn().await {
            Ok(value) => return Ok(value),
            Err(Attempt::Permanent) => return Err(ProviderFailure::Unavailable),
            Err(Attempt::Transient) if attempt >= ATTEMPTS || started.elapsed() >= TOTAL_BUDGET => {
                return Err(ProviderFailure::Unavailable);
            }
            Err(Attempt::Transient) => {
                let delay = RETRY_DELAY
                    .saturating_mul(1u32 << (attempt - 1))
                    .min(RETRY_DELAY_LIMIT);
                tokio::time::sleep(delay).await;
            }
        }
    }
}

/// Percent-encodes everything outside RFC 3986's unreserved set.
pub fn encode_component(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(char::from(byte));
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

/// How a provider expects its API key: a bearer header or a query parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auth {
    Bearer,
    Query(&'static str),
}

/// Live HTTP transport. The retry and timeout policy lives here.
#[derive(Clone)]
pub struct LiveTransport {
    client: reqwest::Client,
    auth: Auth,
    user_agent: Option<&'static str>,
}

impl LiveTransport {
    /// Sends the key as `Authorization: Bearer <key>`.
    pub fn bearer() -> Self {
        Self::with_auth(Auth::Bearer)
    }

    /// Appends the key as `<param>=<encoded key>` to the request URL.
    pub fn query(param: &'static str) -> Self {
        Self::with_auth(Auth::Query(param))
    }

    fn with_auth(auth: Auth) -> Self {
        let client = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("provider HTTP client accepts a static timeout");
        Self {
            client,
            auth,
            user_agent: None,
        }
    }

    /// Sends a fixed `User-Agent`. ComicVine rejects requests without one.
    pub fn user_agent(mut self, value: &'static str) -> Self {
        self.user_agent = Some(value);
        self
    }

    async fn once(&self, url: &str, api_key: &str) -> Result<Value, Attempt> {
        let mut request = self.client.get(auth_url(url, self.auth, api_key));
        if let Some(user_agent) = self.user_agent {
            request = request.header("user-agent", user_agent);
        }
        if self.auth == Auth::Bearer {
            request = request.header("Authorization", format!("Bearer {api_key}"));
        }
        let response = request
            .header("accept", "application/json")
            .send()
            .await
            .map_err(|_| Attempt::Transient)?;
        let status = response.status().as_u16();
        if response.status().is_success() {
            return response.json().await.map_err(|_| Attempt::Permanent);
        }
        if RETRY_STATUS.contains(&status) {
            Err(Attempt::Transient)
        } else {
            Err(Attempt::Permanent)
        }
    }
}

impl Default for LiveTransport {
    fn default() -> Self {
        Self::bearer()
    }
}

fn auth_url(url: &str, auth: Auth, api_key: &str) -> String {
    match auth {
        Auth::Bearer => url.to_owned(),
        Auth::Query(param) => {
            let separator = if url.contains('?') { '&' } else { '?' };
            format!("{url}{separator}{param}={}", encode_component(api_key))
        }
    }
}

/// Fetches provider JSON. Implementations must be safe to call concurrently.
pub trait JsonTransport: Send + Sync {
    fn get_json<'a>(
        &'a self,
        url: &'a str,
        api_key: &'a str,
    ) -> BoxFuture<'a, Result<Value, ProviderFailure>>;
}

impl JsonTransport for LiveTransport {
    fn get_json<'a>(
        &'a self,
        url: &'a str,
        api_key: &'a str,
    ) -> BoxFuture<'a, Result<Value, ProviderFailure>> {
        Box::pin(with_retries(|| self.once(url, api_key)))
    }
}

/// A provider API key: read from the environment or fixed by the caller.
#[derive(Clone)]
pub enum ApiKey {
    Environment(&'static str),
    Fixed(Option<String>),
}

impl ApiKey {
    /// Returns the key, treating an empty value as not configured.
    pub fn current(&self) -> Result<String, ProviderFailure> {
        let value = match self {
            Self::Environment(name) => std::env::var(name).ok(),
            Self::Fixed(value) => value.clone(),
        };
        value
            .filter(|key| !key.is_empty())
            .ok_or(ProviderFailure::NotConfigured)
    }
}

/// One canned response. The first route whose substring is in the URL wins.
#[derive(Clone)]
pub struct FixtureRoute {
    pub path_contains: String,
    pub body: FixtureBody,
}

#[derive(Clone)]
pub enum FixtureBody {
    Json(Value),
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixtureCall {
    pub url: String,
    pub api_key: String,
}

/// In-memory transport. Clone shares the call log.
#[derive(Clone, Default)]
pub struct FixtureTransport {
    routes: Arc<Vec<FixtureRoute>>,
    calls: Arc<Mutex<Vec<FixtureCall>>>,
}

impl FixtureTransport {
    pub fn new(routes: Vec<FixtureRoute>) -> Self {
        Self {
            routes: Arc::new(routes),
            calls: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn calls(&self) -> Vec<FixtureCall> {
        self.calls
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl JsonTransport for FixtureTransport {
    fn get_json<'a>(
        &'a self,
        url: &'a str,
        api_key: &'a str,
    ) -> BoxFuture<'a, Result<Value, ProviderFailure>> {
        Box::pin(async move {
            self.calls
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(FixtureCall {
                    url: url.to_owned(),
                    api_key: api_key.to_owned(),
                });
            let route = self
                .routes
                .iter()
                .find(|route| url.contains(&route.path_contains));
            match route.map(|route| &route.body) {
                Some(FixtureBody::Json(body)) => Ok(body.clone()),
                Some(FixtureBody::Unavailable) | None => Err(ProviderFailure::Unavailable),
            }
        })
    }
}
