//! OS file drag-and-drop (`IDropTarget` + `WM_DROPFILES` fallback) coordination for NanoIsland's
//! File Drop Shelf (`__shelf__`).
//!
//! Strictly gated on `prefs.enabled && prefs.enable_shelf`: dragging files onto the Dynamic Island
//! position automatically expands the 暂存架 (`__shelf__`) page with drop-target visual feedback,
//! collapses smoothly on `DragLeave` if auto-expanded, and stages dropped files on `Drop`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use rune::AppHandle;
use shell_compositor::island_surface::{IslandSurfaceController, drop_event_paths_as_strings};
use shell_compositor::{DockSurfaceEvent, DockSurfaceEventHook};
use shell_island_core::{IslandAction, IslandServiceProvider, ShelfAction, ShelfSubTab};
use shell_win32::{
    DropTargetEvent, DropTargetHandler, DropZoneEffect, OleDropTargetGuard, log_warn,
};

use crate::ui::{ISLAND_PAGE_SHELF, IslandPhase, NanoIslandState};

use super::controller::NanoIslandController;
use super::module_hub::IslandModuleHub;

impl NanoIslandController {
    /// Returns `true` when NanoIsland should accept OS file drags for its File Drop Shelf
    /// (requires both NanoIsland itself and the dedicated 暂存架 `enable_shelf` module enabled).
    #[inline]
    pub(crate) fn is_file_drop_target_enabled(&self) -> bool {
        self.prefs.enabled && self.prefs.enable_shelf
    }

    /// Builds the OLE `IDropTarget` callback wired to the main NanoIsland HWND so dragging OS
    /// files onto NanoIsland automatically expands the 暂存架 (`__shelf__`) page with drop-hover
    /// feedback, collapses cleanly on `DragLeave` if auto-expanded, and stages dropped files.
    pub(crate) fn build_shelf_drop_target_handler(&self) -> DropTargetHandler {
        let hub = Arc::clone(&self.module_hub);
        let handle = self.island_handle.clone();
        let drag_active = Arc::new(AtomicBool::new(false));
        Arc::new(move |ev: DropTargetEvent| match ev {
            DropTargetEvent::DragEnter { .. } => {
                drag_active.store(true, Ordering::Release);
                hub.focus_shelf_tab_for_drop();
                if let Some(ref h) = handle {
                    h.update(|st, tx| {
                        if st.begin_file_drag_to_shelf() {
                            tx.wake_after(Duration::ZERO);
                        }
                    });
                }
                DropZoneEffect::PinItem
            }
            DropTargetEvent::DragOver { .. } => {
                if !drag_active.swap(true, Ordering::AcqRel) {
                    hub.focus_shelf_tab_for_drop();
                    if let Some(ref h) = handle {
                        h.update(|st, tx| {
                            if st.begin_file_drag_to_shelf() {
                                tx.wake_after(Duration::ZERO);
                            }
                        });
                    }
                }
                DropZoneEffect::PinItem
            }
            DropTargetEvent::DragLeave => {
                if drag_active.swap(false, Ordering::AcqRel)
                    && let Some(ref h) = handle
                {
                    h.update(|st, tx| {
                        if st.end_file_drag_to_shelf(false) {
                            tx.wake_after(Duration::ZERO);
                        }
                    });
                }
                DropZoneEffect::None
            }
            DropTargetEvent::Drop { files, .. } => {
                drag_active.store(false, Ordering::Release);
                let paths: Vec<String> = files
                    .into_iter()
                    .filter_map(|p| {
                        let s = p.to_string_lossy().into_owned();
                        (!s.trim().is_empty()).then_some(s)
                    })
                    .collect();
                if paths.is_empty() {
                    if let Some(ref h) = handle {
                        h.update(|st, tx| {
                            if st.end_file_drag_to_shelf(false) {
                                tx.wake_after(Duration::ZERO);
                            }
                        });
                    }
                    return DropZoneEffect::None;
                }
                let _ = hub.add_dropped_files(paths);
                if let Some(ref h) = handle {
                    h.update(|st, tx| {
                        let _ = st.end_file_drag_to_shelf(true);
                        tx.wake_after(Duration::ZERO);
                    });
                }
                DropZoneEffect::PinItem
            }
        })
    }

    /// Installs or revokes the Windows OLE `IDropTarget` (`OleDropTargetGuard`) on the main
    /// NanoIsland HWND so files dragged from NanoFiles (`DoDragDrop`) and Explorer smoothly
    /// auto-expand the Drop Shelf (`__shelf__`) and land in `ShelfService`, falling back to
    /// `WM_DROPFILES` if OLE registration fails.
    pub(super) fn sync_file_drop_target(&mut self) {
        let enabled = self.is_file_drop_target_enabled();
        if !enabled || self.is_headless {
            self.ole_drop_target = None;
            if !enabled
                && let Some(ref h) = self.island_handle
            {
                h.update(|st, tx| {
                    if st.end_file_drag_to_shelf(false) {
                        tx.wake_after(Duration::ZERO);
                    }
                });
            }
            if let Some(surf) = self.surface.as_mut() {
                surf.set_file_drop_enabled(enabled);
            }
            return;
        }
        let Some(hwnd) = self.surface.as_ref().map(IslandSurfaceController::hwnd) else {
            self.ole_drop_target = None;
            return;
        };
        if hwnd == 0 || self.ole_drop_target.is_some() {
            return;
        }
        if let Some(surf) = self.surface.as_mut() {
            surf.set_file_drop_enabled(false);
        }
        let handler = self.build_shelf_drop_target_handler();
        match OleDropTargetGuard::register(hwnd, handler) {
            Ok(guard) => {
                self.ole_drop_target = Some(guard);
            }
            Err(err) => {
                log_warn(format!(
                    "nano-island OleDropTargetGuard::register failed (falling back to WM_DROPFILES): {err}"
                ));
                if let Some(surf) = self.surface.as_mut() {
                    surf.set_file_drop_enabled(true);
                }
            }
        }
    }
}

