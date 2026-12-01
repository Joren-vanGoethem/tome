//! User settings, stored as JSON and saved immediately on change
//! instead of only on exit.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub const DURATION_STEP_SECS: u32 = 5;
pub const MIN_SKIP_SECS: u32 = 5;
pub const MAX_SKIP_SECS: u32 = 120;

/// Colour scheme. `System` follows the freedesktop portal setting when the
/// compositor provides one (Hyprland: xdg-desktop-portal-hyprland/-gtk).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub first_launch: bool,
    pub replay: bool,
    pub autoscan: bool,
    pub swap_author_reader: bool,
    pub volume: f32,
    pub prefer_external_cover: bool,
    pub hide_offline: bool,
    pub rewind_secs: u32,
    pub forward_secs: u32,
    pub theme: Theme,
    pub window_width: f32,
    pub window_height: f32,
    pub window_maximized: bool,
    /// Serve the library to other devices (desktop).
    pub share_enabled: bool,
    /// Access key of the share server; created on first use.
    pub share_key: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            first_launch: true,
            replay: false,
            autoscan: false,
            swap_author_reader: false,
            volume: 1.0,
            prefer_external_cover: false,
            hide_offline: false,
            rewind_secs: 15,
            forward_secs: 30,
            theme: Theme::System,
            window_width: 1100.0,
            window_height: 700.0,
            window_maximized: false,
            share_enabled: false,
            share_key: String::new(),
        }
    }
}

impl Settings {
    /// Clamps values a hand-edited file may have put out of range.
    fn sanitized(mut self) -> Self {
        self.volume = self.volume.clamp(0.0, 1.0);
        self.rewind_secs = self.rewind_secs.clamp(MIN_SKIP_SECS, MAX_SKIP_SECS);
        self.forward_secs = self.forward_secs.clamp(MIN_SKIP_SECS, MAX_SKIP_SECS);
        self
    }
}

/// Settings bound to their file.
pub struct SettingsStore {
    path: PathBuf,
    pub values: Settings,
}

impl SettingsStore {
    /// Loads the file; a missing or unreadable file yields defaults.
    pub fn load(path: &Path) -> Self {
        let values = fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Settings>(&text).ok())
            .unwrap_or_default()
            .sanitized();
        SettingsStore {
            path: path.to_path_buf(),
            values,
        }
    }

    /// Writes atomically (temp file + rename).
    pub fn save(&self) -> Result<()> {
        let text = serde_json::to_string_pretty(&self.values)?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, text).with_context(|| format!("cannot write {}", tmp.display()))?;
        fs::rename(&tmp, &self.path).context("cannot replace settings file")?;
        Ok(())
    }

    /// Applies a change and saves it; logs instead of failing the caller.
    pub fn update(&mut self, change: impl FnOnce(&mut Settings)) {
        let before = self.values.clone();
        change(&mut self.values);
        self.values = self.values.clone().sanitized();
        if self.values == before {
            return;
        }
        if let Err(err) = self.save() {
            log::warn!("saving settings failed: {err:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_partial_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"rewind_secs": 500, "replay": true}"#).expect("write");
        let mut store = SettingsStore::load(&path);
        assert_eq!(store.values.rewind_secs, MAX_SKIP_SECS);
        assert!(store.values.replay);
        assert_eq!(store.values.forward_secs, 30);
        store.update(|s| s.volume = 0.5);
        assert_eq!(SettingsStore::load(&path).values.volume, 0.5);
    }
}
