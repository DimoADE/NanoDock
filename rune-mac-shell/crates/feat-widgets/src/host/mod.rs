//! Decoupled Desktop Widgets host subsystem (`WidgetsHostBridge`, `WidgetsHostHandle`,
//! `DesktopWidgetsController`, multi-monitor overlay manager, Gallery/Workshop/Island bridges,
//! and headless audit CLI).

mod actions;
pub mod audit_cli;
#[cfg(any(test, feature = "dev-tooling"))]
mod audit_cli_dev;
mod backdrop_crop;
pub mod bridge;
pub mod controller;
pub mod dev_mode;
pub(crate) mod display_helpers;
pub mod drag_handoff;
mod gallery;
pub mod handle;
mod inline_editor;
pub mod island_bridge;
pub mod layout_store;
pub mod monitor_surfaces;
pub mod multi_monitor_host;
pub mod occlusion_park;
pub mod popover_routing;
pub mod scenes;
#[cfg(any(test, feature = "dev-tooling"))]
mod scenes_dev;
mod settings_actions;
pub mod smart_stack;
pub mod telemetry_bridge;
mod widget_settings_window;
pub mod window_wire;
mod workshop_host;

pub use audit_cli::run_widget_audit_cli;
pub use bridge::{
    NoopOpticalLensProbe, NoopWidgetsHostBridge, UiStageGuard, WidgetBackdropCaptureHandle,
    WidgetBtDeviceSample, WidgetMediaSample, WidgetOpticalLensProbe, WidgetPopoverSource,
    WidgetRuntimeSummary, WidgetSurfaceSnapshotEntry, WidgetUiStage, WidgetsHostBridge,
    should_hide_host_backdrop_for_optical_lens,
};
pub use controller::DesktopWidgetsController;
pub use dev_mode::{build_widget_inspector_content, start_widget_dev_hotkey};
pub use drag_handoff::handle_popover_widget_drag_event;
pub use handle::{WeakWidgetsHostHandle, WidgetsHostHandle};
pub use island_bridge::{
    apply_gallery_island_update, island_widget_instance_id, merge_gallery_island_prefs,
};
pub use multi_monitor_host::SecondaryDesktopWidgetsHost;
pub use popover_routing::build_desktop_widgets_callbacks_for_monitor;
pub use scenes::{
    DESKTOP_WIDGET_SCENES, popover_scene_nc_widgets_dark, popover_scene_nc_widgets_light,
    popover_scene_nc_widgets_rt, popover_scene_stack_editor_dark,
    popover_scene_stack_editor_light, popover_scene_stack_editor_rt,
    popover_scene_widget_gallery_dark, popover_scene_widget_gallery_drag_dark,
    popover_scene_widget_gallery_drag_light, popover_scene_widget_gallery_drag_rt,
    popover_scene_widget_gallery_en, popover_scene_widget_gallery_light,
    popover_scene_widget_gallery_rt, popover_scene_widget_settings_dark,
    popover_scene_widget_settings_en, popover_scene_widget_settings_light,
    popover_scene_widget_settings_rt, sample_scene_telemetry_for_locale,
};
pub use window_wire::{
    DesktopWidgetsInitLayout, build_desktop_widgets_callbacks, build_desktop_widgets_window_spec,
    init_desktop_widgets_surface, shell_desktop_widgets_window_options,
};
