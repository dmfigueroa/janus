//! Parse RAWG JSON into the records feature code stores and displays.

use serde::Deserialize;
use serde_json::Value;

use super::{RawgGame, RawgSearchHit, RawgSearchPage};

pub(super) fn parse_search(body: Value) -> Result<RawgSearchPage, ()> {
    let body: SearchBody = serde_json::from_value(body).map_err(|_| ())?;
    Ok(RawgSearchPage {
        hits: body.results.into_iter().map(map_game).collect(),
        total_results: body.count.unwrap_or(0),
    })
}

pub(super) fn parse_game(body: Value) -> Result<RawgGame, ()> {
    let game: GameBody = serde_json::from_value(body).map_err(|_| ())?;
    let game = map_game(game);
    Ok(RawgGame {
        id: game.id,
        title: game.title,
        poster: game.poster,
        year: game.year,
        release_date: game.release_date,
        rating: game.rating,
        overview: game.overview,
    })
}

fn map_game(game: GameBody) -> RawgSearchHit {
    let released = game.released.filter(|date| !date.is_empty());
    RawgSearchHit {
        id: game.id.to_string(),
        title: game.name,
        poster: game.background_image.filter(|image| !image.is_empty()),
        year: released
            .as_deref()
            .and_then(|date| date.split('-').next())
            .filter(|year| !year.is_empty())
            .map(str::to_owned),
        release_date: released,
        rating: game
            .rating
            .filter(|rating| *rating != 0.0)
            .map(|rating| rating * 2.0),
        overview: None,
    }
}

#[derive(Deserialize)]
struct SearchBody {
    #[serde(default)]
    results: Vec<GameBody>,
    #[serde(default)]
    count: Option<u32>,
}

#[derive(Deserialize)]
struct GameBody {
    id: i64,
    name: String,
    #[serde(default)]
    background_image: Option<String>,
    #[serde(default)]
    released: Option<String>,
    #[serde(default)]
    rating: Option<f64>,
}
