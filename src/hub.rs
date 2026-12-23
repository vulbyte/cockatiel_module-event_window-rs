use std::sync::Arc;

use cockatiel_client::proto::EventUpdate;
use serde_json::Value;
use tokio::sync::{broadcast, Mutex};

use crate::config::EventWindowConfig;
use crate::events::{ApplyOutcome, EventStore};
use crate::model;

/// Current wall-clock epoch milliseconds.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Shared state between the engine read loop and the browser WebSocket server.
pub struct Hub {
    store: Mutex<EventStore>,
    config: std::sync::Mutex<EventWindowConfig>,
    tx: broadcast::Sender<String>,
}

impl Hub {
    pub fn new(config: EventWindowConfig) -> Arc<Self> {
        let (tx, _) = broadcast::channel(256);
        Arc::new(Self {
            store: Mutex::new(EventStore::new()),
            config: std::sync::Mutex::new(config),
            tx,
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<String> {
        self.tx.subscribe()
    }

    pub fn broadcast_frame(&self, frame: Value) {
        if let Ok(text) = serde_json::to_string(&frame) {
            let _ = self.tx.send(text);
        }
    }

    pub fn config(&self) -> EventWindowConfig {
        self.config.lock().unwrap().clone()
    }

    pub fn hello_frame(&self) -> Value {
        let cfg = self.config();
        model::hello_frame(&cfg)
    }

    /// Update the web-chat-linked display settings and broadcast a fresh hello
    /// so already-connected overlays switch theme/mode/font scale live.
    pub fn sync_web_chat_theme(&self) -> bool {
        let changed = {
            let mut cfg = self.config.lock().unwrap();
            cfg.sync_from_web_chat()
        };
        if changed {
            let cfg = self.config();
            self.broadcast_frame(model::hello_frame(&cfg));
        }
        changed
    }

    /// Ordered visible-events snapshot for a newly connected browser.
    pub async fn snapshot_frame(&self) -> Value {
        let now = now_ms();
        let cfg = self.config();
        let events = {
            let mut store = self.store.lock().await;
            store.prune_stale(now, cfg.event_stale_secs);
            store.ordered(
                now,
                cfg.event_stale_secs,
                cfg.max_events as usize,
            )
        };
        let values = events
            .into_iter()
            .map(|stored| model::event_json(&stored.update, stored.received_at_ms))
            .collect();
        model::events_frame(values)
    }

    /// Apply one engine-relayed update, broadcasting the live frame when it
    /// changes state. Returns the frame that was broadcast, if any.
    pub async fn apply_update(&self, update: EventUpdate, received_at_ms: i64) -> Option<Value> {
        let outcome = {
            let mut store = self.store.lock().await;
            store.apply_update(update, received_at_ms)
        };
        let frame = match outcome {
            ApplyOutcome::Updated {
                update,
                received_at_ms,
            } => Some(model::event_frame(model::event_json(
                &update,
                received_at_ms,
            ))),
            ApplyOutcome::Removed { source, event_id } => {
                Some(model::event_remove_frame(&source, &event_id))
            }
            ApplyOutcome::Stale | ApplyOutcome::Ignored => None,
        };
        if let Some(f) = &frame {
            self.broadcast_frame(f.clone());
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockatiel_client::proto::EventState;

    fn update(id: &str, revision: u32, state: EventState) -> EventUpdate {
        EventUpdate {
            event_id: id.to_string(),
            source: "events".to_string(),
            source_instance_uuid7: "inst-1".to_string(),
            revision,
            state: state as i32,
            priority: 5,
            title: "T".to_string(),
            markdown: "m".to_string(),
            blocks_json: "[]".to_string(),
            schema_version: 1,
            removed: false,
        }
    }

    #[tokio::test]
    async fn update_and_removal_broadcast_live_frames() {
        let hub = Hub::new(EventWindowConfig::default());
        let mut rx = hub.subscribe();

        let frame = hub
            .apply_update(update("e1", 1, EventState::Active), 1000)
            .await
            .expect("event frame");
        assert_eq!(frame["type"], "event");
        assert_eq!(frame["event"]["state"], "active");
        let live: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(live["type"], "event");

        // Stale revision is ignored: no frame and no broadcast.
        assert!(hub
            .apply_update(update("e1", 0, EventState::Active), 2000)
            .await
            .is_none());

        let mut removal = update("e1", 2, EventState::Cancelled);
        removal.removed = true;
        let frame = hub
            .apply_update(removal, 3000)
            .await
            .expect("remove frame");
        assert_eq!(frame["type"], "event_remove");
        assert_eq!(frame["source"], "events");
        assert_eq!(frame["event_id"], "e1");
        let live: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
        assert_eq!(live["type"], "event_remove");
    }

    #[tokio::test]
    async fn snapshot_is_ordered_and_excludes_stale() {
        let hub = Hub::new(EventWindowConfig::default());
        let now = now_ms();
        let mut low = update("low", 1, EventState::Active);
        low.priority = 1;
        let mut high = update("high", 1, EventState::Active);
        high.priority = 10;
        hub.apply_update(low, now).await;
        hub.apply_update(high, now).await;
        // A stale entry way in the past is filtered from snapshot.
        hub.apply_update(update("old", 1, EventState::Active), 0).await;
        let snap = hub.snapshot_frame().await;
        assert_eq!(snap["type"], "events");
        let events = snap["events"].as_array().unwrap();
        let ids: Vec<&str> = events
            .iter()
            .map(|e| e["event_id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["high", "low"]);
    }
}
