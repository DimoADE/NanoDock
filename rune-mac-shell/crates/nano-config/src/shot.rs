//! Persistent preferences for the built-in NanoShot screenshot, annotation, OCR, and recording suite.

use serde::{Deserialize, Serialize};

/// Default filename template used when saving screenshots.
pub const DEFAULT_NANOSHOT_FILE_NAME_TEMPLATE: &str = "NanoShot_{YYYYMMDD}_{HHMMSS}";

const fn default_true() -> bool {
    true
}

/// Persistent preferences for the built-in NanoShot (RustPin-powered) screenshot, annotation,
/// multi-engine OCR/translation, scroll-stitching, recording, and pinning suite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NanoShotPreferences {
    // 常规与捕获
    pub enabled: bool,
    pub finish_on_release: bool,
    pub copy_also_saves: bool,
    pub save_directory: String,
    pub file_name_template: String,
    pub image_format: u32,
    pub jpeg_quality: u32,
    pub hide_shell_during_capture: bool,
    pub show_magnifier_loupe: bool,
    pub auto_snap_windows: bool,
    pub smart_ui_element_snap: bool,
    pub show_pixel_ruler: bool,
    pub show_shortcut_hint_card: bool,
    pub show_completion_toast: bool,
    // 标注、OCR 与历史
    pub default_stroke_width: u32,
    pub default_accent_color: u32,
    pub default_corner_radius: u32,
    pub default_arrow_style: u32,
    pub default_line_style: u32,
    pub default_marker_style: u32,
    pub mosaic_block_size: u32,
    pub watermark_text: String,
    pub ocr_language_tag: String,
    /// `0` = Windows Native, `1` = Local OCR, `2` = PP-OCRv4, `3` = AI Vision.
    pub ocr_provider: u32,
    pub ocr_fallback_to_windows: bool,
    /// `0` = OpenAI, `1` = Ollama, `2` = Anthropic.
    pub ai_protocol: u32,
    pub ai_endpoint: String,
    pub ai_api_key: String,
    pub ai_model: String,
    /// `0` = FreeWeb, `1` = AI Chat.
    pub translator_kind: u32,
    pub history_limit: u32,
    /// When `true`, annotated derivative images appear directly in the chronological history list
    /// instead of being nested under their original screenshot (default `false`).
    pub history_show_annotated_directly: bool,
    pub pin_default_opacity: u32,
    pub pin_keep_shadow: bool,
    /// `0` = Modern Blue Glow, `1` = Minimal Soft Gray Shadow.
    pub pin_glow_style: u32,
    /// `0` = Re-annotate, `1` = Close Pin, `2` = Copy Image.
    pub pin_double_click_action: u32,
    // 区域录屏
    /// Custom directory for region screen recordings (MP4 / GIF). Empty falls back to
    /// `save_directory` if configured, otherwise the default NanoShot directory.
    #[serde(default)]
    pub record_save_directory: String,
    /// `0` = MP4 (H.264), `1` = GIF.
    pub record_format: u32,
    pub record_fps: u32,
    pub record_delay_secs: u32,
    /// `0` = None, `1` = System, `2` = Microphone, `3` = Both.
    pub record_audio_source: u32,
    pub record_show_cursor: bool,
    pub record_show_input_hud: bool,
    #[serde(default = "default_true")]
    pub record_show_selection_border: bool,
    // 入口与扩展
    pub control_center_uses_nanoshot: bool,
    pub custom_send_command: String,
}

