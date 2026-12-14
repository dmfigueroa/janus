use sea_orm::Set;

use crate::database::entities::{
    authors::Authors, item_order_mode::ItemOrderMode, media_type::MediaType, watchlist_items,
};

pub(super) struct SeedWatchlist {
    pub name: &'static str,
    pub description: &'static str,
    pub item_order_mode: ItemOrderMode,
    pub items: &'static [SeedItem],
}

#[derive(Clone, Copy)]
enum SeedMedia {
    Movie { runtime_minutes: i64 },
    Anime,
    Manga { author: &'static str },
    Book { author: &'static str },
}

impl SeedMedia {
    fn media_type(self) -> MediaType {
        match self {
            Self::Movie { .. } => MediaType::Movie,
            Self::Anime => MediaType::Anime,
            Self::Manga { .. } => MediaType::Manga,
            Self::Book { .. } => MediaType::Book,
        }
    }

    fn source(self) -> &'static str {
        match self {
            Self::Movie { .. } | Self::Anime => "tmdb",
            Self::Manga { .. } => "anilist",
            Self::Book { .. } => "google_books",
        }
    }

    fn runtime(self) -> Option<i64> {
        match self {
            Self::Movie { runtime_minutes } => Some(runtime_minutes),
            Self::Anime => Some(24),
            Self::Manga { .. } | Self::Book { .. } => None,
        }
    }

    fn authors(self) -> Option<Authors> {
        match self {
            Self::Manga { author } | Self::Book { author } => {
                Some(Authors(vec![author.to_owned()]))
            }
            Self::Movie { .. } | Self::Anime => None,
        }
    }
}

#[derive(Clone, Copy)]
enum SeedId {
    Tmdb(u64),
    Static(&'static str),
}

impl SeedId {
    fn into_stored(self) -> String {
        match self {
            Self::Tmdb(id) => id.to_string(),
            Self::Static(id) => id.to_owned(),
        }
    }
}

pub(super) struct SeedItem {
    external_id: SeedId,
    title: &'static str,
    release_date: &'static str,
    vote_average: f64,
    media: SeedMedia,
    is_watched: bool,
}

impl SeedItem {
    const fn movie(
        tmdb_id: u64,
        title: &'static str,
        release_date: &'static str,
        vote_average: f64,
        runtime_minutes: i64,
    ) -> Self {
        Self {
            external_id: SeedId::Tmdb(tmdb_id),
            title,
            release_date,
            vote_average,
            media: SeedMedia::Movie { runtime_minutes },
            is_watched: false,
        }
    }

    const fn anime(
        external_id: &'static str,
        title: &'static str,
        release_date: &'static str,
        vote_average: f64,
    ) -> Self {
        Self {
            external_id: SeedId::Static(external_id),
            title,
            release_date,
            vote_average,
            media: SeedMedia::Anime,
            is_watched: false,
        }
    }

    const fn manga(
        external_id: &'static str,
        title: &'static str,
        release_date: &'static str,
        vote_average: f64,
        author: &'static str,
    ) -> Self {
        Self {
            external_id: SeedId::Static(external_id),
            title,
            release_date,
            vote_average,
            media: SeedMedia::Manga { author },
            is_watched: false,
        }
    }

    const fn book(
        external_id: &'static str,
        title: &'static str,
        release_date: &'static str,
        vote_average: f64,
        author: &'static str,
    ) -> Self {
        Self {
            external_id: SeedId::Static(external_id),
            title,
            release_date,
            vote_average,
            media: SeedMedia::Book { author },
            is_watched: false,
        }
    }

    const fn watched(mut self) -> Self {
        self.is_watched = true;
        self
    }

