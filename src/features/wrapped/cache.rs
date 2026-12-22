//! In-memory read-model cache for Janus End reports, validated by SQLite's O(1) version counter.

use super::model::{ConsumedEntry, WrappedOrigin};
use super::storage::{LoadedWrapped, current_local_year, load_wrapped_year, wrapped_cache_version};
use crate::features::watchlists::format::format_timestamp_date;
use chrono::FixedOffset;
use sea_orm::{DatabaseConnection, DbErr};
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
};

const MAX_CACHED_REPORTS: usize = 16;

#[derive(Debug)]
pub struct CachedWrapped {
    pub loaded: LoadedWrapped,
    pub origin_label: String,
    pub hero_posters: Vec<(String, String)>,
    pub item_search_index: Vec<String>,
    pub item_poster_urls: Vec<String>,
    pub completed_watchlist_search: Vec<String>,
    pub completed_show_search: Vec<String>,
}

impl CachedWrapped {
    fn from_loaded(loaded: LoadedWrapped) -> Self {
        let origin_label = match &loaded.report.origin {
            WrappedOrigin::Live => "Live".into(),
            WrappedOrigin::Frozen { frozen_at } => {
                format_timestamp_date(frozen_at).map_or_else(|| "Frozen snapshot".into(), |d| format!("Frozen {d}"))
            }
        };
        let item_poster_urls: Vec<String> = loaded.report.items.iter().map(ConsumedEntry::poster_url).collect();
        let hero_posters: Vec<(String, String)> = loaded
            .report
            .items
            .iter()
            .zip(item_poster_urls.iter())
            .filter(|(_, url)| !url.is_empty())
            .take(4)
            .map(|(item, url)| (item.title.clone(), url.clone()))
            .collect();
        let item_search_index: Vec<String> = loaded
            .report
            .items
            .iter()
            .map(|entry| {
                let mut haystack = String::with_capacity(
                    entry.title.len()
                        + entry.parent_title.as_deref().map_or(0, str::len)
                        + entry.watchlist_name.len()
                        + 2,
                );
                haystack.push_str(&entry.title.to_ascii_lowercase());
                if let Some(parent) = entry.parent_title.as_deref() {
                    haystack.push('\0');
                    haystack.push_str(&parent.to_ascii_lowercase());
                }
                haystack.push('\0');
                haystack.push_str(&entry.watchlist_name.to_ascii_lowercase());
                haystack
            })
            .collect();
        let completed_watchlist_search: Vec<String> =
            loaded.report.completed_watchlists.iter().map(|entry| entry.watchlist_name.to_ascii_lowercase()).collect();
        let completed_show_search: Vec<String> =
            loaded.report.completed_shows.iter().map(|entry| entry.parent_title.to_ascii_lowercase()).collect();

        Self {
            loaded,
            origin_label,
            hero_posters,
            item_search_index,
            item_poster_urls,
            completed_watchlist_search,
            completed_show_search,
        }
    }
}

#[derive(Default)]
struct CacheState {
    version: i64,
    entries: HashMap<(i32, i32, i32), Arc<CachedWrapped>>,
}

#[derive(Clone, Default)]
pub struct WrappedCache(Arc<RwLock<CacheState>>);

impl WrappedCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn cache_version(&self, db: &DatabaseConnection) -> Result<i64, DbErr> {
        wrapped_cache_version(db).await
    }

    pub async fn load_year(
        &self,
        db: &DatabaseConnection,
        year: i32,
        offset: FixedOffset,
    ) -> Result<(i64, Arc<CachedWrapped>), DbErr> {
        let version = wrapped_cache_version(db).await?;
        let key = (year, offset.local_minus_utc(), current_local_year(offset));
        if let Ok(state) = self.0.read()
            && state.version == version
            && let Some(cached) = state.entries.get(&key)
        {
            return Ok((version, Arc::clone(cached)));
        }

        let loaded = load_wrapped_year(db, year, offset).await?;
        let cached = Arc::new(CachedWrapped::from_loaded(loaded));
        if let Ok(mut state) = self.0.write() {
            if state.version != version {
                state.entries.clear();
                state.version = version;
            } else if state.entries.len() >= MAX_CACHED_REPORTS {
                state.entries.clear();
            }
            state.entries.insert(key, Arc::clone(&cached));
        }
        Ok((version, cached))
    }

    pub fn warm_in_background(&self, db: DatabaseConnection, year: i32, offset: FixedOffset) {
        let cache = self.clone();
        tokio::spawn(async move {
            let _ = cache.load_year(&db, year, offset).await;
        });
    }
}
