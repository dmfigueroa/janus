#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct EventId(u64);

impl EventId {
    pub(crate) fn get(self) -> u64 {
        self.0
    }

    pub(crate) fn new(value: u64) -> Self {
        Self(value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Scope {
    Watchlists,
    Watchlist(i64),
    Lineups,
    LineupCustom(i64),
    WatchNow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Invalidation {
    pub(crate) id: EventId,
    pub(crate) scopes: Vec<Scope>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LiveFrame {
    Invalidate(Invalidation),
    Refresh { id: EventId },
}

impl LiveFrame {
    pub(crate) fn id(&self) -> EventId {
        match self {
            Self::Invalidate(event) => event.id,
            Self::Refresh { id } => *id,
        }
    }
}
