use super::super::format::{format_release_date, format_runtime, format_timestamp_date};
use super::super::{MediaType, WatchlistItem};
use super::{TimelineView, poster};
use askama::Template;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct DetailField {
    pub(super) label: &'static str,
    pub(super) value: String,
    pub(super) wide: bool,
}

#[derive(Clone, Copy)]
enum SequenceKind {
    None,
    Episode,
    Issue,
    Chapter,
}

fn spec_for(media_type: MediaType) -> (&'static str, &'static str, &'static str, SequenceKind) {
    match media_type {
        MediaType::Movie => ("Movie", "Series", "Released", SequenceKind::None),
        MediaType::Episode => ("Episode", "Series", "Aired", SequenceKind::Episode),
        MediaType::Game => ("Game", "Series", "Released", SequenceKind::None),
        MediaType::Book => ("Book", "Series", "Published", SequenceKind::None),
        MediaType::Comic => ("Comic", "Volume", "Published", SequenceKind::Issue),
        MediaType::Anime => ("Anime", "Series", "Aired", SequenceKind::Episode),
        MediaType::Manga => ("Manga", "Series", "Published", SequenceKind::Chapter),
    }
}

fn sequence_field(kind: SequenceKind, item: &WatchlistItem) -> Option<DetailField> {
    let episode = item
        .episode
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let (label, value) = match kind {
        SequenceKind::None => return None,
        SequenceKind::Episode => {
            let value = match (item.season, episode) {
                (Some(season), Some(episode)) => format!("Season {season}, Episode {episode}"),
                (None, Some(episode)) if episode.bytes().all(|byte| byte.is_ascii_digit()) => {
                    format!("Episode {episode}")
                }
                (None, Some(episode)) => episode.to_owned(),
                (Some(season), None) => format!("Season {season}"),
                (None, None) => return None,
            };
            ("Episode", value)
        }
        SequenceKind::Issue => ("Issue", format!("#{}", episode?)),
        SequenceKind::Chapter => ("Chapter", episode?.to_owned()),
    };
    Some(DetailField {
        label,
        value,
        wide: false,
    })
}

pub(super) fn fields_for_item(item: &WatchlistItem) -> Vec<DetailField> {
    let (type_label, parent_label, release_label, sequence_kind) = spec_for(item.media_type);
    let mut fields = Vec::new();
    let mut push = |label: &'static str, value: String, wide: bool| {
        fields.push(DetailField { label, value, wide });
    };
    if let Some(parent_title) = item
        .parent_title
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        push(parent_label, parent_title.to_owned(), true);
    }
    if let Some(authors) = item
        .authors
        .as_deref()
        .filter(|authors| !authors.is_empty())
    {
        let label = if authors.len() == 1 {
            "Author"
        } else {
            "Authors"
        };
        push(label, authors.join(", "), true);
    }
    push("Type", type_label.to_owned(), false);
    if let Some(sequence) = sequence_field(sequence_kind, item) {
        push(sequence.label, sequence.value, sequence.wide);
    }
    if let Some(date) = item
        .release_date
        .as_deref()
        .map(|raw| format_release_date(raw.trim(), true))
        .filter(|value| !value.is_empty())
    {
        push(release_label, date, false);
    }
    let runtime = format_runtime(item.runtime);
    if !runtime.is_empty() {
        push("Runtime", runtime, false);
    }
    if let Some(rating) = item
        .vote_average
        .filter(|rating| rating.is_finite() && *rating > 0.0)
    {
        push("Rating", format!("{rating:.1} / 10"), false);
    }
    let source = item.source.trim();
    if !source.is_empty() {
        let label = match source {
            "tmdb" => "TMDB",
            "google_books" => "Google Books",
            "rawg" => "RAWG",
            "comicvine" => "ComicVine",
            "custom" => "Custom",
            "anilist" => "AniList",
            "jikan" | "mal" => "MyAnimeList",
            other => other,
        };
        push("Source", label.to_owned(), false);
    }
    if let Some(added_date) = format_timestamp_date(&item.added_at) {
        push("Added", added_date, false);
    }
    fields
}

struct ItemDetailsView {
    media: &'static str,
    poster: String,
    details: Vec<DetailField>,
}

#[derive(Template)]
#[template(path = "timeline-item-details.html")]
struct ItemDetailsTemplate {
    item: ItemDetailsView,
}

impl TimelineView {
    pub fn render_item_details(item: &WatchlistItem) -> Result<String, askama::Error> {
        ItemDetailsTemplate {
            item: ItemDetailsView {
                media: item.media_type.as_str(),
                poster: poster(item.poster_path.as_deref().unwrap_or("")),
                details: fields_for_item(item),
            },
        }
        .render()
    }
}
