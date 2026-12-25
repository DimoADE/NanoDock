//! Lite-build (`#[cfg(not(feature = "feat-widgets"))]`) no-op stubs for `widgets_bridge`.

use shell_ui::widget_renderer::DesktopWidgetItemView;
use shell_widget_ir::{WidgetAppearancePolicy, WidgetCardStyle};

/// Lightweight mirror of `feat_widgets::WidgetRuntimeSummary` when `feat-widgets` is disabled.
#[derive(Clone, Debug, Default)]
pub struct WidgetRuntimeSummary {
    pub appearance_policy: WidgetAppearancePolicy,
    pub nc_card_style: WidgetCardStyle,
    pub show_desktop_widgets: bool,
    pub has_visible_desktop_widgets: bool,
    pub dev_mode: bool,
    pub aod_mode: bool,
    pub accessory_items: Vec<DesktopWidgetItemView>,
}

/// Zero-sized placeholder when `feat-widgets` is compiled out.
#[derive(Default)]
pub struct SecondaryDesktopWidgetsHost;

impl SecondaryDesktopWidgetsHost {
    pub fn shutdown(&mut self) {}
}

pub fn run_widget_audit_cli(_args: &[String]) -> i32 {
    eprintln!("[shell-app] Desktop Widgets feature (`feat-widgets`) is disabled in this build.");
    1
}

pub fn island_widget_instance_id(widget_id: &str, size: shell_widget_ir::WidgetSize) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in widget_id.trim().to_ascii_lowercase().as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let size_tag = match size {
        shell_widget_ir::WidgetSize::IslandCompact => 1u64,
        shell_widget_ir::WidgetSize::IslandExpanded => 2u64,
        shell_widget_ir::WidgetSize::IslandVertical => 3u64,
        shell_widget_ir::WidgetSize::IslandDetached => 4u64,
        _ => 0u64,
    };
    0x4000_0000 | ((hash & 0x0fff_fff0) | size_tag)
}

pub fn push_widgets_telemetry_from_background() {}
pub fn shutdown_widgets() {}
pub fn sync_island_plugin_mounts_now() {}
