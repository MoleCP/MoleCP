//! Event delivery to the UI with throttling: `Status`, `Log` and `Progress` events are coalesced per key and sent at
//! most every 100 ms (≤ 10/s, `.ai/rules/25-rust.md` → Tauri rules); everything else goes out at once.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::events::{Event, EventSink};
use crate::process::{lock, spawn_thread};

const INTERVAL: Duration = Duration::from_millis(100);

#[derive(Default)]
struct Pending {
    events: Vec<(String, Event)>,
    flushing: bool,
}

/// Sends engine events to the sink. Cheap to clone.
#[derive(Clone)]
pub(crate) struct EventHub {
    sink: Arc<dyn EventSink>,
    pending: Arc<Mutex<Pending>>,
}

impl std::fmt::Debug for EventHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventHub").finish_non_exhaustive()
    }
}

fn throttle_key(event: &Event) -> Option<String> {
    match event {
        Event::Status { server } => Some(format!("s\u{1f}{server}")),
        Event::Log { server, channel } => Some(format!("l\u{1f}{server}\u{1f}{channel}")),
        Event::Progress { id, .. } => Some(format!("p\u{1f}{id}")),
        _ => None,
    }
}

impl EventHub {
    pub fn new(sink: Arc<dyn EventSink>) -> Self {
        Self {
            sink,
            pending: Arc::new(Mutex::new(Pending::default())),
        }
    }

    /// Never call while an engine lock is held (the sink may ask the engine for a snapshot).
    pub fn emit(&self, event: Event) {
        let Some(key) = throttle_key(&event) else {
            self.sink.emit(event);
            return;
        };
        let start = {
            let mut pending = lock(&self.pending);
            match pending.events.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = event,
                None => pending.events.push((key, event)),
            }
            !std::mem::replace(&mut pending.flushing, true)
        };
        if start {
            let hub = self.clone();
            spawn_thread("molecp-events", move || {
                loop {
                    std::thread::sleep(INTERVAL);
                    let events = {
                        let mut pending = lock(&hub.pending);
                        if pending.events.is_empty() {
                            pending.flushing = false;
                            return;
                        }
                        std::mem::take(&mut pending.events)
                    };
                    for (_, event) in events {
                        hub.sink.emit(event);
                    }
                }
            });
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Collect(Mutex<Vec<Event>>);
    impl EventSink for Collect {
        fn emit(&self, event: Event) {
            lock(&self.0).push(event);
        }
    }

    #[test]
    fn coalesces_status_events() {
        let sink = Arc::new(Collect::default());
        let hub = EventHub::new(sink.clone());
        for _ in 0..50 {
            hub.emit(Event::Status { server: "a".into() });
        }
        hub.emit(Event::StateChanged);
        assert_eq!(lock(&sink.0).len(), 1, "StateChanged goes out at once");
        std::thread::sleep(Duration::from_millis(350));
        let events = lock(&sink.0);
        assert_eq!(events.iter().filter(|e| matches!(e, Event::Status { .. })).count(), 1);
    }
}
