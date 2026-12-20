use super::super::format::{display_year, format_authors, format_release_date, format_runtime};
use super::super::{MediaType, WatchlistItem};

const TMDB_POSTER_PREFIX: &str = "https://image.tmdb.org/t/p/w200/";

#[derive(Clone, Debug)]
pub(super) struct Row {
    pub(super) id: i64,
    pub(super) title: String,
    pub(super) parent: String,
    pub(super) authors: String,
    pub(super) authors_full: String,
    pub(super) sequence: String,
    pub(super) date: String,
    pub(super) year: String,
    pub(super) runtime: String,
    pub(super) watched: bool,
    pub(super) poster: String,
    pub(super) media: String,
    pub(super) media_label: &'static str,
    pub(super) deferred: bool,
}

impl Row {
    pub(super) fn same_year(&self, other: &Self) -> bool {
        self.year == other.year
    }

    pub(super) fn numeric_sequence(&self) -> bool {
        self.sequence.bytes().all(|byte| byte.is_ascii_digit())
    }

    pub(super) fn is_focused(&self, id: &Option<i64>) -> bool {
        Some(self.id) == *id
    }

    pub(super) fn is_up_next(&self, next_row: &Option<&Self>) -> bool {
        !self.watched && next_row.is_some_and(|next| next.id == self.id)
    }

    pub(super) fn article_classes(&self, reel: bool, next_row: &Option<&Self>) -> String {
        let mut classes = Vec::with_capacity(4);
        if self.watched {
            classes.push("is-watched");
        }
        if self.is_up_next(next_row) {
            classes.push("is-up-next");
        }
        if reel && self.media != "episode" && !self.poster.is_empty() {
            classes.push("has-poster");
        }
        if self.deferred {
            classes.push("is-deferred");
        }
        classes.join(" ")
    }

    pub(super) fn from_item(item: &WatchlistItem, custom_order: bool, deferred: bool) -> Self {
        let raw_date = item.release_date.as_deref().unwrap_or("");
        let (authors, authors_full) =
            if matches!(item.media_type, MediaType::Book | MediaType::Manga) {
                item.authors
                    .as_deref()
                    .map(format_authors)
                    .unwrap_or_default()
            } else {
                (String::new(), String::new())
            };
        let episode = item.episode.as_deref().unwrap_or("");
        let sequence = if episode.is_empty() || item.media_type == MediaType::Movie {
            String::new()
        } else if item.media_type == MediaType::Comic {
            format!("Issue #{episode}")
        } else if item.source == "custom" {
            episode.into()
        } else {
            item.season
                .map(|season| format!("S{season} E{episode}"))
                .unwrap_or_default()
        };
        let media_label = match item.media_type {
            MediaType::Movie => "Movie",
            MediaType::Game => "Game",
            MediaType::Book => "Book",
            MediaType::Comic => "Comic",
            MediaType::Episode | MediaType::Anime | MediaType::Manga => "",
        };
        Self {
            id: item.id,
            title: item.title.clone(),
            parent: item.parent_title.clone().unwrap_or_default(),
            authors,
            authors_full,
            sequence,
            date: format_release_date(raw_date, custom_order),
            year: display_year(raw_date),
            runtime: format_runtime(item.runtime),
            watched: item.is_watched,
            poster: poster(item.poster_path.as_deref().unwrap_or("")),
            media_label,
            media: item.media_type.as_str().to_owned(),
            deferred,
        }
    }
}

pub(super) fn poster(path: &str) -> String {
    super::super::poster_url(path, TMDB_POSTER_PREFIX)
}
