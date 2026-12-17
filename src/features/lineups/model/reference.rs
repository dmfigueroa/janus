use std::{fmt, str::FromStr};

pub use crate::database::entities::system_lineup_key::SystemLineupKey;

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
