use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimelineMode {
    #[default]
    Index,
    Reel,
}

impl TimelineMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Index => "index",
            Self::Reel => "reel",
        }
    }

    pub const fn is_reel(self) -> bool {
        matches!(self, Self::Reel)
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "index" => Some(Self::Index),
            "reel" => Some(Self::Reel),
            _ => None,
        }
    }
}

/// Display filters applied to one detail snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineFilters {
    pub query: String,
    pub unwatched: bool,
    pub focus: Option<i64>,
    pub mode: TimelineMode,
}

impl TimelineFilters {
    pub fn new(query: impl Into<String>, unwatched: bool) -> Self {
        Self {
            query: query.into(),
            unwatched,
            focus: None,
            mode: TimelineMode::Index,
        }
    }

    pub(super) fn normalized_query(&self) -> String {
        self.query.trim().to_ascii_lowercase()
    }
}

impl Default for TimelineFilters {
    fn default() -> Self {
        Self::new("", true)
    }
}
