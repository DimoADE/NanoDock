//! Pure declarative view models and callback tables for NanoShot's RustPin-powered floating
//! sub-windows: bidirectional Scroll Stitcher, Region Recorder control bar, and Key/Mouse HUD.

use std::sync::Arc;

use rune::Pixels;

use nano_i18n::UiLocale;
use shell_ui::surface_material::DEFAULT_SURFACE_BLUR_PERCENT;

use super::state::{
    ShotBoolCallback, ShotHistoryItemView, ShotIndexCallback, ShotRectDip, ShotSimpleCallback,
};

/// Scroll-stitching direction matching `shell_capture::StitchDirection`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum ShotStitchDirection {
    #[default]
    Vertical,
    Horizontal,
}

/// Callback table for the floating bidirectional scroll-stitching control window.
#[derive(Clone, Default)]
pub struct ShotStitchCallbacks {
    pub on_set_direction: Option<Arc<dyn Fn(ShotStitchDirection) + Send + Sync>>,
    pub on_toggle_capture: Option<ShotSimpleCallback>,
    pub on_copy: Option<ShotSimpleCallback>,
    pub on_save: Option<ShotSimpleCallback>,
    pub on_pin: Option<ShotSimpleCallback>,
    pub on_cancel: Option<ShotSimpleCallback>,
}

/// View model for the full-viewport click-through vertical scroll-stitching overlay and
/// pure side-by-side live preview.
pub struct ShotStitchState {
    pub direction: ShotStitchDirection,
    pub capturing: bool,
    pub frame_count: usize,
    pub output_width: u32,
    pub output_height: u32,
    pub viewport_w_dip: f32,
    pub viewport_h_dip: f32,
    pub selection_dip: Option<ShotRectDip>,
    pub thumbnail: Option<Pixels>,
    pub status_text: String,
    pub theme_dark: bool,
    pub reduce_transparency: bool,
    pub blur_percent: u32,
    pub use_external_backdrop: bool,
    pub locale: UiLocale,
    pub callbacks: ShotStitchCallbacks,
}

impl Default for ShotStitchState {
    fn default() -> Self {
        Self {
            direction: ShotStitchDirection::Vertical,
            capturing: true,
            frame_count: 1,
            output_width: 0,
            output_height: 0,
            viewport_w_dip: 1920.0,
            viewport_h_dip: 1080.0,
            selection_dip: None,
            thumbnail: None,
            status_text: String::new(),
            theme_dark: true,
            reduce_transparency: false,
            blur_percent: DEFAULT_SURFACE_BLUR_PERCENT,
            use_external_backdrop: true,
            locale: UiLocale::default(),
            callbacks: ShotStitchCallbacks::default(),
        }
    }
}

/// View model for the standalone non-activating floating 4-icon scroll-stitch toolbar window.
pub struct ShotStitchToolbarState {
    /// Index (`0..4`) of the currently hovered toolbar icon button for tooltip presentation.
    pub hovered_button: Option<usize>,
    /// When `true`, renders the hover tooltip below the capsule (toolbar placed below selection);
    /// otherwise renders it above the capsule (toolbar placed above selection / bottom edge).
    pub tooltip_below: bool,
    pub theme_dark: bool,
    pub reduce_transparency: bool,
    pub locale: UiLocale,
    pub callbacks: ShotStitchCallbacks,
}

impl Default for ShotStitchToolbarState {
    fn default() -> Self {
        Self {
            hovered_button: None,
            tooltip_below: true,
            theme_dark: true,
            reduce_transparency: false,
            locale: UiLocale::default(),
            callbacks: ShotStitchCallbacks::default(),
        }
    }
}

/// Formats a recording media badge such as `"MP4 00:12"` or `"GIF 00:05"`.
#[must_use]
pub fn format_recording_media_badge(is_gif: bool, duration_secs: f32) -> String {
    let total = duration_secs.max(0.0).round() as u32;
    let mins = total / 60;
    let secs = total % 60;
    let fmt = if is_gif { "GIF" } else { "MP4" };
    format!("{fmt} {mins:02}:{secs:02}")
}

/// Formats a recording history item's combined resolution + media badge label
/// (`"1920 × 1080 · MP4 00:12"`).
#[must_use]
pub fn format_recording_resolution_with_badge(
    width: u32,
    height: u32,
    is_gif: bool,
    duration_secs: f32,
) -> String {
    let badge = format_recording_media_badge(is_gif, duration_secs);
    format!("{width} × {height} · {badge}")
}

