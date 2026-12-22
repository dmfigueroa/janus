use crate::database::entities::{
    authors::Authors, consumption_event_type::ConsumptionEventType as EventType, consumption_events,
    item_order_mode::ItemOrderMode, media_type::MediaType, watchlist_items, watchlists,
};
use crate::features::watchlists::storage::{immediate, read_next_rotation_position};
use crate::features::wrapped::{
    canonical_work_key, current_local_year, current_seasonal_review_year, local_timezone_offset,
};
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, DatabaseConnection, DbErr, EntityTrait, PaginatorTrait, Set, TransactionTrait,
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

// year_offset|month|day|wl_idx|media|source|ext_id|title|release_date|runtime|poster
const WRAPPED_EXTRAS: &str = "\
0|1|14|0|movie|tmdb|693134|Dune: Part Two|2024-02-27|166|/1pdfLvkbY9ohJlCjQH2CZjjYVvJ.jpg
0|2|19|0|movie|tmdb|496243|Parasite|2019-05-30|132|/7IiTTgloJzvGI1TAYymCfbfl3vT.jpg
0|3|11|0|movie|tmdb|129|Spirited Away|2001-07-20|125|/39wmItIWsg5sZMyRUHLkWBcuVCM.jpg
0|4|8|0|movie|tmdb|872585|Oppenheimer|2023-07-19|181|/8Gxv8gSFCU0XGDykEGv7zR1n2ua.jpg
0|5|5|0|movie|tmdb|62|2001: A Space Odyssey|1968-04-02|149|/q6y0Go1tsGEsmtFryDOJo3dEmqu.jpg
0|6|12|0|movie|tmdb|238|The Godfather|1972-03-14|175|/3bhkrj58Vtu7enYsRolD1fZdja1.jpg
0|7|18|0|movie|tmdb|157336|Interstellar|2014-11-04|169|/gEU2QniE6E77NI6lCU6MxlNBvIx.jpg
0|8|23|1|movie|tmdb|348|Alien|1979-05-25|117|/7WsyChQLEftFiDOVTGkv3hFpyyt.jpg
0|9|14|1|movie|tmdb|603|The Matrix|1999-03-31|136|/or06FN3Dka5tukK1e9sl16pB3iy.jpg
0|10|16|0|movie|tmdb|680|Pulp Fiction|1994-09-10|154|/d5iIlFn5s0ImszYzBPb8JPIfbXD.jpg
0|12|5|0|movie|tmdb|155|The Dark Knight|2008-07-16|152|/qJ2tW6WMUDux911r6m7haRef0WH.jpg
0|3|18|1|game|rawg|274755|Hades|2020-09-17||
0|7|25|1|game|rawg|9767|Hollow Knight|2017-02-24||
0|11|12|1|game|rawg|326243|Elden Ring|2022-02-25||
0|4|26|3|book|google_books|seed-book-1|Piranesi|2020-09-15||
0|8|19|3|book|google_books|seed-book-2|Hyperion|1989-05-26||
-1|2|22|0|movie|tmdb|27205|Inception|2010-07-16|148|/gEU2QniE6E77NI6lCU6MxlNBvIx.jpg
-1|5|15|0|movie|tmdb|438631|Dune|2021-10-22|155|/1pdfLvkbY9ohJlCjQH2CZjjYVvJ.jpg
-1|8|19|3|book|google_books|seed-book-3|Foundation|1951-06-01||
-1|10|21|1|game|rawg|4200|Portal 2|2011-04-18||
-1|11|11|0|movie|tmdb|120|The Lord of the Rings|2001-12-19|178|/rCzpDGLbOoPwLjy3OAm5NUPOTrC.jpg";

// wl_idx|media|source|parent_id|parent_title|release_year|runtime|poster|month|count
const WRAPPED_SERIES: &str = "\
1|episode|tmdb|tv-95396|Severance|2022|52|/8Gxv8gSFCU0XGDykEGv7zR1n2ua.jpg|3|9
1|episode|tmdb|tv-83867|Andor|2022|48|/1pdfLvkbY9ohJlCjQH2CZjjYVvJ.jpg|6|10
2|anime|tmdb|anime-209867|Frieren|2023|24|/39wmItIWsg5sZMyRUHLkWBcuVCM.jpg|10|8
2|comic|comicvine|cv-46568|Saga|2012||/7IiTTgloJzvGI1TAYymCfbfl3vT.jpg|8|6
2|manga|anilist|manga-105778|Chainsaw Man|2018||/rCzpDGLbOoPwLjy3OAm5NUPOTrC.jpg|11|6";

