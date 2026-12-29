//! Persistent custom external tool commands and pinned Windows Shell context menu ordering
//! (`OP-P2-03`).

use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::model::{ContextMenuPinConfig, CustomExternalCommand, ShellMenuItem};

use super::context_menu::clean_menu_separators;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PersistedCustomCommands {
    #[serde(default)]
    commands: Vec<CustomExternalCommand>,
    #[serde(default)]
    pins: ContextMenuPinConfig,
}

/// Atomically persisted JSON store for user-defined custom commands and shell context menu pins.
#[derive(Debug, Clone)]
pub struct CustomCommandsStore {
    path: PathBuf,
    commands: Vec<CustomExternalCommand>,
    pins: ContextMenuPinConfig,
}

impl CustomCommandsStore {
    /// Loads the store from `path`, initializing an empty store when `path` does not exist.
    pub fn load(path: PathBuf) -> io::Result<Self> {
        if !path.exists() {
            return Ok(Self::empty(path));
        }
        let raw = fs::read_to_string(&path)?;
        if raw.trim().is_empty() {
            return Ok(Self::empty(path));
        }
        let persisted: PersistedCustomCommands = serde_json::from_str(&raw).map_err(|err| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid custom commands JSON: {err}"),
            )
        })?;
        Ok(Self {
            path,
            commands: persisted.commands,
            pins: persisted.pins,
        })
    }

    /// Creates an empty in-memory store bound to `path` without touching disk until [`Self::save`].
    #[must_use]
    pub fn empty(path: PathBuf) -> Self {
        Self {
            path,
            commands: Vec::new(),
            pins: ContextMenuPinConfig::default(),
        }
    }

    /// Returns all registered custom external commands.
    #[must_use]
    pub fn commands(&self) -> &[CustomExternalCommand] {
        &self.commands
    }

    /// Returns the persisted shell context menu pin and ordering configuration.
    #[must_use]
    pub fn pins(&self) -> &ContextMenuPinConfig {
        &self.pins
    }

    /// Inserts or replaces a custom command matched by `cmd.id` and persists atomically.
    pub fn upsert_command(&mut self, cmd: CustomExternalCommand) -> io::Result<()> {
        if let Some(existing) = self.commands.iter_mut().find(|item| item.id == cmd.id) {
            *existing = cmd;
        } else {
            self.commands.push(cmd);
        }
        self.save()
    }

    /// Removes the custom command with `id` and persists atomically. Returns `true` if removed.
    pub fn remove_command(&mut self, id: &str) -> io::Result<bool> {
        let before = self.commands.len();
        self.commands.retain(|item| item.id != id);
        let removed = self.commands.len() < before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    /// Replaces the context menu pin configuration and persists atomically.
    pub fn set_pins(&mut self, pins: ContextMenuPinConfig) -> io::Result<()> {
        self.pins = pins;
        self.save()
    }

    /// Adds `key` to `pinned_shell_items` if not already present (case-insensitive) and saves.
    pub fn pin_shell_item(&mut self, key: String) -> io::Result<()> {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        if !self
            .pins
            .pinned_shell_items
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(trimmed))
        {
            self.pins.pinned_shell_items.push(trimmed.to_owned());
            self.save()?;
        }
        Ok(())
    }

    /// Removes `key` from `pinned_shell_items` (case-insensitive) and saves.
    pub fn unpin_shell_item(&mut self, key: &str) -> io::Result<bool> {
        let before = self.pins.pinned_shell_items.len();
        self.pins
            .pinned_shell_items
            .retain(|existing| !existing.eq_ignore_ascii_case(key));
        let removed = self.pins.pinned_shell_items.len() < before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    /// Atomically persists the store to disk via temporary sibling file + rename.
    pub fn save(&self) -> io::Result<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let payload = PersistedCustomCommands {
            commands: self.commands.clone(),
            pins: self.pins.clone(),
        };
        let serialized = serde_json::to_string_pretty(&payload).map_err(|err| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("failed to serialize custom commands store: {err}"),
            )
        })?;
        let tmp_name = format!(
            "{}.tmp.{}",
            self.path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("custom_commands.json"),
            std::process::id()
        );
        let tmp_path = self.path.with_file_name(tmp_name);
        fs::write(&tmp_path, serialized)?;
        if let Err(rename_err) = fs::rename(&tmp_path, &self.path) {
            if self.path.exists() {
                fs::remove_file(&self.path)?;
                fs::rename(&tmp_path, &self.path)?;
            } else {
                let _ = fs::remove_file(&tmp_path);
                return Err(rename_err);
            }
        }
        Ok(())
    }
}

/// Expands `{path}`, `{dir}`, `{name}`, `{stem}`, and `{ext}` placeholders in `cmd.args_template`
/// using a single-pass scanner so target path contents can never trigger recursive expansion.
#[must_use]
pub fn expand_command_args(cmd: &CustomExternalCommand, target_path: &Path) -> Vec<String> {
    let full_path = target_path.to_string_lossy().into_owned();
    let dir_path = if target_path.is_dir() {
        target_path
    } else {
        target_path.parent().unwrap_or(target_path)
    }
    .to_string_lossy()
    .into_owned();
    let name = target_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_owned();
    let stem = target_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_owned();
    let ext = target_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_owned();

    cmd.args_template
        .iter()
        .map(|arg| expand_single_template(arg, &full_path, &dir_path, &name, &stem, &ext))
        .collect()
}

