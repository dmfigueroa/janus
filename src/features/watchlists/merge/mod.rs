//! One immediate watchlist merge.

mod items;

use super::Watchlists;
use super::storage::immediate;
use sea_orm::{DbErr, TransactionTrait};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WatchlistId(i64);

impl WatchlistId {
    pub const fn get(self) -> i64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewWatchlistName(String);

impl NewWatchlistName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeTarget {
    Existing(WatchlistId),
    New(NewWatchlistName),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeRequest {
    pub sources: Vec<WatchlistId>,
    pub target: MergeTarget,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeInput {
    pub source_watchlist_ids: Vec<i64>,
    pub target: MergeInputTarget,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeInputTarget {
    Existing(i64),
    New(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeRejectionCode {
    ValidationError,
    NotFound,
}

impl MergeRejectionCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ValidationError => "validation_error",
            Self::NotFound => "not_found",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeRejection {
    pub code: MergeRejectionCode,
    pub message: String,
}

impl MergeRejection {
    pub const NOT_FOUND_MESSAGE: &'static str = "One or more watchlists were not found.";

    fn validation(message: impl Into<String>) -> Self {
        Self {
            code: MergeRejectionCode::ValidationError,
            message: message.into(),
        }
    }

    pub(super) fn not_found() -> Self {
        Self {
            code: MergeRejectionCode::NotFound,
            message: Self::NOT_FOUND_MESSAGE.to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeOutcome {
    Merged {
        target_id: i64,
        deleted_source_ids: Vec<i64>,
    },
    Rejected(MergeRejection),
}

impl TryFrom<MergeInput> for MergeRequest {
    type Error = MergeRejection;

    fn try_from(input: MergeInput) -> Result<Self, Self::Error> {
        if input.source_watchlist_ids.is_empty() {
            return Err(MergeRejection::validation(
                "At least one source watchlist must be selected",
            ));
        }
        let parse_id = |id: i64| {
            (id > 0)
                .then_some(WatchlistId(id))
                .ok_or_else(|| MergeRejection::validation("Number must be greater than 0"))
        };
        let sources = input
            .source_watchlist_ids
            .into_iter()
            .map(parse_id)
            .collect::<Result<Vec<_>, _>>()?;
        let target = match input.target {
            MergeInputTarget::Existing(id) => MergeTarget::Existing(parse_id(id)?),
            MergeInputTarget::New(name) => {
                let trimmed = name.trim();
                if trimmed.is_empty() {
                    return Err(MergeRejection::validation("Name is required"));
                }
                MergeTarget::New(NewWatchlistName(trimmed.to_owned()))
            }
        };
        Ok(Self { sources, target })
    }
}

impl Watchlists {
    pub async fn merge(&self, request: MergeRequest) -> Result<MergeOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let outcome = items::apply(&transaction, &request).await;
        match outcome {
            Ok(merged @ MergeOutcome::Merged { .. }) => {
                transaction.commit().await?;
                Ok(merged)
            }
            Ok(rejected) => {
                transaction.rollback().await?;
                Ok(rejected)
            }
            Err(error) => {
                let _ = transaction.rollback().await;
                Err(error)
            }
        }
    }
}

pub(super) fn participant_ids(request: &MergeRequest) -> Vec<i64> {
    let sources = unique_ids(request.sources.iter().copied().map(WatchlistId::get));
    match request.target {
        MergeTarget::Existing(id) if !sources.contains(&id.get()) => {
            std::iter::once(id.get()).chain(sources).collect()
        }
        MergeTarget::Existing(_) | MergeTarget::New(_) => sources,
    }
}

pub(super) fn deleted_source_ids(request: &MergeRequest, target_id: i64) -> Vec<i64> {
    unique_ids(request.sources.iter().copied().map(WatchlistId::get))
        .into_iter()
        .filter(|id| *id != target_id)
        .collect()
}

fn unique_ids(ids: impl IntoIterator<Item = i64>) -> Vec<i64> {
    let mut seen = std::collections::HashSet::new();
    ids.into_iter().filter(|id| seen.insert(*id)).collect()
}
