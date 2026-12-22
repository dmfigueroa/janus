//! In-memory cache for Janus End reports, validated by SQLite's O(1) version counter.

use super::model::{BreakdownFilter, ConsumedEntry, WrappedOrigin};
use super::storage::{LoadedWrapped, current_local_year, load_wrapped_year, wrapped_cache_version};
use crate::features::watchlists::format::format_timestamp_date;
use chrono::FixedOffset;
use sea_orm::{DatabaseConnection, DbErr};
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
};

const MAX_ENTRIES: usize = 16;

#[derive(Debug)]
pub struct CachedWrapped {
    pub loaded: LoadedWrapped,
    pub origin_label: String,
    pub hero_posters: Vec<(String, String)>,
    pub poster_urls: Vec<String>,
    pub search_keys: Vec<String>,
}

impl CachedWrapped {
    fn new(loaded: LoadedWrapped) -> Self {
        let origin_label = match &loaded.report.origin {
            WrappedOrigin::Live => "Live".into(),
            WrappedOrigin::Frozen { frozen_at } => {
                format_timestamp_date(frozen_at).map_or_else(|| "Frozen snapshot".into(), |d| format!("Frozen {d}"))
            }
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
            .map(|e| {
                format!("{}\0{}\0{}", e.title, e.parent_title.as_deref().unwrap_or(""), e.watchlist_name)
                    .to_ascii_lowercase()
            })
            .collect();
        Self { loaded, origin_label, hero_posters, poster_urls, search_keys }
    }

    pub(crate) fn matching_indices(&self, filter: &BreakdownFilter) -> Vec<usize> {
        let q = filter.query.trim().to_ascii_lowercase();
        self.loaded
            .report
            .items
            .iter()
            .enumerate()
            .filter(|(i, e)| {
                filter.medium.is_none_or(|m| e.media_type == m)
                    && filter.month.is_none_or(|m| e.occurred_month == m)
                    && (q.is_empty() || self.search_keys[*i].contains(&q))
            })
            .map(|(i, _)| i)
            .collect()
    }
}

type CacheEntries = HashMap<(i32, i32, i32), Arc<CachedWrapped>>;

#[derive(Clone, Default)]
pub struct WrappedCache(Arc<RwLock<(i64, CacheEntries)>>);

impl WrappedCache {
    pub fn new() -> Self {
        Self::default()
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
            && state.0 == version
            && let Some(cached) = state.1.get(&key)
        {
            return Ok((version, Arc::clone(cached)));
        }
        let cached = Arc::new(CachedWrapped::new(load_wrapped_year(db, year, offset).await?));
        if let Ok(mut state) = self.0.write() {
            if state.0 != version || state.1.len() >= MAX_ENTRIES {
                state.1.clear();
                state.0 = version;
            }
            state.1.insert(key, Arc::clone(&cached));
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