/// Splits a history item's `resolution_label` into `(clean_resolution, media_badge)` when it
/// carries an encoded recording badge (`" · MP4 MM:SS"` or `" · GIF MM:SS"`).
#[must_use]
pub fn split_history_media_badge(resolution_label: &str) -> (&str, Option<&str>) {
    if let Some((res, badge)) = resolution_label.rsplit_once(" · ") {
        let trimmed = badge.trim();
        if trimmed.starts_with("MP4 ") || trimmed.starts_with("GIF ") {
            return (res.trim(), Some(trimmed));
        }
    }
    (resolution_label, None)
}

/// Returns `true` when `item` represents a saved MP4/GIF screen recording in the history rail.
#[must_use]
pub fn is_recording_history_item(item: &ShotHistoryItemView) -> bool {
    split_history_media_badge(&item.resolution_label)
        .1
        .is_some()
        || item.id.starts_with("rec_")
}

/// Screen recording output container format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum ShotRecordFormat {
    #[default]
    Mp4,
    Gif,
}

/// Audio capture source for MP4 screen recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub enum ShotRecordAudio {
    #[default]
    None,
    System,
    Mic,
    Both,
}

/// Callback table for the floating Nano Liquid Glass region recording control bar.
#[derive(Clone, Default)]
pub struct ShotRecordCallbacks {
    pub on_set_format: Option<Arc<dyn Fn(ShotRecordFormat) + Send + Sync>>,
    pub on_set_fps: Option<ShotIndexCallback>,
    pub on_set_countdown: Option<ShotIndexCallback>,
    pub on_set_audio: Option<Arc<dyn Fn(ShotRecordAudio) + Send + Sync>>,
    pub on_toggle_cursor: Option<ShotBoolCallback>,
    pub on_toggle_hud: Option<ShotBoolCallback>,
    pub on_choose_save_dir: Option<ShotSimpleCallback>,
    pub on_start_or_stop: Option<ShotSimpleCallback>,
    pub on_toggle_pause: Option<ShotSimpleCallback>,
    pub on_cancel: Option<ShotSimpleCallback>,
}

/// View model for the floating Nano Liquid Glass region recording control bar.
pub struct ShotRecordState {
    pub recording: bool,
    pub paused: bool,
    pub countdown_remaining: u8,
    pub elapsed_secs: f32,
    pub frame_count: u64,
    pub format: ShotRecordFormat,
    pub fps_idx: usize,
    pub countdown_idx: usize,
    pub audio: ShotRecordAudio,
    pub include_cursor: bool,
    pub show_hud: bool,
    pub region_w: u32,
    pub region_h: u32,
    pub save_dir_display: String,
    pub save_dir_hovered: bool,
    pub status_text: String,
    pub theme_dark: bool,
    pub reduce_transparency: bool,
    pub locale: UiLocale,
    pub callbacks: ShotRecordCallbacks,
}

impl Default for ShotRecordState {
    fn default() -> Self {
        Self {
            recording: false,
            paused: false,
            countdown_remaining: 0,
            elapsed_secs: 0.0,
            frame_count: 0,
            format: ShotRecordFormat::Mp4,
            fps_idx: 2, // 30 FPS
            countdown_idx: 1, // 3s
            audio: ShotRecordAudio::None,
            include_cursor: true,
            show_hud: false,
            region_w: 0,
            region_h: 0,
            save_dir_display: String::new(),
            save_dir_hovered: false,
            status_text: String::new(),
            theme_dark: true,
            reduce_transparency: false,
            locale: UiLocale::default(),
            callbacks: ShotRecordCallbacks::default(),
        }
    }
}

/// Single animated mouse click ripple displayed in the click-through Key/Mouse HUD.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShotHudRipple {
    pub x_dip: f32,
    pub y_dip: f32,
    /// Normalized animation progress in `0.0..=1.0`.
    pub progress: f32,
    pub is_right: bool,
}

/// View model for the transparent click-through Key/Mouse live recording HUD overlay.
#[derive(Clone)]
pub struct ShotRecordHudState {
    pub width_dip: f32,
    pub height_dip: f32,
    pub key_badges: Vec<String>,
    pub ripples: Vec<ShotHudRipple>,
    pub theme_dark: bool,
    pub reduce_transparency: bool,
}

impl Default for ShotRecordHudState {
    fn default() -> Self {
        Self {
            width_dip: 640.0,
            height_dip: 420.0,
            key_badges: Vec::new(),
            ripples: Vec::new(),
            theme_dark: true,
            reduce_transparency: false,
        }
    }
}
