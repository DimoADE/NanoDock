//! Generation-guarded background multi-engine OCR & on-demand translation worker for NanoShot.
//!
//! All `shell_capture::recognize_with_config` and `translate_ocr_result` invocations execute
//! off the UI thread via [`CaptureHostBridge::submit_background`]; stale results from superseded
//! or cancelled sessions are silently dropped.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rune::TextEdit;
use shell_capture::{
    AiTranslatorConfig, MultiOcrConfig, OcrError, OcrLine, OcrResult, RgbaBuffer, TranslatorKind,
    recognize_with_config, translate_ocr_result,
};

use crate::ui::{ShotOcrLineView, ShotOcrState};

use super::bridge::CaptureHostBridge;

/// Result payload mapped onto selection-local DIP coordinates ready for UI application.
#[derive(Clone, Debug)]
pub(crate) struct OcrDispatchResult {
    pub(crate) generation: u64,
    pub(crate) provider_label: String,
    pub(crate) language_tag: String,
    pub(crate) full_text: String,
    pub(crate) lines: Vec<ShotOcrLineView>,
    pub(crate) error_message: Option<String>,
    pub(crate) missing_language_pack: bool,
}

impl OcrDispatchResult {
    /// Applies this recognition outcome onto `target` in place on the Rune UI thread.
    pub(crate) fn apply_to_ui(self, target: &mut ShotOcrState) {
        target.loading = false;
        target.provider_label = self.provider_label;
        target.language_tag = self.language_tag;
        target.text_edit = TextEdit::new(&self.full_text);
        target.full_text = self.full_text;
        target.lines = self.lines;
        target.error_message = self.error_message;
        target.missing_language_pack = self.missing_language_pack;
        target.translating = false;
        target.translated_text.clear();
        target.translation_error = None;
    }
}

/// On-demand translation dispatch result ready for UI application.
#[derive(Clone, Debug)]
pub(crate) struct TranslateDispatchResult {
    pub(crate) generation: u64,
    pub(crate) translated_text: String,
    pub(crate) line_translations: Vec<String>,
    pub(crate) error_message: Option<String>,
}

impl TranslateDispatchResult {
    pub(crate) fn apply_to_ui(self, target: &mut ShotOcrState) {
        target.translating = false;
        target.translated_text = self.translated_text;
        target.translation_error = self.error_message;
        for (line, tr) in target.lines.iter_mut().zip(self.line_translations) {
            line.translated_text = if tr.trim().is_empty() { None } else { Some(tr) };
        }
    }
}

/// Generation-counter single-flight coordinator for background OCR and on-demand translation.
#[derive(Clone)]
pub(crate) struct OcrWorker {
    generation: Arc<AtomicU64>,
    bridge: Arc<dyn CaptureHostBridge>,
}

impl OcrWorker {
    pub(crate) fn new(bridge: Arc<dyn CaptureHostBridge>) -> Self {
        Self {
            generation: Arc::new(AtomicU64::new(0)),
            bridge,
        }
    }

    pub(crate) fn cancel_all(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    #[inline]
    pub(crate) fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Dispatches multi-engine OCR (with optional Windows fallback) onto the background worker pool.
    pub(crate) fn request_ocr<F>(
        &self,
        cropped: RgbaBuffer,
        config: MultiOcrConfig,
        dpi_scale: f32,
        on_ready: F,
    ) -> u64
    where
        F: FnOnce(OcrDispatchResult) + Send + 'static,
    {
        let ticket = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let gen_ref = Arc::clone(&self.generation);
        let safe_scale = dpi_scale.clamp(0.5, 4.0);

        self.bridge.submit_background(Box::new(move || {
            if gen_ref.load(Ordering::Acquire) != ticket {
                return;
            }
            let outcome = match recognize_with_config(&cropped, &config) {
                Ok((res, provider)) => map_ocr_success(ticket, res, provider, safe_scale),
                Err(err) => map_ocr_error(ticket, err),
            };
            if gen_ref.load(Ordering::Acquire) != ticket {
                return;
            }
            on_ready(outcome);
        }));

        ticket
    }

    /// Dispatches on-demand translation of the current OCR text + lines on the background pool.
    pub(crate) fn request_translate<F>(
        &self,
        full_text: String,
        line_texts: Vec<String>,
        kind: TranslatorKind,
        ai_cfg: Option<AiTranslatorConfig>,
        on_ready: F,
    ) -> u64
    where
        F: FnOnce(TranslateDispatchResult) + Send + 'static,
    {
        let ticket = self.generation.load(Ordering::Acquire);
        let gen_ref = Arc::clone(&self.generation);

        self.bridge.submit_background(Box::new(move || {
            if gen_ref.load(Ordering::Acquire) != ticket {
                return;
            }
            let ocr_result = OcrResult {
                language_tag: String::new(),
                full_text,
                lines: line_texts
                    .into_iter()
                    .map(|text| OcrLine {
                        text,
                        x: 0.0,
                        y: 0.0,
                        width: 0.0,
                        height: 0.0,
                        words: Vec::new(),
                    })
                    .collect(),
            };
            let outcome =
                match translate_ocr_result(&ocr_result, "auto", "auto", kind, ai_cfg.as_ref()) {
                    Ok(res) => TranslateDispatchResult {
                        generation: ticket,
                        translated_text: res.translated_text,
                        line_translations: res.lines.into_iter().map(|l| l.translated).collect(),
                        error_message: None,
                    },
                    Err(err) => TranslateDispatchResult {
                        generation: ticket,
                        translated_text: String::new(),
                        line_translations: Vec::new(),
                        error_message: Some(err),
                    },
                };
            if gen_ref.load(Ordering::Acquire) != ticket {
                return;
            }
            on_ready(outcome);
        }));

        ticket
    }
}

fn map_ocr_success(
    generation: u64,
    res: OcrResult,
    provider_label: String,
    dpi_scale: f32,
) -> OcrDispatchResult {
    let lines = res
        .lines
        .into_iter()
        .map(|line| ShotOcrLineView {
            text: line.text,
            translated_text: None,
            x_dip: (line.x / dpi_scale).max(0.0),
            y_dip: (line.y / dpi_scale).max(0.0),
            width_dip: (line.width / dpi_scale).max(0.0),
            height_dip: (line.height / dpi_scale).max(0.0),
        })
        .collect();
    OcrDispatchResult {
        generation,
        provider_label,
        language_tag: res.language_tag,
        full_text: res.full_text,
        lines,
        error_message: None,
        missing_language_pack: false,
    }
}

fn map_ocr_error(generation: u64, err: OcrError) -> OcrDispatchResult {
    match err {
        OcrError::NoLanguageAvailable => OcrDispatchResult {
            generation,
            provider_label: "Windows OCR".to_owned(),
            language_tag: String::new(),
            full_text: String::new(),
            lines: Vec::new(),
            error_message: None,
            missing_language_pack: true,
        },
        other => OcrDispatchResult {
            generation,
            provider_label: String::new(),
            language_tag: String::new(),
            full_text: String::new(),
            lines: Vec::new(),
            error_message: Some(other.to_string()),
            missing_language_pack: false,
        },
    }
}

/// Opens Windows Settings -> Time & Language so the user can install an OCR language pack.
pub(crate) fn open_ocr_language_settings(bridge: &dyn CaptureHostBridge) {
    bridge.submit_background(Box::new(|| {
        if let Err(err) = shell_win32::open_settings_uri("ms-settings:regionlanguage") {
            shell_win32::log_warn(format!(
                "[nanoshot] failed to open ms-settings:regionlanguage: {err}"
            ));
        }
    }));
}
