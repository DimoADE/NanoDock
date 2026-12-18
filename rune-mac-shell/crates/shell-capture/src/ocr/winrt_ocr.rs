use std::cell::Cell;
use std::sync::{OnceLock, mpsc};
use std::time::Duration;

use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::{OcrEngine, OcrResult as WinOcrResult};
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows_core::HSTRING;

use crate::model::{OcrError, OcrLanguageInfo, OcrLine, OcrResult, OcrWord, RgbaBuffer};

static MTA_KEEPALIVE: OnceLock<isize> = OnceLock::new();

thread_local! {
    static THREAD_WINRT_READY: Cell<bool> = const { Cell::new(false) };
}

fn ensure_winrt_initialized() -> Result<(), OcrError> {
    let _ = MTA_KEEPALIVE.get_or_init(|| {
        unsafe { CoIncrementMTAUsage() }
            .map(|cookie| cookie.0 as isize)
            .unwrap_or(0)
    });

    THREAD_WINRT_READY.with(|ready| {
        if Cell::get(ready) {
            return Ok(());
        }
        match unsafe { RoInitialize(RO_INIT_MULTITHREADED) } {
            Ok(()) => {
                ready.set(true);
                Ok(())
            }
            Err(e) if e.code() == RPC_E_CHANGED_MODE => {
                ready.set(true);
                Ok(())
            }
            Err(e) => Err(OcrError::EngineUnavailable(format!(
                "RoInitialize failed: {e}"
            ))),
        }
    })
}

/// Lists all Windows OCR recognizer language packs installed on this machine.
#[must_use]
pub fn available_ocr_languages() -> Vec<OcrLanguageInfo> {
    if ensure_winrt_initialized().is_err() {
        return Vec::new();
    }
    let Ok(list) = OcrEngine::AvailableRecognizerLanguages() else {
        return Vec::new();
    };
    let Ok(count) = list.Size() else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(count as usize);
    for idx in 0..count {
        if let Ok(lang) = list.GetAt(idx) {
            let tag = lang.LanguageTag().map(|s| s.to_string()).unwrap_or_default();
            let display_name = lang
                .DisplayName()
                .map(|s| s.to_string())
                .unwrap_or_else(|_| tag.clone());
            if !tag.is_empty() {
                out.push(OcrLanguageInfo { tag, display_name });
            }
        }
    }
    out
}

fn create_ocr_engine(preferred_lang_tag: Option<&str>) -> Result<(OcrEngine, String), OcrError> {
    if let Some(tag) = preferred_lang_tag.map(str::trim).filter(|s| !s.is_empty())
        && let Ok(lang) = Language::CreateLanguage(&HSTRING::from(tag))
        && OcrEngine::IsLanguageSupported(&lang).unwrap_or(false)
        && let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang)
    {
        let resolved_tag = engine
            .RecognizerLanguage()
            .and_then(|l| l.LanguageTag())
            .map(|s| s.to_string())
            .unwrap_or_else(|_| tag.to_string());
        return Ok((engine, resolved_tag));
    }

    if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        let tag = engine
            .RecognizerLanguage()
            .and_then(|l| l.LanguageTag())
            .map(|s| s.to_string())
            .unwrap_or_else(|_| "user-profile".to_string());
        return Ok((engine, tag));
    }

    if let Ok(list) = OcrEngine::AvailableRecognizerLanguages() {
        let count = list.Size().unwrap_or(0);
        for idx in 0..count {
            if let Ok(lang) = list.GetAt(idx)
                && let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang)
            {
                let tag = lang
                    .LanguageTag()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|_| "default".to_string());
                return Ok((engine, tag));
            }
        }
    }

    Err(OcrError::NoLanguageAvailable)
}

