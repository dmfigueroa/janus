//! One immediate watchlist merge.
//!
//! v1 keeps an existing target's rotation position and pause, and rolls the
//! whole merge back when any statement fails. Callers parse once into
//! [`MergeRequest`]; this module does not talk to providers.

mod execute;
mod items;

use super::Watchlists;
use sea_orm::{DbErr, TransactionTrait};

const SOURCES_REQUIRED: &str = "At least one source watchlist must be selected";
const NAME_REQUIRED: &str = "Name is required";
const NOT_POSITIVE: &str = "Number must be greater than 0";

/// A stored watchlist id that has already passed v1's positive-integer check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WatchlistId(i64);

impl WatchlistId {
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// A trimmed, non-empty name for a watchlist created by a merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewWatchlistName(String);

impl NewWatchlistName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Where merged items land.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeTarget {
    Existing(WatchlistId),
    New(NewWatchlistName),
}

/// A validated merge. Source ids keep input order and may repeat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeRequest {
    pub sources: Vec<WatchlistId>,
    pub target: MergeTarget,
}

/// Transport values before the shared positive-id and name checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeInput {
    pub source_watchlist_ids: Vec<i64>,
    pub target: MergeInputTarget,
}

/// An existing id or a raw new name, not yet validated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeInputTarget {
    Existing(i64),
    New(String),
}

/// Why a merge was refused without a storage failure.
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

    fn not_found() -> Self {
        Self {
            code: MergeRejectionCode::NotFound,
            message: Self::NOT_FOUND_MESSAGE.to_owned(),
        }
    }
}

/// A committed merge, or a refusal that wrote nothing.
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
            return Err(MergeRejection::validation(SOURCES_REQUIRED));
        }
        let sources = input
            .source_watchlist_ids
            .into_iter()
            .map(WatchlistId::parse)
            .collect::<Result<Vec<_>, _>>()?;
        let target = match input.target {
            MergeInputTarget::Existing(id) => MergeTarget::Existing(WatchlistId::parse(id)?),
            MergeInputTarget::New(name) => MergeTarget::New(NewWatchlistName::parse(name)?),
        };
        Ok(Self { sources, target })
    }
}

impl WatchlistId {
    fn parse(id: i64) -> Result<Self, MergeRejection> {
        if id > 0 {
            Ok(Self(id))
        } else {
            Err(MergeRejection::validation(NOT_POSITIVE))
        }
    }
}

impl NewWatchlistName {
    fn parse(name: String) -> Result<Self, MergeRejection> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(MergeRejection::validation(NAME_REQUIRED));
        }
        Ok(Self(trimmed.to_owned()))
    }
}

impl Watchlists {
    /// Merges `request` in one immediate transaction.
    ///
    /// # Errors
    ///
    /// Returns [`DbErr`] when SQLite fails. The transaction is rolled back, so
    /// a failure leaves the file unchanged.
    pub async fn merge(&self, request: MergeRequest) -> Result<MergeOutcome, DbErr> {
        let transaction = self.0.begin_with_options(execute::immediate()).await?;
        let outcome = execute::apply(&transaction, &request).await;
        finish(transaction, outcome).await
    }
}

async fn finish(
    transaction: sea_orm::DatabaseTransaction,
    outcome: Result<MergeOutcome, DbErr>,
) -> Result<MergeOutcome, DbErr> {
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

pub(super) fn participant_ids(request: &MergeRequest) -> Vec<i64> {
    let sources = unique_ids(request.sources.iter().copied().map(WatchlistId::get));
    match request.target {
        MergeTarget::Existing(id) if !sources.contains(&id.get()) => {
            let mut ids = vec![id.get()];
            ids.extend(sources);
            ids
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
