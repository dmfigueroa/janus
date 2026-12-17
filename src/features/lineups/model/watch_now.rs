use super::LineupReference;
use crate::features::watchlists::WatchlistSummary;

pub const PREVIEW_LIMIT: usize = 6;

#[derive(Clone, Debug, PartialEq)]
pub struct WatchNowLineup {
    pub reference: LineupReference,
    pub name: String,
    pub eligible_count: usize,
    pub first_eligible: Vec<WatchlistSummary>,
}
