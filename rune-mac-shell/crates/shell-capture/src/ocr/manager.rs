//! Multi-engine OCR orchestrator ported from RustPin (`rustpin-ocr/src/lib.rs`).
//!
//! Supports Windows Native (zero-config default), Local OCR, PP-OCRv4, and AI Multimodal Vision
//! (OpenAI / Ollama / Anthropic) with automatic fallback to Windows Native OCR when enabled.

use serde::{Deserialize, Serialize};

use super::ai_ocr::{AiVisionOcrConfig, AiVisionOcrEngine};
use super::local_ocr::{LocalOcrConfig, PpOcrConfig, recognize_local_cli, recognize_pp_ocr};
use super::winrt_ocr::recognize_rgba;
use crate::model::{OcrError, OcrResult, RgbaBuffer};

/// Selectable OCR backend provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OcrProviderKind {
    /// Windows 10/11 built-in offline WinRT OCR (zero configuration).
    #[default]
    WindowsNative,
    /// Local OCR bridge / component.
    LocalOcr,
    /// PP-OCRv4 offline external worker.
    PpOcr,
    /// AI multimodal vision OCR (OpenAI / Ollama / Anthropic).
    AiVision,
}

impl OcrProviderKind {
    #[must_use]
    pub const fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::LocalOcr,
            2 => Self::PpOcr,
            3 => Self::AiVision,
            _ => Self::WindowsNative,
        }
    }

    #[must_use]
    pub const fn to_u32(self) -> u32 {
        match self {
            Self::WindowsNative => 0,
            Self::LocalOcr => 1,
            Self::PpOcr => 2,
            Self::AiVision => 3,
        }
    }
}

/// Complete multi-engine OCR configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiOcrConfig {
    pub provider: OcrProviderKind,
    pub fallback_to_windows: bool,
    pub windows_language_tag: Option<String>,
    pub local: LocalOcrConfig,
    pub pp_ocr: PpOcrConfig,
    pub ai_vision: AiVisionOcrConfig,
}

impl Default for MultiOcrConfig {
    fn default() -> Self {
        Self {
            provider: OcrProviderKind::WindowsNative,
            fallback_to_windows: true,
            windows_language_tag: None,
            local: LocalOcrConfig::default(),
            pp_ocr: PpOcrConfig::default(),
            ai_vision: AiVisionOcrConfig::default(),
        }
    }
}

/// Runs OCR using `config.provider`, gracefully falling back to Windows Native OCR when enabled
/// and the primary provider is unconfigured or errors at runtime. Returns `(OcrResult, provider_name)`.
pub fn recognize_with_config(
    image: &RgbaBuffer,
    config: &MultiOcrConfig,
) -> Result<(OcrResult, String), OcrError> {
    if image.is_empty() {
        return Err(OcrError::InvalidImage("image is empty".to_owned()));
    }

    let primary_res = match config.provider {
        OcrProviderKind::WindowsNative => {
            recognize_rgba(image, config.windows_language_tag.as_deref())
                .map(|r| (r, "Windows OCR".to_owned()))
        }
        OcrProviderKind::LocalOcr => {
            recognize_local_cli(image, &config.local).map(|r| (r, "Local OCR".to_owned()))
        }
        OcrProviderKind::PpOcr => {
            recognize_pp_ocr(image, &config.pp_ocr).map(|r| (r, "PP-OCRv4".to_owned()))
        }
        OcrProviderKind::AiVision => AiVisionOcrEngine::new(config.ai_vision.clone())
            .recognize(image)
            .map(|r| (r, "AI Vision OCR".to_owned())),
    };

    match primary_res {
        Ok(ok) => Ok(ok),
        Err(err) => {
            if config.fallback_to_windows && config.provider != OcrProviderKind::WindowsNative
                && let Ok(fb) = recognize_rgba(image, config.windows_language_tag.as_deref())
            {
                return Ok((fb, "Windows OCR (fallback)".to_owned()));
            }
            Err(err)
        }
    }
}
