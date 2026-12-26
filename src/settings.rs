//! Persistence compatible with the original Tauri PortView backend.
//!
//! - `~/.portview/settings.json` holds `{ "close_to_quit": bool, "show_net": bool }`
//!   and is byte/format-compatible with `src-tauri/src/lib.rs`.
//! - WebView `localStorage` keys (`locale`, `theme`, `drawerWidth`) have no WebView
//!   counterpart in GPUI, so they are mirrored as string entries in
//!   `~/.portview/local-storage.json` with identical defaults and write timing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

pub const DEFAULT_DRAWER_WIDTH: f64 = 400.0;
pub const DRAWER_MIN_WIDTH: f64 = 320.0;
pub const DRAWER_MAX_RATIO: f64 = 0.8;

pub static CLOSE_TO_QUIT: AtomicBool = AtomicBool::new(false);
pub static SHOW_NET: AtomicBool = AtomicBool::new(true);

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub close_to_quit: bool,
    #[serde(default = "default_true")]
    pub show_net: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            close_to_quit: false,
            show_net: true,
        }
    }
}

/// Directory used by the original app for caches and `settings.json`.
/// Always ensures the directory exists so first-launch lock/cache writes work.
pub fn settings_dir() -> Option<PathBuf> {
    let dir = dirs::home_dir().map(|home| home.join(".portview"))?;
    if let Err(err) = std::fs::create_dir_all(&dir) {
        eprintln!("Failed to create cache directory {:?}: {}", dir, err);
        return None;
    }
    Some(dir)
}

pub fn settings_path_in(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

pub fn load_settings_from(dir: &Path) -> AppSettings {
    std::fs::read_to_string(settings_path_in(dir))
        .ok()
        .and_then(|content| serde_json::from_str(&content).ok())
        .unwrap_or_default()
}

pub fn load_settings() -> AppSettings {
    settings_dir()
        .map(|dir| load_settings_from(&dir))
        .unwrap_or_default()
}

pub fn save_settings_to(dir: &Path, settings: &AppSettings) {
    if let Err(err) = std::fs::create_dir_all(dir) {
        eprintln!("Failed to create settings directory {:?}: {}", dir, err);
        return;
    }
    let path = settings_path_in(dir);
    match serde_json::to_string_pretty(settings) {
        Ok(content) => {
            if let Err(err) = std::fs::write(path, content) {
                eprintln!("Failed to save settings: {}", err);
            }
        }
        Err(err) => eprintln!("Failed to serialize settings: {}", err),
    }
}

/// Read-modify-write a single setting, matching the original's `update_setting`
/// (which serializes `AppSettings` and therefore drops unknown keys on save).
pub fn update_setting_in(
    dir: &Path,
    show_net: Option<bool>,
    close_to_quit: Option<bool>,
) -> AppSettings {
    let mut settings = load_settings_from(dir);
    if let Some(value) = show_net {
        settings.show_net = value;
    }
    if let Some(value) = close_to_quit {
        settings.close_to_quit = value;
    }
    save_settings_to(dir, &settings);
    settings
}

pub fn update_setting(show_net: Option<bool>, close_to_quit: Option<bool>) -> AppSettings {
    let updated = settings_dir()
        .map(|dir| update_setting_in(&dir, show_net, close_to_quit))
        .unwrap_or_default();
    SHOW_NET.store(updated.show_net, Ordering::Relaxed);
    CLOSE_TO_QUIT.store(updated.close_to_quit, Ordering::Relaxed);
    updated
}

// ==================== localStorage 等价镜像 ====================

fn local_storage_path(dir: &Path) -> PathBuf {
    dir.join("local-storage.json")
}

fn read_local_storage_map(dir: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(local_storage_path(dir))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn local_storage_get_in(dir: &Path, key: &str) -> Option<String> {
    read_local_storage_map(dir).get(key).cloned()
}

pub fn local_storage_set_in(dir: &Path, key: &str, value: &str) {
    if let Err(err) = std::fs::create_dir_all(dir) {
        eprintln!("Failed to create local storage dir {:?}: {}", dir, err);
        return;
    }
    let mut map = read_local_storage_map(dir);
    map.insert(key.to_string(), value.to_string());
    match serde_json::to_string_pretty(&map) {
        Ok(json) => {
            if let Err(err) = std::fs::write(local_storage_path(dir), json) {
                eprintln!("Failed to write local storage: {}", err);
            }
        }
        Err(err) => eprintln!("Failed to serialize local storage: {}", err),
    }
}

pub fn local_storage_get(key: &str) -> Option<String> {
    settings_dir().and_then(|dir| local_storage_get_in(&dir, key))
}

pub fn local_storage_set(key: &str, value: &str) {
    if let Some(dir) = settings_dir() {
        local_storage_set_in(&dir, key, value);
    }
}

/// Mirrors `localStorage.getItem('locale') || 'zh'` (empty string is falsy).
pub fn initial_locale_raw() -> String {
    local_storage_get("locale")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "zh".to_string())
}

/// JavaScript `Number.parseFloat` prefix parser (returns NaN when nothing parses).
pub fn js_parse_float(input: &str) -> f64 {
    let s = input.trim_start();
    let bytes = s.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    if s[i..].starts_with("Infinity") {
        let end = i + "Infinity".len();
        return s[..end].parse::<f64>().unwrap_or(f64::NAN);
    }
    let mut digits_before = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        digits_before += 1;
    }
    let mut digits_after = 0;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            digits_after += 1;
        }
    }
    if digits_before == 0 && digits_after == 0 {
        return f64::NAN;
    }
    // Exponent is optional; only consume it when it has at least one digit.
    if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'+' || bytes[j] == b'-') {
            j += 1;
        }
        let exp_digits_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_digits_start {
            i = j;
        }
    }
    s[..i].parse::<f64>().unwrap_or(f64::NAN)
}

