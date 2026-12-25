#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 3 vertical feature crate for Desktop Widgets.
//!
//! Owns the desktop widget canvas UI (`ui`), decoupled multi-monitor host runtime & strongly-typed
//! [`WidgetsHostHandle`] / [`WidgetsHostBridge`] (`host`), and Layer 2 microkernel integration
//! (`feature`: `ShellFeature`, `SettingsContributor`).

pub mod feature;
pub mod host;
mod settings_view;
pub mod ui;

#[cfg(test)]
mod feature_tests;

pub use feature::{
    WIDGETS_FEATURE_ID, WIDGETS_SETTINGS_PAGE_GENERAL, WIDGETS_VERB_OPEN_GALLERY,
    WIDGETS_VERB_OPEN_ISLAND_STUDIO, WIDGETS_VERB_OPEN_WORKSHOP, WIDGETS_VERB_POPULATE_EMPTY,
    WIDGETS_VERB_RELOAD_ALL, WIDGETS_VERB_SET_APPEARANCE_POLICY, WIDGETS_VERB_SYNC_ISLAND_MOUNTS,
    WIDGETS_VERB_TOGGLE_DESKTOP, WIDGETS_VERB_TOGGLE_DEV_MODE, WidgetsFeature,
    WidgetsHandledCommand,
};
pub use host::{
    DESKTOP_WIDGET_SCENES, DesktopWidgetsController, DesktopWidgetsInitLayout,
    NoopOpticalLensProbe, NoopWidgetsHostBridge, SecondaryDesktopWidgetsHost, UiStageGuard,
    WeakWidgetsHostHandle, WidgetBackdropCaptureHandle, WidgetBtDeviceSample, WidgetMediaSample,
    WidgetOpticalLensProbe, WidgetPopoverSource, WidgetRuntimeSummary, WidgetSurfaceSnapshotEntry,
    WidgetUiStage, WidgetsHostBridge, WidgetsHostHandle, apply_gallery_island_update,
    build_desktop_widgets_callbacks, build_desktop_widgets_callbacks_for_monitor,
    build_desktop_widgets_window_spec, build_widget_inspector_content,
    handle_popover_widget_drag_event, init_desktop_widgets_surface, island_widget_instance_id,
    merge_gallery_island_prefs, popover_scene_nc_widgets_dark, popover_scene_nc_widgets_light,
    popover_scene_nc_widgets_rt, popover_scene_stack_editor_dark,
    popover_scene_stack_editor_light, popover_scene_stack_editor_rt,
    popover_scene_widget_gallery_dark, popover_scene_widget_gallery_drag_dark,
    popover_scene_widget_gallery_drag_light, popover_scene_widget_gallery_drag_rt,
    popover_scene_widget_gallery_en, popover_scene_widget_gallery_light,
    popover_scene_widget_gallery_rt, popover_scene_widget_settings_dark,
    popover_scene_widget_settings_en, popover_scene_widget_settings_light,
    popover_scene_widget_settings_rt, run_widget_audit_cli, sample_scene_telemetry_for_locale,
    shell_desktop_widgets_window_options, should_hide_host_backdrop_for_optical_lens,
    start_widget_dev_hotkey,
};
pub use ui::{
    CardRectDip, DesktopWidgetCardView, DesktopWidgetItemView, DesktopWidgetsCallbacks,
    DesktopWidgetsState, ExternalWidgetDragPreview, ResolvedWidgetPalette, StackRelayTransition,
    WidgetCardDragEndCallback, WidgetCardDragMoveCallback, WidgetContextMenuCallback,
    WidgetDragSession, WidgetGalleryTemplate, WidgetMoveCommitCallback, WidgetNodeActionCallback,
    audit_widget_elements, compute_stack_dot_center_x, desktop_widgets_poll, desktop_widgets_view,
    find_merge_target_card, reconcile_cards_to_work_area, reflow_cards_after_resize,
    render_desktop_widget_card, render_dev_status_pill, resolve_non_overlapping_position,
    resolve_widget_palette, snap_card_to_grid,
};
