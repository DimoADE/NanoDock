#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 3 vertical feature crate for Stage Manager (台前调度).
//!
//! Owns the pure-Rust 3D perspective grouping FSM & spring layout (`ui`), offscreen `wgpu`
//! 3D preview pipeline coupled with `macos-optical` & `RenderRuntimeSignals` (`preview`),
//! native Win32/DComp/WGC 4-thread host runtime & [`StageManagerHostBridge`] (`host`), and
//! Layer 2 microkernel integration (`feature`: `ShellFeature`, `SettingsContributor`,
//! `MinimizeArbitrator`).

pub mod feature;
pub mod host;
pub mod preview;
mod settings_view;
pub mod ui;

#[cfg(test)]
mod feature_tests;

pub use feature::{
    STAGE_MANAGER_FEATURE_ID, STAGE_MANAGER_SETTINGS_PAGE_GENERAL,
    STAGE_MANAGER_VERB_DEVICE_LOST, STAGE_MANAGER_VERB_REVEAL_DESKTOP,
    STAGE_MANAGER_VERB_SET_ANIM_MODE, STAGE_MANAGER_VERB_SET_ENABLED,
    STAGE_MANAGER_VERB_SET_FORCE_LEFT, STAGE_MANAGER_VERB_SET_GROUP_SAME_APP,
    STAGE_MANAGER_VERB_SET_LIVE_THUMBNAILS, STAGE_MANAGER_VERB_SET_SHOW_THUMBNAILS,
    STAGE_MANAGER_VERB_SET_SIDEBAR, STAGE_MANAGER_VERB_SET_SPRING_PRESET,
    STAGE_MANAGER_VERB_SET_WALLPAPER_REVEAL, STAGE_MANAGER_VERB_TOGGLE, StageManagerFeature,
    StageManagerHandledCommand,
};
pub use host::{
    DefaultStageManagerHostBridge, DismissPopoversFn, DockIconLookupFn, StageDockRoute,
    StageManagerHandle, StageManagerHostBridge, StageManagerService,
    StageOverlayAvoidanceSnapshot, decide_stage_dock_click_route, parse_watchdog_arg_from_env,
    resolve_stage_dock_active_flag, run_watchdog_child,
};
pub use preview::{
    STAGE_PREVIEW_IDLE_RELEASE_SECS, StagePreviewConfig, StagePreviewQualityBudget,
    StagePreviewRuntime, global_preview_runtime, notify_preview_device_lost,
    optical_level_from_tier, optical_tier_from_level, release_idle_preview_device,
    release_preview_device_now, render_stage_manager_5groups_preview_rgba,
    render_stage_manager_5groups_preview_rgba_with_runtime,
    render_stage_manager_fan_preview_rgba, render_stage_manager_fan_preview_rgba_with_runtime,
    render_stage_manager_flight_sharpness_rgba,
    render_stage_manager_flight_sharpness_rgba_with_runtime, render_stage_manager_preview_rgba,
    render_stage_manager_preview_rgba_with_runtime, should_release_idle_device,
};
pub use ui::{
    BADGE_ICON_WGSL, CARD_3D_WGSL, GroupPose3D, MonitorStageLayoutHint, MonitorWorkspace,
    PhysicalFlightFrame, Rect2D, STAGE_BADGE_QUAD_PAD_RATIO, STAGE_BADGE_SHADOW_MARGIN_DIP,
    STAGE_CARD_CORNER_RADIUS_DESK_DIP, STAGE_CARD_CORNER_RADIUS_SIDE_DIP,
    STAGE_CARD_SHADOW_MARGIN_DIP, STAGE_DESKTOP_REVEAL_MAX_MOVE_PX, STAGE_DOCK_SNAP_BAND_DIP,
    STAGE_DRAG_OUT_MERGE_DIP, STAGE_FAN_BASE_CENTER_INSET_DIP, STAGE_FAN_CARD_BASE_H_DIP,
    STAGE_FAN_CARD_BASE_W_DIP, STAGE_FAN_EDGE_PIVOT_INSET_DIP, STAGE_FLIGHT_INTERRUPT_GUARD_MS,
    STAGE_FLIGHT_LANDING_GUARD_MS, STAGE_FLIGHT_PIXEL_SNAP_TC, STAGE_FLIGHT_PIXEL_SNAP_VEL_EPS,
    STAGE_FLIGHT_START_GUARD_MS, STAGE_GROUP_MAX_VISIBLE_BADGES, STAGE_GROUP_MAX_VISIBLE_CARDS,
    STAGE_HOVER_HYSTERESIS_PAD_DIP, STAGE_MINIMIZE_EXTERNAL_FG_GUARD_MS,
    STAGE_MODE_B_MIN_CARD_H_DIP, STAGE_MODE_B_MIN_CARD_W_DIP, STAGE_MODE_B_THRESHOLD_DIP,
    STAGE_PERSPECTIVE_D_DIP, STAGE_PIVOT_INSET_DIP, STAGE_SELF_MUTATION_GUARD_MS,
    STAGE_SIDEBAR_DRAG_MAGNET_Y_DIP, STAGE_SIDEBAR_DRAG_TO_DESKTOP_DIST_DIP,
    STAGE_SIDEBAR_GAP_DIVIDER_W_DIP, STAGE_SIDEBAR_MAX_VISIBLE_GROUPS,
    STAGE_SIDEBAR_OCCLUSION_BAND_DIP, STAGE_SIDEBAR_SLOT_PITCH_DIP,
    STAGE_SIDEBAR_WAKE_STRIP_HEIGHT_DIP, STAGE_SIDEBAR_WAKE_STRIP_WIDTH_DIP,
    STAGE_SIDEBAR_WINDOW_WIDTH_DIP, STAGE_SLOT_GAP_DIP, STAGE_SLOT_HEIGHT_DIP,
    STAGE_SLOT_INNER_H_DIP, STAGE_SLOT_INNER_W_DIP, STAGE_SLOT_OUTER_MARGIN_DIP,
    STAGE_SLOT_WIDTH_DIP, STAGE_SPRING_TARGET_DEADZONE_PX, SidebarEdge, SidebarWindowBoundsDip,
    SidebarWindowMode, Spring1D, StageAnimMode, StageBadgeInput, StageBadgeLayout, StageCardInput,
    StageCardLayout, StageEffect, StageFanCardInput, StageFanCardSolved, StageFanGroupParams,
    StageFanGroupSolved, StageFanHitSlotPx, StageFanIconSolved, StageFanWindowHitPx, StageGroup,
    StageId, StageManagerConfig, StageManagerEngine, StageMoveContext, StageSpringPreset,
    StageStackMode, StageWindowRecord, WindowFlightEndpoints, WindowFlightSample,
    adaptive_sidebar_slot_height_dip, build_group_projection_matrix_col_major,
    compute_expanded_sidebar_width_dip, compute_group_badges_layout,
    compute_group_badges_layout_with_card, compute_group_cards_layout, compute_group_pivot,
    compute_group_pose, compute_physical_swapchain_size, compute_sidebar_local_slot_rects,
    compute_sidebar_slot_rects, compute_sidebar_window_bounds_dip, evaluate_flight_frame,
    evaluate_flight_frame_physical, evaluate_flight_frame_physical_with_arc_amp,
    evaluate_flight_frame_physical_with_motion, evaluate_flight_frame_with_arc_amp,
    hit_test_sidebar_fan_px, hit_test_sidebar_slot, hit_test_sidebar_slot_px, mul_mat4_col_major,
    project_explicit_3d_vertex, project_local_vertex_to_clip, sidebar_base_center_x_dip,
    sidebar_edge_pivot_x_dip, sidebar_slot_gap_dip, solve_stage_fan_group, transpose_4x4,
};
