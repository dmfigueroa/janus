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

macro_rules! error_enum {
    ($name:ident { $($variant:ident => $message:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($variant),+ }
        impl $name {
            pub fn message(self) -> &'static str {
                match self { $(Self::$variant => $message),+ }
            }
        }
        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.message())
            }
        }
        impl std::error::Error for $name {}
    };
}

error_enum!(ItemMetadataError {
    TitleRequired => "Title is required.",
    TitleTooLong => "Title must be 250 characters or fewer.",
    ParentTitleBlank => "Parent title cannot be blank.",
    ParentTitleTooLong => "Parent title must be 250 characters or fewer.",
    AuthorsEmpty => "Authors must include at least one author.",
    AuthorBlank => "Author names cannot be blank.",
    AuthorLineBreak => "Author names cannot contain line breaks.",
    TooManyAuthors => "Authors must contain 50 or fewer entries.",
    AuthorTooLong => "Each author name must be 120 characters or fewer.",
    SeasonInvalid => "Season must be a whole number between 0 and 9999.",
    EpisodeBlank => "Episode or issue number cannot be blank.",
    EpisodeTooLong => "Episode or issue number must be 50 characters or fewer.",
    ReleaseDateFormat => "Release date must be YYYY or YYYY-MM-DD.",
    ReleaseDateInvalid => "Release date must be a valid calendar date.",
    RuntimeInvalid => "Runtime must be a whole number of minutes greater than 0.",
    VoteAverageInvalid => "Rating must be a number between 0 and 10.",
    PosterPathScheme => "Poster image must be an HTTPS URL or a provider path beginning with /.",
    PosterPathSpaces => "Poster image path must start with / and contain no spaces.",
    NoFieldsToUpdate => "No fields to update.",
});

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
    macro_rules! patch {
        ($($col:ident => $field:expr),+ $(,)?) => {
            $(if let Some(v) = $field.into_sql_value(|inner| Some(inner.into_inner())) {
                update = update.col_expr(Column::$col, Expr::val(v));
            })+
        };
    }
    patch!(
        ParentTitle => updates.parent_title,
        Season => updates.season,
        Episode => updates.episode,
        ReleaseDate => updates.release_date,
        Runtime => updates.runtime,
        VoteAverage => updates.vote_average,
        PosterPath => updates.poster_path,
    );
    Ok(if update.exec(transaction).await?.rows_affected > 0 {
        UpdateOutcome::Updated
    } else {
        UpdateOutcome::NotFound
    })
}
