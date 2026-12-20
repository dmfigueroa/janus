use super::{Invalidation, LiveFrame, Scope};
use futures::Stream;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, MutexGuard},
};
use tokio::sync::broadcast;

pub(crate) const RING_CAPACITY: usize = 256;

#[derive(Clone)]
pub(crate) struct InvalidationHub {
    inner: Arc<HubInner>,
}

struct HubInner {
    live: broadcast::Sender<Invalidation>,
    state: Mutex<HubState>,
}

struct HubState {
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
        let (live, _) = broadcast::channel(64);
        Self {
            inner: Arc::new(HubInner {
                live,
                state: Mutex::new(HubState {
                    published: 0,
                    recent: VecDeque::with_capacity(RING_CAPACITY),
                }),
            }),
        }
    }

    pub(crate) fn publish(&self, scopes: &[Scope]) -> Option<u64> {
        if scopes.is_empty() {
            return None;
        }
        let mut state = self.lock();
        state.published += 1;
        let id = state.published;
        let event = Invalidation {
            id,
            scopes: scopes.to_vec(),
        };
        state.recent.push_back(event.clone());
        if state.recent.len() > RING_CAPACITY {
            state.recent.pop_front();
        }
        let _ = self.inner.live.send(event);
        Some(id)
    }

    pub(crate) fn subscribe(
        &self,
        last_event_id: Option<u64>,
    ) -> impl Stream<Item = LiveFrame> + Send + use<> {
        let receiver = self.inner.live.subscribe();
        let state = self.lock();
        let (prelude, skip_through) = replay(&state.recent, state.published, last_event_id);
        drop(state);
        let cursor = Cursor {
            prelude: prelude.into_iter(),
            receiver,
            skip_through,
            hub: self.clone(),
        };
        futures::stream::unfold(cursor, |mut cursor| async move {
            loop {
                if let Some(frame) = cursor.prelude.next() {
                    return Some((frame, cursor));
                }
                match cursor.receiver.recv().await {
                    Ok(event) if event.id > cursor.skip_through => {
                        return Some((LiveFrame::Invalidate(event), cursor));
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        let id = cursor.hub.lock().published;
                        cursor.skip_through = id;
                        return Some((LiveFrame::Refresh { id }, cursor));
                    }
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        })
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
    if last == latest {
        return (Vec::new(), latest);
    }
    if last > latest
        || recent
            .front()
            .is_none_or(|oldest| oldest.id > last.saturating_add(1))
    {
        return (vec![LiveFrame::Refresh { id: latest }], latest);
    }
    let prelude: Vec<_> = recent
        .iter()
        .filter(|event| event.id > last)
        .cloned()
        .map(LiveFrame::Invalidate)
        .collect();
    let skip_through = prelude.iter().map(LiveFrame::id).max().unwrap_or(last);
    (prelude, skip_through)
}

#[cfg(test)]
mod tests {
    use super::{InvalidationHub, RING_CAPACITY};
    use crate::sync::{Invalidation, LiveFrame, Scope};
    use futures::StreamExt;

    #[test]
    fn publish_assigns_monotonic_ids_and_ignores_an_empty_scope_list() {
        let hub = InvalidationHub::new();
        assert_eq!(hub.publish(&[]), None);
        assert_eq!(hub.publish(&[Scope::Watchlists]), Some(1));
        assert_eq!(
            hub.publish(&[Scope::Watchlist { id: 4 }, Scope::WatchNow]),
            Some(2)
        );
    }

    #[tokio::test]
    async fn subscribe_without_a_last_event_id_receives_only_later_events() {
        let hub = InvalidationHub::new();
        hub.publish(&[Scope::Watchlists]);
        let mut stream = std::pin::pin!(hub.subscribe(None));
        let id = hub.publish(&[Scope::WatchNow]).unwrap();
        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Invalidate(Invalidation {
                id,
                scopes: vec![Scope::WatchNow]
            }))
        );
    }

    #[tokio::test]
    async fn subscribe_replays_ring_entries_after_the_last_event_id_then_live_events() {
        let hub = InvalidationHub::new();
        hub.publish(&[Scope::Watchlists]);
        hub.publish(&[Scope::Lineups]);
        hub.publish(&[Scope::WatchNow]);
        let mut stream = std::pin::pin!(hub.subscribe(Some(1)));
        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Invalidate(Invalidation {
                id: 2,
                scopes: vec![Scope::Lineups]
            }))
        );
        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Invalidate(Invalidation {
                id: 3,
                scopes: vec![Scope::WatchNow]
            }))
        );
        hub.publish(&[Scope::LineupCustom { id: 9 }]);
        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Invalidate(Invalidation {
                id: 4,
                scopes: vec![Scope::LineupCustom { id: 9 }]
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
                id: published as u64
            })
        );
        hub.publish(&[Scope::WatchNow]);
        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Invalidate(Invalidation {
                id: published as u64 + 1,
                scopes: vec![Scope::WatchNow]
            }))
        );
    }

    #[tokio::test]
    async fn subscribe_refreshes_when_the_cursor_is_ahead_of_this_process() {
        let hub = InvalidationHub::new();
        hub.publish(&[Scope::Watchlists]);
        hub.publish(&[Scope::Lineups]);
        let mut stream = std::pin::pin!(hub.subscribe(Some(40)));
        assert_eq!(stream.next().await, Some(LiveFrame::Refresh { id: 2 }));
        hub.publish(&[Scope::WatchNow]);
        assert_eq!(
            stream.next().await,
            Some(LiveFrame::Invalidate(Invalidation {
                id: 3,
                scopes: vec![Scope::WatchNow]
            }))
        );
    }
}
