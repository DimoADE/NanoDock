use std::path::{Path, PathBuf};

use crate::window_tracker::{
    PinnedShortcut, normalize_app_id, normalize_path_key,
};
use crate::{Result, ShellWin32Error};

use super::dedup::{PinDeduper, deduplicate_pins_in_place};
use super::json::{JsonCursor, atomic_write_json_file, json_escape_str};

/// Persistent Dock pin list backed by `%APPDATA%\rune-mac-shell\dock_pins.json`.
///
/// Seeds once from Windows Taskbar pinned shortcuts plus up to 10 deduplicated recently used
/// applications. Desktop import is strictly opt-in; a saved empty list is an explicit choice.
#[derive(Debug, Clone)]
pub struct PinStore {
    path: PathBuf,
    pins: Vec<PinnedShortcut>,
}

impl PinStore {
    /// Returns the default `%APPDATA%\rune-mac-shell\dock_pins.json` storage path.
    pub fn default_path() -> Option<PathBuf> {
        let appdata = std::env::var_os("APPDATA")?;
        Some(
            PathBuf::from(appdata)
                .join("rune-mac-shell")
                .join("dock_pins.json"),
        )
    }

    /// Resolve redirected user and public desktops through the existing application indexer.
    pub fn desktop_apps() -> Vec<PinnedShortcut> {
        use crate::drop_target::{DroppedPin, resolve_dropped_pin};
        use crate::indexer::{SpotlightIndexer, scan_app_roots};
        let roots = SpotlightIndexer::default_scan_roots()
            .into_iter()
            .filter(|root| root.is_desktop)
            .collect::<Vec<_>>();
        scan_app_roots(&roots)
            .into_iter()
            .filter_map(|entry| {
                let path = entry.launch_path?;
                if path.extension()?.eq_ignore_ascii_case("appref-ms") {
                    return Some(PinnedShortcut {
                        app_id: normalize_path_key(&path),
                        title: entry.title,
                        exe_path: None,
                        launch_path: path,
                        profile_directory: None,
                    });
                }
                match resolve_dropped_pin(&path)? {
                    DroppedPin::App(app) => Some(app),
                    DroppedPin::Folder(_) => None,
                }
            })
            .collect()
    }

    pub fn import_desktop_apps(&mut self, apps: Vec<PinnedShortcut>) -> Result<bool> {
        let before = self.pins.len();
        for app in apps {
            if !self.contains_shortcut(&app) {
                self.pins.push(app);
            }
        }
        if self.pins.len() == before {
            return Ok(false);
        }
        if let Err(error) = self.save() {
            self.pins.truncate(before);
            return Err(error);
        }
        Ok(true)
    }

    /// Returns Windows Taskbar pinned `.lnk` shortcuts for manual import in Settings.
    pub fn taskbar_pinned_apps() -> Vec<PinnedShortcut> {
        crate::window_tracker::load_pinned_taskbar_shortcuts()
    }

    /// Returns the deduplicated "Taskbar pinned + top 10 frequent apps" list (with Finder first).
    pub fn taskbar_and_recent_apps() -> Vec<PinnedShortcut> {
        super::seed::seed_default_dock_pins()
    }

    /// Builds a fresh Dock pin list for the given `preferences.dock_source` (`0..=2`).
    pub fn seed_for_source(source: u32) -> Vec<PinnedShortcut> {
        super::seed::seed_dock_pins_for_source(source)
    }

    /// Replaces the entire persisted pin list atomically (rolling back on save failure).
    pub fn replace_pins(&mut self, mut pins: Vec<PinnedShortcut>) -> Result<bool> {
        let _ = deduplicate_pins_in_place(&mut pins);
        if self.pins == pins {
            return Ok(false);
        }
        let previous = std::mem::replace(&mut self.pins, pins);
        if let Err(error) = self.save() {
            self.pins = previous;
            return Err(error);
        }
        Ok(true)
    }

    pub fn load_or_seed() -> Self {
        Self::load_or_seed_for_source(0)
    }

    /// Loads `%APPDATA%\rune-mac-shell\dock_pins.json` or seeds according to `dock_source` (`0..=2`).
    pub fn load_or_seed_for_source(dock_source: u32) -> Self {
        let path = Self::default_path()
            .unwrap_or_else(|| PathBuf::from("rune-mac-shell-dock-pins.json"));
        Self::load_or_seed_at(path, move || super::seed::seed_dock_pins_for_source(dock_source))
    }

