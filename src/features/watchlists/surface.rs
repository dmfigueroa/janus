use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum WatchlistSurface {
    #[serde(rename = "home")]
    Home,
    #[serde(rename = "browse")]
    Browse,
    #[serde(rename = "detail")]
    Detail,
    #[serde(rename = "watch-now")]
    WatchNow,
    #[serde(rename = "lineup")]
    Lineup,
}

impl WatchlistSurface {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Browse => "browse",
            Self::Detail => "detail",
            Self::WatchNow => "watch-now",
            Self::Lineup => "lineup",
        }
    }

    pub fn from_card_menu(raw: &str) -> Option<Self> {
        match raw {
            "browse" => Some(Self::Browse),
            "watch-now" => Some(Self::WatchNow),
            "lineup" => Some(Self::Lineup),
            _ => None,
        }
    }

    pub fn from_delete(raw: &str) -> Self {
        match raw {
            "detail" => Self::Detail,
            "watch-now" => Self::WatchNow,
            "lineup" => Self::Lineup,
            _ => Self::Home,
        }
    }

    pub fn from_lifecycle(raw: &str) -> Self {
        match raw {
            "watch-now" => Self::WatchNow,
            "lineup" => Self::Lineup,
            _ => Self::Browse,
        }
    }

    pub const fn card_target(self) -> Option<&'static str> {
        match self {
            Self::Browse => Some("#watchlist-browse"),
            Self::WatchNow => Some("#watch-now"),
            Self::Lineup => Some("#lineup-detail"),
            Self::Home | Self::Detail => None,
        }
    }
}
