mod values;

pub use values::{
    EpisodeLabel, ItemAuthors, ItemTitle, ParentTitle, PosterPath, ReleaseDate, RuntimeMinutes,
    SeasonNumber, VoteAverage, format_vote_average,
};

use super::storage::{bump_revision, immediate};
use super::write::UpdateOutcome;
use super::{FieldPatch, Watchlists};
use crate::database::entities::watchlist_items;
use sea_orm::{ColumnTrait, DbErr, EntityTrait, QueryFilter, TransactionTrait, sea_query::Expr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemMetadataError {
    TitleRequired,
    TitleTooLong,
    ParentTitleBlank,
    ParentTitleTooLong,
    AuthorsEmpty,
    AuthorBlank,
    AuthorLineBreak,
    TooManyAuthors,
    AuthorTooLong,
    SeasonInvalid,
    EpisodeBlank,
    EpisodeTooLong,
    ReleaseDateFormat,
    ReleaseDateInvalid,
    RuntimeInvalid,
    VoteAverageInvalid,
    PosterPathScheme,
    PosterPathSpaces,
    NoFieldsToUpdate,
}

impl ItemMetadataError {
    pub fn message(self) -> &'static str {
        match self {
            Self::TitleRequired => "Title is required.",
            Self::TitleTooLong => "Title must be 250 characters or fewer.",
            Self::ParentTitleBlank => "Parent title cannot be blank.",
            Self::ParentTitleTooLong => "Parent title must be 250 characters or fewer.",
            Self::AuthorsEmpty => "Authors must include at least one author.",
            Self::AuthorBlank => "Author names cannot be blank.",
            Self::AuthorLineBreak => "Author names cannot contain line breaks.",
            Self::TooManyAuthors => "Authors must contain 50 or fewer entries.",
            Self::AuthorTooLong => "Each author name must be 120 characters or fewer.",
            Self::SeasonInvalid => "Season must be a whole number between 0 and 9999.",
            Self::EpisodeBlank => "Episode or issue number cannot be blank.",
            Self::EpisodeTooLong => "Episode or issue number must be 50 characters or fewer.",
            Self::ReleaseDateFormat => "Release date must be YYYY or YYYY-MM-DD.",
            Self::ReleaseDateInvalid => "Release date must be a valid calendar date.",
            Self::RuntimeInvalid => "Runtime must be a whole number of minutes greater than 0.",
            Self::VoteAverageInvalid => "Rating must be a number between 0 and 10.",
            Self::PosterPathScheme => {
                "Poster image must be an HTTPS URL or a provider path beginning with /."
            }
            Self::PosterPathSpaces => "Poster image path must start with / and contain no spaces.",
            Self::NoFieldsToUpdate => "No fields to update.",
        }
    }
}

impl std::fmt::Display for ItemMetadataError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for ItemMetadataError {}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemFieldUpdates {
    pub title: Option<ItemTitle>,
    pub parent_title: FieldPatch<ParentTitle>,
    pub authors: FieldPatch<ItemAuthors>,
    pub season: FieldPatch<SeasonNumber>,
    pub episode: FieldPatch<EpisodeLabel>,
    pub release_date: FieldPatch<ReleaseDate>,
    pub runtime: FieldPatch<RuntimeMinutes>,
    pub vote_average: FieldPatch<VoteAverage>,
    pub poster_path: FieldPatch<PosterPath>,
}

impl ItemFieldUpdates {
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.parent_title.is_keep()
            && self.authors.is_keep()
            && self.season.is_keep()
            && self.episode.is_keep()
            && self.release_date.is_keep()
            && self.runtime.is_keep()
            && self.vote_average.is_keep()
            && self.poster_path.is_keep()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WatchlistItemChanges {
    watchlist_id: i64,
    item_id: i64,
    updates: ItemFieldUpdates,
}

impl WatchlistItemChanges {
    pub fn new(
        watchlist_id: i64,
        item_id: i64,
        updates: ItemFieldUpdates,
    ) -> Result<Self, ItemMetadataError> {
        if updates.is_empty() {
            return Err(ItemMetadataError::NoFieldsToUpdate);
        }
        Ok(Self {
            watchlist_id,
            item_id,
            updates,
        })
    }

    pub fn watchlist_id(&self) -> i64 {
        self.watchlist_id
    }

    pub fn item_id(&self) -> i64 {
        self.item_id
    }
}

impl Watchlists {
    pub async fn edit_watchlist_item(
        &self,
        changes: WatchlistItemChanges,
    ) -> Result<UpdateOutcome, DbErr> {
        let watchlist_id = changes.watchlist_id;
        let transaction = self.0.begin_with_options(immediate()).await?;
        let outcome = edit_watchlist_item_in(&transaction, changes).await?;
        if outcome == UpdateOutcome::Updated {
            bump_revision(&transaction, watchlist_id).await?;
            transaction.commit().await?;
        } else {
            transaction.rollback().await?;
        }
        Ok(outcome)
    }
}

macro_rules! apply_patch {
    ($update:expr, $column:expr, $patch:expr) => {
        if let Some(value) = $patch.into_sql_value(|inner| Some(inner.into_inner())) {
            $update = $update.col_expr($column, Expr::val(value));
        }
    };
}

pub(crate) async fn edit_watchlist_item_in<C: sea_orm::ConnectionTrait>(
    transaction: &C,
    changes: WatchlistItemChanges,
) -> Result<UpdateOutcome, DbErr> {
    use watchlist_items::Column;
    let updates = changes.updates;
    let mut update = watchlist_items::Entity::update_many()
        .filter(Column::Id.eq(changes.item_id))
        .filter(Column::WatchlistId.eq(changes.watchlist_id));
    if let Some(title) = updates.title {
        update = update.col_expr(Column::Title, Expr::val(title.into_inner()));
    }
    let authors = updates
        .authors
        .try_map(|authors| authors.to_json_string())
        .map_err(|error| DbErr::Custom(error.to_string()))?;
    if let Some(value) = authors.into_sql_value(Some) {
        update = update.col_expr(Column::Authors, Expr::val(value));
    }
    apply_patch!(update, Column::ParentTitle, updates.parent_title);
    apply_patch!(update, Column::Season, updates.season);
    apply_patch!(update, Column::Episode, updates.episode);
    apply_patch!(update, Column::ReleaseDate, updates.release_date);
    apply_patch!(update, Column::Runtime, updates.runtime);
    apply_patch!(update, Column::VoteAverage, updates.vote_average);
    apply_patch!(update, Column::PosterPath, updates.poster_path);
    let updated = update.exec(transaction).await?;
    Ok(if updated.rows_affected > 0 {
        UpdateOutcome::Updated
    } else {
        UpdateOutcome::NotFound
    })
}
