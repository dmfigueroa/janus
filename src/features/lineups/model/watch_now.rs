use super::LineupReference;
use crate::features::watchlists::WatchlistSummary;

#[derive(Clone, Debug, PartialEq)]
pub struct WatchNowLineup {
    pub reference: LineupReference,
    pub name: String,
    pub eligible_count: usize,
    pub first_eligible: Vec<WatchlistSummary>,
}