    /// Loads from a custom `path`, or runs `seed_fn` to initialize and persist if missing.
    /// Automatically self-heals duplicate entries (e.g. legacy `Finder` + `File Explorer.lnk`
    /// pairs or Squirrel/MSIX duplicates) on load.
    pub fn load_or_seed_at<F>(path: PathBuf, seed_fn: F) -> Self
    where
        F: FnOnce() -> Vec<PinnedShortcut>,
    {
        if path.exists()
            && let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(mut pins) = decode_pins_json(&text)
        {
            let cleaned = deduplicate_pins_in_place(&mut pins);
            let store = Self { path, pins };
            if cleaned {
                nano_core::log_if_err!(store.save(), "shell-win32::dock_store::pins", "persist deduplicated pins");
            }
            return store;
        }

        let mut pins = seed_fn();
        let _ = deduplicate_pins_in_place(&mut pins);
        let store = Self { path, pins };
        nano_core::log_if_err!(store.save(), "shell-win32::dock_store::pins", "persist seeded pins");
        store
    }

    /// Atomically persists the current pin list to disk as UTF-8 JSON by writing to a sibling
    /// temp file and replacing the target via `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`.
    pub fn save(&self) -> Result<()> {
        atomic_write_json_file(&self.path, &encode_pins_json(&self.pins), "dock_pins.json")
    }

    /// Returns `true` if `app_id` (case-insensitive) is currently pinned.
    pub fn is_pinned(&self, app_id: &str) -> bool {
        let target = normalize_app_id(app_id);
        if target.is_empty() {
            return false;
        }
        self.pins.iter().any(|p| {
            normalize_app_id(&p.app_id) == target
                || p.exe_path
                    .as_deref()
                    .is_some_and(|e| normalize_path_key(e) == target)
        })
    }

    /// Pins `shortcut` if not already present and persists to disk.
    /// Returns `Ok(true)` if newly added, `Ok(false)` if already pinned.
    pub fn pin_app(&mut self, shortcut: PinnedShortcut) -> Result<bool> {
        if self.contains_shortcut(&shortcut) {
            return Ok(false);
        }

        self.pins.push(shortcut);
        if let Err(error) = self.save() {
            self.pins.pop();
            return Err(error);
        }
        Ok(true)
    }

    /// Pins `shortcut` at pinned slot `index` (clamped to the end) if not already present, e.g.
    /// when a running/recent Dock icon is dropped between two pinned icons, and atomically
    /// persists the list (rolling the in-memory insert back if the write fails).
    /// Returns `Ok(true)` if newly inserted, `Ok(false)` if already pinned (no disk I/O).
    pub fn pin_app_at(&mut self, shortcut: PinnedShortcut, index: usize) -> Result<bool> {
        if self.contains_shortcut(&shortcut) {
            return Ok(false);
        }
        let at = index.min(self.pins.len());
        self.pins.insert(at, shortcut);
        if let Err(err) = self.save() {
            self.pins.remove(at);
            return Err(err);
        }
        Ok(true)
    }

    /// Returns `true` when `shortcut` matches an existing pin by Explorer unification, normalized
    /// `app_id`/AUMID, `exe_path`, MSIX package family, Squirrel stub, known alias family, or
    /// `launch_path` (strictly respecting Chromium-style `profile_directory`).
    fn contains_shortcut(&self, shortcut: &PinnedShortcut) -> bool {
        PinDeduper::from_pins(&self.pins).contains(shortcut)
    }