impl IslandModuleHub {
    /// Returns `true` when NanoIsland and the dedicated 暂存架 (`enable_shelf`) module are enabled.
    #[inline]
    pub(crate) fn is_file_shelf_enabled(&self) -> bool {
        self.state
            .lock()
            .map(|g| g.flags.shelf_files)
            .unwrap_or(false)
    }

    /// Switches the Shelf/Clipboard service tab to `Shelf` only if not already active.
    pub(crate) fn focus_shelf_tab_for_drop(&self) {
        if self.shelf.snapshot().active_tab != ShelfSubTab::Shelf {
            let _ = self
                .shelf
                .handle_action(&IslandAction::Shelf(ShelfAction::SwitchTab(
                    ShelfSubTab::Shelf,
                )));
            let _ = self.builtin_plugins.shelf.notify_changed();
            self.push_snapshot_to_ui();
        }
    }

    /// Adds dropped file/folder paths into the File Drop Shelf and pushes the refreshed snapshot.
    pub(crate) fn add_dropped_files(&self, paths: Vec<String>) -> usize {
        if paths.is_empty() {
            return 0;
        }
        if self.shelf.snapshot().active_tab != ShelfSubTab::Shelf {
            let _ = self
                .shelf
                .handle_action(&IslandAction::Shelf(ShelfAction::SwitchTab(
                    ShelfSubTab::Shelf,
                )));
        }
        let added = self.shelf.add_files(paths);
        if added > 0 {
            let _ = self.builtin_plugins.shelf.notify_changed();
            self.publish_shelf_to_shared_hub();
        }
        self.push_snapshot_to_ui();
        added
    }

    /// Adds dropped paths, opens the Shelf tab, expands NanoIsland, and pushes the snapshot.
    pub(crate) fn add_dropped_files_and_focus_shelf(&self, paths: Vec<String>) -> usize {
        let added = self.add_dropped_files(paths);
        let handle = self
            .island_handle
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(h) = handle {
            h.update(|st, tx| {
                st.open_page_and_expand(ISLAND_PAGE_SHELF);
                tx.wake_after(Duration::ZERO);
            });
        }
        added
    }

    /// Builds the `DockSurfaceEventHook` for `IslandSurfaceController`, routing `PointerLeave` to
    /// Daozai's 120ms debounced leave handler in `Expanded` phase and `DropFiles` to the Drop Shelf
    /// when `enable_shelf` is active.
    pub(crate) fn build_surface_event_hook(
        self: &Arc<Self>,
        handle: Option<AppHandle<NanoIslandState>>,
    ) -> DockSurfaceEventHook {
        let hub = Arc::clone(self);
        Arc::new(move |ev| match ev {
            DockSurfaceEvent::PointerLeave => {
                if let Some(ref h) = handle {
                    h.update(|st, tx| {
                        if st.phase == IslandPhase::Expanded {
                            if st.sync_external_cursor_presence(false, 0.0) {
                                tx.wake_after(Duration::ZERO);
                            }
                        } else {
                            st.on_ui_hover_leave();
                        }
                    });
                }
            }
            DockSurfaceEvent::DropFiles(drop_ev) => {
                if !hub.is_file_shelf_enabled() {
                    return;
                }
                let paths = drop_event_paths_as_strings(&drop_ev);
                if !paths.is_empty() {
                    let _ = hub.add_dropped_files_and_focus_shelf(paths);
                }
            }
            _ => {}
        })
    }
}

#[cfg(test)]
mod tests {
    use nano_config::NanoIslandPreferences;
    use shell_win32::{DropTargetEvent, DropZoneEffect};

    use super::*;

    #[test]
    fn shelf_file_drop_target_strictly_gates_on_enable_shelf_and_expands_shelf_page() {
        let mut ctrl = NanoIslandController::new(true);
        let mut prefs = NanoIslandPreferences {
            enabled: true,
            enable_shelf: false,
            enable_clipboard: true,
            ..Default::default()
        };
        prefs.sync_derived_switches();
        ctrl.set_test_prefs(prefs.clone());
        // Clipboard alone must NOT enable file-drop auto-expand.
        assert!(!ctrl.is_file_drop_target_enabled());

        prefs.enable_shelf = true;
        prefs.sync_derived_switches();
        ctrl.set_test_prefs(prefs.clone());
        assert!(ctrl.is_file_drop_target_enabled());

        // Disabled NanoIsland disables file drop target even when `enable_shelf == true`.
        prefs.enabled = false;
        ctrl.set_test_prefs(prefs);
        assert!(!ctrl.is_file_drop_target_enabled());

        // Verify DragEnter -> DragOver -> DragLeave / Drop effects on handler.
        let handler = ctrl.build_shelf_drop_target_handler();
        assert_eq!(
            handler(DropTargetEvent::DragEnter {
                client_x_px: 40,
                client_y_px: 16
            }),
            DropZoneEffect::PinItem
        );
        assert_eq!(
            handler(DropTargetEvent::DragOver {
                client_x_px: 42,
                client_y_px: 16
            }),
            DropZoneEffect::PinItem
        );
        assert_eq!(handler(DropTargetEvent::DragLeave), DropZoneEffect::None);
        assert_eq!(
            handler(DropTargetEvent::Drop {
                client_x_px: 42,
                client_y_px: 16,
                files: Vec::new(),
            }),
            DropZoneEffect::None
        );
    }
}