fn expand_single_template(
    template: &str,
    path: &str,
    dir: &str,
    name: &str,
    stem: &str,
    ext: &str,
) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open_idx) = rest.find('{') {
        out.push_str(&rest[..open_idx]);
        let after_open = &rest[open_idx..];
        let matched = [
            ("{path}", path),
            ("{dir}", dir),
            ("{name}", name),
            ("{stem}", stem),
            ("{ext}", ext),
        ]
        .into_iter()
        .find_map(|(token, value)| {
            after_open
                .strip_prefix(token)
                .map(|tail| (value, tail))
        });

        if let Some((value, tail)) = matched {
            out.push_str(value);
            rest = tail;
        } else {
            out.push('{');
            rest = &after_open[1..];
        }
    }
    out.push_str(rest);
    out
}

/// Filters `commands` applicable to `path` (`is_dir`) and sorts them by
/// `(pinned desc, sort_order asc, label asc)`.
#[must_use]
pub fn matching_commands_for_entry(
    commands: &[CustomExternalCommand],
    path: &Path,
    is_dir: bool,
) -> Vec<CustomExternalCommand> {
    let file_ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.trim_start_matches('.').to_ascii_lowercase())
        .unwrap_or_default();

    let mut matched: Vec<CustomExternalCommand> = commands
        .iter()
        .filter(|cmd| {
            if is_dir {
                cmd.allow_dirs
            } else if cmd.extensions.is_empty() {
                true
            } else {
                !file_ext.is_empty()
                    && cmd.extensions.iter().any(|allowed| {
                        allowed
                            .trim()
                            .trim_start_matches('.')
                            .eq_ignore_ascii_case(&file_ext)
                    })
            }
        })
        .cloned()
        .collect();

    matched.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| a.sort_order.cmp(&b.sort_order))
            .then_with(|| {
                a.label
                    .to_ascii_lowercase()
                    .cmp(&b.label.to_ascii_lowercase())
            })
            .then_with(|| a.id.cmp(&b.id))
    });
    matched
}

/// Partitions and orders Windows Shell context menu items into `(pinned_top_level, remaining_submenu)`
/// according to `pins`.
#[must_use]
pub fn apply_shell_menu_pins_and_order(
    items: &[ShellMenuItem],
    pins: &ContextMenuPinConfig,
) -> (Vec<ShellMenuItem>, Vec<ShellMenuItem>) {
    let mut pinned: Vec<(usize, usize, ShellMenuItem)> = Vec::new();
    let mut remaining: Vec<(Option<usize>, usize, ShellMenuItem)> = Vec::new();

    for (orig_idx, item) in items.iter().enumerate() {
        if item.is_separator {
            remaining.push((None, orig_idx, item.clone()));
            continue;
        }
        if let Some(pin_rank) = find_key_rank(&pins.pinned_shell_items, item) {
            pinned.push((pin_rank, orig_idx, item.clone()));
        } else {
            let order_rank = find_key_rank(&pins.ordered_shell_items, item);
            remaining.push((order_rank, orig_idx, item.clone()));
        }
    }

    pinned.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let pinned_out: Vec<ShellMenuItem> = pinned.into_iter().map(|(_, _, item)| item).collect();

    let remaining_out = if pins.ordered_shell_items.is_empty() {
        clean_menu_separators(remaining.into_iter().map(|(_, _, item)| item).collect())
    } else {
        remaining.sort_by(|a, b| match (a.0, b.0) {
            (Some(ra), Some(rb)) => ra.cmp(&rb).then_with(|| a.1.cmp(&b.1)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => a.1.cmp(&b.1),
        });
        clean_menu_separators(remaining.into_iter().map(|(_, _, item)| item).collect())
    };

    (pinned_out, remaining_out)
}

fn find_key_rank(keys: &[String], item: &ShellMenuItem) -> Option<usize> {
    keys.iter().position(|key| {
        let trimmed = key.trim();
        !trimmed.is_empty()
            && (item.id.eq_ignore_ascii_case(trimmed) || item.label.eq_ignore_ascii_case(trimmed))
    })
}

/// Launches `cmd.executable` directly with expanded argv (never via `cmd /C` shell interpolation).
pub fn execute_custom_command(cmd: &CustomExternalCommand, target_path: &Path) -> io::Result<()> {
    let exe = cmd.executable.trim();
    if exe.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "custom command executable path is empty",
        ));
    }
    let args = expand_command_args(cmd, target_path);
    let work_dir = if target_path.is_dir() {
        Some(target_path)
    } else {
        target_path.parent().filter(|p| !p.as_os_str().is_empty())
    };

    let mut process = Command::new(exe);
    process.args(&args);
    if let Some(dir) = work_dir
        && dir.is_dir()
    {
        process.current_dir(dir);
    }
    process.spawn()?;
    Ok(())
}
