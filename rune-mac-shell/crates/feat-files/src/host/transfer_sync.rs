//! Optimistic source removal, multi-path post-transfer highlighting, scroll-into-view triggering,
//! and cross-window synchronization for NanoFiles move/copy operations.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Weak};

use shell_files::{BrowseLocation, ConflictPolicy};

use crate::ui::NanoFilesState;

use super::controller::FilesWindowController;
use super::workspace::normalize_win_path_key;

/// Pending post-load highlight request scoped to a target directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PendingSelect {
    /// Normalized lowercase Windows path key of the target directory (empty matches parent of paths).
    pub(super) dir_key: String,
    /// Target file/folder paths to highlight once the directory listing loads.
    pub(super) paths: Vec<PathBuf>,
    /// `true` once confirmed by a finished transfer (with actual `created_paths`) or an explicit
    /// reveal/create call. When `false` (pre-registered before transfer completion), an in-flight
    /// snapshot that does not contain the paths yet will not prematurely clear this request.
    pub(super) confirmed: bool,
}

impl PendingSelect {
    pub(super) fn single(path: PathBuf) -> Self {
        let dir_key = path
            .parent()
            .map(normalize_win_path_key)
            .unwrap_or_default();
        Self {
            dir_key,
            paths: vec![path],
            confirmed: true,
        }
    }

    #[cfg(test)]
    pub(super) fn for_dir(dir: &Path, paths: Vec<PathBuf>, confirmed: bool) -> Self {
        Self {
            dir_key: normalize_win_path_key(dir),
            paths,
            confirmed,
        }
    }
}

/// Outcome of reconciling a tab's loaded entries against an active [`PendingSelect`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PendingSelectOutcome {
    /// No pending selection applied to this tab; keep any pending request intact.
    Untouched,
    /// One or more target paths were matched and selected; consume request and scroll into view.
    Matched,
    /// Directory matched a confirmed request, but none of its paths exist; consume the stale request.
    ConsumedEmpty,
}

impl FilesWindowController {
    pub(super) fn next_scroll_nonce(&mut self) -> u64 {
        self.next_scroll_nonce = self.next_scroll_nonce.wrapping_add(1).max(1);
        self.next_scroll_nonce
    }

    /// Unified entry point for async move/copy transfers across drag-and-drop, clipboard paste,
    /// conflict resolution, Drop Shelf transfers, and "Move to..." dialogs.
    ///
    /// Performs immediate optimistic removal of moved sources across this window and all sibling
    /// windows, pre-registers expected destination highlights for windows viewing `dest_dir`,
    /// and starts the background `FilesEngine` task.
    pub(super) fn start_transfer(
        &mut self,
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        is_move: bool,
        policy: ConflictPolicy,
        state: Option<&mut NanoFilesState>,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if sources.is_empty() || self.engine.is_none() {
            return;
        }
        let expected_dest_paths: Vec<PathBuf> = sources
            .iter()
            .filter_map(|src| src.file_name().map(|name| dest_dir.join(name)))
            .collect();

        if is_move {
            let dirty_tabs = self.optimistically_remove_paths_from_tabs(&sources);
            if let Some(st) = state {
                self.sync_dirty_tabs_after_optimistic_remove(&dirty_tabs, st);
            } else if !dirty_tabs.is_empty() {
                let weak_ui = Weak::clone(self_weak);
                self.handle.update(move |st, _| {
                    if let Some(arc) = weak_ui.upgrade()
                        && let Ok(mut ctrl) = arc.lock()
                    {
                        ctrl.sync_dirty_tabs_after_optimistic_remove(&dirty_tabs, st);
                    }
                });
            }
            super::instances::broadcast_optimistic_remove(self_weak, sources.clone());
        }

        if !expected_dest_paths.is_empty() {
            self.register_pending_select_for_open_dir(&dest_dir, &expected_dest_paths, false);
            super::instances::broadcast_pending_select(
                self_weak,
                dest_dir.clone(),
                expected_dest_paths,
                false,
            );
        }

        let verify = self.ops_v3.verify_after_copy;
        let dest_for_retry = dest_dir.clone();
        if let Some(eng) = self.engine.as_ref() {
            let task_id = if is_move {
                eng.move_items_with_options_async(sources, dest_dir, policy, verify)
            } else {
                eng.copy_items_with_options_async(sources, dest_dir, policy, verify)
            };
            self.ops_v3.transfer_retry_meta.insert(
                task_id,
                super::ops_v3::TransferRetryMeta {
                    kind: if is_move {
                        shell_files::TransferKind::Move
                    } else {
                        shell_files::TransferKind::Copy
                    },
                    dest_dir: Some(dest_for_retry),
                },
            );
        }
    }

