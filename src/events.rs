//! In-memory event map for the event-window bridge.
//!
//! Events are keyed by `(source, event_id)` for display/removal, with engine
//! `source_instance_uuid7` identity semantics: stale revisions from the same
//! instance are ignored, while a new instance replaces the stored event.

use std::collections::HashMap;

use cockatiel_client::proto::{EventState, EventUpdate};

/// Epoch milliseconds for a received `EventUpdate`, stored for staleness.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredEvent {
    pub update: EventUpdate,
    pub received_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ApplyOutcome {
    /// Stored/replaced update (stamped `source`/instance from the engine).
    Updated {
        update: EventUpdate,
        received_at_ms: i64,
    },
    /// Removal for `(source, event_id)`.
    Removed { source: String, event_id: String },
    /// Older revision from the same instance; ignored.
    Stale,
    /// Invalid/unsupported update; ignored.
    Ignored,
}

/// Map a proto `EventState` integer to its JSON string. Unknown/unspecified
/// states map to `"error"` defensively (the engine rejects them upstream).
pub fn event_state_str(state: i32) -> &'static str {
    match EventState::try_from(state) {
        Ok(EventState::Active) => "active",
        Ok(EventState::Paused) => "paused",
        Ok(EventState::Closed) => "closed",
        Ok(EventState::Resolved) => "resolved",
        Ok(EventState::Cancelled) => "cancelled",
        Ok(EventState::Expired) => "expired",
        Ok(EventState::Error) => "error",
        _ => "error",
    }
}

/// Whether a stored event has gone too long without an update.
pub fn is_stale(received_at_ms: i64, now_ms: i64, stale_secs: u32) -> bool {
    now_ms.saturating_sub(received_at_ms) > (stale_secs as i64).saturating_mul(1000)
}

pub fn key(source: &str, event_id: &str) -> (String, String) {
    (source.to_string(), event_id.to_string())
}

#[derive(Debug, Default)]
pub struct EventStore {
    events: HashMap<(String, String), StoredEvent>,
}

impl EventStore {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    #[cfg(test)]
    pub fn get(&self, source: &str, event_id: &str) -> Option<&StoredEvent> {
        self.events.get(&key(source, event_id))
    }

    /// Apply one engine-relayed update. Identity is `(source, event_id)`;
    /// engine-stamped `source_instance_uuid7` changes replace regardless of
    /// revision; same-instance strictly-older revisions are stale.
    pub fn apply_update(&mut self, update: EventUpdate, received_at_ms: i64) -> ApplyOutcome {
        if update.event_id.trim().is_empty() {
            return ApplyOutcome::Ignored;
        }
        match EventState::try_from(update.state) {
            Ok(EventState::Unspecified) | Err(_) => return ApplyOutcome::Ignored,
            Ok(_) => (),
        }
        let k = key(&update.source, &update.event_id);
        if update.removed {
            self.events.remove(&k);
            return ApplyOutcome::Removed {
                source: update.source,
                event_id: update.event_id,
            };
        }
        if let Some(existing) = self.events.get(&k) {
            if existing.update.source_instance_uuid7 == update.source_instance_uuid7
                && update.revision < existing.update.revision
            {
                return ApplyOutcome::Stale;
            }
        }
        self.events.insert(
            k,
            StoredEvent {
                update: update.clone(),
                received_at_ms,
            },
        );
        ApplyOutcome::Updated {
            update,
            received_at_ms,
        }
    }

    /// Remove events that have not been updated within `stale_secs`.
    pub fn prune_stale(&mut self, now_ms: i64, stale_secs: u32) -> Vec<(String, String)> {
        let mut removed: Vec<(String, String)> = self
            .events
            .iter()
            .filter(|(_, stored)| is_stale(stored.received_at_ms, now_ms, stale_secs))
            .map(|(k, _)| k.clone())
            .collect();
        removed.sort();
        for k in &removed {
            self.events.remove(k);
        }
        removed
    }

