//! NanoShot pure declarative Rune UI views: full-viewport capture & annotation overlay,
//! dual-tier Liquid Glass toolbar, custom color picker, Live Text OCR & translation overlay,
//! borderless pinned screenshot window, bidirectional scroll stitcher, region recorder & HUD,
//! and 20-item editable history + color palette gallery.

pub mod color_picker_view;
pub mod copy;
mod history_menu;
pub mod history_view;
mod live_runtime;
pub mod loupe_view;
pub mod ocr_view;
pub mod overlay;
pub mod pin_view;
pub mod placement;
pub mod record_view;
pub mod state;
pub mod stitch_view;
pub mod subwindow_state;
pub mod toolbar;

#[cfg(test)]
mod tests;

pub use copy::{
    ShotCopy, format_annotation_count_badge, format_history_count_badge, format_tool_tooltip,
    shot_copy, shot_tool_label,
};
pub use history_view::{
    HISTORY_RAIL_RADIUS_DIP, HISTORY_RAIL_WIDTH_DIP, shot_history_specimen_view, shot_history_view,
};
pub use ocr_view::build_ocr_overlay;
pub use overlay::shot_overlay_view;
pub use pin_view::shot_pin_view;
pub use record_view::{shot_record_hud_view, shot_record_view};
pub use state::{
    SHOT_CORNER_RADIUS_PRESETS, SHOT_LOUPE_CURSOR_OFFSET_DIP, SHOT_RECORD_COUNTDOWN_PRESETS,
    SHOT_RECORD_FPS_PRESETS, SHOT_STROKE_WIDTHS_DIP, SHOT_TOOLBAR_GAP_DIP,
    SHOT_TOOLBAR_TIER_GAP_DIP, SHOT_VIEWPORT_MARGIN_DIP, ShotBoolCallback, ShotCallbacks,
    ShotFloatCallback, ShotHistoryCallbacks, ShotHistoryItemView, ShotHistoryState, ShotHudRipple,
    ShotIndexCallback, ShotKeyCallback, ShotLoupeState, ShotOcrLineView, ShotOcrState,
    ShotOverlayState, ShotPhase, ShotPinCallbacks, ShotPinState, ShotPointerCallback,
    ShotRecordAudio, ShotRecordCallbacks, ShotRecordFormat, ShotRecordHudState, ShotRecordState,
    ShotRectDip, ShotRgbaCallback, ShotSimpleCallback, ShotStitchCallbacks, ShotStitchDirection,
    ShotStitchState, ShotStringCallback, ShotToolCallback, ShotToolKind, ShotToolbarTooltip,
    ShotWheelCallback, ToolbarPlacement, compute_loupe_placement, compute_toolbar_placement,
};
pub use stitch_view::{
    STITCH_PANEL_RADIUS_DIP, STITCH_PANEL_W_DIP, STITCH_TOOLBAR_BAR_H_DIP,
    STITCH_TOOLBAR_BAR_W_DIP, STITCH_TOOLBAR_WIN_H_DIP, STITCH_TOOLBAR_WIN_W_DIP,
    StitchToolbarPlacement, compute_stitch_preview_rect, compute_stitch_toolbar_placement,
    shot_stitch_toolbar_view, shot_stitch_view,
};
pub use subwindow_state::{
    ShotStitchToolbarState, format_recording_media_badge, format_recording_resolution_with_badge,
    is_recording_history_item, split_history_media_badge,
};
pub use toolbar::{
    SHOT_PRIMARY_TOOLBAR_H_DIP, SHOT_PRIMARY_TOOLBAR_W_DIP, SHOT_SECONDARY_TOOLBAR_H_DIP,
    build_shot_toolbar,
};
