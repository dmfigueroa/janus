//! Rich preview-seed consumption history so Janus End (`/wrapped/{year}`) ships populated out of the box.

use crate::database::entities::{
    authors::Authors, consumption_event_type::ConsumptionEventType as EventType, consumption_events,
    media_type::MediaType,
};
use crate::features::wrapped::{
    canonical_work_key, current_local_year, current_seasonal_review_year, local_timezone_offset,
};
use sea_orm::{ConnectionTrait, DbErr, EntityTrait, Set};

pub(crate) struct SeededWatchedItem {
    pub(crate) watchlist_id: i64,
    pub(crate) watchlist_name: &'static str,
    pub(crate) item_id: i64,
    pub(crate) source: &'static str,
    pub(crate) external_id: &'static str,
    pub(crate) media_type: MediaType,
    pub(crate) title: &'static str,
    pub(crate) release_date: &'static str,
    pub(crate) vote_average: Option<f64>,
    pub(crate) runtime: Option<i64>,
    pub(crate) authors: Option<Authors>,
}

const POSTER_IRON_MAN: &str = "/78lPtwv72eTNqFW9COBYI0dWDJa.jpg";
const POSTER_AVENGERS: &str = "/RYMX2wcKCBAr24UyPD7xwmjaTn.jpg";
const POSTER_STAR_WARS: &str = "/6FfCtAuVAW8XJjZ7eWeLibRLWTw.jpg";
const POSTER_EMPIRE: &str = "/nNAeTmF4CtdSgMDplXTDPOpYzsX.jpg";
const POSTER_JEDI: &str = "/jQYlydvHm3kUix1f8prMucrplhm.jpg";
const POSTER_SPIRITED: &str = "/39wmItIWsg5sZMyRUHLkWBcuVCM.jpg";
const POSTER_ENDGAME: &str = "/or06FN3Dka5tukK1e9sl16pB3iy.jpg";
const POSTER_INFINITY: &str = "/7WsyChQLEftFiDOVTGkv3hFpyyt.jpg";
const POSTER_PULP: &str = "/d5iIlFn5s0ImszYzBPb8JPIfbXD.jpg";
const POSTER_DARK_KNIGHT: &str = "/qJ2tW6WMUDux911r6m7haRef0WH.jpg";