    /// Unpins `app_id` (case-insensitive) and persists to disk.
    /// Returns `Ok(true)` if an entry was removed, `Ok(false)` if not found.
    pub fn unpin_app(&mut self, app_id: &str) -> Result<bool> {
        let target = normalize_app_id(app_id);
        let before = self.pins.clone();
        self.pins.retain(|p| {
            let id_match = normalize_app_id(&p.app_id) == target;
            let exe_match = p
                .exe_path
                .as_deref()
                .is_some_and(|e| normalize_path_key(e) == target);
            !(id_match || exe_match)
        });
        if self.pins.len() != before.len() {
            if let Err(error) = self.save() {
                self.pins = before;
                return Err(error);
            }
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Moves the pinned shortcut at `from_idx` to `to_idx` (shifting intermediate slots so
    /// relative order of sibling pins is preserved) and atomically persists the updated list.
    ///
    /// - Returns `Ok(true)` when the slot order changed and was atomically saved to disk.
    /// - Returns `Ok(false)` without performing any disk I/O when `from_idx == to_idx` (in bounds).
    /// - Returns `Err(ShellWin32Error::InvalidState(_))` without mutating state or writing to disk
    ///   when either index is out of bounds (`>= self.pins.len()`).
    pub fn move_pin(&mut self, from_idx: usize, to_idx: usize) -> Result<bool> {
        let len = self.pins.len();
        if from_idx >= len || to_idx >= len {
            return Err(ShellWin32Error::InvalidState(format!(
                "move_pin index out of bounds: from_idx={from_idx}, to_idx={to_idx}, len={len}"
            )));
        }
        if from_idx == to_idx {
            return Ok(false);
        }
        let item = self.pins.remove(from_idx);
        self.pins.insert(to_idx, item);
        if let Err(err) = self.save() {
            let rollback = self.pins.remove(to_idx);
            self.pins.insert(from_idx, rollback);
            return Err(err);
        }
        Ok(true)
    }

    /// Returns the ordered slice of pinned shortcuts.
    pub fn pins(&self) -> &[PinnedShortcut] {
        &self.pins
    }

    /// Returns the backing JSON file path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Serializes pinned shortcuts into formatted UTF-8 JSON.
pub fn encode_pins_json(pins: &[PinnedShortcut]) -> String {
    let mut out = String::from("[\n");
    for (idx, pin) in pins.iter().enumerate() {
        out.push_str("  {\n");
        out.push_str("    \"app_id\": ");
        json_escape_str(&pin.app_id, &mut out);
        out.push_str(",\n    \"title\": ");
        json_escape_str(&pin.title, &mut out);
        out.push_str(",\n    \"exe_path\": ");
        match &pin.exe_path {
            Some(p) => json_escape_str(&p.to_string_lossy(), &mut out),
            None => out.push_str("null"),
        }
        out.push_str(",\n    \"launch_path\": ");
        json_escape_str(&pin.launch_path.to_string_lossy(), &mut out);
        if let Some(ref prof) = pin.profile_directory {
            out.push_str(",\n    \"profile_directory\": ");
            json_escape_str(prof, &mut out);
        }
        out.push_str("\n  }");
        if idx + 1 < pins.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("]\n");
    out
}

/// Parses pinned shortcuts from UTF-8 JSON produced by [`encode_pins_json`].
pub fn decode_pins_json(input: &str) -> Result<Vec<PinnedShortcut>> {
    let mut cur = JsonCursor::new(input);
    cur.expect_byte(b'[')?;
    let mut out = Vec::new();
    if cur.peek() == Some(b']') {
        return Ok(out);
    }

    loop {
        cur.expect_byte(b'{')?;
        let mut app_id = String::new();
        let mut title = String::new();
        let mut exe_path: Option<PathBuf> = None;
        let mut launch_path: Option<PathBuf> = None;
        let mut profile_directory: Option<String> = None;

        if cur.peek() != Some(b'}') {
            loop {
                let key = cur.parse_string()?;
                cur.expect_byte(b':')?;
                match key.as_str() {
                    "app_id" => app_id = cur.parse_string()?,
                    "title" => title = cur.parse_string()?,
                    "exe_path" => exe_path = cur.parse_optional_string()?.map(PathBuf::from),
                    "launch_path" => {
                        launch_path = cur.parse_optional_string()?.map(PathBuf::from);
                    }
                    "profile_directory" => profile_directory = cur.parse_optional_string()?,
                    _ => cur.skip_unknown_value()?,
                }
                match cur.peek() {
                    Some(b',') => cur.pos += 1,
                    Some(b'}') => break,
                    _ => {
                        return Err(ShellWin32Error::InvalidState(
                            "expected ',' or '}' in pin object".into(),
                        ));
                    }
                }
            }
        }
        cur.expect_byte(b'}')?;

        if let Some(lp) = launch_path {
            out.push(PinnedShortcut {
                app_id,
                title,
                exe_path,
                launch_path: lp,
                profile_directory,
            });
        }

        match cur.peek() {
            Some(b',') => cur.pos += 1,
            Some(b']') => break,
            _ => {
                return Err(ShellWin32Error::InvalidState(
                    "expected ',' or ']' in pin array".into(),
                ));
            }
        }
    }

    Ok(out)
}
