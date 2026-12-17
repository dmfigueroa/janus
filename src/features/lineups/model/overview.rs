use super::{LineupReference, SystemLineupKey};
use crate::database::entities::lineups;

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