// Format: month|day|wl_idx|media|source|ext_id|title|release_date|runtime|poster|added_year_offset|added_month
const EXTRA_CURRENT_WORKS: &str = "\
1|14|0|movie|tmdb|693134|Dune: Part Two|2024-02-27|166|/1pdfLvkbY9ohJlCjQH2CZjjYVvJ.jpg|-1|3
1|27|0|movie|tmdb|496243|Parasite|2019-05-30|132|/7IiTTgloJzvGI1TAYymCfbfl3vT.jpg|0|1
2|9|0|movie|tmdb|129|Spirited Away|2001-07-20|125|/39wmItIWsg5sZMyRUHLkWBcuVCM.jpg|0|1
2|21|0|movie|tmdb|335984|Blade Runner 2049|2017-10-04|164|/gajva2L0rPYkEWjzgFlBXCAVBE5.jpg|-1|8
3|11|0|movie|tmdb|329865|Arrival|2016-11-10|116|/x2FJsf1ElAgr63Y3PNPtJrcmpoe.jpg|0|2
3|24|0|movie|tmdb|157336|Interstellar|2014-11-04|169|/gEU2QniE6E77NI6lCU6MxlNBvIx.jpg|0|2
4|8|0|movie|tmdb|872585|Oppenheimer|2023-07-19|181|/8Gxv8gSFCU0XGDykEGv7zR1n2ua.jpg|0|1
4|19|0|movie|tmdb|238|The Godfather|1972-03-14|175|/3bhkrj58Vtu7enYsRolD1fZdja1.jpg|-1|10
5|5|0|movie|tmdb|62|2001: A Space Odyssey|1968-04-02|149|/q6y0Go1tsGEsmtFryDOJo3dEmqu.jpg|-1|5
5|22|0|movie|tmdb|76341|Mad Max: Fury Road|2015-05-13|120|/rCzpDGLbOoPwLjy3OAm5NUPOTrC.jpg|0|4
6|12|0|movie|tmdb|666277|Past Lives|2023-06-02|106|/pB8BM7pdSp6B6Ih7QZ4DrQ3PmJK.jpg|0|5
7|4|0|movie|tmdb|545611|Everything Everywhere All at Once|2022-03-24|139|/d5iIlFn5s0ImszYzBPb8JPIfbXD.jpg|0|6
7|18|0|movie|tmdb|569094|Spider-Man: Across the Spider-Verse|2023-05-31|140|/qJ2tW6WMUDux911r6m7haRef0WH.jpg|0|6
8|9|1|movie|tmdb|78|Blade Runner|1982-06-25|117|/gajva2L0rPYkEWjzgFlBXCAVBE5.jpg|0|7
8|23|1|movie|tmdb|348|Alien|1979-05-25|117|/7WsyChQLEftFiDOVTGkv3hFpyyt.jpg|0|7
9|14|1|movie|tmdb|603|The Matrix|1999-03-31|136|/or06FN3Dka5tukK1e9sl16pB3iy.jpg|0|8
10|3|0|movie|tmdb|155|The Dark Knight|2008-07-16|152|/qJ2tW6WMUDux911r6m7haRef0WH.jpg|0|9
10|16|0|movie|tmdb|680|Pulp Fiction|1994-09-10|154|/d5iIlFn5s0ImszYzBPb8JPIfbXD.jpg|0|9
11|8|0|movie|tmdb|497|The Green Mile|1999-12-10|189|/3bhkrj58Vtu7enYsRolD1fZdja1.jpg|0|10
12|5|0|movie|tmdb|278|The Shawshank Redemption|1994-09-23|142|/q6y0Go1tsGEsmtFryDOJo3dEmqu.jpg|0|11
2|14|3|book|google_books|seed-book-101|The Left Hand of Darkness|1969-03-01|||0|1
4|26|3|book|google_books|seed-book-102|Piranesi|2020-09-15|||0|3
6|28|3|book|google_books|seed-book-103|The Three-Body Problem|2008-01-01|||0|5
8|19|3|book|google_books|seed-book-104|Children of Time|2015-06-04|||0|7
10|11|3|book|google_books|seed-book-105|Hyperion|1989-05-26|||0|9
11|20|3|book|google_books|seed-book-106|Neuromancer|1984-07-01|||0|10
3|18|1|game|rawg|274755|Hades|2020-09-17|||0|2
5|14|1|game|rawg|326243|Elden Ring|2022-02-25|||-1|11
7|25|1|game|rawg|9767|Hollow Knight|2017-02-24|||0|6
9|28|1|game|rawg|3328|The Witcher 3: Wild Hunt|2015-05-18|||0|8
11|12|1|game|rawg|58175|God of War|2018-04-20|||0|10";

// Format: wl_idx|media|source|parent_id|parent_title|release_year|runtime|poster|month|episode_count
const SERIES_ARCS: &str = "\
1|episode|tmdb|tv-95396|Severance|2022|52|/8Gxv8gSFCU0XGDykEGv7zR1n2ua.jpg|3|9
1|episode|tmdb|tv-83867|Andor|2022|48|/1pdfLvkbY9ohJlCjQH2CZjjYVvJ.jpg|6|10
1|episode|tmdb|tv-126308|Shōgun|2024|58|/gEU2QniE6E77NI6lCU6MxlNBvIx.jpg|9|8
2|anime|tmdb|anime-209867|Frieren: Beyond Journey's End|2023|24|/39wmItIWsg5sZMyRUHLkWBcuVCM.jpg|10|8
2|comic|comicvine|cv-46568|Saga|2012||/7IiTTgloJzvGI1TAYymCfbfl3vT.jpg|8|6
2|manga|anilist|manga-105778|Chainsaw Man|2018||/rCzpDGLbOoPwLjy3OAm5NUPOTrC.jpg|11|6";

