//! SeaORM models for the four application tables.
//!
//! These types own column names for typed row decoding. Feature code still issues
//! parameterized SQL for windows, CTEs, bulk updates, and upserts.

mod lineup_watchlists;
mod lineups;
mod watchlist_items;
mod watchlists;

pub use lineup_watchlists::Model as LineupWatchlist;
pub use lineups::Model as Lineup;
pub use watchlist_items::Model as WatchlistItem;
pub use watchlists::Model as Watchlist;
