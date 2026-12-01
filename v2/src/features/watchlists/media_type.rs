//! Stored watchlist item media type.
//!
//! The database accepts exactly these seven values. Search/addition inputs may
//! use a wider vocabulary (`tv`, `comic_issue`); those stay at the transport
//! boundary and never enter this enum.

use sea_orm::DbErr;

/// Stored `media_type` for a watchlist item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MediaType {
    Movie,
    Episode,
    Game,
    Book,
    Comic,
    Anime,
    Manga,
}

impl MediaType {
    /// Every stored media type, in schema-check order.
    pub const ALL: [Self; 7] = [
        Self::Movie,
        Self::Episode,
        Self::Game,
        Self::Book,
        Self::Comic,
        Self::Anime,
        Self::Manga,
    ];

    /// Wire / SQLite string values for [`Self::ALL`].
    pub fn all_as_str() -> [&'static str; 7] {
        [
            Self::Movie.as_str(),
            Self::Episode.as_str(),
            Self::Game.as_str(),
            Self::Book.as_str(),
            Self::Comic.as_str(),
            Self::Anime.as_str(),
            Self::Manga.as_str(),
        ]
    }

    /// Decodes a stored `media_type` value.
    ///
    /// # Errors
    ///
    /// Returns [`DbErr`] when the stored text is outside the closed set.
    pub fn from_stored(value: &str) -> Result<Self, DbErr> {
        Self::parse(value)
            .ok_or_else(|| DbErr::Custom(format!("Unsupported watchlist item media type: {value}")))
    }

    /// Parses a media type supplied by a web or MCP caller.
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "movie" => Self::Movie,
            "episode" => Self::Episode,
            "game" => Self::Game,
            "book" => Self::Book,
            "comic" => Self::Comic,
            "anime" => Self::Anime,
            "manga" => Self::Manga,
            _ => return None,
        })
    }

    /// The stored value for this media type.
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
            assert_eq!(
                MediaType::from_stored(media_type.as_str()).unwrap(),
                media_type
            );
        }
    }

    #[test]
    fn media_type_rejects_unknown_stored_values() {
        let error = MediaType::from_stored("comic_issue").unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Unsupported watchlist item media type: comic_issue"),
            "{error}"
        );
    }
}
