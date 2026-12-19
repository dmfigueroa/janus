use super::storage::{bump_revision, immediate};
use super::{MediaType, WatchlistItem, Watchlists};
use crate::database::entities::watchlist_items;
use sea_orm::{
    ColumnTrait, DbErr, EntityTrait, QueryFilter, QuerySelect, TransactionTrait,
    sea_query::{Expr, ExprTrait, Func},
};

pub const ITEM_REMOVE_FAILED_MESSAGE: &str = "Failed to remove item";
pub const PARENT_REMOVE_FAILED_MESSAGE: &str = "Failed to remove group";

#[derive(Debug)]
pub struct ItemRemoveForm {
    pub action: String,
    pub title: String,
    pub confirm_label: &'static str,
    pub item_title: Option<String>,
    pub description: String,
    pub parent_id: Option<String>,
    pub fallback_error: &'static str,
    pub error: Option<String>,
}

impl ItemRemoveForm {
    pub fn for_item(item: &WatchlistItem) -> Self {
        let labels = RemovalLabels::for_media_type(item.media_type);
        Self {
            action: format!("/watchlists/{}/items/{}/remove", item.watchlist_id, item.id),
            title: format!("{}?", labels.item),
            confirm_label: labels.item,
            item_title: Some(item.title.clone()),
            description: String::new(),
            parent_id: None,
            fallback_error: ITEM_REMOVE_FAILED_MESSAGE,
            error: None,
        }
    }

    pub fn for_parent(
        item: &WatchlistItem,
        parent_id: &str,
        parent_title: &str,
        preview: Option<ParentRemovalPreview>,
    ) -> Self {
        let labels = RemovalLabels::for_media_type(item.media_type);
        let description = match preview {
            Some(preview) => format!(
                "This will remove {} items from {parent_title}, including {} watched.",
                preview.count, preview.watched_count
            ),
            None => format!(
                "This will remove {parent_title} from this watchlist. The affected item count is unavailable."
            ),
        };
        Self {
            action: format!(
                "/watchlists/{}/items/{}/remove-parent",
                item.watchlist_id, item.id
            ),
            title: format!("{}?", labels.parent),
            confirm_label: labels.parent,
            item_title: None,
            description,
            parent_id: Some(parent_id.to_owned()),
            fallback_error: PARENT_REMOVE_FAILED_MESSAGE,
            error: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemovalLabels {
    pub item: &'static str,
    pub parent: &'static str,
}

impl RemovalLabels {
    pub const fn for_media_type(media_type: MediaType) -> Self {
        match media_type {
            MediaType::Episode => Self {
                item: "Remove episode",
                parent: "Remove show",
            },
            MediaType::Comic => Self {
                item: "Remove issue",
                parent: "Remove volume",
            },
            MediaType::Movie
            | MediaType::Game
            | MediaType::Book
            | MediaType::Anime
            | MediaType::Manga => Self {
                item: "Remove item",
                parent: "Remove group",
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, sea_orm::FromQueryResult)]
pub struct ParentRemovalPreview {
    pub count: i64,
    pub watched_count: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemovalResult {
    pub removed_count: u64,
}

impl RemovalResult {
    pub const fn item_message() -> &'static str {
        "Removed item from watchlist."
    }

    pub fn parent_message(self) -> String {
        // v1 always uses plural "items", including 0 and 1.
        format!("Removed {} items from watchlist.", self.removed_count)
    }
}

impl Watchlists {
    /// Leaves watchlist timestamps and `custom_rank` gaps untouched to match v1's SQLite state.
    pub async fn remove_item(
        &self,
        watchlist_id: i64,
        item_id: i64,
    ) -> Result<RemovalResult, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let result = remove_item_in(&transaction, watchlist_id, item_id).await?;
        if result.removed_count > 0 {
            bump_revision(&transaction, watchlist_id).await?;
        }
        transaction.commit().await?;
        Ok(result)
    }

    /// Deletes by `(watchlist_id, parent_id)` with no `media_type` or `source` filter, matching v1.
    pub async fn remove_parent(
        &self,
        watchlist_id: i64,
        parent_id: &str,
    ) -> Result<RemovalResult, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let result = remove_parent_in(&transaction, watchlist_id, parent_id).await?;
        if result.removed_count > 0 {
            bump_revision(&transaction, watchlist_id).await?;
        }
        transaction.commit().await?;
        Ok(result)
    }

    pub async fn parent_removal_preview(
        &self,
        watchlist_id: i64,
        parent_id: &str,
    ) -> Result<Option<ParentRemovalPreview>, DbErr> {
        let watched_case =
            Expr::case(Expr::col(watchlist_items::Column::IsWatched).eq(true), 1).finally(0);
        let watched_count = Func::coalesce([Expr::from(Func::sum(watched_case)), Expr::val(0)]);
        watchlist_items::Entity::find()
            .select_only()
            .column_as(watchlist_items::Column::Id.count(), "count")
            .expr_as(watched_count, "watched_count")
            .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
            .filter(watchlist_items::Column::ParentId.eq(parent_id))
            .into_model()
            .one(&self.0)
            .await
    }
}

pub(crate) async fn remove_item_in<C: sea_orm::ConnectionTrait>(
    transaction: &C,
    watchlist_id: i64,
    item_id: i64,
) -> Result<RemovalResult, DbErr> {
    let deleted = watchlist_items::Entity::delete_many()
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::Id.eq(item_id))
        .exec(transaction)
        .await?;
    Ok(RemovalResult {
        removed_count: deleted.rows_affected,
    })
}

pub(crate) async fn remove_parent_in<C: sea_orm::ConnectionTrait>(
    transaction: &C,
    watchlist_id: i64,
    parent_id: &str,
) -> Result<RemovalResult, DbErr> {
    let deleted = watchlist_items::Entity::delete_many()
        .filter(watchlist_items::Column::WatchlistId.eq(watchlist_id))
        .filter(watchlist_items::Column::ParentId.eq(parent_id))
        .exec(transaction)
        .await?;
    Ok(RemovalResult {
        removed_count: deleted.rows_affected,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removal_labels_match_v1_media_types() {
        assert_eq!(
            RemovalLabels::for_media_type(MediaType::Episode),
            RemovalLabels {
                item: "Remove episode",
                parent: "Remove show",
            }
        );
        assert_eq!(
            RemovalLabels::for_media_type(MediaType::Comic),
            RemovalLabels {
                item: "Remove issue",
                parent: "Remove volume",
            }
        );
        for media_type in [
            MediaType::Movie,
            MediaType::Game,
            MediaType::Book,
            MediaType::Anime,
            MediaType::Manga,
        ] {
            assert_eq!(
                RemovalLabels::for_media_type(media_type),
                RemovalLabels {
                    item: "Remove item",
                    parent: "Remove group",
                }
            );
        }
    }

    #[test]
    fn removal_messages_preserve_v1_pluralization() {
        assert_eq!(
            RemovalResult::item_message(),
            "Removed item from watchlist."
        );
        assert_eq!(
            RemovalResult { removed_count: 0 }.parent_message(),
            "Removed 0 items from watchlist."
        );
        assert_eq!(
            RemovalResult { removed_count: 1 }.parent_message(),
            "Removed 1 items from watchlist."
        );
        assert_eq!(
            RemovalResult { removed_count: 3 }.parent_message(),
            "Removed 3 items from watchlist."
        );
    }
}
