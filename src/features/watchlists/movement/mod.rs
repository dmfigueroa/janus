mod persist;

use super::{
    Watchlists,
    addition::{
        DestinationFailure, InsertionIntent, InsertionPosition, validate_addition_destination,
    },
    storage::{immediate, watchlist},
};
use sea_orm::{DbErr, TransactionTrait};
use std::borrow::Cow;

pub enum MoveSource<'a> {
    Item {
        watchlist_id: Option<i64>,
        item_id: i64,
    },
    ParentFromItem {
        watchlist_id: i64,
        item_id: i64,
    },
    Parent {
        watchlist_id: i64,
        parent_id: &'a str,
    },
}

pub enum MoveResult {
    Moved { message: String, count: usize },
    Rejected(MoveFailure),
}

pub enum MoveFailure {
    ItemNotFound,
    ParentNotFound,
    Destination(DestinationFailure),
    NoParentGroup,
    SameListAnchor,
    InvalidReference(Option<i64>),
    Duplicate,
    InternalError,
}

impl MoveResult {
    pub fn success(&self) -> bool {
        matches!(self, Self::Moved { .. })
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Moved { .. } => "moved",
            Self::Rejected(failure) => match failure {
                MoveFailure::ItemNotFound | MoveFailure::ParentNotFound => "not_found",
                MoveFailure::Destination(destination) => destination.code(),
                MoveFailure::NoParentGroup => "no_parent_group",
                MoveFailure::SameListAnchor | MoveFailure::InvalidReference(_) => {
                    "invalid_reference"
                }
                MoveFailure::Duplicate => "duplicate",
                MoveFailure::InternalError => "internal_error",
            },
        }
    }

    pub fn message(&self) -> Cow<'_, str> {
        match self {
            Self::Moved { message, .. } => message.as_str().into(),
            Self::Rejected(failure) => match failure {
                MoveFailure::ItemNotFound => "Item not found.".into(),
                MoveFailure::ParentNotFound => "Parent not found in this watchlist.".into(),
                MoveFailure::Destination(DestinationFailure::NotFound) => {
                    "Destination watchlist not found.".into()
                }
                MoveFailure::Destination(destination) => destination.message().into(),
                MoveFailure::NoParentGroup => "Item has no parent group.".into(),
                MoveFailure::SameListAnchor => "Cannot anchor a move within the same watchlist. Use reorder_watchlist_items for same-list reordering.".into(),
                MoveFailure::InvalidReference(Some(id)) => {
                    format!("Reference item {id} is not in this watchlist.").into()
                }
                MoveFailure::InvalidReference(None) => {
                    "Reference item is required for anchored insertion.".into()
                }
                MoveFailure::Duplicate => "Item already exists in the destination watchlist.".into(),
                MoveFailure::InternalError => {
                    "The operation failed unexpectedly. Verify its state before retrying.".into()
                }
            },
        }
    }

    pub fn affected_count(&self) -> usize {
        match self {
            Self::Moved { count, .. } => *count,
            Self::Rejected(_) => 0,
        }
    }
}

impl Watchlists {
    pub async fn move_items(
        &self,
        source: MoveSource<'_>,
        destination_id: i64,
        insertion: Option<InsertionIntent>,
    ) -> MoveResult {
        match move_in_transaction(self, source, destination_id, insertion).await {
            Ok(outcome) => outcome,
            Err(error) => {
                eprintln!("Watchlist move failed: {error}");
                MoveResult::Rejected(MoveFailure::InternalError)
            }
        }
    }
}

async fn move_in_transaction(
    lists: &Watchlists,
    source: MoveSource<'_>,
    destination_id: i64,
    insertion: Option<InsertionIntent>,
) -> Result<MoveResult, DbErr> {
    let transaction = lists.0.begin_with_options(immediate()).await?;
    let outcome = apply_move(&transaction, source, destination_id, insertion).await;
    match outcome {
        Ok(MoveResult::Moved { .. }) => transaction.commit().await?,
        _ => transaction.rollback().await?,
    }
    outcome
}

async fn apply_move(
    transaction: &sea_orm::DatabaseTransaction,
    source: MoveSource<'_>,
    destination_id: i64,
    insertion: Option<InsertionIntent>,
) -> Result<MoveResult, DbErr> {
    let items = match persist::select_source(transaction, &source).await? {
        Ok(items) => items,
        Err(MoveFailure::NoParentGroup)
            if watchlist(transaction, destination_id).await?.is_none() =>
        {
            return Ok(MoveResult::Rejected(MoveFailure::Destination(
                DestinationFailure::NotFound,
            )));
        }
        Err(failure) => return Ok(MoveResult::Rejected(failure)),
    };
    let Some(destination) = watchlist(transaction, destination_id).await? else {
        return Ok(MoveResult::Rejected(MoveFailure::Destination(
            DestinationFailure::NotFound,
        )));
    };
    if matches!(source, MoveSource::Item { .. })
        && items
            .first()
            .is_some_and(|item| item.watchlist_id == destination_id)
        && insertion
            .map(InsertionIntent::position)
            .is_some_and(InsertionPosition::is_anchor)
    {
        return Ok(MoveResult::Rejected(MoveFailure::SameListAnchor));
    }
    if let Err(failure) = validate_addition_destination(
        Some(destination.item_order_mode),
        insertion.map(InsertionIntent::position),
    ) {
        return Ok(MoveResult::Rejected(MoveFailure::Destination(failure)));
    }
    if let Err(failure) = persist::move_rows(transaction, &destination, &items, insertion).await? {
        return Ok(MoveResult::Rejected(failure));
    }
    let count = items.len();
    let label = match items.as_slice() {
        [item] => item.title.clone(),
        _ => format!("{count} items"),
    };
    Ok(MoveResult::Moved {
        message: format!("Moved {label} to {}.", destination.name),
        count,
    })
}
