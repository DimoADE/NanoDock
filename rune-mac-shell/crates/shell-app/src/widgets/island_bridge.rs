//! Zero-redundancy bridge exposing live `WidgetTree` evaluation & `CallbackToken` dispatch from
//! `DesktopWidgetsController` to NanoIsland plugins without spawning a second widget worker.

use std::collections::BTreeMap;

use shell_ui::UiLocale;
use shell_widget_ir::{WidgetSize, WidgetTree};
use shell_widgets::{WidgetCommand, WidgetMountSpec};

use super::controller::DesktopWidgetsController;
use super::layout_store::script_path_for;

/// Dedicated non-colliding instance ID base for NanoIsland mounted plugin slots inside
/// `WidgetRuntimeHandle`.
const ISLAND_INSTANCE_ID_BASE: u64 = 0x4000_0000;

/// Deterministically maps `(widget_id, size)` to a stable `WidgetRuntimeHandle` instance ID
/// outside desktop card (`1..1000`) and accessory (`200..`) ID ranges.
pub(crate) fn island_widget_instance_id(widget_id: &str, size: WidgetSize) -> u64 {
    let mut hash: u64 = 0x9E37_79B9_7F4A_7C15;
    for b in widget_id.bytes() {
        hash = hash.wrapping_mul(0x0100_0000_01B3).wrapping_add(u64::from(b));
    }
    let size_salt: u64 = match size {
        WidgetSize::IslandCompact => 1,
        WidgetSize::IslandExpanded => 2,
        WidgetSize::IslandVertical => 3,
        WidgetSize::IslandDetached => 4,
        _ => 0,
    };
    ISLAND_INSTANCE_ID_BASE | ((hash & 0x0FFF_FFFF) << 4) | size_salt
}

impl DesktopWidgetsController {
    /// Evaluates or retrieves the best available [`WidgetTree`] for NanoIsland plugin `widget_id`
    /// at `size`, reusing any live desktop/accessory tree when compatible and falling back to
    /// sandboxed preview evaluation on demand.
    pub(crate) fn resolve_island_plugin_tree(
        &self,
        widget_id: &str,
        size: WidgetSize,
        locale: UiLocale,
    ) -> Option<WidgetTree> {
        if let Some(live) = self.find_live_tree_for_widget(widget_id, size) {
            return Some(live);
        }
        self.evaluate_preview_tree(widget_id, size, locale)
            .or_else(|| self.find_any_live_tree_for_widget(widget_id))
    }

    /// Ensures `widget_id` is mounted in the shared `WidgetRuntimeHandle` at `size` when the
    /// worker is active, so interactive `CallbackToken` triggers evaluate live state.
    #[allow(dead_code)]
    pub(crate) fn ensure_island_plugin_mounted(&self, widget_id: &str, size: WidgetSize) {
        let Some(handle) = &self.runtime_handle else {
            return;
        };
        let instance_id = island_widget_instance_id(widget_id, size);
        handle.send(WidgetCommand::Mount(WidgetMountSpec {
            instance_id,
            widget_id: widget_id.to_owned(),
            script_path: script_path_for(&self.scripts_dir, widget_id),
            size,
            settings: BTreeMap::new(),
        }));
    }

    fn find_live_tree_for_widget(&self, widget_id: &str, size: WidgetSize) -> Option<WidgetTree> {
        for card in &self.cards {
            if card.size != size {
                continue;
            }
            for entry in &card.entries {
                if entry.widget_id.eq_ignore_ascii_case(widget_id)
                    && let Some(tree) = &entry.tree
                {
                    return Some(tree.clone());
                }
            }
        }
        None
    }

    fn find_any_live_tree_for_widget(&self, widget_id: &str) -> Option<WidgetTree> {
        for card in &self.cards {
            for entry in &card.entries {
                if entry.widget_id.eq_ignore_ascii_case(widget_id)
                    && let Some(tree) = &entry.tree
                {
                    return Some(tree.clone());
                }
            }
        }
        for acc in &self.accessory_items {
            if acc.widget_id.eq_ignore_ascii_case(widget_id)
                && let Some(tree) = &acc.tree
            {
                return Some(tree.clone());
            }
        }
        None
    }
}
