mod allow;
mod codec;
mod fetch;
mod route;

pub use allow::{AllowedUrl, ResolveHost, SystemLookup, parse_upstream};
pub use codec::resize;
pub use fetch::{FetchPoster, Fetched, ReqwestFetch};
pub use route::{ImageProxy, image_router};

pub const ALLOWED_HOSTS: &[&str] = &["image.tmdb.org", "media.rawg.io"];

const TMDB_IMAGE_ORIGIN: &str = "https://image.tmdb.org/t/p";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbSize {
    W92,
    W200,
    W500,
}

impl ThumbSize {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "w92" => Some(Self::W92),
            "w200" => Some(Self::W200),
            "w500" => Some(Self::W500),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::W92 => "w92",
            Self::W200 => "w200",
            Self::W500 => "w500",
        }
    }

    pub fn width(self) -> u32 {
        match self {
            Self::W92 => 92,
            Self::W200 => 200,
            Self::W500 => 500,
        }
    }
}

impl<'de> serde::Deserialize<'de> for ThumbSize {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = <String as serde::Deserialize>::deserialize(deserializer)?;
        Self::parse(&value).ok_or_else(|| serde::de::Error::custom("unknown thumb size"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImgError {
    Rejected,
    Upstream,
}

pub fn display_url(stored: &str, size: ThumbSize) -> String {
    if stored.is_empty() {
        return String::new();
    }
    if stored.starts_with("https://") || stored.starts_with("http://") {
        return if allow::syntax(stored, ALLOWED_HOSTS).is_ok() {
            proxy_query(size, stored)
        } else {
            stored.to_owned()
        };
    }
    match tmdb_object(stored) {
        Some(object) => {
            let upstream = format!("{TMDB_IMAGE_ORIGIN}/{}/{object}", size.as_str());
            proxy_query(size, &upstream)
        }
        None => stored.to_owned(),
    }
}

fn proxy_query(size: ThumbSize, upstream: &str) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());
    query.append_pair("s", size.as_str());
    query.append_pair("u", upstream);
    format!("/img?{}", query.finish())
}

fn tmdb_object(stored: &str) -> Option<String> {
    let mut segments = Vec::new();
    for segment in stored.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            other => segments.push(other),
        }
    }
    if segments.is_empty() {
        None
    } else {
        Some(segments.join("/"))
    }
}
