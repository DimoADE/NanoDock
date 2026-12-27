//! Dev Mode hotkey (`Ctrl+Shift+D`), wireframe caliper toggle, and 4-tab `WidgetDevInspector`
//! popover construction.

use std::sync::Arc;

use nano_i18n::UiLocale;
use shell_compositor::{
    CompositorHotkeySpec, GlobalHotkeyGuard, HOTKEY_MOD_CONTROL, HOTKEY_MOD_NOREPEAT,
    HOTKEY_MOD_SHIFT,
};
use shell_ui::{PopoverContent, WidgetDevInspectorState, WidgetInspectorTab};
use shell_widget_ir::WidgetDevSnapshot;

use crate::ui::{DesktopWidgetsState, audit_widget_elements, resolve_widget_palette};

use super::controller::DesktopWidgetsController;
use super::handle::WidgetsHostHandle;

const WIDGET_DEV_HOTKEY_ID: i32 = 0x5744;
const VK_D_U32: u32 = 0x44;

/// Registers global `Ctrl+Shift+D` hotkey toggling Widget Dev Mode cleanly without blocking UI.
pub fn start_widget_dev_hotkey(host: WidgetsHostHandle) -> Option<GlobalHotkeyGuard> {
    let spec = CompositorHotkeySpec::new(
        WIDGET_DEV_HOTKEY_ID,
        HOTKEY_MOD_CONTROL | HOTKEY_MOD_SHIFT | HOTKEY_MOD_NOREPEAT,
        VK_D_U32,
        "Ctrl+Shift+D",
    );
    match GlobalHotkeyGuard::start(
        vec![spec],
        Arc::new(move |_| {
            let host_ui = host.clone();
            host.bridge().run_on_ui_thread(Box::new(move || {
                let _ = host_ui.toggle_dev_mode();
            }));
        }),
    ) {
        Ok(guard) => Some(guard),
        Err(err) => {
            eprintln!("[feat-widgets] GlobalHotkeyGuard(Ctrl+Shift+D) failed: {err}");
            None
        }
    }
}

/// Builds a [`PopoverContent::WidgetInspector`] payload for `instance_id`.
pub fn build_widget_inspector_content(
    snapshot: WidgetDevSnapshot,
    wireframe_on: bool,
    locale: UiLocale,
) -> PopoverContent {
    PopoverContent::WidgetInspector(WidgetDevInspectorState {
        snapshot,
        active_tab: WidgetInspectorTab::Diagnostics,
        wireframe_on,
        locale,
    })
}

impl DesktopWidgetsController {
    /// Audits rendered widget elements strictly when Dev Mode is active.
    pub fn audit_dev_mode_frame(&mut self, rt: &rune::Runtime<DesktopWidgetsState>) {
        if !self.dev_mode {
            return;
        }
        let state_snap = &rt.state;
        let els = rt.elements();
        let mut changed_issues = false;
        for card in &mut self.cards {
            if !state_snap.cards.iter().any(|sc| sc.card_id == card.card_id) {
                continue;
            }
            let rect = state_snap.card_rect_surface_dip(card);
            let mode = card
                .mode_override
                .unwrap_or_else(|| state_snap.appearance_policy.resolve(state_snap.desktop_focused));
            let bg = card
                .active_entry()
                .and_then(|e| e.tree.as_ref())
                .map(|t| &t.background)
                .unwrap_or(&shell_widget_ir::WidgetBackground::SystemGlass);
            let palette = resolve_widget_palette(
                bg,
                mode,
                state_snap.dark,
                state_snap.reduce_transparency,
                false,
                state_snap.aod_mode,
            );
            let entry_count = card.entries.len().max(1);
            let active_idx = card.active_index % entry_count;
            if let Some(entry) = card.entries.get_mut(active_idx)
                && let Some(tree) = &entry.tree
            {
                let issues = audit_widget_elements(
                    [rect.x, rect.y, rect.w, rect.h],
                    card.size,
                    palette.effective_bg_rgb,
                    tree,
                    &els,
                );
                if entry.ui_issues != issues {
                    entry.ui_issues = issues.clone();
                    if let Some(snap) = self.dev_snapshots.get_mut(&entry.instance_id) {
                        snap.ui_issues = issues;
                    }
                    changed_issues = true;
                }
            }
        }
        if changed_issues {
            self.sync_all_monitor_surfaces(false);
        }
    }
}
