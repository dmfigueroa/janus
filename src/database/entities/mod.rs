macro_rules! active_enum {
    ($mod_name:ident, $name:ident { $($variant:ident => $str:literal),+ $(,)? } $($extra:item)*) => {
        pub mod $mod_name {
            use sea_orm::{ActiveEnum, DeriveActiveEnum, EnumIter};
            use serde::{Deserialize, Serialize};
            #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, EnumIter, DeriveActiveEnum)]
            #[sea_orm(rs_type = "String", db_type = "Text")]
            #[serde(rename_all = "lowercase")]
            pub enum $name {
                $(#[sea_orm(string_value = $str)] $variant,)+
            }
            impl $name {
                pub fn parse(value: &str) -> Option<Self> {
                    Self::try_from_value(&value.to_owned()).ok()
                }
                pub fn as_str(self) -> &'static str {
                    match self { $(Self::$variant => $str,)+ }
                }
            }
            $($extra)*
        }
    };
}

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

active_enum!(item_order_mode, ItemOrderMode { Release => "release", Custom => "custom" });

active_enum!(lineup_kind, LineupKind { System => "system", Custom => "custom" });

active_enum!(media_type, MediaType {
    Movie => "movie", Episode => "episode", Game => "game", Book => "book",
    Comic => "comic", Anime => "anime", Manga => "manga",
}

    impl MediaType {
        pub const ALL: [Self; 7] = [
            Self::Movie, Self::Episode, Self::Game, Self::Book, Self::Comic, Self::Anime, Self::Manga,
        ];

        pub fn all_as_str() -> [&'static str; 7] {
            Self::ALL.map(Self::as_str)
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

);

active_enum!(system_lineup_key, SystemLineupKey {
    Movie => "movie", Television => "television", Game => "game", Book => "book", Comic => "comic",
}

    impl SystemLineupKey {
        pub const ALL: [Self; 5] = [Self::Movie, Self::Television, Self::Game, Self::Book, Self::Comic];
        pub const DEFAULTS: [(Self, &'static str); 5] = [
            (Self::Movie, "Movies"), (Self::Television, "TV"), (Self::Game, "Games"),
            (Self::Book, "Books"), (Self::Comic, "Comics"),
        ];

        pub fn all_as_str() -> [&'static str; 5] { Self::ALL.map(Self::as_str) }

        pub fn for_media_type(media_type: super::media_type::MediaType) -> Self {
            use super::media_type::MediaType;
            match media_type {
                MediaType::Movie => Self::Movie,
                MediaType::Episode | MediaType::Anime => Self::Television,
                MediaType::Game => Self::Game,
                MediaType::Book => Self::Book,
                MediaType::Comic | MediaType::Manga => Self::Comic,
            }
        }
    }

);

macro_rules! leaf_relation {
    () => {
        #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
        pub enum Relation {}
        impl ActiveModelBehavior for ActiveModel {}
    };
}

pub mod watchlists {
    use sea_orm::entity::prelude::*;
    use serde::Serialize;

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, DeriveEntityModel)]
    #[sea_orm(table_name = "watchlists")]
    #[serde(rename_all = "camelCase")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub name: String,
        pub description: Option<String>,
        pub created_at: String,
        pub updated_at: Option<String>,
        pub last_watched_at: Option<String>,
        #[serde(skip_serializing)]
        pub rotation_entry_position: Option<String>,
        pub last_item_added_at: Option<String>,
        pub item_order_mode: super::item_order_mode::ItemOrderMode,
        pub paused_at: Option<String>,
    }

    leaf_relation!();
}

pub mod watchlist_items {
    use sea_orm::entity::prelude::*;
    use serde::Serialize;

    #[derive(Clone, Debug, PartialEq, Serialize, DeriveEntityModel)]
    #[sea_orm(table_name = "watchlist_items")]
    #[serde(rename_all = "camelCase")]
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

    leaf_relation!();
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

    leaf_relation!();
}

pub mod watchlist_stats {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "watchlist_stats")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub watchlist_id: i64,
        pub total_items: i64,
        pub watched_items: i64,
        pub next_item_id: Option<i64>,
        pub next_media_type: Option<super::media_type::MediaType>,
        pub cover_item_id: Option<i64>,
        pub next_dirty: bool,
    }

    leaf_relation!();
}

pub mod lineups {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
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

    leaf_relation!();
}

pub mod lineup_watchlists {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "lineup_watchlists")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub lineup_id: i64,
        #[sea_orm(primary_key, auto_increment = false)]
        pub watchlist_id: i64,
    }

    leaf_relation!();
}

active_enum!(consumption_event_type, ConsumptionEventType {
    ItemWatched => "item_watched",
    ItemUnwatched => "item_unwatched",
    WatchlistSkipped => "watchlist_skipped",
    WatchlistSkipUndone => "watchlist_skip_undone",
    WatchlistPaused => "watchlist_paused",
    WatchlistResumed => "watchlist_resumed",
    WatchlistCompleted => "watchlist_completed",
    WatchlistUncompleted => "watchlist_uncompleted",
});

pub mod consumption_events {
    use sea_orm::entity::prelude::*;
    use serde::{Deserialize, Serialize};

    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, DeriveEntityModel)]
    #[sea_orm(table_name = "consumption_events")]
    #[serde(rename_all = "camelCase")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub event_type: super::consumption_event_type::ConsumptionEventType,
        pub recorded_at: String,
        pub occurred_at: Option<String>,
        pub compensates_event_id: Option<i64>,
        pub watchlist_id: i64,
        pub watchlist_name: String,
        pub item_id: Option<i64>,
        pub canonical_work_key: Option<String>,
        pub source: Option<String>,
        pub external_id: Option<String>,
        pub media_type: Option<super::media_type::MediaType>,
        pub title: Option<String>,
        pub parent_id: Option<String>,
        pub parent_title: Option<String>,
        pub season: Option<i64>,
        pub episode: Option<String>,
        pub poster_path: Option<String>,
        pub release_date: Option<String>,
        pub vote_average: Option<f64>,
        pub runtime: Option<i64>,
        pub authors: Option<super::authors::Authors>,
        pub item_added_at: Option<String>,
        pub watchlist_total_items: Option<i64>,
    }

    leaf_relation!();
}

pub mod annual_wrapped_snapshots {
    use sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "annual_wrapped_snapshots")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub year: i32,
        pub timezone_offset_seconds: i32,
        pub last_event_id: i64,
        pub frozen_at: String,
        pub payload_json: String,
    }

    leaf_relation!();
}
