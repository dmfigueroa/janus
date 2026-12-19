pub(super) mod admission;
pub(super) mod ranked;
pub(super) mod rotation;
pub(super) mod watch_now;

use crate::database::entities::lineups;
use crate::features::watchlists::WatchlistSummary;
use std::{fmt, str::FromStr};

pub use crate::database::entities::system_lineup_key::SystemLineupKey;
pub use watch_now::{LineupPreview, StagedLineup, WatchNow};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineupReference {
    System(SystemLineupKey),
    Custom(i64),
}

impl fmt::Display for LineupReference {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System(key) => write!(formatter, "system:{}", key.as_str()),
            Self::Custom(id) => write!(formatter, "custom:{id}"),
        }
    }
}

impl FromStr for LineupReference {
    type Err = &'static str;

    fn from_str(token: &str) -> Result<Self, Self::Err> {
        let trimmed = token.trim();
        if let Some(key) = trimmed.strip_prefix("system:") {
            return SystemLineupKey::parse(key)
                .map(Self::System)
                .ok_or("Invalid lineup reference.");
        }
        let Some(raw_id) = trimmed.strip_prefix("custom:") else {
            return Err("Invalid lineup reference.");
        };
        if !raw_id.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("Invalid lineup reference.");
        }
        raw_id
            .parse::<i64>()
            .ok()
            .filter(|&id| id > 0)
            .map(Self::Custom)
            .ok_or("Invalid lineup reference.")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SystemLineup {
    pub identity: lineups::Model,
    pub system_key: SystemLineupKey,
    pub eligible_watchlists: Vec<WatchlistSummary>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CustomLineup {
    pub identity: lineups::Model,
    pub configured_watchlists: Vec<WatchlistSummary>,
    pub eligible_watchlists: Vec<WatchlistSummary>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lineup {
    System(SystemLineup),
    Custom(CustomLineup),
}

impl Lineup {
    pub fn identity(&self) -> &lineups::Model {
        match self {
            Self::System(lineup) => &lineup.identity,
            Self::Custom(lineup) => &lineup.identity,
        }
    }

    pub fn reference(&self) -> LineupReference {
        match self {
            Self::System(lineup) => LineupReference::System(lineup.system_key),
            Self::Custom(lineup) => LineupReference::Custom(lineup.identity.id),
        }
    }

    pub fn eligible_watchlists(&self) -> &[WatchlistSummary] {
        match self {
            Self::System(lineup) => &lineup.eligible_watchlists,
            Self::Custom(lineup) => &lineup.eligible_watchlists,
        }
    }

    pub fn is_visible_on_watch_now(&self) -> bool {
        self.identity().enabled && !self.eligible_watchlists().is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineupManagementData {
    pub lineups: Vec<Lineup>,
    pub watchlists: Vec<WatchlistSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineupOverview {
    System {
        identity: lineups::Model,
        system_key: SystemLineupKey,
    },
    Custom {
        identity: lineups::Model,
        configured_count: usize,
        eligible_count: usize,
    },
}

impl LineupOverview {
    pub fn identity(&self) -> &lineups::Model {
        match self {
            Self::System { identity, .. } | Self::Custom { identity, .. } => identity,
        }
    }

    pub fn reference(&self) -> LineupReference {
        match self {
            Self::System { system_key, .. } => LineupReference::System(*system_key),
            Self::Custom { identity, .. } => LineupReference::Custom(identity.id),
        }
    }
}
