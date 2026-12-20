//! Destination order-mode checks run before the `tv` unsupported rejection so
//! missing watchlists, custom-order missing positions, and release-mode anchors
//! keep v1's precedence.

use crate::database::entities::watchlist_items;
use sea_orm::Set;
use std::fmt::Write as _;

use super::super::{ItemTitle, MediaType, ReleaseDate, Watchlists};
use super::{
    InsertionIntent, Unchanged, WatchlistWriteResult, WriteFailure, from_destination,
    internal_error, persist, providers,
};

pub const UNSUPPORTED_TV_SOURCE_MESSAGE: &str =
    "TV shows must come from TMDB so Janus can expand them into episodes.";

crate::http::str_enum!(pub enum CustomMediaType {
    Movie => "movie",
    Tv => "tv",
    Episode => "episode",
    Book => "book",
    Game => "game",
    Comic => "comic",
});

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CustomItemKind {
    Movie,
    Book,
    Game,
    Comic,
    UnsupportedTelevision,
    Episode {
        parent_title: String,
        episode: String,
    },
}

impl CustomItemKind {
    pub fn media_type(&self) -> CustomMediaType {
        match self {
            Self::Movie => CustomMediaType::Movie,
            Self::Book => CustomMediaType::Book,
            Self::Game => CustomMediaType::Game,
            Self::Comic => CustomMediaType::Comic,
            Self::UnsupportedTelevision => CustomMediaType::Tv,
            Self::Episode { .. } => CustomMediaType::Episode,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomItemAddition {
    pub watchlist_id: i64,
    pub title: ItemTitle,
    pub kind: CustomItemKind,
    pub release_date: Option<ReleaseDate>,
    pub draft_id: Option<String>,
    pub insertion: Option<InsertionIntent>,
}

pub fn new_custom_id() -> String {
    format!("custom-{}", uuid::Uuid::new_v4())
}

pub fn custom_parent_id(parent_title: &str) -> String {
    format!(
        "custom:{}",
        encode_uri_component(&parent_title.to_lowercase())
    )
}

pub async fn add_custom_item(
    lists: &Watchlists,
    addition: &CustomItemAddition,
) -> WatchlistWriteResult {
    let mode = match persist::order_mode(lists, addition.watchlist_id).await {
        Ok(mode) => mode,
        Err(error) => return internal_error(error),
    };
    if let Err(failure) = super::validate_addition_destination(
        mode,
        addition.insertion.map(InsertionIntent::position),
    ) {
        return from_destination(failure);
    }
    let Some(item) = build_item(addition) else {
        return WatchlistWriteResult::failed(
            WriteFailure::Unsupported,
            UNSUPPORTED_TV_SOURCE_MESSAGE,
        );
    };
    providers::persist_and_map(
        lists,
        addition.watchlist_id,
        &[item],
        addition.insertion,
        |_| "Added to watchlist".into(),
        Unchanged::Duplicate("Already in watchlist".into()),
    )
    .await
}

fn build_item(addition: &CustomItemAddition) -> Option<watchlist_items::ActiveModel> {
    let (media_type, parent_id, parent_title, episode) = match &addition.kind {
        CustomItemKind::Movie => (MediaType::Movie, None, None, None),
        CustomItemKind::Book => (MediaType::Book, None, None, None),
        CustomItemKind::Game => (MediaType::Game, None, None, None),
        CustomItemKind::Comic => (MediaType::Comic, None, None, None),
        CustomItemKind::UnsupportedTelevision => return None,
        CustomItemKind::Episode {
            parent_title,
            episode,
        } => (
            MediaType::Episode,
            Some(custom_parent_id(parent_title)),
            Some(parent_title.clone()),
            Some(episode.clone()),
        ),
    };
    let tmdb_id = addition
        .draft_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(new_custom_id);
    let mut item = providers::base_item(
        tmdb_id,
        "custom",
        media_type,
        addition.title.as_str().to_owned(),
        None,
        addition
            .release_date
            .as_ref()
            .map(|date| date.as_str().to_owned()),
    );
    item.parent_id = Set(parent_id);
    item.parent_title = Set(parent_title);
    item.episode = Set(episode);
    Some(item)
}

/// Matches ECMAScript `encodeURIComponent` unescaped set.
fn encode_uri_component(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}
