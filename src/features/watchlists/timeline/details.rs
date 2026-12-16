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

impl DetailField {
    fn narrow(label: &'static str, value: impl Into<String>) -> Self {
        Self {
            label,
            value: value.into(),
            wide: false,
        }
    }

    fn wide(label: &'static str, value: impl Into<String>) -> Self {
        Self {
            label,
            value: value.into(),
            wide: true,
        }
    }
}

#[derive(Clone, Copy)]
enum SequenceKind {
    None,
    Episode,
    Issue,
    Chapter,
}

#[derive(Clone, Copy)]
struct MediaSpec {
    type_label: &'static str,
    parent_label: &'static str,
    release_label: &'static str,
    sequence: SequenceKind,
}

fn spec_for(media_type: MediaType) -> MediaSpec {
    match media_type {
        MediaType::Movie => MediaSpec {
            type_label: "Movie",
            parent_label: "Series",
            release_label: "Released",
            sequence: SequenceKind::None,
        },
        MediaType::Episode => MediaSpec {
            type_label: "Episode",
            parent_label: "Series",
            release_label: "Aired",
            sequence: SequenceKind::Episode,
        },
        MediaType::Game => MediaSpec {
            type_label: "Game",
            parent_label: "Series",
            release_label: "Released",
            sequence: SequenceKind::None,
        },
        MediaType::Book => MediaSpec {
            type_label: "Book",
            parent_label: "Series",
            release_label: "Published",
            sequence: SequenceKind::None,
        },
        MediaType::Comic => MediaSpec {
            type_label: "Comic",
            parent_label: "Volume",
            release_label: "Published",
            sequence: SequenceKind::Issue,
        },
        MediaType::Anime => MediaSpec {
            type_label: "Anime",
            parent_label: "Series",
            release_label: "Aired",
            sequence: SequenceKind::Episode,
        },
        MediaType::Manga => MediaSpec {
            type_label: "Manga",
            parent_label: "Series",
            release_label: "Published",
            sequence: SequenceKind::Chapter,
        },
    }
}

fn sequence_field(spec: MediaSpec, item: &WatchlistItem) -> Option<DetailField> {
    let episode = item
        .episode
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    match spec.sequence {
        SequenceKind::None => None,
        SequenceKind::Episode => episode_sequence(item.season, episode),
        SequenceKind::Issue => {
            episode.map(|issue| DetailField::narrow("Issue", format!("#{issue}")))
        }
        SequenceKind::Chapter => episode.map(|chapter| DetailField::narrow("Chapter", chapter)),
    }
}

fn episode_sequence(season: Option<i64>, episode: Option<&str>) -> Option<DetailField> {
    let value = match (season, episode) {
        (Some(season), Some(episode)) => format!("Season {season}, Episode {episode}"),
        (None, Some(episode)) if episode.bytes().all(|byte| byte.is_ascii_digit()) => {
            format!("Episode {episode}")
        }
        (None, Some(episode)) => episode.to_owned(),
        (Some(season), None) => format!("Season {season}"),
        (None, None) => return None,
    };
    Some(DetailField::narrow("Episode", value))
}

fn source_label(source: &str) -> Option<&str> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return None;
    }
    let label = match trimmed {
        "tmdb" => "TMDB",
        "google_books" => "Google Books",
        "rawg" => "RAWG",
        "comicvine" => "ComicVine",
        "custom" => "Custom",
        "anilist" => "AniList",
        "jikan" | "mal" => "MyAnimeList",
        other => other,
    };
    Some(label)
}

pub(super) fn fields_for_item(item: &WatchlistItem) -> Vec<DetailField> {
    let spec = spec_for(item.media_type);
    let mut fields = Vec::new();

    if let Some(parent_title) = item
        .parent_title
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        fields.push(DetailField::wide(spec.parent_label, parent_title));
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
        fields.push(DetailField::wide(label, authors.join(", ")));
    }

    fields.push(DetailField::narrow("Type", spec.type_label));

    if let Some(sequence) = sequence_field(spec, item) {
        fields.push(sequence);
    }

    if let Some(release_date) = item
        .release_date
        .as_deref()
        .map(|raw| format_release_date(raw.trim(), true))
        .filter(|value| !value.is_empty())
    {
        fields.push(DetailField::narrow(spec.release_label, release_date));
    }

    let runtime = format_runtime(item.runtime);
    if !runtime.is_empty() {
        fields.push(DetailField::narrow("Runtime", runtime));
    }

    if let Some(rating) = item
        .vote_average
        .filter(|rating| rating.is_finite() && *rating > 0.0)
    {
        fields.push(DetailField::narrow("Rating", format!("{rating:.1} / 10")));
    }

    if let Some(source) = source_label(&item.source) {
        fields.push(DetailField::narrow("Source", source));
    }

    if let Some(added_date) = format_timestamp_date(&item.added_at) {
        fields.push(DetailField::narrow("Added", added_date));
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
