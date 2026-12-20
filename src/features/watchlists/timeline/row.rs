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

    pub(super) fn article_classes(&self, reel: bool, next_row: &Option<&Self>) -> ArticleClasses {
        ArticleClasses {
            watched: self.watched,
            up_next: self.is_up_next(next_row),
            has_poster: reel && self.media != "episode" && !self.poster.is_empty(),
            deferred: self.deferred,
        }
    }

    pub(super) fn from_item(item: &WatchlistItem, custom_order: bool, deferred: bool) -> Self {
        let raw_date = item.release_date.clone().unwrap_or_default();
        let (authors, authors_full) =
            if matches!(item.media_type, MediaType::Book | MediaType::Manga) {
                item.authors
                    .as_deref()
                    .map(format_authors)
                    .unwrap_or_default()
            } else {
                (String::new(), String::new())
            };
        Self {
            id: item.id,
            title: item.title.clone(),
            parent: item.parent_title.clone().unwrap_or_default(),
            authors,
            authors_full,
            sequence: sequence_label(item),
            date: format_release_date(&raw_date, custom_order),
            year: display_year(&raw_date),
            runtime: format_runtime(item.runtime),
            watched: item.is_watched,
            poster: poster(item.poster_path.as_deref().unwrap_or("")),
            media_label: media_label(item.media_type),
            media: item.media_type.as_str().to_owned(),
            deferred,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ArticleClasses {
    watched: bool,
    up_next: bool,
    has_poster: bool,
    deferred: bool,
}

impl ArticleClasses {
    pub(super) fn is_empty(self) -> bool {
        !(self.watched || self.up_next || self.has_poster || self.deferred)
    }
}

impl std::fmt::Display for ArticleClasses {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut first = true;
        for (enabled, name) in [
            (self.watched, "is-watched"),
            (self.up_next, "is-up-next"),
            (self.has_poster, "has-poster"),
            (self.deferred, "is-deferred"),
        ] {
            if !enabled {
                continue;
            }
            if !first {
                formatter.write_str(" ")?;
            }
            formatter.write_str(name)?;
            first = false;
        }
        Ok(())
    }
}

pub(super) fn poster(path: &str) -> String {
    super::super::poster::poster_url(path, TMDB_POSTER_PREFIX)
}

fn sequence_label(item: &WatchlistItem) -> String {
    let episode = item.episode.as_deref().unwrap_or("");
    if episode.is_empty() || item.media_type == MediaType::Movie {
        return String::new();
    }
    if item.media_type == MediaType::Comic {
        return format!("Issue #{episode}");
    }
    if item.source == "custom" {
        return episode.into();
    }
    match item.season {
        Some(season) => format!("S{season} E{episode}"),
        None => String::new(),
    }
}

fn media_label(media_type: MediaType) -> &'static str {
    match media_type {
        MediaType::Movie => "Movie",
        MediaType::Game => "Game",
        MediaType::Book => "Book",
        MediaType::Comic => "Comic",
        MediaType::Episode | MediaType::Anime | MediaType::Manga => "",
    }
}
