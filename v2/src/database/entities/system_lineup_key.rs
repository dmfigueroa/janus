use super::media_type::MediaType;
use sea_orm::{ActiveEnum, DeriveActiveEnum, EnumIter};
use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, EnumIter, DeriveActiveEnum,
)]
#[sea_orm(rs_type = "String", db_type = "Text")]
#[serde(rename_all = "lowercase")]
pub enum SystemLineupKey {
    #[sea_orm(string_value = "movie")]
    Movie,
    #[sea_orm(string_value = "television")]
    Television,
    #[sea_orm(string_value = "game")]
    Game,
    #[sea_orm(string_value = "book")]
    Book,
    #[sea_orm(string_value = "comic")]
    Comic,
}

impl SystemLineupKey {
    pub const ALL: [Self; 5] = [
        Self::Movie,
        Self::Television,
        Self::Game,
        Self::Book,
        Self::Comic,
    ];

    pub const DEFAULTS: [(Self, &'static str); 5] = [
        (Self::Movie, "Movies"),
        (Self::Television, "TV"),
        (Self::Game, "Games"),
        (Self::Book, "Books"),
        (Self::Comic, "Comics"),
    ];

    pub fn all_as_str() -> [&'static str; 5] {
        Self::ALL.map(Self::as_str)
    }

    pub fn for_media_type(media_type: MediaType) -> Self {
        match media_type {
            MediaType::Movie => Self::Movie,
            MediaType::Episode | MediaType::Anime => Self::Television,
            MediaType::Game => Self::Game,
            MediaType::Book => Self::Book,
            MediaType::Comic | MediaType::Manga => Self::Comic,
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::try_from_value(&value.to_owned()).ok()
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Television => "television",
            Self::Game => "game",
            Self::Book => "book",
            Self::Comic => "comic",
        }
    }
}
