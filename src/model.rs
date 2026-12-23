//! Wire-frame construction: proto `EventUpdate` -> browser JSON.

use cockatiel_client::proto::EventUpdate;
use serde_json::{json, Value};

use crate::config::EventWindowConfig;
use crate::events::event_state_str;

/// Parse `blocks_json` into a JSON array. Invalid JSON / non-array content is
/// omitted from `blocks` and returned as `blocks_raw` for debugging/fallback.
pub fn parse_blocks(blocks_json: &str) -> (Vec<Value>, Option<String>) {
    let trimmed = blocks_json.trim();
    if trimmed.is_empty() {
        return (Vec::new(), None);
    }
    match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::Array(items)) => (items, None),
        _ => (Vec::new(), Some(blocks_json.to_string())),
    }
}

/// Convert an `EventUpdate` into the browser-facing event JSON object.
pub fn event_json(update: &EventUpdate, received_at_ms: i64) -> Value {
    let (blocks, blocks_raw) = parse_blocks(&update.blocks_json);
    let mut obj = json!({
        "event_id": update.event_id,
        "source": update.source,
        "source_instance_uuid7": update.source_instance_uuid7,
        "revision": update.revision,
        "state": event_state_str(update.state),
        "priority": update.priority,
        "title": update.title,
        "markdown": update.markdown,
        "blocks": blocks,
        "schema_version": update.schema_version,
        "removed": update.removed,
        "received_at_ms": received_at_ms,
    });
    if let Some(raw) = blocks_raw {
        obj["blocks_raw"] = Value::String(raw);
    }
    obj
}

pub fn hello_frame(config: &EventWindowConfig) -> Value {
    json!({
        "type": "hello",
        "config": {
            "listen_ip": config.listen_ip,
            "listen_port": config.listen_port,
            "event_stale_secs": config.event_stale_secs,
            "cycle_secs": config.cycle_secs,
            "max_events": config.max_events,
            "theme": config.theme,
            "theme_mode": config.theme_mode,
            "font_scale": config.font_scale as f64,
            "vote_bar_color_a": config.vote_bar_color_a,
            "vote_bar_color_b": config.vote_bar_color_b,
        }
    })
}

pub fn events_frame(events: Vec<Value>) -> Value {
    json!({ "type": "events", "events": events })
}

pub fn event_frame(event: Value) -> Value {
    json!({ "type": "event", "event": event })
}

pub fn event_remove_frame(source: &str, event_id: &str) -> Value {
    json!({
        "type": "event_remove",
        "source": source,
        "event_id": event_id,
    })
}

pub fn status_frame(connected: bool, detail: &str) -> Value {
    json!({
        "type": "status",
        "connected": connected,
        "detail": detail,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockatiel_client::proto::EventState;

    fn sample() -> EventUpdate {
        EventUpdate {
            event_id: "evt-1".to_string(),
            source: "events".to_string(),
            source_instance_uuid7: "inst-1".to_string(),
            revision: 3,
            state: EventState::Resolved as i32,
            priority: 7,
            title: "Poll".to_string(),
            markdown: "**done**".to_string(),
            blocks_json: r#"[{"type":"badge","label":"WIN"}]"#.to_string(),
            schema_version: 1,
            removed: false,
        }
    }

    #[test]
    fn event_json_maps_fields_and_blocks() {
        let value = event_json(&sample(), 12345);
        assert_eq!(value["event_id"], "evt-1");
        assert_eq!(value["source"], "events");
        assert_eq!(value["source_instance_uuid7"], "inst-1");
        assert_eq!(value["revision"], 3);
        assert_eq!(value["state"], "resolved");
        assert_eq!(value["priority"], 7);
        assert_eq!(value["title"], "Poll");
        assert_eq!(value["markdown"], "**done**");
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["removed"], false);
        assert_eq!(value["received_at_ms"], 12345);
        assert_eq!(value["blocks"][0]["type"], "badge");
        assert_eq!(value["blocks"][0]["label"], "WIN");
        assert!(value.get("blocks_raw").is_none());
    }

    #[test]
    fn invalid_blocks_json_is_omitted_and_raw_kept() {
        let mut upd = sample();
        upd.blocks_json = "not json".to_string();
        let value = event_json(&upd, 1);
        assert_eq!(value["blocks"], json!([]));
        assert_eq!(value["blocks_raw"], "not json");

        upd.blocks_json = r#"{"type":"bar"}"#.to_string();
        let value = event_json(&upd, 1);
        assert_eq!(value["blocks"], json!([]));
        assert_eq!(value["blocks_raw"], r#"{"type":"bar"}"#);

        upd.blocks_json = "  ".to_string();
        let value = event_json(&upd, 1);
        assert_eq!(value["blocks"], json!([]));
        assert!(value.get("blocks_raw").is_none());
    }

    #[test]
    fn state_strings_are_stable_in_frames() {
        let states = [
            (EventState::Active, "active"),
            (EventState::Paused, "paused"),
            (EventState::Closed, "closed"),
            (EventState::Resolved, "resolved"),
            (EventState::Cancelled, "cancelled"),
            (EventState::Expired, "expired"),
            (EventState::Error, "error"),
        ];
        for (state, expected) in states {
            let mut upd = sample();
            upd.state = state as i32;
            let value = event_json(&upd, 1);
            assert_eq!(value["state"], expected);
        }
    }

    #[test]
    fn hello_and_frame_shapes_match_contract() {
        let cfg = EventWindowConfig::default();
        let hello = hello_frame(&cfg);
        assert_eq!(hello["type"], "hello");
        assert_eq!(hello["config"]["event_stale_secs"], 180);
        assert_eq!(hello["config"]["cycle_secs"], 8);
        assert_eq!(hello["config"]["max_events"], 20);
        assert_eq!(hello["config"]["listen_port"], 9741);
        assert_eq!(hello["config"]["theme"], "default");
        assert_eq!(hello["config"]["theme_mode"], "dark");
        assert_eq!(hello["config"]["font_scale"].as_f64(), Some(1.0));
        assert_eq!(hello["config"]["vote_bar_color_a"], "#00ffff");
        assert_eq!(hello["config"]["vote_bar_color_b"], "#006464");

        let snap = events_frame(vec![json!({"event_id": "a"})]);
        assert_eq!(snap["type"], "events");
        assert_eq!(snap["events"][0]["event_id"], "a");

        let ev = event_frame(json!({"event_id": "a"}));
        assert_eq!(ev["type"], "event");
        assert_eq!(ev["event"]["event_id"], "a");

        let rm = event_remove_frame("events", "a");
        assert_eq!(rm["type"], "event_remove");
        assert_eq!(rm["source"], "events");
        assert_eq!(rm["event_id"], "a");

        let status = status_frame(false, "reconnecting");
        assert_eq!(status["type"], "status");
        assert_eq!(status["connected"], false);
        assert_eq!(status["detail"], "reconnecting");
    }
}
