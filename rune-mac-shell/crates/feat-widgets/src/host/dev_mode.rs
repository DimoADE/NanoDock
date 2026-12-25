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
