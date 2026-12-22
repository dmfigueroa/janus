//! In-memory cache for Janus End reports, validated by SQLite's O(1) version counter.

use super::model::{BreakdownFilter, ConsumedEntry, WrappedOrigin};
use super::storage::{LoadedWrapped, current_local_year, load_wrapped_cache_version, load_wrapped_year};
use crate::features::watchlists::format::format_timestamp_date;
use chrono::FixedOffset;
use sea_orm::{DatabaseConnection, DbErr};
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
};

const MAX_CACHED_YEARS: usize = 16;

#[derive(Debug)]
pub struct CachedWrapped {
    pub loaded: LoadedWrapped,
    pub origin_label: String,
    pub hero_posters: Vec<(String, String)>,
    pub poster_urls: Vec<String>,
    pub search_keys: Vec<String>,
}

impl CachedWrapped {
    fn from_loaded(loaded: LoadedWrapped) -> Self {
        let origin_label = match &loaded.report.origin {
            WrappedOrigin::Live => "Live".into(),
            WrappedOrigin::Frozen { frozen_at } => format_timestamp_date(frozen_at)
                .map_or_else(|| "Frozen snapshot".into(), |date| format!("Frozen {date}")),
        };
        let poster_urls: Vec<String> = loaded.report.items.iter().map(ConsumedEntry::poster_url).collect();
        let hero_posters = loaded
            .report
            .items
            .iter()
            .zip(&poster_urls)
            .filter(|(_, url)| !url.is_empty())
            .take(4)
            .map(|(item, url)| (item.title.clone(), url.clone()))
            .collect();
        let search_keys = loaded
            .report
            .items
            .iter()
            .map(|entry| {
                format!("{}\0{}\0{}", entry.title, entry.parent_title.as_deref().unwrap_or(""), entry.watchlist_name)
                    .to_ascii_lowercase()
            })
            .collect();
        Self { loaded, origin_label, hero_posters, poster_urls, search_keys }
    }

    pub(crate) fn matching_item_indices(&self, filter: &BreakdownFilter) -> Vec<usize> {
        let query = filter.query.trim().to_ascii_lowercase();
        self.loaded
            .report
            .items
            .iter()
            .enumerate()
            .filter(|(index, entry)| {
                filter.medium.is_none_or(|medium| entry.media_type == medium)
                    && filter.month.is_none_or(|month| entry.occurred_month == month)
                    && (query.is_empty() || self.search_keys[*index].contains(&query))
            })
            .map(|(index, _)| index)
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    year: i32,
    offset_seconds: i32,
    current_year: i32,
}

#[derive(Default)]
struct CacheState {
    version: i64,
    entries: HashMap<CacheKey, Arc<CachedWrapped>>,
}

#[derive(Clone, Default)]
pub struct WrappedCache {
    state: Arc<RwLock<CacheState>>,
}

impl WrappedCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn load_year(
        &self,
        database: &DatabaseConnection,
        year: i32,
        offset: FixedOffset,
    ) -> Result<(i64, Arc<CachedWrapped>), DbErr> {
        let version = load_wrapped_cache_version(database).await?;
        let key = CacheKey { year, offset_seconds: offset.local_minus_utc(), current_year: current_local_year(offset) };
        if let Ok(state) = self.state.read()
            && state.version == version
            && let Some(cached) = state.entries.get(&key)
        {
            return Ok((version, Arc::clone(cached)));
        }
        let cached = Arc::new(CachedWrapped::from_loaded(load_wrapped_year(database, year, offset).await?));
        if let Ok(mut state) = self.state.write() {
            if state.version != version || state.entries.len() >= MAX_CACHED_YEARS {
                state.entries.clear();
                state.version = version;
            }
            state.entries.insert(key, Arc::clone(&cached));
        }
        Ok((version, cached))
    }

    pub fn warm_in_background(&self, database: DatabaseConnection, year: i32, offset: FixedOffset) {
        let cache = self.clone();
        tokio::spawn(async move {
            let _ = cache.load_year(&database, year, offset).await;
        });
    }
}
