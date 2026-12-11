//! Stored watchlist item media type.
//!
//! The database accepts exactly these seven values. Search/addition inputs may
//! use a wider vocabulary (`tv`, `comic_issue`); those stay at the transport
//! boundary and never enter this enum.

use sea_orm::{ActiveEnum, DeriveActiveEnum, EnumIter};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, EnumIter, DeriveActiveEnum)]
#[sea_orm(rs_type = "String", db_type = "Text")]
pub enum MediaType {
    #[sea_orm(string_value = "movie")]
    Movie,
    #[sea_orm(string_value = "episode")]
    Episode,
    #[sea_orm(string_value = "game")]
    Game,
    #[sea_orm(string_value = "book")]
    Book,
    #[sea_orm(string_value = "comic")]
    Comic,
    #[sea_orm(string_value = "anime")]
    Anime,
    #[sea_orm(string_value = "manga")]
    Manga,
}

impl MediaType {
    pub const ALL: [Self; 7] = [
        Self::Movie,
        Self::Episode,
        Self::Game,
        Self::Book,
        Self::Comic,
        Self::Anime,
        Self::Manga,
    ];

    pub fn all_as_str() -> [&'static str; 7] {
        Self::ALL.map(Self::as_str)
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::try_from_value(&value.to_owned()).ok()
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Episode => "episode",
            Self::Game => "game",
            Self::Book => "book",
            Self::Comic => "comic",
            Self::Anime => "anime",
            Self::Manga => "manga",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_type_round_trips_every_stored_value() {
        for media_type in MediaType::ALL {
            assert_eq!(MediaType::parse(media_type.as_str()).unwrap(), media_type);
        }
    }

    #[test]
    fn media_type_rejects_unknown_stored_values() {
        assert!(MediaType::parse("comic_issue").is_none());
    }
}
