pub mod authors {
    use sea_orm::FromJsonQueryResult;
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, FromJsonQueryResult)]
    #[serde(transparent)]
    pub struct Authors(pub Vec<String>);

    impl From<Vec<String>> for Authors {
        fn from(authors: Vec<String>) -> Self {
            Self(authors)
        }
    }

    impl std::ops::Deref for Authors {
        type Target = [String];
        fn deref(&self) -> &Self::Target {
            &self.0
        }
    }
}

pub mod item_order_mode {
    use sea_orm::{ActiveEnum, DeriveActiveEnum, EnumIter};

    #[derive(Clone, Copy, Debug, PartialEq, Eq, EnumIter, DeriveActiveEnum)]
    #[sea_orm(rs_type = "String", db_type = "Text")]
    pub enum ItemOrderMode {
        #[sea_orm(string_value = "release")]
        Release,
        #[sea_orm(string_value = "custom")]
        Custom,
    }

    impl ItemOrderMode {
        pub fn parse(value: &str) -> Option<Self> {
            Self::try_from_value(&value.to_owned()).ok()
        }
        pub fn as_str(self) -> &'static str {
            match self {
                Self::Release => "release",
                Self::Custom => "custom",
            }
        }
    }
}

pub mod lineup_kind {
    use sea_orm::{DeriveActiveEnum, EnumIter};

    #[derive(Clone, Copy, Debug, PartialEq, Eq, EnumIter, DeriveActiveEnum)]
    #[sea_orm(rs_type = "String", db_type = "Text")]
    pub enum LineupKind {
        #[sea_orm(string_value = "system")]
        System,
        #[sea_orm(string_value = "custom")]
        Custom,
    }
}

pub mod media_type {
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
}

pub mod system_lineup_key {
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
}

pub mod watchlists {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
    #[sea_orm(table_name = "watchlists")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub name: String,
        pub description: Option<String>,
        pub created_at: String,
        pub updated_at: Option<String>,
        pub last_watched_at: Option<String>,
        pub rotation_entry_position: Option<String>,
        pub last_item_added_at: Option<String>,
        pub item_order_mode: super::item_order_mode::ItemOrderMode,
        pub paused_at: Option<String>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}
    impl ActiveModelBehavior for ActiveModel {}
}

pub mod watchlist_items {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "watchlist_items")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub watchlist_id: i64,
        pub tmdb_id: String,
        pub source: String,
        pub media_type: super::media_type::MediaType,
        pub title: String,
        pub parent_id: Option<String>,
        pub parent_title: Option<String>,
        pub season: Option<i64>,
        pub episode: Option<String>,
        pub poster_path: Option<String>,
        pub release_date: Option<String>,
        pub vote_average: Option<f64>,
        pub runtime: Option<i64>,
        pub custom_rank: Option<i64>,
        pub is_watched: bool,
        pub authors: Option<super::authors::Authors>,
        pub added_at: String,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}
    impl ActiveModelBehavior for ActiveModel {}
}

pub mod watchlist_revisions {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "watchlist_revisions")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub watchlist_id: i64,
        pub revision: i64,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}
    impl ActiveModelBehavior for ActiveModel {}
}

pub mod lineups {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
    #[sea_orm(table_name = "lineups")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub kind: super::lineup_kind::LineupKind,
        pub system_key: Option<super::system_lineup_key::SystemLineupKey>,
        pub name: String,
        pub enabled: bool,
        pub rank: i64,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}
    impl ActiveModelBehavior for ActiveModel {}
}

pub mod lineup_watchlists {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
    #[sea_orm(table_name = "lineup_watchlists")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub lineup_id: i64,
        #[sea_orm(primary_key, auto_increment = false)]
        pub watchlist_id: i64,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}
    impl ActiveModelBehavior for ActiveModel {}
}