    /// Immediately removes `sources` from all open tabs in this controller and updates UI state.
    /// If the background move later fails, cancels, or skips an item, the completion directory
    /// reload restores the untouched source entries automatically.
    pub(super) fn optimistically_remove_paths(
        &mut self,
        sources: &[PathBuf],
        state: &mut NanoFilesState,
    ) {
        if !self.is_open || sources.is_empty() {
            return;
        }
        let dirty_tabs = self.optimistically_remove_paths_from_tabs(sources);
        self.sync_dirty_tabs_after_optimistic_remove(&dirty_tabs, state);
    }

    pub(super) fn optimistically_remove_paths_from_tabs(
        &mut self,
        sources: &[PathBuf],
    ) -> Vec<(usize, usize)> {
        if sources.is_empty() {
            return Vec::new();
        }
        let removed_keys: HashSet<String> = sources
            .iter()
            .map(|p| normalize_win_path_key(p))
            .filter(|k| !k.is_empty())
            .collect();
        if removed_keys.is_empty() {
            return Vec::new();
        }

        let mut dirty_tabs = Vec::new();
        for (pane_idx, pane) in self.panes.iter_mut().enumerate() {
            for (tab_idx, tab) in pane.tabs.iter_mut().enumerate() {
                if !matches!(
                    tab.location,
                    BrowseLocation::Local(_) | BrowseLocation::SearchResults { .. }
                ) {
                    continue;
                }
                let mut changed = false;

                let before_raw = tab.raw_entries.len();
                tab.raw_entries
                    .retain(|e| !removed_keys.contains(&normalize_win_path_key(&e.path)));
                if tab.raw_entries.len() != before_raw {
                    changed = true;
                }

                let before_exp = tab.expanded_dirs.len();
                tab.expanded_dirs.retain(|dir| {
                    let key = normalize_win_path_key(dir);
                    !is_path_or_descendant_removed(&key, &removed_keys)
                });
                if tab.expanded_dirs.len() != before_exp {
                    changed = true;
                }

                let before_map = tab.expanded_children.len();
                tab.expanded_children.retain(|dir, _| {
                    let key = normalize_win_path_key(dir);
                    !is_path_or_descendant_removed(&key, &removed_keys)
                });
                if tab.expanded_children.len() != before_map {
                    changed = true;
                }
                for children in tab.expanded_children.values_mut() {
                    let before_ch = children.len();
                    children.retain(|e| !removed_keys.contains(&normalize_win_path_key(&e.path)));
                    if children.len() != before_ch {
                        changed = true;
                    }
                }

                if changed {
                    tab.selected_paths
                        .retain(|p| !removed_keys.contains(&normalize_win_path_key(p)));
                    if tab.selected_paths.is_empty() {
                        tab.last_anchor_index = None;
                    } else {
                        let first_key = normalize_win_path_key(&tab.selected_paths[0]);
                        tab.last_anchor_index = tab
                            .raw_entries
                            .iter()
                            .position(|e| normalize_win_path_key(&e.path) == first_key);
                    }
                    dirty_tabs.push((pane_idx, tab_idx));
                }
            }
        }
        dirty_tabs
    }

