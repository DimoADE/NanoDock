//! Display-mode and fullscreen/maximized app-shielding policy helpers for [`NanoIslandPreferences`].

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::island::NanoIslandPreferences;

/// Maximum number of user-added shield application process names retained after normalization.
pub const MAX_ISLAND_SHIELD_APPS: usize = 128;
/// Maximum number of dismissed auto-detected game process names retained after normalization.
pub const MAX_ISLAND_SHIELD_IGNORED_GAMES: usize = 128;

/// Display & auto-hide mode for NanoIsland.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IslandDisplayMode {
    /// Auto-hide to the edge trigger strip (`HiddenEdge`) when idle (`0`).
    AutoHide = 0,
    /// Always visible in compact form unless shielded by the app shield list (`1`).
    AlwaysShow = 1,
    /// Visible normally; collapse to the edge trigger strip (`HiddenEdge`) when a fullscreen
    /// application or game runs on the island's monitor (`2`).
    #[default]
    HideInFullscreen = 2,
}

impl IslandDisplayMode {
    /// Converts a settings choice index (`0`=AutoHide, `1`=AlwaysShow, `2`=HideInFullscreen)
    /// into [`Self`].
    #[inline]
    #[must_use]
    pub const fn from_choice_index(raw: u32) -> Self {
        match raw {
            0 => Self::AutoHide,
            1 => Self::AlwaysShow,
            _ => Self::HideInFullscreen,
        }
    }

    /// Converts [`Self`] into its settings choice index (`0..=2`).
    #[inline]
    #[must_use]
    pub const fn to_choice_index(self) -> usize {
        self as usize
    }
}

/// Extracts a trimmed executable basename from either a bare process name (`"vlc.exe"`) or a
/// full file path (`"C:\\Program Files\\VideoLAN\\VLC\\vlc.exe"`).
#[must_use]
pub fn normalize_shield_exe_name(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let basename = trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .trim();
    basename.to_owned()
}

pub(crate) fn normalize_shield_exe_list(list: &mut Vec<String>, max_len: usize) {
    let mut seen = HashSet::new();
    list.retain_mut(|entry| {
        *entry = normalize_shield_exe_name(entry);
        !entry.is_empty() && seen.insert(entry.to_ascii_lowercase())
    });
    list.truncate(max_len);
}

impl NanoIslandPreferences {
    /// Returns the effective [`IslandDisplayMode`] derived from `(auto_hide, hide_in_fullscreen)`.
    #[inline]
    #[must_use]
    pub const fn display_mode(&self) -> IslandDisplayMode {
        if self.auto_hide {
            IslandDisplayMode::AutoHide
        } else if self.hide_in_fullscreen {
            IslandDisplayMode::HideInFullscreen
        } else {
            IslandDisplayMode::AlwaysShow
        }
    }

    /// Sets the [`IslandDisplayMode`] and synchronizes the backing `auto_hide` and
    /// `hide_in_fullscreen` fields for full JSON backward compatibility.
    #[inline]
    pub fn set_display_mode(&mut self, mode: IslandDisplayMode) {
        match mode {
            IslandDisplayMode::AutoHide => {
                self.auto_hide = true;
                self.hide_in_fullscreen = true;
            }
            IslandDisplayMode::AlwaysShow => {
                self.auto_hide = false;
                self.hide_in_fullscreen = false;
            }
            IslandDisplayMode::HideInFullscreen => {
                self.auto_hide = false;
                self.hide_in_fullscreen = true;
            }
        }
    }

    /// Returns `true` when `exe_name` matches a user-added entry in [`Self::shield_apps`]
    /// (ASCII case-insensitive basename comparison).
    #[must_use]
    pub fn is_shield_app(&self, exe_name: &str) -> bool {
        let needle = normalize_shield_exe_name(exe_name);
        if needle.is_empty() {
            return false;
        }
        self.shield_apps
            .iter()
            .any(|entry| entry.eq_ignore_ascii_case(&needle))
    }

    /// Returns `true` when `exe_name` was explicitly dismissed from auto-detected game shielding.
    #[must_use]
    pub fn is_ignored_shield_game(&self, exe_name: &str) -> bool {
        let needle = normalize_shield_exe_name(exe_name);
        if needle.is_empty() {
            return false;
        }
        self.shield_ignored_games
            .iter()
            .any(|entry| entry.eq_ignore_ascii_case(&needle))
    }

    /// Adds `exe_or_path` to [`Self::shield_apps`] (deduplicated case-insensitively) and clears it
    /// from [`Self::shield_ignored_games`] if previously dismissed. Returns `true` when added.
    pub fn add_shield_app(&mut self, exe_or_path: &str) -> bool {
        let name = normalize_shield_exe_name(exe_or_path);
        if name.is_empty() {
            return false;
        }
        self.shield_ignored_games
            .retain(|entry| !entry.eq_ignore_ascii_case(&name));
        if self
            .shield_apps
            .iter()
            .any(|entry| entry.eq_ignore_ascii_case(&name))
        {
            return false;
        }
        if self.shield_apps.len() >= MAX_ISLAND_SHIELD_APPS {
            return false;
        }
        self.shield_apps.push(name);
        true
    }

    /// Removes `exe_name` from [`Self::shield_apps`] (case-insensitive).
    pub fn remove_shield_app(&mut self, exe_name: &str) {
        let needle = normalize_shield_exe_name(exe_name);
        if needle.is_empty() {
            return;
        }
        self.shield_apps
            .retain(|entry| !entry.eq_ignore_ascii_case(&needle));
    }

    /// Dismisses an auto-detected game executable from shielding by recording it in
    /// [`Self::shield_ignored_games`] (and removing any duplicate user entry).
    pub fn ignore_auto_detected_shield_game(&mut self, exe_name: &str) {
        let name = normalize_shield_exe_name(exe_name);
        if name.is_empty() {
            return;
        }
        self.shield_apps
            .retain(|entry| !entry.eq_ignore_ascii_case(&name));
        if !self
            .shield_ignored_games
            .iter()
            .any(|entry| entry.eq_ignore_ascii_case(&name))
            && self.shield_ignored_games.len() < MAX_ISLAND_SHIELD_IGNORED_GAMES
        {
            self.shield_ignored_games.push(name);
        }
    }

    /// Clears [`Self::shield_ignored_games`] so all auto-detected games participate again.
    pub fn restore_ignored_shield_games(&mut self) {
        self.shield_ignored_games.clear();
    }
}