// Format: month|day|wl_idx|media|source|ext_id|title|release_date|runtime|poster
const PRIOR_YEAR_WORKS: &str = "\
1|19|0|movie|tmdb|603|The Matrix|1999-03-31|136|/or06FN3Dka5tukK1e9sl16pB3iy.jpg
2|22|0|movie|tmdb|27205|Inception|2010-07-16|148|/gEU2QniE6E77NI6lCU6MxlNBvIx.jpg
3|15|1|movie|tmdb|1895|Star Wars: Episode III|2005-05-19|140|/6FfCtAuVAW8XJjZ7eWeLibRLWTw.jpg
4|28|0|movie|tmdb|438631|Dune|2021-10-22|155|/1pdfLvkbY9ohJlCjQH2CZjjYVvJ.jpg
6|10|0|movie|tmdb|324857|Spider-Man: Into the Spider-Verse|2018-12-14|117|/qJ2tW6WMUDux911r6m7haRef0WH.jpg
7|19|3|book|google_books|seed-book-201|Foundation|1951-06-01||
8|25|1|game|rawg|4200|Portal 2|2011-04-18||
9|14|0|movie|tmdb|244786|Whiplash|2014-10-10|107|/d5iIlFn5s0ImszYzBPb8JPIfbXD.jpg
10|21|0|movie|tmdb|550|Fight Club|1999-10-15|139|/pB8BM7pdSp6B6Ih7QZ4DrQ3PmJK.jpg
11|11|0|movie|tmdb|120|The Lord of the Rings: The Fellowship of the Ring|2001-12-19|178|/rCzpDGLbOoPwLjy3OAm5NUPOTrC.jpg
12|8|3|book|google_books|seed-book-202|Snow Crash|1992-06-01||";

struct WatchedEventInput<'a> {
    occurred: String,
    added: String,
    watchlist: (i64, &'a str),
    item_id: Option<i64>,
    source: &'a str,
    external_id: &'a str,
    media_type: MediaType,
    title: &'a str,
    parent: Option<(&'a str, &'a str, Option<i64>, &'a str)>,
    poster: Option<&'a str>,
    release_date: &'a str,
    vote_average: Option<f64>,
    runtime: Option<i64>,
    authors: Option<Authors>,
}

fn baseline_poster(external_id: &str) -> &'static str {
    match external_id {
        "1726" => POSTER_IRON_MAN,
        "1724" => POSTER_INFINITY,
        "10138" => POSTER_ENDGAME,
        "10195" => POSTER_DARK_KNIGHT,
        "1771" => POSTER_PULP,
        "24428" => POSTER_AVENGERS,
        "11" => POSTER_STAR_WARS,
        "1891" => POSTER_EMPIRE,
        "1892" => POSTER_JEDI,
        "tmdb-1425" => POSTER_SPIRITED,
        _ => "",
    }
}

fn utc_stamp(year: i32, month: u32, day: u32, hour: u32) -> String {
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:30:00.000Z")
}

fn build_watched_event(input: WatchedEventInput<'_>) -> consumption_events::ActiveModel {
    let parent_title = input.parent.map(|(_, pt, _, _)| pt);
    let key = canonical_work_key(input.source, input.media_type, input.external_id, input.title, parent_title);
    consumption_events::ActiveModel {
        event_type: Set(EventType::ItemWatched),
        recorded_at: Set(input.occurred.clone()),
        occurred_at: Set(Some(input.occurred)),
        compensates_event_id: Set(None),
        watchlist_id: Set(input.watchlist.0),
        watchlist_name: Set(input.watchlist.1.to_owned()),
        item_id: Set(input.item_id),
        canonical_work_key: Set(Some(key)),
        source: Set(Some(input.source.to_owned())),
        external_id: Set(Some(input.external_id.to_owned())),
        media_type: Set(Some(input.media_type)),
        title: Set(Some(input.title.to_owned())),
        parent_id: Set(input.parent.map(|(pid, ..)| pid.to_owned())),
        parent_title: Set(parent_title.map(str::to_owned)),
        season: Set(input.parent.and_then(|(_, _, season, _)| season)),
        episode: Set(input.parent.map(|(_, _, _, ep)| ep.to_owned())),
        poster_path: Set(input.poster.filter(|p| !p.is_empty()).map(str::to_owned)),
        release_date: Set((!input.release_date.is_empty()).then(|| input.release_date.to_owned())),
        vote_average: Set(input.vote_average),
        runtime: Set(input.runtime),
        authors: Set(input.authors),
        item_added_at: Set(Some(input.added)),
        watchlist_total_items: Set(None),
        ..Default::default()
    }
}