impl Default for NanoShotPreferences {
    fn default() -> Self {
        Self {
            enabled: true,
            finish_on_release: false,
            copy_also_saves: false,
            save_directory: String::new(),
            file_name_template: DEFAULT_NANOSHOT_FILE_NAME_TEMPLATE.to_owned(),
            image_format: 0,
            jpeg_quality: 92,
            hide_shell_during_capture: false,
            show_magnifier_loupe: true,
            auto_snap_windows: true,
            smart_ui_element_snap: true,
            show_pixel_ruler: false,
            show_shortcut_hint_card: true,
            show_completion_toast: true,
            default_stroke_width: 4,
            default_accent_color: 0,
            default_corner_radius: 0,
            default_arrow_style: 0,
            default_line_style: 0,
            default_marker_style: 0,
            mosaic_block_size: 12,
            watermark_text: "NanoShot".to_owned(),
            ocr_language_tag: String::new(),
            ocr_provider: 0,
            ocr_fallback_to_windows: true,
            ai_protocol: 0,
            ai_endpoint: String::new(),
            ai_api_key: String::new(),
            ai_model: String::new(),
            translator_kind: 0,
            history_limit: 20,
            history_show_annotated_directly: false,
            pin_default_opacity: 100,
            pin_keep_shadow: true,
            pin_glow_style: 0,
            pin_double_click_action: 0,
            record_save_directory: String::new(),
            record_format: 0,
            record_fps: 30,
            record_delay_secs: 0,
            record_audio_source: 0,
            record_show_cursor: true,
            record_show_input_hud: true,
            record_show_selection_border: true,
            control_center_uses_nanoshot: true,
            custom_send_command: String::new(),
        }
    }
}

impl NanoShotPreferences {
    /// Clamps and sanitizes all NanoShot settings to valid bounds.
    pub fn normalize(&mut self) {
        self.finish_on_release = false;
        self.save_directory = self.save_directory.trim().to_owned();
        self.file_name_template = self.file_name_template.trim().to_owned();
        if self.file_name_template.is_empty() {
            self.file_name_template = DEFAULT_NANOSHOT_FILE_NAME_TEMPLATE.to_owned();
        }
        self.image_format = self.image_format.min(2);
        self.jpeg_quality = self.jpeg_quality.clamp(60, 100);
        self.default_stroke_width = match self.default_stroke_width {
            ..=2 => 2,
            3..=4 => 4,
            _ => 6,
        };
        self.default_accent_color = self.default_accent_color.min(7);
        self.default_corner_radius = self.default_corner_radius.min(48);
        self.default_arrow_style = self.default_arrow_style.min(6);
        self.default_line_style = self.default_line_style.min(4);
        self.default_marker_style = self.default_marker_style.min(4);
        self.mosaic_block_size = self.mosaic_block_size.clamp(6, 24);
        self.watermark_text = self.watermark_text.trim().to_owned();
        if self.watermark_text.is_empty() {
            self.watermark_text = "NanoShot".to_owned();
        }
        self.ocr_language_tag = self.ocr_language_tag.trim().to_owned();
        self.ocr_provider = self.ocr_provider.min(3);
        self.ai_protocol = self.ai_protocol.min(2);
        self.ai_endpoint = self.ai_endpoint.trim().to_owned();
        self.ai_api_key = self.ai_api_key.trim().to_owned();
        self.ai_model = self.ai_model.trim().to_owned();
        self.translator_kind = self.translator_kind.min(1);
        self.history_limit = self.history_limit.min(20);
        self.pin_default_opacity = self.pin_default_opacity.clamp(50, 100);
        self.pin_glow_style = self.pin_glow_style.min(1);
        self.pin_double_click_action = self.pin_double_click_action.min(2);
        self.record_save_directory = self.record_save_directory.trim().to_owned();
        self.record_format = self.record_format.min(1);
        self.record_fps = match self.record_fps {
            ..=18 => 15,
            19..=26 => 24,
            27..=45 => 30,
            _ => 60,
        };
        self.record_delay_secs = self.record_delay_secs.min(10);
        self.record_audio_source = self.record_audio_source.min(3);
        self.custom_send_command = self.custom_send_command.trim().to_owned();
    }

    /// Resolves the preferred recording save directory string before OS default fallback:
    /// uses `record_save_directory` when non-empty, otherwise falls back to `save_directory`.
    #[must_use]
    pub fn effective_record_save_dir(&self) -> Option<&str> {
        let rec = self.record_save_directory.trim();
        if !rec.is_empty() {
            return Some(rec);
        }
        let shot = self.save_directory.trim();
        if !shot.is_empty() {
            return Some(shot);
        }
        None
    }
}
