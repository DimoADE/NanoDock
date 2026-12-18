//! On-demand OCR text translation engine (FreeWeb via WinHTTP + AI multi-protocol translator)
//! ported from RustPin (`rustpin-ocr/src/translate.rs`).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpReadData,
    WinHttpReceiveResponse, WinHttpSendRequest,
};
use windows_core::{HSTRING, PCWSTR, w};

use super::ai_ocr::{
    AiApiProtocol, build_text_request_body, extract_error_message, is_local_endpoint,
    normalize_endpoint, parse_ai_response_content, winhttp_post_json,
};
use crate::model::{OcrLine, OcrResult};

/// Translation request payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranslateRequest {
    pub text: String,
    pub source_lang: String,
    pub target_lang: String,
}

/// One OCR line paired with its translated text for side-by-side or in-place overlay display.
#[derive(Debug, Clone, PartialEq)]
pub struct TranslateLine {
    pub original: OcrLine,
    pub translated: String,
}

/// Complete translation result for an OCR capture.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TranslateResult {
    pub source_text: String,
    pub translated_text: String,
    pub lines: Vec<TranslateLine>,
}

/// Translation backend selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TranslatorKind {
    #[default]
    FreeWeb,
    AiChat,
}

/// Configuration for AI-backed text translation.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AiTranslatorConfig {
    pub protocol: AiApiProtocol,
    pub endpoint: String,
    pub api_key: String,
    pub model: String,
}

/// Picks `"en"` when the text is primarily CJK, otherwise `"zh-CN"`.
#[must_use]
pub fn auto_target_lang(text: &str) -> &'static str {
    let mut total = 0usize;
    let mut cjk = 0usize;
    for ch in text.chars() {
        if !ch.is_whitespace() {
            total += 1;
            if ('\u{4E00}'..='\u{9FFF}').contains(&ch) {
                cjk += 1;
            }
        }
    }
    if total > 0 && cjk * 4 >= total {
        "en"
    } else {
        "zh-CN"
    }
}

/// Translates `req` using either configured AI chat backend or zero-key WinHTTP free web backend.
pub fn translate_text(
    req: &TranslateRequest,
    kind: TranslatorKind,
    ai_cfg: Option<&AiTranslatorConfig>,
) -> Result<String, String> {
    if req.text.trim().is_empty() {
        return Ok(String::new());
    }
    let target = if req.target_lang.is_empty() || req.target_lang == "auto" {
        auto_target_lang(&req.text)
    } else {
        req.target_lang.as_str()
    };

    if kind == TranslatorKind::AiChat
        && let Some(cfg) = ai_cfg
        && is_ai_translator_ready(cfg)
    {
        return translate_via_ai(cfg, &req.text, target);
    }

    translate_via_free_web(&req.text, &req.source_lang, target)
}

/// Translates an existing [`OcrResult`] on demand (without re-running OCR) and aligns per-line output.
pub fn translate_ocr_result(
    ocr: &OcrResult,
    source_lang: &str,
    target_lang: &str,
    kind: TranslatorKind,
    ai_cfg: Option<&AiTranslatorConfig>,
) -> Result<TranslateResult, String> {
    if ocr.full_text.trim().is_empty() {
        return Ok(TranslateResult::default());
    }
    let translated_text = translate_text(
        &TranslateRequest {
            text: ocr.full_text.clone(),
            source_lang: source_lang.to_owned(),
            target_lang: target_lang.to_owned(),
        },
        kind,
        ai_cfg,
    )?;

    let mut translated_lines = translated_text.lines();
    let lines = ocr
        .lines
        .iter()
        .cloned()
        .map(|original| {
            let translated = translated_lines
                .next()
                .unwrap_or(original.text.as_str())
                .to_owned();
            TranslateLine {
                original,
                translated,
            }
        })
        .collect();

    Ok(TranslateResult {
        source_text: ocr.full_text.clone(),
        translated_text,
        lines,
    })
}

fn is_ai_translator_ready(cfg: &AiTranslatorConfig) -> bool {
    let ep = cfg.endpoint.trim();
    let model = cfg.model.trim();
    if ep.is_empty() || model.is_empty() {
        return false;
    }
    cfg.protocol == AiApiProtocol::Ollama
        || is_local_endpoint(ep)
        || !cfg.api_key.trim().is_empty()
}

