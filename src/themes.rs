//! CSS theme discovery for the event-window browser overlay.
//!
//! Themes are `.css` files under `web/themes/` (the slug is the filename stem);
//! files whose stem starts with `_` are templates and are not offered. The
//! event-window ships a copy of every web-chat theme so its card matches the
//! chat overlay's `--ck-*` token contract.

use std::collections::BTreeSet;
use std::path::PathBuf;

/// Resolve a web asset path relative to the process CWD when it exists there
/// (the normal `cargo run` case), else fall back to the crate source dir baked
/// in at compile time.
pub fn resolve_web_path(rel: &str) -> PathBuf {
    let rel_path = PathBuf::from(rel);
    if rel_path.is_dir() || rel_path.is_file() {
        return rel_path;
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
}

/// Validate a theme slug. Trims, drops a trailing `.css`, rejects empty names,
/// names longer than 64 chars, and anything outside `[A-Za-z0-9_-]`.
pub fn sanitize_theme(name: &str) -> Option<String> {
    let trimmed = name.trim();
    let stem = trimmed.strip_suffix(".css").unwrap_or(trimmed);
    if stem.is_empty() || stem.len() > 64 {
        return None;
    }
    if !stem
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    Some(stem.to_string())
}

/// Discover available theme slugs, always including `"default"`.
pub fn list_themes() -> Vec<String> {
    let mut themes = BTreeSet::new();
    if let Ok(entries) = std::fs::read_dir(resolve_web_path("web/themes")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("css") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if stem.starts_with('_') {
                continue;
            }
            if let Some(name) = sanitize_theme(stem) {
                themes.insert(name);
            }
        }
    }
    themes.insert("default".to_string());
    themes.into_iter().collect()
}

/// Resolve a requested theme to a discovered slug, falling back to `"default"`.
pub fn resolve_theme(name: &str) -> String {
    match sanitize_theme(name) {
        Some(slug) if list_themes().iter().any(|t| t == &slug) => slug,
        _ => "default".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_accepts_simple_slugs_and_strips_css() {
        assert_eq!(sanitize_theme("neon-rust").as_deref(), Some("neon-rust"));
        assert_eq!(sanitize_theme("  dark_theme  ").as_deref(), Some("dark_theme"));
        assert_eq!(sanitize_theme("default.css").as_deref(), Some("default"));
    }

    #[test]
    fn sanitize_rejects_traversal_empty_and_garbage() {
        assert_eq!(sanitize_theme("../x"), None);
        assert_eq!(sanitize_theme(""), None);
        assert_eq!(sanitize_theme("   "), None);
        assert_eq!(sanitize_theme("a/b"), None);
        assert_eq!(sanitize_theme("bad name"), None);
        assert_eq!(sanitize_theme(&"x".repeat(65)), None);
    }

    #[test]
    fn theme_discovery_sorts_filters_and_keeps_default() {
        let themes = list_themes();
        assert!(themes.contains(&"default".to_string()));
        assert!(themes.contains(&"neon-rust".to_string()));
        assert!(themes.iter().all(|t| !t.starts_with('_')), "templates excluded");
        let mut sorted = themes.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(themes, sorted);
        assert_eq!(resolve_theme("neon-rust.css"), "neon-rust");
        assert_eq!(resolve_theme("../escape"), "default");
        assert_eq!(resolve_theme("does-not-exist"), "default");
    }
}
