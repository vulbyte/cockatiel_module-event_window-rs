use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

/// Runtime settings for the event-window overlay, read from the module's
/// `config.json` `module_specific` object. `listen_ip`/`listen_port` are the
/// local browser WebSocket listener and are deliberately separate from the
/// top-level `ip`/`port` (the engine connection address).
#[derive(Debug, Clone, PartialEq)]
pub struct EventWindowConfig {
    pub listen_ip: String,
    pub listen_port: u16,
    pub event_stale_secs: u32,
    pub cycle_secs: u32,
    pub max_events: u32,
    pub reconnect_base_secs: u32,
    pub reconnect_max_secs: u32,
    pub theme: String,
    pub theme_mode: String,
    pub font_scale: f32,
    pub vote_bar_color_a: String,
    pub vote_bar_color_b: String,
}

impl Default for EventWindowConfig {
    fn default() -> Self {
        Self {
            listen_ip: "127.0.0.1".to_string(),
            listen_port: 9741,
            event_stale_secs: 180,
            cycle_secs: 8,
            max_events: 20,
            reconnect_base_secs: 1,
            reconnect_max_secs: 30,
            theme: "default".to_string(),
            theme_mode: "dark".to_string(),
            font_scale: 1.0,
            vote_bar_color_a: "#00ffff".to_string(),
            vote_bar_color_b: "#006464".to_string(),
        }
    }
}