fn translate_via_ai(cfg: &AiTranslatorConfig, text: &str, target: &str) -> Result<String, String> {
    let target_desc = match target {
        "zh-CN" | "zh" => "Simplified Chinese",
        "en" => "English",
        other => other,
    };
    let prompt = format!(
        "Translate the following text accurately into {target_desc}. Strictly preserve line breaks and line count. Output only the translation without commentary:\n\n{text}"
    );
    let endpoint = normalize_endpoint(cfg.protocol, cfg.endpoint.trim());
    let body = build_text_request_body(cfg.protocol, cfg.model.trim(), &prompt, None);
    let (status, resp) =
        winhttp_post_json(cfg.protocol, &endpoint, cfg.api_key.trim(), body.as_bytes())
            .map_err(|e| e.to_string())?;
    if !(200..300).contains(&status) {
        let detail = extract_error_message(&resp).unwrap_or_else(|| format!("HTTP {status}"));
        return Err(format!("AI translation failed: {detail}"));
    }
    parse_ai_response_content(cfg.protocol, &resp)
        .ok_or_else(|| "AI translation returned empty text".to_owned())
}

fn translate_via_free_web(text: &str, source_lang: &str, target_lang: &str) -> Result<String, String> {
    let sl = if source_lang.trim().is_empty() {
        "auto"
    } else {
        source_lang.trim()
    };
    let path = format!(
        "/translate_a/single?client=gtx&sl={}&tl={}&dt=t&q={}",
        url_encode(sl),
        url_encode(target_lang),
        url_encode(text)
    );
    let body = winhttp_get("translate.googleapis.com", &path)?;
    parse_gtx_response(&body).ok_or_else(|| "failed to parse translation response".to_owned())
}

fn url_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
        }
    }
    out
}

struct WinHttpHandle(*mut std::ffi::c_void);

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn winhttp_get(host: &str, path: &str) -> Result<String, String> {
    unsafe {
        let session = WinHttpOpen(
            w!("NanoShot/1.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen failed".to_owned());
        }
        let _s = WinHttpHandle(session);
        let host_w = HSTRING::from(host);
        let connect = WinHttpConnect(session, &host_w, 443, 0);
        if connect.is_null() {
            return Err("WinHttpConnect failed".to_owned());
        }
        let _c = WinHttpHandle(connect);
        let path_w = HSTRING::from(path);
        let request = WinHttpOpenRequest(
            connect,
            w!("GET"),
            &path_w,
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if request.is_null() {
            return Err("WinHttpOpenRequest failed".to_owned());
        }
        let _r = WinHttpHandle(request);

        let ok = WinHttpSendRequest(request, None, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(request, std::ptr::null_mut()).is_ok();
        if !ok {
            return Err("translation network request failed".to_owned());
        }

        let mut bytes = Vec::new();
        loop {
            let mut avail = 0u32;
            if WinHttpQueryDataAvailable(request, &mut avail).is_err() || avail == 0 {
                break;
            }
            let mut buf = vec![0u8; avail as usize];
            let mut read = 0u32;
            if WinHttpReadData(request, buf.as_mut_ptr().cast(), avail, &mut read).is_err()
                || read == 0
            {
                break;
            }
            bytes.extend_from_slice(&buf[..read as usize]);
        }
        String::from_utf8(bytes).map_err(|e| format!("invalid UTF-8 translation response: {e}"))
    }
}

fn parse_gtx_response(json: &str) -> Option<String> {
    let val: Value = serde_json::from_str(json).ok()?;
    let outer = val.as_array()?.first()?.as_array()?;
    let mut out = String::new();
    for seg in outer {
        if let Some(part) = seg.as_array().and_then(|a| a.first()).and_then(Value::as_str) {
            out.push_str(part);
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_target_lang_detects_chinese_vs_english() {
        assert_eq!(auto_target_lang("你好世界"), "en");
        assert_eq!(auto_target_lang("Hello world from NanoShot"), "zh-CN");
    }

    #[test]
    fn parses_gtx_translation_segments() {
        let raw = r#"[[["Hello ","你好",null,null,1],["world","世界",null,null,1]],null,"zh-CN"]"#;
        assert_eq!(parse_gtx_response(raw).as_deref(), Some("Hello world"));
    }
}