    pub(super) fn sync_dirty_tabs_after_optimistic_remove(
        &mut self,
        dirty_tabs: &[(usize, usize)],
        state: &mut NanoFilesState,
    ) {
        if dirty_tabs.is_empty() {
            return;
        }
        let mut active_dirty = false;
        for &(pane_idx, tab_idx) in dirty_tabs {
            self.sync_pane_tab_into_ui(pane_idx, tab_idx, state);
            let active_idx = self.panes[pane_idx]
                .active_tab
                .min(self.panes[pane_idx].tabs.len().saturating_sub(1));
            if pane_idx == self.active_pane && tab_idx == active_idx {
                active_dirty = true;
                self.sync_extra_watched_dirs(pane_idx);
            }
        }
        if active_dirty {
            self.sync_quick_look_after_reload(state);
            self.sync_inline_preview(state);
        }
    }

    pub(super) fn has_tab_in_dir(&self, dir_key: &str) -> bool {
        if dir_key.is_empty() {
            return false;
        }
        self.panes.iter().any(|pane| {
            pane.tabs.iter().any(|tab| {
                tab.location
                    .local_path()
                    .is_some_and(|p| normalize_win_path_key(p) == dir_key)
            })
        })
    }

    /// Registers a pending selection only when this controller currently has at least one tab
    /// viewing `dest_dir` so unrelated windows never inherit stale highlight requests.
    pub(super) fn register_pending_select_for_open_dir(
        &mut self,
        dest_dir: &Path,
        paths: &[PathBuf],
        confirmed: bool,
    ) {
        if paths.is_empty() {
            return;
        }
        let dir_key = normalize_win_path_key(dest_dir);
        if !self.has_tab_in_dir(&dir_key) {
            return;
        }
        self.pending_select = Some(PendingSelect {
            dir_key,
            paths: paths.to_vec(),
            confirmed,
        });
    }

    /// Clears an unconfirmed optimistic pending selection for `dest_dir` when a transfer finishes
    /// without creating any destination files (e.g., all skipped or cancelled).
    pub(super) fn clear_unconfirmed_pending_select_for_dir(&mut self, dest_dir: &Path) {
        let dir_key = normalize_win_path_key(dest_dir);
        if let Some(pending) = &self.pending_select
            && !pending.confirmed
            && pending.dir_key == dir_key
        {
            self.pending_select = None;
        }
    }

    /// Applies confirmed post-transfer destination paths to this controller: if the active tab
    /// already finished loading `dest_dir` with all `created_paths` present, highlights and
    /// scrolls immediately in place; otherwise stores a confirmed [`PendingSelect`] for the
    /// imminent reload.
    pub(super) fn apply_confirmed_transfer_selection(
        &mut self,
        dest_dir: &Path,
        created_paths: &[PathBuf],
        state: &mut NanoFilesState,
    ) {
        if created_paths.is_empty() {
            self.clear_unconfirmed_pending_select_for_dir(dest_dir);
            return;
        }
        let dir_key = normalize_win_path_key(dest_dir);
        if !self.has_tab_in_dir(&dir_key) {
            return;
        }
        if !state.search_active
            && self.try_select_loaded_paths_in_active_tab(&dir_key, created_paths, state)
        {
            self.pending_select = None;
            return;
        }
        self.pending_select = Some(PendingSelect {
            dir_key,
            paths: created_paths.to_vec(),
            confirmed: true,
        });
    }

    /// Processes finished copy/move transfer metadata from `drain_engine_events`, updating
    /// confirmed destination highlights in this window and across all sibling windows before
    /// directory reloads execute.
    pub(super) fn handle_completed_transfers(
        &mut self,
        completed: Vec<(PathBuf, Vec<PathBuf>)>,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        for (dest_dir, created_paths) in completed {
            if created_paths.is_empty() {
                self.clear_unconfirmed_pending_select_for_dir(&dest_dir);
                super::instances::broadcast_clear_unconfirmed_pending_select(self_weak, dest_dir);
            } else {
                self.apply_confirmed_transfer_selection(&dest_dir, &created_paths, state);
                super::instances::broadcast_pending_select(
                    self_weak,
                    dest_dir,
                    created_paths,
                    true,
                );
            }
        }
    }

