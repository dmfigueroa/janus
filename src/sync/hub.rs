use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard},
};

use futures::Stream;
use tokio::sync::broadcast;

pub(crate) const RING_CAPACITY: usize = 256;
const LIVE_CAPACITY: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct EventId(u64);

impl EventId {
    pub(crate) fn get(self) -> u64 {
        self.0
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
    fn id(&self) -> EventId {
        match self {
            Self::Invalidate(event) => event.id,
            Self::Refresh { id } => *id,
        }
    }
}

#[derive(Clone)]
pub(crate) struct InvalidationHub {
    inner: Arc<HubInner>,
}

struct HubInner {
    live: broadcast::Sender<Invalidation>,
    state: Mutex<HubState>,
}

struct HubState {
    next: u64,
    published: u64,
    recent: VecDeque<Invalidation>,
}

struct Cursor {
    prelude: std::vec::IntoIter<LiveFrame>,
    receiver: broadcast::Receiver<Invalidation>,
    skip_through: u64,
    hub: InvalidationHub,
}

impl InvalidationHub {
    pub(crate) fn new() -> Self {
        let (live, _) = broadcast::channel(LIVE_CAPACITY);
        Self {
            inner: Arc::new(HubInner {
                live,
                state: Mutex::new(HubState {
                    next: 1,
                    published: 0,
                    recent: VecDeque::with_capacity(RING_CAPACITY),
                }),
            }),
        }
    }

    pub(crate) fn publish(&self, scopes: &[Scope]) -> Option<EventId> {
        if scopes.is_empty() {
            return None;
        }
        let mut state = self.lock();
        let id = EventId(state.next);
        state.next += 1;
        let event = Invalidation {
            id,
            scopes: scopes.to_vec(),
        };
        state.recent.push_back(event.clone());
        while state.recent.len() > RING_CAPACITY {
            state.recent.pop_front();
        }
        state.published = id.get();
        drop(state);
        let _ = self.inner.live.send(event);
        Some(id)
    }

    pub(crate) fn subscribe(
        &self,
        last_event_id: Option<u64>,
    ) -> impl Stream<Item = LiveFrame> + Send + use<> {
        let cursor = self.open(last_event_id);
        futures::stream::unfold(cursor, |mut cursor| async move {
            loop {
                if let Some(frame) = cursor.prelude.next() {
                    return Some((frame, cursor));
                }
                match cursor.receiver.recv().await {
                    Ok(event) if event.id.get() > cursor.skip_through => {
                        return Some((LiveFrame::Invalidate(event), cursor));
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        let id = cursor.hub.latest();
                        cursor.skip_through = id.get();
                        return Some((LiveFrame::Refresh { id }, cursor));
                    }
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        })
    }

    fn open(&self, last_event_id: Option<u64>) -> Cursor {
        let receiver = self.inner.live.subscribe();
        let state = self.lock();
        let (prelude, skip_through) = replay(&state.recent, state.published, last_event_id);
        drop(state);
        Cursor {
            prelude: prelude.into_iter(),
            receiver,
            skip_through,
            hub: self.clone(),
        }
    }

    fn latest(&self) -> EventId {
        EventId(self.lock().published)
    }

    fn lock(&self) -> MutexGuard<'_, HubState> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }
}

fn replay(
    recent: &VecDeque<Invalidation>,
    latest: u64,
    last_event_id: Option<u64>,
) -> (Vec<LiveFrame>, u64) {
    let Some(last) = last_event_id else {
        return (Vec::new(), 0);
    };
    // Ids restart with the process, so a cursor above the tip is a gap.
    if last > latest {
        return (
            vec![LiveFrame::Refresh {
                id: EventId(latest),
            }],
            latest,
        );
    }
    if last == latest {
        return (Vec::new(), latest);
    }
    let missed = last.saturating_add(1);
    let gap = recent.front().is_none_or(|oldest| oldest.id.get() > missed);
    if gap {
        return (
            vec![LiveFrame::Refresh {
                id: EventId(latest),
            }],
            latest,
        );
    }
    let prelude = recent
        .iter()
        .filter(|event| event.id.get() > last)
        .cloned()
        .map(LiveFrame::Invalidate)
        .collect::<Vec<_>>();
    let skip_through = prelude
        .iter()
        .map(LiveFrame::id)
        .map(EventId::get)
        .max()
        .unwrap_or(last);
    (prelude, skip_through)
}

#[cfg(test)]
mod tests {
    use super::{EventId, InvalidationHub, LiveFrame, RING_CAPACITY, Scope};
    use futures::StreamExt;

    fn watch_now() -> Scope {
        Scope::WatchNow
    }

    #[test]
    fn publish_assigns_monotonic_ids_and_ignores_an_empty_scope_list() {
        let hub = InvalidationHub::new();
        assert_eq!(hub.publish(&[]), None);
        assert_eq!(hub.publish(&[Scope::Watchlists]).unwrap().get(), 1);
        assert_eq!(
            hub.publish(&[Scope::Watchlist(4), watch_now()])
                .unwrap()
                .get(),
            2
        );
    }

    #[tokio::test]
    async fn subscribe_without_a_last_event_id_receives_only_later_events() {
        let hub = InvalidationHub::new();
        hub.publish(&[Scope::Watchlists]);
        let mut stream = std::pin::pin!(hub.subscribe(None));
        let id = hub.publish(&[watch_now()]).unwrap();

        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Invalidate(super::Invalidation {
                id,
                scopes: vec![watch_now()],
            }))
        );
    }

    #[tokio::test]
    async fn subscribe_replays_ring_entries_after_the_last_event_id_then_live_events() {
        let hub = InvalidationHub::new();
        hub.publish(&[Scope::Watchlists]);
        hub.publish(&[Scope::Lineups]);
        hub.publish(&[watch_now()]);
        let mut stream = std::pin::pin!(hub.subscribe(Some(1)));

        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Invalidate(super::Invalidation {
                id: EventId(2),
                scopes: vec![Scope::Lineups],
            }))
        );
        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Invalidate(super::Invalidation {
                id: EventId(3),
                scopes: vec![watch_now()],
            }))
        );

        hub.publish(&[Scope::LineupCustom(9)]);
        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Invalidate(super::Invalidation {
                id: EventId(4),
                scopes: vec![Scope::LineupCustom(9)],
            }))
        );
    }

    #[tokio::test]
    async fn subscribe_emits_one_refresh_when_the_last_event_id_falls_behind_the_ring() {
        let hub = InvalidationHub::new();
        let published = RING_CAPACITY + 10;
        for _ in 0..published {
            hub.publish(&[Scope::Watchlists]);
        }
        let mut stream = std::pin::pin!(hub.subscribe(Some(1)));

        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Refresh {
                id: EventId(published as u64),
            })
        );

        hub.publish(&[watch_now()]);
        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Invalidate(super::Invalidation {
                id: EventId(published as u64 + 1),
                scopes: vec![watch_now()],
            }))
        );
    }

    #[tokio::test]
    async fn subscribe_refreshes_when_the_cursor_is_ahead_of_this_process() {
        let hub = InvalidationHub::new();
        hub.publish(&[Scope::Watchlists]);
        hub.publish(&[Scope::Lineups]);
        let mut stream = std::pin::pin!(hub.subscribe(Some(40)));

        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Refresh { id: EventId(2) })
        );

        hub.publish(&[watch_now()]);
        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Invalidate(super::Invalidation {
                id: EventId(3),
                scopes: vec![watch_now()],
            }))
        );
    }
}
