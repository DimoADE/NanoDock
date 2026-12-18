pub mod ai_ocr;
pub mod local_ocr;
pub mod manager;
pub mod translate;
pub mod winrt_ocr;

pub use ai_ocr::{AiApiProtocol, AiVisionOcrConfig, AiVisionOcrEngine, normalize_endpoint};
pub use local_ocr::{DetectedLocalOcr, LocalOcrConfig, PpOcrConfig, detect_local_ocr_paths};
pub use manager::{MultiOcrConfig, OcrProviderKind, recognize_with_config};
pub use translate::{
    AiTranslatorConfig, TranslateLine, TranslateRequest, TranslateResult, TranslatorKind,
    auto_target_lang, translate_ocr_result, translate_text,
};
pub use winrt_ocr::{available_ocr_languages, recognize_rgba};