fn build_software_bitmap(image: &RgbaBuffer) -> Result<SoftwareBitmap, OcrError> {
    if image.is_empty() {
        return Err(OcrError::InvalidImage("image is empty".to_string()));
    }
    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(10_000);
    if image.width > max_dim || image.height > max_dim {
        return Err(OcrError::InvalidImage(format!(
            "image {}x{} exceeds OCR maximum dimension {max_dim}",
            image.width, image.height
        )));
    }

    // Convert RGBA8 -> BGRA8 so every Windows 10/11 OCR engine revision accepts the bitmap directly.
    let mut bgra = vec![0u8; image.pixels.len()];
    let (src_chunks, _) = image.pixels.as_chunks::<4>();
    let (dst_chunks, _) = bgra.as_chunks_mut::<4>();
    for (s, d) in src_chunks.iter().zip(dst_chunks.iter_mut()) {
        *d = [s[2], s[1], s[0], s[3]];
    }

    let writer = DataWriter::new()
        .map_err(|e| OcrError::EngineUnavailable(format!("DataWriter::new failed: {e}")))?;
    writer
        .WriteBytes(&bgra)
        .map_err(|e| OcrError::RecognitionFailed(format!("DataWriter::WriteBytes failed: {e}")))?;
    let buffer = writer
        .DetachBuffer()
        .map_err(|e| OcrError::RecognitionFailed(format!("DataWriter::DetachBuffer failed: {e}")))?;

    SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        image.width as i32,
        image.height as i32,
        BitmapAlphaMode::Premultiplied,
    )
    .map_err(|e| OcrError::RecognitionFailed(format!("SoftwareBitmap creation failed: {e}")))
}

fn extract_ocr_result(win_res: &WinOcrResult, language_tag: String) -> Result<OcrResult, OcrError> {
    let full_text = win_res
        .Text()
        .map(|s| s.to_string())
        .map_err(|e| OcrError::RecognitionFailed(format!("OcrResult::Text failed: {e}")))?;
    let win_lines = win_res
        .Lines()
        .map_err(|e| OcrError::RecognitionFailed(format!("OcrResult::Lines failed: {e}")))?;
    let line_count = win_lines.Size().unwrap_or(0);

    let mut lines = Vec::with_capacity(line_count as usize);
    for li in 0..line_count {
        let Ok(win_line) = win_lines.GetAt(li) else {
            continue;
        };
        let line_text = win_line.Text().map(|s| s.to_string()).unwrap_or_default();
        let mut words = Vec::new();
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;

        if let Ok(win_words) = win_line.Words() {
            let word_count = win_words.Size().unwrap_or(0);
            for wi in 0..word_count {
                let Ok(win_word) = win_words.GetAt(wi) else {
                    continue;
                };
                let text = win_word.Text().map(|s| s.to_string()).unwrap_or_default();
                let rect = win_word.BoundingRect().unwrap_or_default();
                min_x = min_x.min(rect.X);
                min_y = min_y.min(rect.Y);
                max_x = max_x.max(rect.X + rect.Width);
                max_y = max_y.max(rect.Y + rect.Height);
                words.push(OcrWord {
                    text,
                    x: rect.X,
                    y: rect.Y,
                    width: rect.Width,
                    height: rect.Height,
                });
            }
        }

        let (lx, ly, lw, lh) = if min_x.is_finite() && min_y.is_finite() {
            (min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0))
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };

        lines.push(OcrLine {
            text: line_text,
            x: lx,
            y: ly,
            width: lw,
            height: lh,
            words,
        });
    }

    Ok(OcrResult {
        language_tag,
        full_text,
        lines,
    })
}

/// Performs local offline OCR on an [`RgbaBuffer`] using Windows WinRT `Windows::Media::Ocr`.
///
/// Uses `IAsyncOperation::when` + `std::sync::mpsc::channel` with a 10-second timeout instead of
/// blocking WinRT synchronous waits.
pub fn recognize_rgba(
    image: &RgbaBuffer,
    preferred_lang_tag: Option<&str>,
) -> Result<OcrResult, OcrError> {
    ensure_winrt_initialized()?;
    let (engine, resolved_tag) = create_ocr_engine(preferred_lang_tag)?;
    let bitmap = build_software_bitmap(image)?;

    let op = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| OcrError::RecognitionFailed(format!("RecognizeAsync failed: {e}")))?;

    let (tx, rx) = mpsc::channel::<Result<WinOcrResult, String>>();
    op.when(move |outcome| {
        let _ = tx.send(outcome.map_err(|e| e.to_string()));
    })
    .map_err(|e| OcrError::RecognitionFailed(format!("RecognizeAsync::when failed: {e}")))?;

    let win_res = match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(Ok(res)) => res,
        Ok(Err(msg)) => return Err(OcrError::RecognitionFailed(msg)),
        Err(mpsc::RecvTimeoutError::Timeout) => return Err(OcrError::TimedOut),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            return Err(OcrError::RecognitionFailed(
                "OCR completion channel closed unexpectedly".to_string(),
            ));
        }
    };

    extract_ocr_result(&win_res, resolved_tag)
}