impl EventWindowConfig {
    /// Load `module_specific` from `config.json`, backfilling any missing keys
    /// (and the `module_specific` object itself) so every knob is editable in
    /// place. Never touches the top-level engine connection fields.
    pub fn load_or_default() -> Self {
        Self::load_from(Path::new("config.json"))
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(data) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(mut root) = serde_json::from_str::<Value>(&data) else {
            return Self::default();
        };
        let Some(obj) = root.as_object_mut() else {
            return Self::default();
        };
        let ms = obj
            .entry("module_specific".to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        let Some(ms_obj) = ms.as_object_mut() else {
            return Self::default();
        };
        let mut cfg = Self::from_module_specific(ms_obj);
        cfg.theme = crate::themes::resolve_theme(&cfg.theme);
        let defaults = cfg.to_module_specific();
        let mut changed = false;
        for (key, value) in defaults {
            if !ms_obj.contains_key(&key) {
                ms_obj.insert(key, value);
                changed = true;
            }
        }
        if changed {
            if let Ok(pretty) = serde_json::to_string_pretty(&root) {
                let _ = fs::write(path, pretty);
            }
        }
        cfg
    }

    /// Candidate web-chat config paths in priority order. In dev mode the
    /// `dev-` prefixed file is preferred (web-chat resolves its config through
    /// `cockatiel_client::devcfg`), falling back to the plain name; installed
    /// layout checks the sibling data dir and `$HOME/.cockatiel/modules`.
    pub fn web_chat_config_candidates(
        dev: bool,
        home: Option<&str>,
        explicit: Option<&str>,
    ) -> Vec<std::path::PathBuf> {
        let mut candidates: Vec<std::path::PathBuf> = Vec::new();
        if let Some(p) = explicit.map(str::trim).filter(|p| !p.is_empty()) {
            candidates.push(std::path::PathBuf::from(p));
        }
        let names: &[&str] = if dev {
            &["dev-web_chat_config.json", "web_chat_config.json"]
        } else {
            &["web_chat_config.json", "dev-web_chat_config.json"]
        };
        let mut dirs: Vec<std::path::PathBuf> = vec![
            std::path::PathBuf::from("../web-chat"),
            std::path::PathBuf::from("../web_chat"),
            std::path::PathBuf::from("../cockatiel_module-web_chat-rs"),
            std::path::PathBuf::from("../../cockatiel_module-web_chat-rs"),
        ];
        if let Some(home) = home.filter(|h| !h.trim().is_empty()) {
            dirs.push(std::path::PathBuf::from(home).join(".cockatiel/modules/web-chat"));
        }
        for dir in dirs {
            for name in names {
                candidates.push(dir.join(name));
            }
        }
        candidates
    }

    /// Locate the web-chat module's runtime config (sibling module directory in
    /// the installed layout, with dev/fallback paths). Used to link the event
    /// overlay's theme/mode/font-scale to the web-chat selection.
    pub fn find_web_chat_config() -> Option<std::path::PathBuf> {
        let explicit = std::env::var("COCKATIEL_WEB_CHAT_CONFIG").ok();
        let home = std::env::var("HOME").ok();
        let dev = cockatiel_client::devcfg::is_dev();
        Self::web_chat_config_candidates(dev, home.as_deref(), explicit.as_deref())
            .into_iter()
            .find(|p| p.is_file())
    }

    /// Read theme/theme_mode/font_scale from a web-chat `web_chat_config.json`.
    pub fn read_web_chat_theme(
        path: &Path,
    ) -> Option<(String, String, f32)> {
        let data = fs::read_to_string(path).ok()?;
        let root: Value = serde_json::from_str(&data).ok()?;
        let theme = root
            .get("theme")
            .and_then(|v| v.as_str())
            .and_then(crate::themes::sanitize_theme)?;
        let theme = crate::themes::resolve_theme(&theme);
        let mode = root
            .get("theme_mode")
            .and_then(|v| v.as_str())
            .map(|m| m.trim().to_ascii_lowercase())
            .map(|m| if m == "light" { "light".to_string() } else { "dark".to_string() })
            .unwrap_or_else(|| "dark".to_string());
        let scale = root
            .get("font_scale")
            .and_then(|v| v.as_f64())
            .filter(|n| n.is_finite() && *n > 0.0)
            .map(|n| (n as f32).clamp(0.5, 3.0))
            .unwrap_or(1.0);
        Some((theme, mode, scale))
    }

    /// Adopt web-chat's current theme/mode/font scale if its config is present.
    /// Returns true when this changed the local display settings.
    pub fn sync_from_web_chat(&mut self) -> bool {
        let Some(path) = Self::find_web_chat_config() else {
            return false;
        };
        let Some((theme, mode, scale)) = Self::read_web_chat_theme(&path) else {
            return false;
        };
        let changed = self.theme != theme || self.theme_mode != mode || (self.font_scale - scale).abs() > f32::EPSILON;
        self.theme = theme;
        self.theme_mode = mode;
        self.font_scale = scale;
        changed
    }

    /// Parse settings from a `module_specific` object, using defaults for any
    /// missing or malformed key.
    pub fn from_module_specific(ms: &Map<String, Value>) -> Self {
        let d = Self::default();
        let s = |key: &str, fallback: &str| -> String {
            ms.get(key)
                .and_then(|v| v.as_str())
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| fallback.to_string())
        };
        let n = |key: &str, fallback: u32| -> u32 {
            ms.get(key)
                .and_then(|v| {
                    v.as_u64()
                        .map(|n| n.min(u32::MAX as u64) as u32)
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u32>().ok()))
                })
                .unwrap_or(fallback)
        };
        let listen_port = ms
            .get("listen_port")
            .and_then(|v| {
                v.as_u64()
                    .map(|n| n.min(u16::MAX as u64) as u16)
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u16>().ok()))
            })
            .filter(|p| *p > 0)
            .unwrap_or(d.listen_port);
        let theme_mode = s("theme_mode", &d.theme_mode).to_ascii_lowercase();
        let theme = ms
            .get("theme")
            .and_then(|v| v.as_str())
            .and_then(crate::themes::sanitize_theme)
            .unwrap_or_else(|| d.theme.clone());
        let font_scale = ms
            .get("font_scale")
            .and_then(|v| {
                v.as_f64()
                    .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
            })
            .filter(|n| n.is_finite() && *n > 0.0)
            .map(|n| (n as f32).clamp(0.5, 3.0))
            .unwrap_or(d.font_scale);
        let color = |key: &str, fallback: &str| -> String {
            let value = ms
                .get(key)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("");
            if is_valid_hex_color(value) {
                value.to_string()
            } else {
                fallback.to_string()
            }
        };
        Self {
            listen_ip: s("listen_ip", &d.listen_ip),
            listen_port,
            event_stale_secs: n("event_stale_secs", d.event_stale_secs).max(1),
            cycle_secs: n("cycle_secs", d.cycle_secs).max(1),
            max_events: n("max_events", d.max_events).max(1),
            reconnect_base_secs: n("reconnect_base_secs", d.reconnect_base_secs).max(1),
            reconnect_max_secs: n("reconnect_max_secs", d.reconnect_max_secs).max(1),
            theme,
            theme_mode: if theme_mode == "light" {
                "light".to_string()
            } else {
                "dark".to_string()
            },
            font_scale,
            vote_bar_color_a: color("vote_bar_color_a", &d.vote_bar_color_a),
            vote_bar_color_b: color("vote_bar_color_b", &d.vote_bar_color_b),
        }
    }

    pub fn to_module_specific(&self) -> Vec<(String, Value)> {
        vec![
            (
                "listen_ip".to_string(),
                Value::String(self.listen_ip.clone()),
            ),
            ("listen_port".to_string(), serde_json::json!(self.listen_port)),
            (
                "event_stale_secs".to_string(),
                serde_json::json!(self.event_stale_secs),
            ),
            ("cycle_secs".to_string(), serde_json::json!(self.cycle_secs)),
            ("max_events".to_string(), serde_json::json!(self.max_events)),
            (
                "reconnect_base_secs".to_string(),
                serde_json::json!(self.reconnect_base_secs),
            ),
            (
                "reconnect_max_secs".to_string(),
                serde_json::json!(self.reconnect_max_secs),
            ),
            ("theme".to_string(), Value::String(self.theme.clone())),
            (
                "theme_mode".to_string(),
                Value::String(self.theme_mode.clone()),
            ),
            ("font_scale".to_string(), serde_json::json!(self.font_scale)),
            (
                "vote_bar_color_a".to_string(),
                Value::String(self.vote_bar_color_a.clone()),
            ),
            (
                "vote_bar_color_b".to_string(),
                Value::String(self.vote_bar_color_b.clone()),
            ),
        ]
    }
}