pub async fn seed_preview(database: &DatabaseConnection) -> Result<SeedOutcome, DbErr> {
    let transaction = database.begin_with_options(immediate()).await?;
    let existing_watchlists = watchlists::Entity::find().count(&transaction).await?;
    if existing_watchlists > 0 {
        transaction.rollback().await?;
        return Ok(SeedOutcome::Skipped { existing_watchlists });
    }
    let mut seeded = Vec::with_capacity(DEMO_WATCHLISTS.len());
    let mut seeded_watchlists = Vec::with_capacity(DEMO_WATCHLISTS.len());
    let mut watched_items = Vec::new();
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
        seeded_watchlists.push((inserted.id, name));
        let mut item_count = 0;
        for (index, line) in rows.lines().enumerate() {
            let Some(model) = parse_row(inserted.id, mode, index, line) else { continue };
            let saved = model.insert(&transaction).await?;
            item_count += 1;
            if saved.is_watched {
                watched_items.push((saved, name));
            }
        }
        seeded.push(SeededWatchlist { id: inserted.id, name, item_count });
    }
    seed_wrapped_history(&transaction, &seeded_watchlists, &watched_items).await?;
    transaction.commit().await?;
    Ok(SeedOutcome::Seeded(seeded))
}

fn parse_row(watchlist_id: i64, mode: ItemOrderMode, index: usize, line: &str) -> Option<watchlist_items::ActiveModel> {
    let columns: Vec<_> = line.split('|').collect();
    let media_type = MediaType::parse(columns.get(4)?)?;
    let source = match media_type {
        MediaType::Manga => "anilist",
        MediaType::Book => "google_books",
        _ => "tmdb",
    };
    Some(watchlist_items::ActiveModel {
        watchlist_id: Set(watchlist_id),
        tmdb_id: Set((*columns.first()?).to_owned()),
        source: Set(source.to_owned()),
        media_type: Set(media_type),
        title: Set((*columns.get(1)?).to_owned()),
        release_date: Set(Some((*columns.get(2)?).to_owned())),
        vote_average: Set(columns.get(3)?.parse().ok()),
        runtime: Set(columns.get(5)?.parse().ok()),
        custom_rank: Set((mode == ItemOrderMode::Custom).then_some((index + 1) as i64)),
        is_watched: Set(columns.get(7).is_some_and(|flag| *flag == "1")),
        authors: Set(columns
            .get(6)
            .filter(|author| !author.is_empty())
            .map(|author| Authors(vec![(*author).to_owned()]))),
        ..Default::default()
    })
}

fn utc_timestamp(year: i32, month: u32, day: u32) -> String {
    format!("{year:04}-{month:02}-{day:02}T20:00:00.000Z")
}

fn build_watchlist_event(
    event_type: EventType,
    timestamp: String,
    watchlist: (i64, &str),
    total_items: Option<i64>,
) -> consumption_events::ActiveModel {
    consumption_events::ActiveModel {
        event_type: Set(event_type),
        recorded_at: Set(timestamp.clone()),
        occurred_at: Set(Some(timestamp)),
        watchlist_id: Set(watchlist.0),
        watchlist_name: Set(watchlist.1.to_owned()),
        watchlist_total_items: Set(total_items),
        ..Default::default()
    }
}