fn build_watchlist_event(
    event_type: EventType,
    occurred: String,
    watchlist: (i64, &str),
    total_items: Option<i64>,
) -> consumption_events::ActiveModel {
    consumption_events::ActiveModel {
        event_type: Set(event_type),
        recorded_at: Set(occurred.clone()),
        occurred_at: Set(Some(occurred)),
        watchlist_id: Set(watchlist.0),
        watchlist_name: Set(watchlist.1.to_owned()),
        watchlist_total_items: Set(total_items),
        ..Default::default()
    }
}

pub(crate) async fn seed_wrapped_history<C: ConnectionTrait>(
    transaction: &C,
    watchlists: &[(i64, &'static str)],
    watched_items: &[SeededWatchedItem],
) -> Result<(), DbErr> {
    if watchlists.len() < 4 {
        return Ok(());
    }
    let offset = local_timezone_offset();
    let year = current_seasonal_review_year(offset).unwrap_or_else(|| current_local_year(offset));
    let prior_year = year - 1;
    let mut events = Vec::with_capacity(120);

    for (idx, item) in watched_items.iter().enumerate() {
        let month = ((idx % 11) + 1) as u32;
        let day = ((idx * 3) % 24 + 2) as u32;
        let occurred = utc_stamp(year, month, day, 20);
        let added = if idx == 6 {
            utc_stamp(prior_year - 1, 8, 12, 14)
        } else {
            utc_stamp(prior_year, ((idx % 10) + 1) as u32, 10, 12)
        };
        let poster = baseline_poster(item.external_id);
        events.push(build_watched_event(WatchedEventInput {
            occurred,
            added,
            watchlist: (item.watchlist_id, item.watchlist_name),
            item_id: Some(item.item_id),
            source: item.source,
            external_id: item.external_id,
            media_type: item.media_type,
            title: item.title,
            parent: None,
            poster: (!poster.is_empty()).then_some(poster),
            release_date: item.release_date,
            vote_average: item.vote_average,
            runtime: item.runtime,
            authors: item.authors.clone(),
        }));
    }

    for line in EXTRA_CURRENT_WORKS.lines() {
        let cols: Vec<&str> = line.split('|').collect();
        let (Some(month), Some(day), Some(wl_idx), Some(media)) = (
            cols.first().and_then(|v| v.parse::<u32>().ok()),
            cols.get(1).and_then(|v| v.parse::<u32>().ok()),
            cols.get(2).and_then(|v| v.parse::<usize>().ok()),
            cols.get(3).and_then(|v| MediaType::parse(v)),
        ) else {
            continue;
        };
        let Some(&wl) = watchlists.get(wl_idx) else { continue };
        let added_year = year + cols.get(10).and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        let added_month = cols.get(11).and_then(|v| v.parse::<u32>().ok()).unwrap_or(1);
        events.push(build_watched_event(WatchedEventInput {
            occurred: utc_stamp(year, month, day, 21),
            added: utc_stamp(added_year, added_month, 3, 12),
            watchlist: wl,
            item_id: None,
            source: cols.get(4).copied().unwrap_or("tmdb"),
            external_id: cols.get(5).copied().unwrap_or(""),
            media_type: media,
            title: cols.get(6).copied().unwrap_or("Untitled"),
            parent: None,
            poster: cols.get(9).copied(),
            release_date: cols.get(7).copied().unwrap_or(""),
            vote_average: Some(8.4),
            runtime: cols.get(8).and_then(|v| v.parse::<i64>().ok()),
            authors: None,
        }));
    }

    for line in SERIES_ARCS.lines() {
        let cols: Vec<&str> = line.split('|').collect();
        let (Some(wl_idx), Some(media), Some(month), Some(count)) = (
            cols.first().and_then(|v| v.parse::<usize>().ok()),
            cols.get(1).and_then(|v| MediaType::parse(v)),
            cols.get(8).and_then(|v| v.parse::<u32>().ok()),
            cols.get(9).and_then(|v| v.parse::<u32>().ok()),
        ) else {
            continue;
        };
        let Some(&wl) = watchlists.get(wl_idx) else { continue };
        let source = cols.get(2).copied().unwrap_or("tmdb");
        let parent_id = cols.get(3).copied().unwrap_or("");
        let parent_title = cols.get(4).copied().unwrap_or("");
        let release_year = cols.get(5).copied().unwrap_or("");
        let runtime = cols.get(6).and_then(|v| v.parse::<i64>().ok());
        let poster = cols.get(7).copied();
        let season = matches!(media, MediaType::Episode | MediaType::Anime).then_some(1);
        for ep in 1..=count {
            let ext_id = format!("{parent_id}-e{ep}");
            let ep_str = ep.to_string();
            let title = format!("{parent_title} #{ep}");
            let release_date = format!("{release_year}-01-{ep:02}");
            events.push(build_watched_event(WatchedEventInput {
                occurred: utc_stamp(year, month, (ep * 2).min(28), 20),
                added: utc_stamp(year, month.saturating_sub(1).max(1), 1, 10),
                watchlist: wl,
                item_id: None,
                source,
                external_id: &ext_id,
                media_type: media,
                title: &title,
                parent: Some((parent_id, parent_title, season, &ep_str)),
                poster,
                release_date: &release_date,
                vote_average: Some(8.6),
                runtime,
                authors: None,
            }));
        }
    }

    events.push(build_watchlist_event(
        EventType::WatchlistCompleted,
        utc_stamp(year, 9, 25, 22),
        watchlists[1],
        Some(18),
    ));
    events.push(build_watchlist_event(
        EventType::WatchlistCompleted,
        utc_stamp(year, 11, 22, 21),
        watchlists[2],
        Some(20),
    ));
    for (month, day) in [(2, 18), (5, 9), (8, 15)] {
        events.push(build_watchlist_event(
            EventType::WatchlistSkipped,
            utc_stamp(year, month, day, 19),
            watchlists[1],
            None,
        ));
    }
    events.push(build_watchlist_event(EventType::WatchlistSkipped, utc_stamp(year, 7, 2, 19), watchlists[3], None));
    events.push(build_watchlist_event(EventType::WatchlistPaused, utc_stamp(year, 3, 5, 18), watchlists[2], None));
    events.push(build_watchlist_event(EventType::WatchlistResumed, utc_stamp(year, 4, 18, 18), watchlists[2], None));

    for line in PRIOR_YEAR_WORKS.lines() {
        let cols: Vec<&str> = line.split('|').collect();
        let (Some(month), Some(day), Some(wl_idx), Some(media)) = (
            cols.first().and_then(|v| v.parse::<u32>().ok()),
            cols.get(1).and_then(|v| v.parse::<u32>().ok()),
            cols.get(2).and_then(|v| v.parse::<usize>().ok()),
            cols.get(3).and_then(|v| MediaType::parse(v)),
        ) else {
            continue;
        };
        let Some(&wl) = watchlists.get(wl_idx) else { continue };
        events.push(build_watched_event(WatchedEventInput {
            occurred: utc_stamp(prior_year, month, day, 20),
            added: utc_stamp(prior_year, month.saturating_sub(1).max(1), 1, 12),
            watchlist: wl,
            item_id: None,
            source: cols.get(4).copied().unwrap_or("tmdb"),
            external_id: cols.get(5).copied().unwrap_or(""),
            media_type: media,
            title: cols.get(6).copied().unwrap_or("Untitled"),
            parent: None,
            poster: cols.get(9).copied(),
            release_date: cols.get(7).copied().unwrap_or(""),
            vote_average: Some(8.5),
            runtime: cols.get(8).and_then(|v| v.parse::<i64>().ok()),
            authors: None,
        }));
    }
    events.push(build_watchlist_event(
        EventType::WatchlistCompleted,
        utc_stamp(prior_year, 11, 15, 22),
        watchlists[0],
        Some(11),
    ));

    if !events.is_empty() {
        consumption_events::Entity::insert_many(events).exec_without_returning(transaction).await?;
    }
    Ok(())
}