/// Allowed vote-bar colors: `#rgb`, `#rrggbb` or `#rrggbbaa`.
fn is_valid_hex_color(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.first() != Some(&b'#') {
        return false;
    }
    let digits = &bytes[1..];
    matches!(digits.len(), 3 | 6 | 8) && digits.iter().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir() -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "event_window_rs_test_{}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn defaults_are_as_documented() {
        let cfg = EventWindowConfig::default();
        assert_eq!(cfg.listen_ip, "127.0.0.1");
        assert_eq!(cfg.listen_port, 9741);
        assert_eq!(cfg.event_stale_secs, 180);
        assert_eq!(cfg.cycle_secs, 8);
        assert_eq!(cfg.max_events, 20);
        assert_eq!(cfg.reconnect_base_secs, 1);
        assert_eq!(cfg.reconnect_max_secs, 30);
        assert_eq!(cfg.theme, "default");
        assert_eq!(cfg.theme_mode, "dark");
        assert_eq!(cfg.font_scale, 1.0);
        assert_eq!(cfg.vote_bar_color_a, "#00ffff");
        assert_eq!(cfg.vote_bar_color_b, "#006464");
    }

    #[test]
    fn missing_file_returns_defaults_without_writing() {
        let dir = tempdir();
        let path = dir.join("missing.json");
        let cfg = EventWindowConfig::load_from(&path);
        assert_eq!(cfg, EventWindowConfig::default());
        assert!(!path.exists());
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn backfills_missing_module_specific_keys_and_preserves_engine_fields() {
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(
            &path,
            r#"{
              "ip": "10.0.0.5",
              "port": 9999,
              "module_name": "event-window",
              "module_specific": {"cycle_secs": 12, "listen_port": 9800}
            }"#,
        )
        .unwrap();
        let cfg = EventWindowConfig::load_from(&path);
        assert_eq!(cfg.cycle_secs, 12);
        assert_eq!(cfg.listen_port, 9800);
        assert_eq!(cfg.listen_ip, "127.0.0.1");
        assert_eq!(cfg.event_stale_secs, 180);
        assert_eq!(cfg.max_events, 20);

        let written: Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["ip"], "10.0.0.5");
        assert_eq!(written["port"], 9999);
        assert_eq!(written["module_specific"]["cycle_secs"], 12);
        assert_eq!(written["module_specific"]["listen_port"], 9800);
        assert_eq!(written["module_specific"]["listen_ip"], "127.0.0.1");
        assert_eq!(written["module_specific"]["event_stale_secs"], 180);
        assert_eq!(written["module_specific"]["max_events"], 20);
        assert_eq!(written["module_specific"]["reconnect_base_secs"], 1);
        assert_eq!(written["module_specific"]["reconnect_max_secs"], 30);
        assert_eq!(written["module_specific"]["theme"], "default");
        assert_eq!(written["module_specific"]["theme_mode"], "dark");
        assert_eq!(written["module_specific"]["font_scale"], 1.0);
        assert_eq!(written["module_specific"]["vote_bar_color_a"], "#00ffff");
        assert_eq!(written["module_specific"]["vote_bar_color_b"], "#006464");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn vote_bar_colors_accept_valid_hex_and_reject_bad_values() {
        let mut ms = Map::new();
        ms.insert("vote_bar_color_a".into(), serde_json::json!("#abc"));
        ms.insert("vote_bar_color_b".into(), serde_json::json!("#11223344"));
        let cfg = EventWindowConfig::from_module_specific(&ms);
        assert_eq!(cfg.vote_bar_color_a, "#abc");
        assert_eq!(cfg.vote_bar_color_b, "#11223344");

        ms.insert("vote_bar_color_a".into(), serde_json::json!("rgb(1,2,3)"));
        ms.insert("vote_bar_color_b".into(), serde_json::json!("#12345"));
        let cfg = EventWindowConfig::from_module_specific(&ms);
        assert_eq!(cfg.vote_bar_color_a, "#00ffff");
        assert_eq!(cfg.vote_bar_color_b, "#006464");

        ms.insert("vote_bar_color_a".into(), serde_json::json!(" #A1B2C3 "));
        ms.insert("vote_bar_color_b".into(), serde_json::json!(42));
        let cfg = EventWindowConfig::from_module_specific(&ms);
        assert_eq!(cfg.vote_bar_color_a, "#A1B2C3");
        assert_eq!(cfg.vote_bar_color_b, "#006464");
    }

    #[test]
    fn creates_module_specific_object_when_absent() {
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(&path, r#"{"ip":"127.0.0.1","port":9734}"#).unwrap();
        let cfg = EventWindowConfig::load_from(&path);
        assert_eq!(cfg.listen_port, 9741);
        let written: Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["module_specific"]["listen_port"], 9741);
        assert_eq!(written["port"], 9734);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn malformed_and_out_of_range_values_fall_back_or_clamp() {
        let mut ms = Map::new();
        ms.insert("listen_port".into(), serde_json::json!(0));
        ms.insert("cycle_secs".into(), serde_json::json!(0));
        ms.insert("event_stale_secs".into(), serde_json::json!("nope"));
        ms.insert("theme_mode".into(), serde_json::json!("LIGHT"));
        let cfg = EventWindowConfig::from_module_specific(&ms);
        assert_eq!(cfg.listen_port, 9741);
        assert_eq!(cfg.cycle_secs, 1);
        assert_eq!(cfg.event_stale_secs, 180);
        assert_eq!(cfg.theme_mode, "light");

        ms.insert("theme_mode".into(), serde_json::json!("purple"));
        ms.insert("max_events".into(), serde_json::json!("15"));
        let cfg = EventWindowConfig::from_module_specific(&ms);
        assert_eq!(cfg.theme_mode, "dark");
        assert_eq!(cfg.max_events, 15);
        assert_eq!(cfg.theme, "default");
    }

    #[test]
    fn web_chat_candidates_prefer_dev_file_in_dev_mode() {
        let dev = EventWindowConfig::web_chat_config_candidates(
            true,
            Some("/home/u"),
            Some("/explicit.json"),
        );
        assert_eq!(dev[0], std::path::PathBuf::from("/explicit.json"));
        assert_eq!(dev[1], std::path::PathBuf::from("../web-chat/dev-web_chat_config.json"));
        assert!(dev.contains(&std::path::PathBuf::from(
            "/home/u/.cockatiel/modules/web-chat/dev-web_chat_config.json"
        )));
        let prod =
            EventWindowConfig::web_chat_config_candidates(false, None, None);
        assert_eq!(prod[0], std::path::PathBuf::from("../web-chat/web_chat_config.json"));
        assert_eq!(prod[1], std::path::PathBuf::from("../web-chat/dev-web_chat_config.json"));
    }

    #[test]
    fn theme_slug_is_sanitized_and_font_scale_clamped() {
        let mut ms = Map::new();
        ms.insert("theme".into(), serde_json::json!("neon-rust.css"));
        ms.insert("font_scale".into(), serde_json::json!(9.0));
        let cfg = EventWindowConfig::from_module_specific(&ms);
        assert_eq!(cfg.theme, "neon-rust");
        assert_eq!(cfg.font_scale, 3.0);

        ms.insert("theme".into(), serde_json::json!("../escape"));
        ms.insert("font_scale".into(), serde_json::json!("0.1"));
        let cfg = EventWindowConfig::from_module_specific(&ms);
        assert_eq!(cfg.theme, "default");
        assert_eq!(cfg.font_scale, 0.5);

        ms.insert("font_scale".into(), serde_json::json!("nope"));
        let cfg = EventWindowConfig::from_module_specific(&ms);
        assert_eq!(cfg.font_scale, 1.0);
    }

    #[test]
    fn shipped_config_files_include_vote_bar_colors() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let shipped: Value = serde_json::from_str(
            &fs::read_to_string(root.join("config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(shipped["module_specific"]["vote_bar_color_a"], "#00ffff");
        assert_eq!(shipped["module_specific"]["vote_bar_color_b"], "#006464");
        let defaults: Value = serde_json::from_str(
            &fs::read_to_string(root.join("default-event_window_config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(defaults["vote_bar_color_a"], "#00ffff");
        assert_eq!(defaults["vote_bar_color_b"], "#006464");
    }

    #[test]
    fn configured_theme_must_exist_in_web_themes() {
        let dir = tempdir();
        let path = dir.join("config.json");
        fs::write(
            &path,
            r#"{"module_specific":{"theme":"neon-rust"}}"#,
        )
        .unwrap();
        assert_eq!(EventWindowConfig::load_from(&path).theme, "neon-rust");

        fs::write(
            &path,
            r#"{"module_specific":{"theme":"does-not-exist"}}"#,
        )
        .unwrap();
        assert_eq!(EventWindowConfig::load_from(&path).theme, "default");
        fs::remove_dir_all(&dir).ok();
    }
}