async fn seed_wrapped_history<C: ConnectionTrait>(
    transaction: &C,
    watchlists: &[(i64, &str)],
    watched_items: &[(watchlist_items::Model, &str)],
) -> Result<(), DbErr> {
    let offset = local_timezone_offset();
    let year = current_seasonal_review_year(offset).unwrap_or_else(|| current_local_year(offset));
    let mut events = Vec::with_capacity(80);

    for (index, (item, watchlist_name)) in watched_items.iter().enumerate() {
        let occurred = utc_timestamp(year, ((index % 11) + 1) as u32, ((index * 3) % 24 + 2) as u32);
        let added = utc_timestamp(year - if index == 6 { 2 } else { 1 }, ((index % 10) + 1) as u32, 10);
        let work_key = canonical_work_key(&item.source, item.media_type, &item.tmdb_id, &item.title, None);
        events.push(consumption_events::ActiveModel {
            event_type: Set(EventType::ItemWatched),
            recorded_at: Set(occurred.clone()),
            occurred_at: Set(Some(occurred)),
            watchlist_id: Set(item.watchlist_id),
            watchlist_name: Set((*watchlist_name).to_owned()),
            item_id: Set(Some(item.id)),
            canonical_work_key: Set(Some(work_key)),
            source: Set(Some(item.source.clone())),
            external_id: Set(Some(item.tmdb_id.clone())),
            media_type: Set(Some(item.media_type)),
            title: Set(Some(item.title.clone())),
            release_date: Set(item.release_date.clone()),
            vote_average: Set(item.vote_average),
            runtime: Set(item.runtime),
            authors: Set(item.authors.clone()),
            item_added_at: Set(Some(added)),
            ..Default::default()
        });
    }

    for line in WRAPPED_EXTRAS.lines() {
        let columns: Vec<_> = line.split('|').collect();
        let (Ok(year_offset), Ok(month), Ok(day), Ok(watchlist_index), Some(media_type)) = (
            columns[0].parse::<i32>(),
            columns[1].parse(),
            columns[2].parse(),
            columns[3].parse::<usize>(),
            MediaType::parse(columns[4]),
        ) else {
            continue;
        };
        let Some(&(watchlist_id, watchlist_name)) = watchlists.get(watchlist_index) else { continue };
        let timestamp = utc_timestamp(year + year_offset, month, day);
        let added = utc_timestamp(year + year_offset, month.saturating_sub(1).max(1), 2);
        let work_key = canonical_work_key(columns[5], media_type, columns[6], columns[7], None);
        events.push(consumption_events::ActiveModel {
            event_type: Set(EventType::ItemWatched),
            recorded_at: Set(timestamp.clone()),
            occurred_at: Set(Some(timestamp)),
            watchlist_id: Set(watchlist_id),
            watchlist_name: Set(watchlist_name.to_owned()),
            canonical_work_key: Set(Some(work_key)),
            source: Set(Some(columns[5].to_owned())),
            external_id: Set(Some(columns[6].to_owned())),
            media_type: Set(Some(media_type)),
            title: Set(Some(columns[7].to_owned())),
            release_date: Set((!columns[8].is_empty()).then(|| columns[8].to_owned())),
            runtime: Set(columns[9].parse().ok()),
            poster_path: Set(columns.get(10).filter(|path| !path.is_empty()).map(|path| (*path).to_owned())),
            item_added_at: Set(Some(added)),
            ..Default::default()
        });
    }

    for line in WRAPPED_SERIES.lines() {
        let columns: Vec<_> = line.split('|').collect();
        let (Ok(watchlist_index), Some(media_type), Ok(month), Ok(count)) = (
            columns[0].parse::<usize>(),
            MediaType::parse(columns[1]),
            columns[8].parse::<u32>(),
            columns[9].parse::<u32>(),
        ) else {
            continue;
        };
        let Some(&(watchlist_id, watchlist_name)) = watchlists.get(watchlist_index) else { continue };
        let season = matches!(media_type, MediaType::Episode | MediaType::Anime).then_some(1);
        for episode in 1..=count {
            let timestamp = utc_timestamp(year, month, (episode * 2).min(28));
            let external_id = format!("{}-e{episode}", columns[3]);
            let title = format!("{} #{episode}", columns[4]);
            let work_key = canonical_work_key(columns[2], media_type, &external_id, &title, Some(columns[4]));
            events.push(consumption_events::ActiveModel {
                event_type: Set(EventType::ItemWatched),
                recorded_at: Set(timestamp.clone()),
                occurred_at: Set(Some(timestamp)),
                watchlist_id: Set(watchlist_id),
                watchlist_name: Set(watchlist_name.to_owned()),
                canonical_work_key: Set(Some(work_key)),
                source: Set(Some(columns[2].to_owned())),
                external_id: Set(Some(external_id)),
                media_type: Set(Some(media_type)),
                title: Set(Some(title)),
                parent_id: Set(Some(columns[3].to_owned())),
                parent_title: Set(Some(columns[4].to_owned())),
                season: Set(season),
                episode: Set(Some(episode.to_string())),
                poster_path: Set((!columns[7].is_empty()).then(|| columns[7].to_owned())),
                release_date: Set(Some(format!("{}-01-{episode:02}", columns[5]))),
                runtime: Set(columns[6].parse().ok()),
                item_added_at: Set(Some(utc_timestamp(year, month.saturating_sub(1).max(1), 1))),
                ..Default::default()
            });
        }
    }

    if let [mcu, star_wars, anime, ..] = watchlists {
        events.extend([
            build_watchlist_event(EventType::WatchlistCompleted, utc_timestamp(year, 9, 25), *star_wars, Some(18)),
            build_watchlist_event(EventType::WatchlistCompleted, utc_timestamp(year, 11, 22), *anime, Some(20)),
            build_watchlist_event(EventType::WatchlistSkipped, utc_timestamp(year, 2, 18), *star_wars, None),
            build_watchlist_event(EventType::WatchlistSkipped, utc_timestamp(year, 5, 9), *star_wars, None),
            build_watchlist_event(EventType::WatchlistPaused, utc_timestamp(year, 3, 5), *anime, None),
            build_watchlist_event(EventType::WatchlistResumed, utc_timestamp(year, 4, 18), *anime, None),
            build_watchlist_event(EventType::WatchlistCompleted, utc_timestamp(year - 1, 11, 15), *mcu, Some(5)),
        ]);
    }
    consumption_events::Entity::insert_many(events).exec_without_returning(transaction).await?;
    Ok(())
}
