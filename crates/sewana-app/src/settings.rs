//! App settings and data locations.
//!
//! `settings.json` lives in the platform config dir; threads live in `threads.sqlite3` in
//! the data dir. `SEWANA_HOME` overrides both (tests, portable installs).

use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
};

use serde::{Deserialize, Serialize};
use sewana_transport::Branding;

use crate::connections::{Connection, ConnectionKind};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub connections: Vec<Connection>,
    /// Connection selected at startup.
    pub last_connection: Option<String>,
    pub theme: ThemeChoice,
    /// The theme by name; `None` is the default one.
    pub theme_name: Option<String>,
    /// The user's accent colour, `#rrggbb`; `None` leaves it to the theme.
    pub accent: Option<String>,
    /// Text size in pixels; `None` leaves it to the theme.
    pub font_size: Option<f32>,
    /// How agents asked to look, by connection id: known before they answer.
    pub agent_looks: BTreeMap<String, Branding>,
    /// What the user chose instead. An empty text means "none", not even the agent's.
    pub own_looks: BTreeMap<String, Branding>,
    /// Show the state, plan, files and timeline panels when the agent provides them.
    pub show_side_panels: bool,
    /// The window's size and state when the app last quit.
    pub window: Option<SavedWindow>,
    /// Connections whose token is on its way to the keychain: not written to the file.
    #[serde(skip)]
    pub unsaved_tokens: HashSet<String>,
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
            // A first start opens on the demo: nothing else is sure to answer.
            connections: vec![Connection::demo(), Connection::http("Local agent", "http://127.0.0.1:8000/")],
            last_connection: None,
            theme: ThemeChoice::System,
            theme_name: None,
            accent: None,
            font_size: None,
            agent_looks: BTreeMap::new(),
            own_looks: BTreeMap::new(),
            show_side_panels: true,
            window: None,
            unsaved_tokens: HashSet::new(),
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
    /// How the agent asked to look.
    pub fn agent_look(&self, id: &str) -> Branding {
        self.agent_looks.get(id).cloned().unwrap_or_default()
    }

    /// How to show the agent: the user's choices, then the agent's.
    pub fn look(&self, id: &str) -> Branding {
        let own = self.own_looks.get(id).cloned().unwrap_or_default();
        let sent = self.agent_look(id);
        let pick = |own: Option<String>, sent: Option<String>| own.or(sent).filter(|v| !v.is_empty());
        Branding {
            logo: pick(own.logo, sent.logo),
            accent: pick(own.accent, sent.accent),
            welcome: pick(own.welcome, sent.welcome),
        }
    }

    /// The accent colour while this agent is selected; `None` leaves it to the theme.
    ///
    /// A colour the user set for this agent comes first, then the user's own theme or accent.
    /// The agent's colour only replaces the default look.
    pub fn accent_for(&self, id: Option<&str>) -> Option<String> {
        let own = id.and_then(|id| self.own_looks.get(id)?.accent.clone());
        match own {
            Some(own) if !own.is_empty() => Some(own),
            _ if self.accent.is_some() || self.theme_name.is_some() => self.accent.clone(),
            _ => id.and_then(|id| self.look(id).accent),
        }
    }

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

    /// What goes into the file: tokens the keychain has (or is about to have) stay out.
    fn for_disk(&self) -> Self {
        let mut disk = self.clone();
        for connection in &mut disk.connections {
            let unsaved = self.unsaved_tokens.contains(&connection.id);
            if let ConnectionKind::Http { token, keychain, .. } = &mut connection.kind
                && (*keychain || unsaved)
            {
                *token = None;
            }
        }
        disk
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(&self.for_disk()).map_err(std::io::Error::other)?;
        write_private(&tmp, &text)?;
        std::fs::rename(tmp, path)
    }

    pub fn connection(&self, id: &str) -> Option<&Connection> {
        self.connections.iter().find(|c| c.id == id)
    }
}

/// Write a file only the user can read: without a keychain it holds tokens.
fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    #[cfg(unix)] // an existing file keeps its old mode
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    file.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tokens_without_a_keychain_reach_the_file() {
        let agent = |id: &str, keychain| Connection {
            kind: ConnectionKind::Http { url: id.into(), token: Some(format!("{id}-token")), keychain },
            ..Connection::http(id, id)
        };
        let settings = Settings {
            connections: vec![agent("stored", true), agent("moving", false), agent("plain", false)],
            unsaved_tokens: HashSet::from(["moving".to_string()]),
            ..Settings::default()
        };
        let json = serde_json::to_string(&settings.for_disk()).expect("json");
        assert!(!json.contains("stored-token") && !json.contains("moving-token"), "{json}");
        let back: Settings = serde_json::from_str(&json).expect("back");
        assert!(back.connections[0].in_keychain() && !back.connections[1].in_keychain());
        assert_eq!(back.connections[2].token(), Some("plain-token"));
        // Written by 0.1.0, which knew no keychain.
        let old: Connection =
            serde_json::from_str(r#"{"id":"u","name":"n","kind":"http","url":"u","token":"t"}"#)
                .expect("old");
        assert!(old.token() == Some("t") && !old.in_keychain());
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let path = std::env::temp_dir().join(format!("sewana-private-{}", std::process::id()));
        std::fs::write(&path, "readable by others").expect("write");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("mode");
        write_private(&path, "secret").expect("write private");
        let mode = std::fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!((mode, std::fs::read_to_string(&path).expect("read").as_str()), (0o600, "secret"));
        let _ = std::fs::remove_file(&path);
    }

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
