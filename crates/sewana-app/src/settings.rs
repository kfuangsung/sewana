//! App settings and data locations.
//!
//! `settings.json` lives in the platform config dir; threads live in `threads.sqlite3` in
//! the data dir. `SEWANA_HOME` overrides both (tests, portable installs).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::connections::Connection;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub connections: Vec<Connection>,
    /// Connection selected at startup.
    pub last_connection: Option<String>,
    pub theme: ThemeChoice,
    /// Show the state, plan, files and timeline panels when the agent provides them.
    pub show_side_panels: bool,
    /// The window's size and state when the app last quit.
    pub window: Option<SavedWindow>,
}

/// Restore size (logical pixels) and whether the window was maximized or fullscreen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
}

impl SavedWindow {
    /// The smallest window that still fits the sidebar, chat and side panel.
    pub const MIN: (f32, f32) = (720., 480.);

    #[cfg(feature = "gui")]
    pub fn from_bounds(bounds: gpui_kit::WindowBounds) -> Self {
        let (restore, maximized) = match bounds {
            gpui_kit::WindowBounds::Windowed(b) => (b, false),
            // Fullscreen reopens maximized: starting fullscreen surprises people.
            gpui_kit::WindowBounds::Maximized(b) | gpui_kit::WindowBounds::Fullscreen(b) => (b, true),
        };
        SavedWindow {
            width: f32::from(restore.size.width),
            height: f32::from(restore.size.height),
            maximized,
        }
    }

    /// Size to open at, never below [`SavedWindow::MIN`] (a corrupt file must not hide the app).
    pub fn size(&self) -> (f32, f32) {
        let ok = |v: f32, min: f32| if v.is_finite() && v >= min { v } else { min };
        (ok(self.width, Self::MIN.0), ok(self.height, Self::MIN.1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            connections: vec![Connection::http("Local agent", "http://127.0.0.1:8000/")],
            last_connection: None,
            theme: ThemeChoice::System,
            show_side_panels: true,
            window: None,
        }
    }
}

pub fn config_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("SEWANA_HOME") {
        return PathBuf::from(home);
    }
    platform_dir("XDG_CONFIG_HOME", ".config", "Library/Application Support", "APPDATA")
}

pub fn data_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("SEWANA_HOME") {
        return PathBuf::from(home);
    }
    platform_dir("XDG_DATA_HOME", ".local/share", "Library/Application Support", "LOCALAPPDATA")
}

fn platform_dir(xdg: &str, xdg_default: &str, mac: &str, windows: &str) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let base = if cfg!(target_os = "macos") {
        home.join(mac)
    } else if cfg!(windows) {
        std::env::var_os(windows).map(PathBuf::from).unwrap_or(home)
    } else {
        std::env::var_os(xdg).map(PathBuf::from).unwrap_or_else(|| home.join(xdg_default))
    };
    base.join("sewana")
}

impl Settings {
    pub fn path() -> PathBuf {
        config_dir().join("settings.json")
    }

    /// Load settings; a missing or unreadable file gives defaults (and a warning).
    pub fn load() -> Self {
        let path = Self::path();
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                tracing::warn!("ignoring invalid {}: {e}", path.display());
                Settings::default()
            }),
            Err(_) => Settings::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(tmp, path)
    }

    pub fn connection(&self, id: &str) -> Option<&Connection> {
        self.connections.iter().find(|c| c.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_window_round_trips_and_stays_usable() {
        // Settings written before `window` existed still load.
        let old: Settings = serde_json::from_str(r#"{"theme":"dark"}"#).expect("old settings");
        assert_eq!(old.window, None);
        let w = SavedWindow { width: 1500., height: 900., maximized: true };
        let json = serde_json::to_string(&Settings { window: Some(w), ..Settings::default() }).expect("json");
        assert_eq!(serde_json::from_str::<Settings>(&json).expect("back").window, Some(w));
        // A corrupt or tiny size never opens an unusable window.
        assert_eq!(SavedWindow { width: 10., height: f32::NAN, maximized: false }.size(), SavedWindow::MIN);
    }
}
