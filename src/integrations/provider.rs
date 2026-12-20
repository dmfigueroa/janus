//! Shared provider transport, retry policy, fixtures, and parsing helpers.

use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderFailure {
    NotConfigured,
    Unavailable,
}

impl std::fmt::Display for ProviderFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotConfigured => "provider is not configured",
            Self::Unavailable => "provider is unavailable",
        })
    }
}
impl std::error::Error for ProviderFailure {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attempt {
    Transient,
    Permanent,
}

const RETRY_STATUS: &[u16] = &[408, 429, 500, 502, 503, 504];

pub async fn with_retries<T, F, Fut>(mut attempt_fn: F) -> Result<T, ProviderFailure>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, Attempt>>,
{
    let started = Instant::now();
    for attempt in 1..=3u32 {
        match attempt_fn().await {
            Ok(value) => return Ok(value),
            Err(Attempt::Transient)
                if attempt < 3 && started.elapsed() < Duration::from_secs(20) =>
            {
                let delay = Duration::from_millis(300)
                    .saturating_mul(1 << (attempt - 1))
                    .min(Duration::from_secs(2));
                tokio::time::sleep(delay).await;
            }
            Err(_) => break,
        }
    }
    Err(ProviderFailure::Unavailable)
}

pub fn encode_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auth {
    Bearer,
    Query(&'static str),
}

#[derive(Clone)]
pub struct LiveTransport {
    client: reqwest::Client,
    auth: Auth,
    user_agent: Option<&'static str>,
}

impl LiveTransport {
    pub fn bearer() -> Self {
        Self::with_auth(Auth::Bearer)
    }
    pub fn query(param: &'static str) -> Self {
        Self::with_auth(Auth::Query(param))
    }
    fn with_auth(auth: Auth) -> Self {
        Self {
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(5))
                .build()
                .expect("provider HTTP client accepts a static timeout"),
            auth,
            user_agent: None,
        }
    }
    pub fn user_agent(mut self, value: &'static str) -> Self {
        self.user_agent = Some(value);
        self
    }

    async fn once(&self, url: &str, api_key: &str) -> Result<Value, Attempt> {
        let target = match self.auth {
            Auth::Bearer => url.to_owned(),
            Auth::Query(param) => format!(
                "{url}{}{param}={}",
                if url.contains('?') { '&' } else { '?' },
                encode_component(api_key)
            ),
        };
        let mut request = self.client.get(target).header("accept", "application/json");
        if let Some(user_agent) = self.user_agent {
            request = request.header("user-agent", user_agent);
        }
        if self.auth == Auth::Bearer {
            request = request.header("Authorization", format!("Bearer {api_key}"));
        }
        let response = request.send().await.map_err(|_| Attempt::Transient)?;
        if response.status().is_success() {
            return response.json().await.map_err(|_| Attempt::Permanent);
        }
        Err(if RETRY_STATUS.contains(&response.status().as_u16()) {
            Attempt::Transient
        } else {
            Attempt::Permanent
        })
    }
}

impl Default for LiveTransport {
    fn default() -> Self {
        Self::bearer()
    }
}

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

#[derive(Clone)]
pub enum ApiKey {
    Environment(&'static str),
    Fixed(Option<String>),
}

impl ApiKey {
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
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(FixtureCall {
                    url: url.to_owned(),
                    api_key: api_key.to_owned(),
                });
            match self
                .routes
                .iter()
                .find(|route| url.contains(&route.path_contains))
            {
                Some(FixtureRoute {
                    body: FixtureBody::Json(body),
                    ..
                }) => Ok(body.clone()),
                _ => Err(ProviderFailure::Unavailable),
            }
        })
    }
}

pub(super) fn blank(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.is_empty())
}
pub(super) fn first_text(primary: Option<String>, fallback: Option<String>) -> Option<String> {
    blank(primary).or_else(|| blank(fallback))
}
pub(super) fn year_of(date: Option<&str>) -> Option<String> {
    date.and_then(|date| date.split('-').next())
        .filter(|year| !year.is_empty())
        .map(str::to_owned)
}
pub(super) fn scale_rating(rating: Option<f64>) -> Option<f64> {
    rating
        .filter(|rating| *rating != 0.0)
        .map(|rating| rating * 2.0)
}
pub(super) fn parse_value<R: DeserializeOwned>(value: Value) -> Result<R, ProviderFailure> {
    serde_json::from_value(value).map_err(|_| ProviderFailure::Unavailable)
}

pub(super) fn validate_positive_decimal<'a>(
    value: &'a str,
    required_msg: &'static str,
    decimal_msg: &'static str,
    safe_msg: &'static str,
) -> Result<&'a str, &'static str> {
    let value = value.trim();
    if value.is_empty() {
        return Err(required_msg);
    }
    let mut bytes = value.bytes();
    if !matches!(bytes.next(), Some(b'1'..=b'9')) || !bytes.all(|byte| byte.is_ascii_digit()) {
        return Err(decimal_msg);
    }
    value
        .parse::<u64>()
        .ok()
        .filter(|number| *number <= 9_007_199_254_740_991)
        .map(|_| value)
        .ok_or(safe_msg)
}

macro_rules! define_provider_client {
    ($client:ident, $transport:expr, $api_key:expr) => {
        #[derive(Clone)]
        pub struct $client<T> {
            transport: T,
            api_key: crate::integrations::provider::ApiKey,
        }
        impl $client<crate::integrations::provider::LiveTransport> {
            pub fn from_env() -> Self {
                Self {
                    transport: $transport,
                    api_key: $api_key,
                }
            }
        }
        impl<T> $client<T> {
            pub fn with_key(transport: T, api_key: Option<String>) -> Self {
                Self {
                    transport,
                    api_key: crate::integrations::provider::ApiKey::Fixed(api_key),
                }
            }
        }
        impl<T: crate::integrations::provider::JsonTransport> $client<T> {
            async fn get(
                &self,
                url: &str,
            ) -> Result<serde_json::Value, crate::integrations::provider::ProviderFailure> {
                self.transport.get_json(url, &self.api_key.current()?).await
            }
            async fn get_typed<R: serde::de::DeserializeOwned>(
                &self,
                url: &str,
            ) -> Result<R, crate::integrations::provider::ProviderFailure> {
                crate::integrations::provider::parse_value(self.get(url).await?)
            }
        }
    };
}
pub(super) use define_provider_client;
