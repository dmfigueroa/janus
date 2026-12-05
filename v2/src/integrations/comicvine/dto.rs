//! Parse ComicVine JSON into the records search and addition store.

use serde::Deserialize;
use serde_json::Value;

use super::{
    ComicIssue, ComicvineIssueDetail, ComicvineSearchHit, ComicvineSearchPage, ComicvineVolume,
};

pub(super) fn parse_search(body: Value) -> Result<ComicvineSearchPage, ()> {
    let body: SearchBody = serde_json::from_value(body).map_err(|_| ())?;
    check_error(&body.error)?;
    Ok(ComicvineSearchPage {
        hits: body.results.into_iter().map(map_search_volume).collect(),
        total_results: body.number_of_total_results,
    })
}

pub(super) fn parse_volume(body: Value) -> Result<ComicvineVolume, ()> {
    let body: VolumeEnvelopeBody = serde_json::from_value(body).map_err(|_| ())?;
    check_error(&body.error)?;
    Ok(ComicvineVolume {
        title: blank(body.results.name).unwrap_or_else(|| "Unknown Title".into()),
    })
}

pub(super) fn parse_issues(body: Value) -> Result<(Vec<ComicIssue>, u32), ()> {
    let body: IssuesBody = serde_json::from_value(body).map_err(|_| ())?;
    check_error(&body.error)?;
    Ok((
        body.results.into_iter().map(map_issue).collect(),
        body.number_of_total_results,
    ))
}

pub(super) fn parse_issue_detail(body: Value) -> Result<ComicvineIssueDetail, ()> {
    let body: IssueDetailBody = serde_json::from_value(body).map_err(|_| ())?;
    check_error(&body.error)?;
    Ok(ComicvineIssueDetail {
        issue: map_issue(body.results.item),
        parent_id: body.results.volume.id.to_string(),
        parent_title: blank(body.results.volume.name),
    })
}

fn check_error(error: &str) -> Result<(), ()> {
    if error == "OK" { Ok(()) } else { Err(()) }
}

fn map_search_volume(item: VolumeBody) -> ComicvineSearchHit {
    ComicvineSearchHit {
        id: item.id.to_string(),
        title: blank(item.name).unwrap_or_else(|| "Unknown Title".into()),
        poster: image_url(item.image),
        year: blank(item.start_year),
        overview: first_blank(item.deck, item.description),
    }
}

fn map_issue(item: IssueBody) -> ComicIssue {
    let title = blank(item.name).unwrap_or_else(|| {
        format!(
            "Issue #{}",
            item.issue_number
                .clone()
                .unwrap_or_else(|| "undefined".into())
        )
    });
    ComicIssue {
        id: item.id.to_string(),
        title,
        poster: image_url(item.image),
        cover_date: blank(item.cover_date),
        issue_number: blank(item.issue_number),
        description: first_blank(item.description, item.deck),
    }
}

fn image_url(image: Option<ImageBody>) -> Option<String> {
    let image = image?;
    blank(image.medium_url).or_else(|| blank(image.small_url))
}

fn first_blank(first: Option<String>, second: Option<String>) -> Option<String> {
    blank(first).or_else(|| blank(second))
}

fn blank(value: Option<String>) -> Option<String> {
    value.filter(|text| !text.is_empty())
}

#[derive(Deserialize)]
struct SearchBody {
    error: String,
    number_of_total_results: u32,
    results: Vec<VolumeBody>,
}

#[derive(Deserialize)]
struct VolumeEnvelopeBody {
    error: String,
    results: VolumeResult,
}

#[derive(Deserialize)]
struct IssuesBody {
    error: String,
    number_of_total_results: u32,
    results: Vec<IssueBody>,
}

#[derive(Deserialize)]
struct IssueDetailBody {
    error: String,
    results: IssueDetailResult,
}

#[derive(Deserialize)]
struct VolumeResult {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct IssueDetailResult {
    #[serde(flatten)]
    item: IssueBody,
    volume: VolumeParent,
}

#[derive(Deserialize)]
struct VolumeParent {
    id: u64,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct VolumeBody {
    id: u64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    image: Option<ImageBody>,
    #[serde(default)]
    start_year: Option<String>,
    #[serde(default)]
    deck: Option<String>,
    #[serde(default)]
    description: Option<String>,
}

#[derive(Deserialize)]
struct IssueBody {
    id: u64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    issue_number: Option<String>,
    #[serde(default)]
    image: Option<ImageBody>,
    #[serde(default)]
    cover_date: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    deck: Option<String>,
}

#[derive(Deserialize)]
struct ImageBody {
    #[serde(default)]
    medium_url: Option<String>,
    #[serde(default)]
    small_url: Option<String>,
}