    /// Visible events ordered by priority descending, then received time
    /// descending (ties broken deterministically by source + event id), capped
    /// at `max_events`.
    pub fn ordered(
        &self,
        now_ms: i64,
        stale_secs: u32,
        max_events: usize,
    ) -> Vec<StoredEvent> {
        let mut list: Vec<StoredEvent> = self
            .events
            .values()
            .filter(|stored| !is_stale(stored.received_at_ms, now_ms, stale_secs))
            .cloned()
            .collect();
        list.sort_by(|a, b| {
            b.update
                .priority
                .cmp(&a.update.priority)
                .then_with(|| b.received_at_ms.cmp(&a.received_at_ms))
                .then_with(|| a.update.source.cmp(&b.update.source))
                .then_with(|| a.update.event_id.cmp(&b.update.event_id))
        });
        list.truncate(max_events.max(1));
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(id: &str, revision: u32, state: EventState) -> EventUpdate {
        EventUpdate {
            event_id: id.to_string(),
            source: "events".to_string(),
            source_instance_uuid7: "inst-1".to_string(),
            revision,
            state: state as i32,
            priority: 5,
            title: "Title".to_string(),
            markdown: "body".to_string(),
            blocks_json: "[]".to_string(),
            schema_version: 1,
            removed: false,
        }
    }

    #[test]
    fn state_string_mapping_covers_all_states_and_fallbacks() {
        assert_eq!(event_state_str(EventState::Active as i32), "active");
        assert_eq!(event_state_str(EventState::Paused as i32), "paused");
        assert_eq!(event_state_str(EventState::Closed as i32), "closed");
        assert_eq!(event_state_str(EventState::Resolved as i32), "resolved");
        assert_eq!(event_state_str(EventState::Cancelled as i32), "cancelled");
        assert_eq!(event_state_str(EventState::Expired as i32), "expired");
        assert_eq!(event_state_str(EventState::Error as i32), "error");
        assert_eq!(event_state_str(EventState::Unspecified as i32), "error");
        assert_eq!(event_state_str(99), "error");
    }

    #[test]
    fn update_inserts_and_replaces_with_stamped_fields() {
        let mut store = EventStore::new();
        let res = store.apply_update(update("e1", 1, EventState::Active), 1000);
        assert!(matches!(res, ApplyOutcome::Updated { .. }));
        assert_eq!(store.len(), 1);
        let stored = store.get("events", "e1").unwrap();
        assert_eq!(stored.received_at_ms, 1000);

        let mut next = update("e1", 2, EventState::Paused);
        next.priority = 10;
        let res = store.apply_update(next, 2000);
        assert!(matches!(res, ApplyOutcome::Updated { .. }));
        let stored = store.get("events", "e1").unwrap();
        assert_eq!(stored.update.revision, 2);
        assert_eq!(stored.update.state, EventState::Paused as i32);
        assert_eq!(stored.received_at_ms, 2000);
    }

    #[test]
    fn stale_revision_same_instance_ignored_but_new_instance_replaces() {
        let mut store = EventStore::new();
        store.apply_update(update("e1", 5, EventState::Active), 1000);
        assert_eq!(
            store.apply_update(update("e1", 4, EventState::Active), 2000),
            ApplyOutcome::Stale
        );
        assert_eq!(store.get("events", "e1").unwrap().received_at_ms, 1000);

        // Same revision is accepted (only strictly older is stale).
        assert!(matches!(
            store.apply_update(update("e1", 5, EventState::Paused), 2000),
            ApplyOutcome::Updated { .. }
        ));

        // A new instance replaces regardless of revision.
        let mut newer = update("e1", 1, EventState::Closed);
        newer.source_instance_uuid7 = "inst-2".to_string();
        assert!(matches!(
            store.apply_update(newer, 3000),
            ApplyOutcome::Updated { .. }
        ));
        let stored = store.get("events", "e1").unwrap();
        assert_eq!(stored.update.source_instance_uuid7, "inst-2");
        assert_eq!(stored.update.revision, 1);
        assert_eq!(stored.received_at_ms, 3000);
    }

    #[test]
    fn removal_deletes_by_source_and_event_id() {
        let mut store = EventStore::new();
        store.apply_update(update("e1", 1, EventState::Active), 1000);
        let mut other = update("e1", 1, EventState::Active);
        other.source = "other".to_string();
        store.apply_update(other, 1000);
        assert_eq!(store.len(), 2);

        let mut removal = update("e1", 2, EventState::Cancelled);
        removal.removed = true;
        let res = store.apply_update(removal, 2000);
        assert_eq!(
            res,
            ApplyOutcome::Removed {
                source: "events".to_string(),
                event_id: "e1".to_string()
            }
        );
        assert_eq!(store.len(), 1);
        assert!(store.get("events", "e1").is_none());
        assert!(store.get("other", "e1").is_some());
    }

    #[test]
    fn invalid_updates_are_ignored() {
        let mut store = EventStore::new();
        let mut empty = update("", 1, EventState::Active);
        empty.event_id = "   ".to_string();
        assert_eq!(store.apply_update(empty, 1000), ApplyOutcome::Ignored);

        let mut bad_state = update("e1", 1, EventState::Active);
        bad_state.state = 0;
        assert_eq!(store.apply_update(bad_state, 1000), ApplyOutcome::Ignored);
        assert!(store.is_empty());
    }

    #[test]
    fn ordered_filters_stale_sorts_priority_time_and_caps() {
        let mut store = EventStore::new();
        let mut low = update("low", 1, EventState::Active);
        low.priority = 1;
        let mut high = update("high", 1, EventState::Active);
        high.priority = 9;
        let mut high_newer = update("high2", 1, EventState::Active);
        high_newer.priority = 9;
        let mut old = update("old", 1, EventState::Active);
        old.priority = 100;
        store.apply_update(low, 1000);
        store.apply_update(high, 1000);
        store.apply_update(high_newer, 2000);
        store.apply_update(old, 0);

        let now = 4000;
        // old is stale (4000ms > 3s); high2 sorts before high at equal priority.
        let ordered = store.ordered(now, 3, 10);
        let ids: Vec<&str> = ordered
            .iter()
            .map(|e| e.update.event_id.as_str())
            .collect();
        assert_eq!(ids, vec!["high2", "high", "low"]);

        let capped = store.ordered(now, 3, 2);
        assert_eq!(capped.len(), 2);
        assert_eq!(capped[0].update.event_id, "high2");

        let pruned = store.prune_stale(now, 3);
        assert_eq!(pruned, vec![("events".to_string(), "old".to_string())]);
        assert_eq!(store.len(), 3);
        assert!(store.get("events", "old").is_none());
    }

    #[test]
    fn stale_boundary_is_strictly_greater_than_window() {
        assert!(!is_stale(1000, 4000, 3));
        assert!(is_stale(1000, 4001, 3));
        assert!(!is_stale(5000, 1000, 3));
    }
}
