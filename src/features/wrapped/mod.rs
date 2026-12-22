//! Year-in-review personal informatics backed by an append-only consumption event log.

pub mod cache;
pub mod events;
pub mod model;
pub mod project;
pub mod storage;
pub mod web;

pub use crate::database::entities::consumption_event_type::ConsumptionEventType;
pub use cache::WrappedCache;
pub use events::{EventTimestamp, canonical_work_key};
pub use model::*;
pub use project::{available_years, project_year};
pub use storage::{
    LoadedWrapped, current_local_year, current_seasonal_review_year, freeze_wrapped_year, load_all_events,
    load_available_years, load_wrapped_cache_version, load_wrapped_year, local_timezone_offset, seasonal_review_year,
};
