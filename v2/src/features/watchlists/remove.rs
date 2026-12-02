use super::{MediaType, WatchlistItem, Watchlists, storage};
use sea_orm::{ConnectionTrait, DbErr};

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
            action: format!(
                "/v2/watchlists/{}/items/{}/remove",
                item.watchlist_id, item.id
            ),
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
                "/v2/watchlists/{}/items/{}/remove-parent",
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParentRemovalPreview {
    pub count: u64,
    pub watched_count: u64,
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
    /// Removes one item from an explicit watchlist without modifying watchlist timestamps or ranks.
    ///
    /// # Errors
    /// Returns database failures, including lock contention.
    pub async fn remove_item(
        &self,
        watchlist_id: i64,
        item_id: i64,
    ) -> Result<RemovalResult, DbErr> {
        let deleted = self
            .0
            .query_all_raw(storage::statement(
                "DELETE FROM watchlist_items WHERE watchlist_id=? AND id=? RETURNING id",
                vec![watchlist_id.into(), item_id.into()],
            ))
            .await?;
        Ok(RemovalResult {
            removed_count: deleted.len() as u64,
        })
    }

    /// Removes every item matching `parent_id` inside one watchlist without touching other lists.
    ///
    /// # Errors
    /// Returns database failures, including lock contention.
    pub async fn remove_parent(
        &self,
        watchlist_id: i64,
        parent_id: &str,
    ) -> Result<RemovalResult, DbErr> {
        let deleted = self
            .0
            .query_all_raw(storage::statement(
                "DELETE FROM watchlist_items WHERE watchlist_id=? AND parent_id=? RETURNING id",
                vec![watchlist_id.into(), parent_id.into()],
            ))
            .await?;
        Ok(RemovalResult {
            removed_count: deleted.len() as u64,
        })
    }

    /// Counts items and watched items that belong to `parent_id` inside one watchlist.
    ///
    /// # Errors
    /// Returns database failures.
    pub async fn parent_removal_preview(
        &self,
        watchlist_id: i64,
        parent_id: &str,
    ) -> Result<ParentRemovalPreview, DbErr> {
        let row = self
            .0
            .query_one_raw(storage::statement(
                "SELECT COUNT(*) AS count, \
                 COALESCE(SUM(CASE WHEN is_watched = 1 THEN 1 ELSE 0 END), 0) AS watched_count \
                 FROM watchlist_items WHERE watchlist_id=? AND parent_id=?",
                vec![watchlist_id.into(), parent_id.into()],
            ))
            .await?;
        let Some(row) = row else {
            return Ok(ParentRemovalPreview {
                count: 0,
                watched_count: 0,
            });
        };
        let count = row.try_get::<i64>("", "count")?;
        let watched_count = row.try_get::<i64>("", "watched_count")?;
        Ok(ParentRemovalPreview {
            count: u64::try_from(count).unwrap_or(0),
            watched_count: u64::try_from(watched_count).unwrap_or(0),
        })
    }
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
