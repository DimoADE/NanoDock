#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Layer 3 vertical feature crate for NanoShot (screenshot/annotation overlay, floating pins,
//! vertical scroll stitching, region MP4/GIF recording with border & Key/Mouse HUD, multi-engine
//! OCR & translation, editable 20-item history rail, L2 `ScreenshotYield` events, and
//! `SettingsContributor`).

pub mod feature;
pub mod host;
pub mod ui;

#[cfg(test)]
mod feature_tests;

pub use shell_capture;

pub use feature::{
    CAPTURE_FEATURE_ID, CAPTURE_SETTINGS_PAGE_GENERAL, CAPTURE_SETTINGS_PAGE_RECORDING,
    CAPTURE_VERB_CAPTURE, CAPTURE_VERB_CLEAR_HISTORY, CAPTURE_VERB_OPEN_HISTORY,
    CAPTURE_VERB_PIN_CLIPBOARD, CAPTURE_VERB_RESTORE_PIN, CAPTURE_VERB_TOGGLE_HISTORY,
    CAPTURE_VERB_TOGGLE_PINS, CaptureFeature, CaptureHandledCommand,
};
pub use host::{
    CaptureDockInsets, CaptureHostBridge, CaptureSurfaceAppearance, CaptureToastPayload,
    HistoryBackdropHandle, NanoShotController, UiDispatcher, handle_nanoshot_toast_click,
};
pub use ui::{
    HISTORY_RAIL_RADIUS_DIP, HISTORY_RAIL_WIDTH_DIP, SHOT_CORNER_RADIUS_PRESETS,
    SHOT_LOUPE_CURSOR_OFFSET_DIP, SHOT_PRIMARY_TOOLBAR_H_DIP, SHOT_PRIMARY_TOOLBAR_W_DIP,
    SHOT_RECORD_COUNTDOWN_PRESETS, SHOT_RECORD_FPS_PRESETS, SHOT_SECONDARY_TOOLBAR_H_DIP,
    SHOT_STROKE_WIDTHS_DIP, SHOT_TOOLBAR_GAP_DIP, SHOT_TOOLBAR_TIER_GAP_DIP,
    SHOT_VIEWPORT_MARGIN_DIP, STITCH_PANEL_RADIUS_DIP, STITCH_PANEL_W_DIP,
    STITCH_TOOLBAR_BAR_H_DIP, STITCH_TOOLBAR_BAR_W_DIP, STITCH_TOOLBAR_WIN_H_DIP,
    STITCH_TOOLBAR_WIN_W_DIP, ShotBoolCallback, ShotCallbacks, ShotCopy, ShotFloatCallback,
    ShotHistoryCallbacks, ShotHistoryItemView, ShotHistoryState, ShotHudRipple, ShotIndexCallback,
    ShotKeyCallback, ShotLoupeState, ShotOcrLineView, ShotOcrState, ShotOverlayState, ShotPhase,
    ShotPinCallbacks, ShotPinState, ShotPointerCallback, ShotRecordAudio, ShotRecordCallbacks,
    ShotRecordFormat, ShotRecordHudState, ShotRecordState, ShotRectDip, ShotRgbaCallback,
    ShotSimpleCallback, ShotStitchCallbacks, ShotStitchDirection, ShotStitchState,
    ShotStitchToolbarState, ShotStringCallback, ShotToolCallback, ShotToolKind, ShotToolbarTooltip,
    ShotWheelCallback, StitchToolbarPlacement, ToolbarPlacement, build_ocr_overlay,
    build_shot_toolbar, compute_loupe_placement, compute_stitch_preview_rect,
    compute_stitch_toolbar_placement, compute_toolbar_placement, format_annotation_count_badge,
    format_history_count_badge, format_recording_media_badge,
    format_recording_resolution_with_badge, format_tool_tooltip, is_recording_history_item,
    shot_copy, shot_history_view, shot_overlay_view, shot_pin_view, shot_record_hud_view,
    shot_record_view, shot_stitch_toolbar_view, shot_stitch_view, shot_tool_label,
    split_history_media_badge,
};