/// Mirrors `Number.parseFloat(localStorage.getItem("drawerWidth") || "") || 400`.
pub fn initial_drawer_width_from(saved: Option<&str>) -> f64 {
    let parsed = saved.map(js_parse_float).unwrap_or(f64::NAN);
    if parsed.is_nan() || parsed == 0.0 {
        DEFAULT_DRAWER_WIDTH
    } else {
        parsed
    }
}

pub fn initial_drawer_width() -> f64 {
    initial_drawer_width_from(local_storage_get("drawerWidth").as_deref())
}

pub fn clamp_drawer_drag_width(width: f64, viewport_width: f64) -> f64 {
    let max = (viewport_width * DRAWER_MAX_RATIO).max(DRAWER_MIN_WIDTH);
    width.min(max).max(DRAWER_MIN_WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults_match_original() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(load_settings_from(tmp.path()), AppSettings::default());
        assert!(!tmp.path().join("settings.json").exists());

        std::fs::write(tmp.path().join("settings.json"), r#"{"show_net": false}"#).unwrap();
        let partial = load_settings_from(tmp.path());
        assert!(!partial.show_net);
        assert!(!partial.close_to_quit);

        std::fs::write(tmp.path().join("settings.json"), "{broken json").unwrap();
        assert_eq!(load_settings_from(tmp.path()), AppSettings::default());
    }

    #[test]
    fn update_setting_preserves_other_field_and_drops_unknown_keys_like_original() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join("settings.json"),
            r#"{"close_to_quit":true,"show_net":false,"theme":"dark"}"#,
        )
        .unwrap();
        let updated = update_setting_in(tmp.path(), Some(true), None);
        assert_eq!(
            updated,
            AppSettings {
                close_to_quit: true,
                show_net: true
            }
        );
        let raw = std::fs::read_to_string(tmp.path().join("settings.json")).unwrap();
        assert!(raw.contains("\n  \"close_to_quit\": true,"));
        assert!(!raw.contains("theme"));
    }

    #[test]
    fn js_parse_float_matches_web_behavior() {
        assert!(js_parse_float("").is_nan());
        assert!(js_parse_float("abc").is_nan());
        assert_eq!(js_parse_float("12abc"), 12.0);
        assert_eq!(js_parse_float("  -15.5px "), -15.5);
        assert_eq!(js_parse_float(".5"), 0.5);
        assert_eq!(js_parse_float("1e"), 1.0);
        assert_eq!(js_parse_float("1e2px"), 100.0);
        assert_eq!(js_parse_float("Infinityxyz"), f64::INFINITY);
        assert_eq!(initial_drawer_width_from(Some("0")), 400.0);
        assert_eq!(initial_drawer_width_from(None), 400.0);
        assert_eq!(initial_drawer_width_from(Some("abc")), 400.0);
        assert_eq!(initial_drawer_width_from(Some("512")), 512.0);
        assert_eq!(clamp_drawer_drag_width(100.0, 1280.0), 320.0);
        assert_eq!(clamp_drawer_drag_width(2000.0, 1280.0), 1024.0);
    }

    #[test]
    fn local_storage_mirror_stores_strings() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(local_storage_get_in(tmp.path(), "locale"), None);
        local_storage_set_in(tmp.path(), "locale", "en");
        local_storage_set_in(tmp.path(), "drawerWidth", "410");
        assert_eq!(
            local_storage_get_in(tmp.path(), "locale").as_deref(),
            Some("en")
        );
        assert_eq!(
            local_storage_get_in(tmp.path(), "drawerWidth").as_deref(),
            Some("410")
        );
        local_storage_set_in(tmp.path(), "locale", "zh");
        assert_eq!(
            local_storage_get_in(tmp.path(), "locale").as_deref(),
            Some("zh")
        );
    }
}
