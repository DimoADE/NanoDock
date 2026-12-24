#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! `shell-capture`: RustPin-powered screenshot capture (DXGI+HDR+GDI black-frame proof),
//! smart UIA window/element snapping, bidirectional scroll stitching, native MP4/GIF screen
//! recording, multi-engine OCR & translation, non-destructive vector annotations, history/color
//! stores, and clipboard/file export.

pub mod annotate;
pub mod export;
pub mod grab;
pub mod history;
pub mod model;
pub mod ocr;
pub mod recorder;
pub mod stitch;

pub use annotate::{
    AnnotationDocument, clear_render_caches, composite_annotations, hit_test_items,
    hit_test_items_scaled, item_bounding_rect, render_annotation_layer, snap_angle_45,
};
pub use export::{
    ClipboardPinContent, copy_image_to_clipboard, copy_text_to_clipboard, default_save_directory,
    encode_image, flip_rgba_horizontal, flip_rgba_vertical, format_file_name, parse_hex_color,
    read_clipboard_pin_content, render_color_swatch_card, render_text_pin_card, rotate_rgba_ccw,
    rotate_rgba_cw, run_custom_send_command, save_image_to_file,
};
pub use grab::{
    GdiRegionCapturer, SnapWindowEntry, aces_tonemap_channel, capture_all_monitors,
    capture_monitor_at_point, capture_rect_gdi, collect_window_uia_elements, f16_to_f32,
    is_hdr_color_space, is_likely_black_frame, linear_to_srgb_u8, resolve_snap_hierarchy,
    tonemap_rgba16f_to_rgba8,
};
pub use history::{
    ColorHistoryEntry, ColorHistoryStore, MAX_COLOR_HISTORY, MAX_HISTORY_ENTRIES, PinArchiveStack,
    RestoredPinPayload, ShotHistoryStore,
};
pub use model::{
    AnnotationItem, AnnotationStyle, AnnotationTool, CapturedMonitor, ExportFormat, ExportOptions,
    EyedropperSample, HistoryEntryMeta, HistoryMediaKind, HistoryRecord, MagnifierSample, OcrError,
    OcrLanguageInfo, OcrLine, OcrResult, OcrWord, PointF, RectF, ResizeEdge, RgbaBuffer, RgbaColor,
    SelectionRect, VirtualCanvas,
};
pub use ocr::{
    AiApiProtocol, AiTranslatorConfig, AiVisionOcrConfig, AiVisionOcrEngine, DetectedLocalOcr,
    LocalOcrConfig, MultiOcrConfig, OcrProviderKind, PpOcrConfig, TranslateLine, TranslateRequest,
    TranslateResult, TranslatorKind, auto_target_lang, available_ocr_languages,
    detect_local_ocr_paths, normalize_endpoint, recognize_rgba, recognize_with_config,
    translate_ocr_result, translate_text,
};
pub use recorder::{
    AUDIO_BITS_PER_SAMPLE, AUDIO_CHANNELS, AUDIO_SAMPLE_RATE, AudioCapturer, AudioSource,
    GifRecorder, Mp4Recorder, RecordConfig, RecordFormat, bgra_to_nv12, mix_pcm16_into,
};
pub use stitch::{ScrollStitcher, StitchDirection, StitchUpdate};
