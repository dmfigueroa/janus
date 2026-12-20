use crate::database::entities::{
    authors::Authors, item_order_mode::ItemOrderMode, media_type::MediaType, watchlist_items,
    watchlists,
};
use crate::features::watchlists::storage::{immediate, read_next_rotation_position};
use sea_orm::{
    ActiveModelTrait, DatabaseConnection, DbErr, EntityTrait, PaginatorTrait, Set, TransactionTrait,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SeedOutcome {
    Skipped { existing_watchlists: u64 },
    Seeded(Vec<SeededWatchlist>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeededWatchlist {
    pub id: i64,
    pub name: &'static str,
    pub item_count: usize,
}

const DEMO_WATCHLISTS: &[(&str, &str, ItemOrderMode, &str)] = &[
    (
        "Marvel Cinematic Universe",
        "Every MCU film in release order.",
        ItemOrderMode::Release,
        "1726|Iron Man|2008-05-02|7.6|movie|126||1
1724|The Incredible Hulk|2008-06-13|6.6|movie|114||1
10138|Iron Man 2|2010-05-07|6.8|movie|124||1
10195|Thor|2011-05-06|7.0|movie|115||1
1771|Captain America: The First Avenger|2011-07-22|7.0|movie|124||1
24428|The Avengers|2012-05-04|7.7|movie|143||1
284054|Black Panther|2018-02-16|7.4|movie|134||0
299534|Avengers: Endgame|2019-04-26|8.3|movie|181||0
822119|Captain America: Brave New World|2025-02-14|6.1|movie|118||0",
    ),
    (
        "Star Wars",
        "The Skywalker saga and adjacent series.",
        ItemOrderMode::Release,
        "11|Star Wars|1977-05-25|8.2|movie|121||1
1891|The Empire Strikes Back|1980-05-21|8.4|movie|124||1
1892|Return of the Jedi|1983-05-25|8.0|movie|131||1
12180|The Clone Wars|2008-08-15|6.9|movie|98||0
140607|The Force Awakens|2015-12-18|7.3|movie|136||0
181808|The Last Jedi|2017-12-15|6.9|movie|152||0
181812|The Rise of Skywalker|2019-12-20|6.2|movie|142||0",
    ),
    (
        "Anime & Manga",
        "A mixed anime and manga backlog.",
        ItemOrderMode::Release,
        "tmdb-37854|One Piece|1999-10-20|8.7|anime|24||0
tmdb-1425|Fullmetal Alchemist: Brotherhood|2009-04-05|8.9|anime|24||1
tmdb-1429|Attack on Titan|2013-04-07|8.6|anime|24||0
tmdb-60625|Demon Slayer: Kimetsu no Yaiba|2019-04-06|8.5|anime|24||0
manga-1|Berserk|1989-10-01|9.1|manga||Kentaro Miura|0
manga-2|Vagabond|1998-09-17|9.0|manga||Takehiko Inoue|0
manga-3|Chainsaw Man|2018-12-03|8.6|manga||Tatsuki Fujimoto|0",
    ),
    (
        "Reading List",
        "Books in the order I plan to read them.",
        ItemOrderMode::Custom,
        "book-1|The Name of the Wind|2007-03-27|8.7|book||Patrick Rothfuss|0
book-2|The Way of Kings|2010-08-31|8.9|book||Brandon Sanderson|0
book-3|Dune|1965-08-01|8.4|book||Frank Herbert|1
book-4|Project Hail Mary|2021-05-04|8.8|book||Andy Weir|0",
    ),
];

pub async fn seed_preview(database: &DatabaseConnection) -> Result<SeedOutcome, DbErr> {
    let transaction = database.begin_with_options(immediate()).await?;
    let existing_watchlists = watchlists::Entity::find().count(&transaction).await?;
    if existing_watchlists > 0 {
        transaction.rollback().await?;
        return Ok(SeedOutcome::Skipped {
            existing_watchlists,
        });
    }
    let mut seeded = Vec::with_capacity(DEMO_WATCHLISTS.len());
    for &(name, description, mode, rows) in DEMO_WATCHLISTS {
        let position = read_next_rotation_position(&transaction).await?;
        let inserted = watchlists::ActiveModel {
            name: Set(name.to_owned()),
            description: Set(Some(description.to_owned())),
            item_order_mode: Set(mode),
            last_watched_at: Set(Some(position.clone())),
            rotation_entry_position: Set(Some(position)),
            paused_at: Set(None),
            ..Default::default()
        }
        .insert(&transaction)
        .await?;
        let models: Vec<_> = rows
            .lines()
            .enumerate()
            .filter_map(|(index, line)| parse_row(inserted.id, mode, index, line))
            .collect();
        let item_count = models.len();
        if !models.is_empty() {
            watchlist_items::Entity::insert_many(models)
                .exec_without_returning(&transaction)
                .await?;
        }
        seeded.push(SeededWatchlist {
            id: inserted.id,
            name,
            item_count,
        });
    }
    transaction.commit().await?;
    Ok(SeedOutcome::Seeded(seeded))
}

fn parse_row(
    watchlist_id: i64,
    mode: ItemOrderMode,
    index: usize,
    line: &str,
) -> Option<watchlist_items::ActiveModel> {
    let cols: Vec<_> = line.split('|').collect();
    let media_type = MediaType::parse(cols.get(4)?)?;
    let source = match media_type {
        MediaType::Manga => "anilist",
        MediaType::Book => "google_books",
        _ => "tmdb",
    };
    Some(watchlist_items::ActiveModel {
        watchlist_id: Set(watchlist_id),
        tmdb_id: Set((*cols.first()?).to_owned()),
        source: Set(source.to_owned()),
        media_type: Set(media_type),
        title: Set((*cols.get(1)?).to_owned()),
        release_date: Set(Some((*cols.get(2)?).to_owned())),
        vote_average: Set(cols.get(3)?.parse().ok()),
        runtime: Set(cols.get(5)?.parse().ok()),
        custom_rank: Set((mode == ItemOrderMode::Custom).then_some((index + 1) as i64)),
        is_watched: Set(cols.get(7).is_some_and(|flag| *flag == "1")),
        authors: Set(cols
            .get(6)
            .filter(|author| !author.is_empty())
            .map(|author| Authors(vec![(*author).to_owned()]))),
        ..Default::default()
    })
}