    /// Handles a cross-window pending selection broadcast from a sibling NanoFiles window.
    pub(super) fn on_external_pending_select(
        &mut self,
        dest_dir: &Path,
        paths: &[PathBuf],
        confirmed: bool,
        state: &mut NanoFilesState,
    ) {
        if !self.is_open {
            return;
        }
        if confirmed {
            self.apply_confirmed_transfer_selection(dest_dir, paths, state);
        } else {
            self.register_pending_select_for_open_dir(dest_dir, paths, false);
        }
    }

    fn try_select_loaded_paths_in_active_tab(
        &mut self,
        dir_key: &str,
        paths: &[PathBuf],
        state: &mut NanoFilesState,
    ) -> bool {
        let pane_idx = self.active_pane.min(self.panes.len().saturating_sub(1));
        let tab_idx = self.panes[pane_idx]
            .active_tab
            .min(self.panes[pane_idx].tabs.len().saturating_sub(1));
        let wanted: HashSet<String> = paths
            .iter()
            .map(|p| normalize_win_path_key(p))
            .filter(|k| !k.is_empty())
            .collect();
        if wanted.is_empty() {
            return false;
        }

        let (matched_paths, first_idx, already_selected) = {
            let Some(tab) = self.panes[pane_idx].tabs.get(tab_idx) else {
                return false;
            };
            if tab.loading
                || !tab
                    .location
                    .local_path()
                    .is_some_and(|p| normalize_win_path_key(p) == dir_key)
            {
                return false;
            }
            let mut matched = Vec::with_capacity(wanted.len());
            let mut first = None;
            for (idx, entry) in tab.raw_entries.iter().enumerate() {
                let key = normalize_win_path_key(&entry.path);
                if wanted.contains(&key) {
                    first.get_or_insert(idx);
                    matched.push(entry.path.clone());
                }
            }
            if matched.len() < wanted.len() {
                return false;
            }
            let current_keys: HashSet<String> = tab
                .selected_paths
                .iter()
                .map(|p| normalize_win_path_key(p))
                .collect();
            let same_selection = current_keys.len() == wanted.len()
                && wanted.iter().all(|k| current_keys.contains(k));
            (matched, first, same_selection)
        };

        if already_selected {
            return true;
        }
        if let Some(tab) = self.panes[pane_idx].tabs.get_mut(tab_idx) {
            tab.selected_paths = matched_paths;
            tab.last_anchor_index = first_idx;
        }
        self.sync_pane_tab_into_ui(pane_idx, tab_idx, state);
        self.trigger_scroll_to_selection(pane_idx, tab_idx, state);
        self.sync_inline_preview(state);
        true
    }

    /// Computes the visible entry index of the first selected item in `tab_idx` and schedules a
    /// one-shot `pending_scroll_to` so List/Grid/Columns views automatically scroll it into view.
    pub(super) fn trigger_scroll_to_selection(
        &mut self,
        pane_idx: usize,
        tab_idx: usize,
        state: &mut NanoFilesState,
    ) {
        let Some(ui_tab) = state.pane(pane_idx).tabs.get(tab_idx) else {
            return;
        };
        let Some(first_id) = ui_tab.selected_ids.first() else {
            return;
        };
        let first_key = normalize_win_path_key(Path::new(first_id));
        let vis_idx = ui_tab.entries.iter().position(|e| {
            e.id == *first_id
                || e.path.eq_ignore_ascii_case(first_id)
                || (!first_key.is_empty() && normalize_win_path_key(Path::new(&e.path)) == first_key)
        });
        let Some(idx) = vis_idx else {
            return;
        };
        let nonce = self.next_scroll_nonce();
        if let Some(ui_tab_mut) = state.pane_mut(pane_idx).tabs.get_mut(tab_idx) {
            ui_tab_mut.focused_index = Some(idx);
            ui_tab_mut.pending_scroll_to = Some((nonce, idx));
        }
    }
}

fn is_path_or_descendant_removed(key: &str, removed_keys: &HashSet<String>) -> bool {
    if removed_keys.contains(key) {
        return true;
    }
    removed_keys.iter().any(|removed| {
        if removed.ends_with('\\') {
            key.starts_with(removed.as_str())
        } else {
            key.strip_prefix(removed.as_str())
                .is_some_and(|rest| rest.starts_with('\\'))
        }
    })
}
