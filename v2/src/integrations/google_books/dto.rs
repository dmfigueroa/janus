//! Parse Google Books JSON into the records feature code stores and displays.

use serde::Deserialize;
use serde_json::Value;

use super::{Book, GoogleBooksSearchHit, GoogleBooksSearchPage};

pub(super) fn parse_search(body: Value) -> Result<GoogleBooksSearchPage, ()> {
    let body: SearchBody = serde_json::from_value(body).map_err(|_| ())?;
    Ok(GoogleBooksSearchPage {
        hits: body.items.into_iter().map(map_book).collect(),
        total_results: body.total_items.unwrap_or(0),
    })
}

pub(super) fn parse_book(body: Value) -> Result<Book, ()> {
    let item: ItemBody = serde_json::from_value(body).map_err(|_| ())?;
    let hit = map_book(item);
    Ok(Book {
        id: hit.id,
        title: hit.title,
        poster: hit.poster,
        year: hit.year,
        release_date: hit.release_date,
        rating: hit.rating,
        overview: hit.overview,
        authors: hit.authors,
    })
}

fn map_book(item: ItemBody) -> GoogleBooksSearchHit {
    let info = item.volume_info;
    let published_date = info.published_date.filter(|date| !date.is_empty());
    GoogleBooksSearchHit {
        id: item.id,
        title: blank_as_none(info.title).unwrap_or_else(|| "Unknown Title".into()),
        poster: info
            .image_links
            .and_then(|links| links.thumbnail)
            .filter(|thumbnail| !thumbnail.is_empty())
            .map(rewrite_thumbnail),
        year: published_date
            .as_deref()
            .and_then(|date| date.split('-').next())
            .filter(|year| !year.is_empty())
            .map(str::to_owned),
        release_date: published_date,
        rating: info
            .average_rating
            .filter(|rating| *rating != 0.0)
            .map(|rating| rating * 2.0),
        overview: blank_as_none(info.description),
        authors: info.authors,
    }
}

/// v1 upgrades the thumbnail scheme and requests a larger, uncropped image.
fn rewrite_thumbnail(thumbnail: String) -> String {
    thumbnail
        .replacen("http:", "https:", 1)
        .replacen("&zoom=1", "&zoom=0", 1)
        .replacen("&edge=curl", "", 1)
}

fn blank_as_none(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.is_empty())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchBody {
    #[serde(default)]
    items: Vec<ItemBody>,
    #[serde(default)]
    total_items: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ItemBody {
    id: String,
    volume_info: VolumeInfoBody,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct VolumeInfoBody {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    authors: Option<Vec<String>>,
    #[serde(default)]
    image_links: Option<ImageLinksBody>,
    #[serde(default)]
    published_date: Option<String>,
    #[serde(default)]
    average_rating: Option<f64>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Deserialize)]
struct ImageLinksBody {
    #[serde(default)]
    thumbnail: Option<String>,
}