    pub(super) fn to_active_model(
        &self,
        watchlist_id: i64,
        custom_rank: Option<i64>,
    ) -> watchlist_items::ActiveModel {
        watchlist_items::ActiveModel {
            watchlist_id: Set(watchlist_id),
            tmdb_id: Set(self.external_id.into_stored()),
            source: Set(self.media.source().to_owned()),
            media_type: Set(self.media.media_type()),
            title: Set(self.title.to_owned()),
            release_date: Set(Some(self.release_date.to_owned())),
            vote_average: Set(Some(self.vote_average)),
            runtime: Set(self.media.runtime()),
            custom_rank: Set(custom_rank),
            is_watched: Set(self.is_watched),
            authors: Set(self.media.authors()),
            ..Default::default()
        }
    }
}

pub(super) const DEMO_WATCHLISTS: &[SeedWatchlist] = &[
    SeedWatchlist {
        name: "Marvel Cinematic Universe",
        description: "Every MCU film in release order.",
        item_order_mode: ItemOrderMode::Release,
        items: &[
            SeedItem::movie(1726, "Iron Man", "2008-05-02", 7.6, 126).watched(),
            SeedItem::movie(1724, "The Incredible Hulk", "2008-06-13", 6.6, 114).watched(),
            SeedItem::movie(10138, "Iron Man 2", "2010-05-07", 6.8, 124).watched(),
            SeedItem::movie(10195, "Thor", "2011-05-06", 7.0, 115).watched(),
            SeedItem::movie(
                1771,
                "Captain America: The First Avenger",
                "2011-07-22",
                7.0,
                124,
            )
            .watched(),
            SeedItem::movie(24428, "The Avengers", "2012-05-04", 7.7, 143).watched(),
            SeedItem::movie(284054, "Black Panther", "2018-02-16", 7.4, 134),
            SeedItem::movie(299534, "Avengers: Endgame", "2019-04-26", 8.3, 181),
            SeedItem::movie(
                822119,
                "Captain America: Brave New World",
                "2025-02-14",
                6.1,
                118,
            ),
        ],
    },
    SeedWatchlist {
        name: "Star Wars",
        description: "The Skywalker saga and adjacent series.",
        item_order_mode: ItemOrderMode::Release,
        items: &[
            SeedItem::movie(11, "Star Wars", "1977-05-25", 8.2, 121).watched(),
            SeedItem::movie(1891, "The Empire Strikes Back", "1980-05-21", 8.4, 124).watched(),
            SeedItem::movie(1892, "Return of the Jedi", "1983-05-25", 8.0, 131).watched(),
            SeedItem::movie(12180, "The Clone Wars", "2008-08-15", 6.9, 98),
            SeedItem::movie(140607, "The Force Awakens", "2015-12-18", 7.3, 136),
            SeedItem::movie(181808, "The Last Jedi", "2017-12-15", 6.9, 152),
            SeedItem::movie(181812, "The Rise of Skywalker", "2019-12-20", 6.2, 142),
        ],
    },
    SeedWatchlist {
        name: "Anime & Manga",
        description: "A mixed anime and manga backlog.",
        item_order_mode: ItemOrderMode::Release,
        items: &[
            SeedItem::anime("tmdb-37854", "One Piece", "1999-10-20", 8.7),
            SeedItem::anime(
                "tmdb-1425",
                "Fullmetal Alchemist: Brotherhood",
                "2009-04-05",
                8.9,
            )
            .watched(),
            SeedItem::anime("tmdb-1429", "Attack on Titan", "2013-04-07", 8.6),
            SeedItem::anime(
                "tmdb-60625",
                "Demon Slayer: Kimetsu no Yaiba",
                "2019-04-06",
                8.5,
            ),
            SeedItem::manga("manga-1", "Berserk", "1989-10-01", 9.1, "Kentaro Miura"),
            SeedItem::manga("manga-2", "Vagabond", "1998-09-17", 9.0, "Takehiko Inoue"),
            SeedItem::manga(
                "manga-3",
                "Chainsaw Man",
                "2018-12-03",
                8.6,
                "Tatsuki Fujimoto",
            ),
        ],
    },
    SeedWatchlist {
        name: "Reading List",
        description: "Books in the order I plan to read them.",
        item_order_mode: ItemOrderMode::Custom,
        items: &[
            SeedItem::book(
                "book-1",
                "The Name of the Wind",
                "2007-03-27",
                8.7,
                "Patrick Rothfuss",
            ),
            SeedItem::book(
                "book-2",
                "The Way of Kings",
                "2010-08-31",
                8.9,
                "Brandon Sanderson",
            ),
            SeedItem::book("book-3", "Dune", "1965-08-01", 8.4, "Frank Herbert").watched(),
            SeedItem::book(
                "book-4",
                "Project Hail Mary",
                "2021-05-04",
                8.8,
                "Andy Weir",
            ),
        ],
    },
];
