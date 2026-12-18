//! Multimodal AI Vision OCR engine & multi-protocol WinHTTP JSON client ported from RustPin
//! (`rustpin-ocr/src/ai_ocr.rs`), supporting OpenAI-compatible, Ollama native, and Anthropic APIs.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use windows::Win32::Foundation::GetLastError;
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpAddRequestHeaders,
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetTimeouts,
};
use windows_core::{HSTRING, PCWSTR, w};

use crate::export::encode_image;
use crate::model::{ExportFormat, OcrError, OcrLine, OcrResult, RgbaBuffer};

/// Supported AI HTTP API protocols for vision OCR and text translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AiApiProtocol {
    /// OpenAI Chat Completions compatible (`/v1/chat/completions`).
    #[default]
    OpenAi,
    /// Ollama native chat API (`/api/chat`).
    Ollama,
    /// Anthropic Messages API (`/v1/messages`).
    Anthropic,
}

impl AiApiProtocol {
    #[must_use]
    pub const fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::Ollama,
            2 => Self::Anthropic,
            _ => Self::OpenAi,
        }
    }

    #[must_use]
    pub const fn to_u32(self) -> u32 {
        match self {
            Self::OpenAi => 0,
            Self::Ollama => 1,
            Self::Anthropic => 2,
        }
    }
}

/// Configuration for multimodal AI vision OCR.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiVisionOcrConfig {
    pub protocol: AiApiProtocol,
    pub endpoint: String,
    pub api_key: String,
    pub model: String,
    pub prompt: String,
}

impl Default for AiVisionOcrConfig {
    fn default() -> Self {
        Self {
            protocol: AiApiProtocol::OpenAi,
            endpoint: String::new(),
            api_key: String::new(),
            model: String::new(),
            prompt: "Please accurately recognize all text in this image, preserving original line breaks and paragraphs. Output only the recognized plain text without explanations or Markdown fences.".to_owned(),
        }
    }
}

/// Multimodal AI vision OCR engine using Windows native WinHTTP (inherits system proxy).
pub struct AiVisionOcrEngine {
    config: AiVisionOcrConfig,
}

impl AiVisionOcrEngine {
    #[must_use]
    pub fn new(config: AiVisionOcrConfig) -> Self {
        Self { config }
    }

    #[must_use]
    pub fn is_available(&self) -> bool {
        let endpoint = self.config.endpoint.trim();
        let model = self.config.model.trim();
        if endpoint.is_empty() || model.is_empty() {
            return false;
        }
        if parse_url(&normalize_endpoint(self.config.protocol, endpoint)).is_err() {
            return false;
        }
        self.config.protocol == AiApiProtocol::Ollama
            || is_local_endpoint(endpoint)
            || !self.config.api_key.trim().is_empty()
    }

    /// Sends a lightweight handshake request to verify endpoint, protocol, model, and API key.
    pub fn test_connection(&self) -> Result<String, OcrError> {
        if !self.is_available() {
            return Err(OcrError::EngineUnavailable(
                "AI endpoint, model, or API key is not configured".to_owned(),
            ));
        }
        let endpoint = normalize_endpoint(self.config.protocol, self.config.endpoint.trim());
        let body = build_text_request_body(
            self.config.protocol,
            self.config.model.trim(),
            "Reply OK",
            Some(16),
        );
        let (status, resp) = winhttp_post_json(
            self.config.protocol,
            &endpoint,
            self.config.api_key.trim(),
            body.as_bytes(),
        )?;
        if !(200..300).contains(&status) {
            return Err(OcrError::RecognitionFailed(format_http_error(status, &resp)));
        }
        parse_ai_response_content(self.config.protocol, &resp)
            .map(|s| s.trim().to_owned())
            .ok_or_else(|| {
                OcrError::RecognitionFailed("AI endpoint responded without text content".to_owned())
            })
    }

    /// Recognizes text from `image` via multimodal vision API.
    pub fn recognize(&self, image: &RgbaBuffer) -> Result<OcrResult, OcrError> {
        if image.is_empty() {
            return Err(OcrError::InvalidImage("image is empty".to_owned()));
        }
        if !self.is_available() {
            return Err(OcrError::EngineUnavailable(
                "AI vision OCR is not configured".to_owned(),
            ));
        }
        let png_bytes = encode_image(image, ExportFormat::Png, 100)
            .map_err(|e| OcrError::RecognitionFailed(format!("PNG encode failed: {e}")))?;
        let b64 = encode_base64(&png_bytes);
        let endpoint = normalize_endpoint(self.config.protocol, self.config.endpoint.trim());
        let body = build_vision_request_body(
            self.config.protocol,
            self.config.model.trim(),
            self.config.prompt.trim(),
            &b64,
        );
        let (status, resp) = winhttp_post_json(
            self.config.protocol,
            &endpoint,
            self.config.api_key.trim(),
            body.as_bytes(),
        )?;
        if !(200..300).contains(&status) {
            return Err(OcrError::RecognitionFailed(format_http_error(status, &resp)));
        }
        if let Some(content) = parse_ai_response_content(self.config.protocol, &resp) {
            let cleaned = strip_markdown_fence(&content);
            let lines: Vec<OcrLine> = cleaned
                .lines()
                .map(str::trim_end)
                .filter(|l| !l.trim().is_empty())
                .map(|line| OcrLine {
                    text: line.to_owned(),
                    x: 0.0,
                    y: 0.0,
                    width: 0.0,
                    height: 0.0,
                    words: Vec::new(),
                })
                .collect();
            let full_text = lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            return Ok(OcrResult {
                language_tag: format!("ai:{}", self.config.model.trim()),
                full_text,
                lines,
            });
        }
        if let Some(msg) = extract_error_message(&resp) {
            return Err(OcrError::RecognitionFailed(msg));
        }
        Err(OcrError::RecognitionFailed(
            "failed to parse text from AI response".to_owned(),
        ))
    }
}

fn build_vision_request_body(
    protocol: AiApiProtocol,
    model: &str,
    prompt: &str,
    png_b64: &str,
) -> String {
    let payload = match protocol {
        AiApiProtocol::OpenAi => serde_json::json!({
            "model": model,
            "temperature": 0,
            "messages": [{
                "role": "user",
                "content": [
                    { "type": "text", "text": prompt },
                    { "type": "image_url", "image_url": { "url": format!("data:image/png;base64,{png_b64}") } }
                ]
            }]
        }),
        AiApiProtocol::Ollama => serde_json::json!({
            "model": model,
            "stream": false,
            "messages": [{
                "role": "user",
                "content": prompt,
                "images": [png_b64]
            }]
        }),
        AiApiProtocol::Anthropic => serde_json::json!({
            "model": model,
            "max_tokens": 4096,
            "messages": [{
                "role": "user",
                "content": [
                    { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": png_b64 } },
                    { "type": "text", "text": prompt }
                ]
            }]
        }),
    };
    payload.to_string()
}

pub(crate) fn build_text_request_body(
    protocol: AiApiProtocol,
    model: &str,
    prompt: &str,
    max_tokens: Option<u32>,
) -> String {
    let payload = match protocol {
        AiApiProtocol::OpenAi => {
            if let Some(mt) = max_tokens {
                serde_json::json!({
                    "model": model,
                    "max_tokens": mt,
                    "temperature": 0.1,
                    "messages": [{ "role": "user", "content": prompt }]
                })
            } else {
                serde_json::json!({
                    "model": model,
                    "temperature": 0.1,
                    "messages": [{ "role": "user", "content": prompt }]
                })
            }
        }
        AiApiProtocol::Ollama => serde_json::json!({
            "model": model,
            "stream": false,
            "messages": [{ "role": "user", "content": prompt }]
        }),
        AiApiProtocol::Anthropic => serde_json::json!({
            "model": model,
            "max_tokens": max_tokens.unwrap_or(4096),
            "messages": [{ "role": "user", "content": prompt }]
        }),
    };
    payload.to_string()
}

/// Auto-completes base endpoint URLs with the protocol's standard path when omitted.
#[must_use]
pub fn normalize_endpoint(protocol: AiApiProtocol, raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    match protocol {
        AiApiProtocol::OpenAi => {
            if lower.ends_with("/chat/completions")
                || lower.ends_with("/completions")
                || lower.ends_with("/responses")
            {
                trimmed.to_owned()
            } else {
                format!("{trimmed}/chat/completions")
            }
        }
        AiApiProtocol::Ollama => {
            if lower.ends_with("/api/chat") || lower.ends_with("/api/generate") {
                trimmed.to_owned()
            } else {
                format!("{trimmed}/api/chat")
            }
        }
        AiApiProtocol::Anthropic => {
            if lower.ends_with("/messages") {
                trimmed.to_owned()
            } else if lower.ends_with("/v1") {
                format!("{trimmed}/messages")
            } else {
                format!("{trimmed}/v1/messages")
            }
        }
    }
}

pub(crate) fn is_local_endpoint(url: &str) -> bool {
    let Ok((_, host, _, _)) = parse_url(url.trim()) else {
        return false;
    };
    let h = host.trim_matches(['[', ']']).to_ascii_lowercase();
    matches!(h.as_str(), "localhost" | "127.0.0.1" | "::1" | "0.0.0.0")
}

fn format_http_error(status: u32, resp: &str) -> String {
    if let Some(msg) = extract_error_message(resp) {
        return format!("HTTP {status}: {msg}");
    }
    let snippet: String = resp.trim().chars().take(160).collect();
    if snippet.is_empty() {
        format!("AI endpoint returned HTTP {status}")
    } else {
        format!("HTTP {status}: {snippet}")
    }
}

fn parse_url(url: &str) -> Result<(bool, String, u16, String), OcrError> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(OcrError::RecognitionFailed(
            "Endpoint must start with http:// or https://".to_owned(),
        ));
    };
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = if host_port.starts_with('[') {
        let end_bracket = host_port
            .find(']')
            .ok_or_else(|| OcrError::RecognitionFailed("invalid IPv6 host".to_owned()))?;
        let h = &host_port[..=end_bracket];
        let rem = &host_port[end_bracket + 1..];
        let port = if let Some(p) = rem.strip_prefix(':') {
            p.parse::<u16>()
                .map_err(|_| OcrError::RecognitionFailed("invalid port".to_owned()))?
        } else if https {
            443
        } else {
            80
        };
        (h.to_owned(), port)
    } else if let Some((h, p)) = host_port.rsplit_once(':') {
        let port = p
            .parse::<u16>()
            .map_err(|_| OcrError::RecognitionFailed("invalid port".to_owned()))?;
        (h.to_owned(), port)
    } else {
        (host_port.to_owned(), if https { 443 } else { 80 })
    };
    if host.is_empty() {
        return Err(OcrError::RecognitionFailed("missing host".to_owned()));
    }
    Ok((https, host, port, path.to_owned()))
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

pub(crate) fn winhttp_post_json(
    protocol: AiApiProtocol,
    url: &str,
    api_key: &str,
    body: &[u8],
) -> Result<(u32, String), OcrError> {
    let (https, host, port, path) = parse_url(url)?;
    unsafe {
        let session = WinHttpOpen(
            w!("NanoShot/1.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err(OcrError::RecognitionFailed("WinHttpOpen failed".to_owned()));
        }
        let _sess_guard = WinHttpHandle(session);
        let _ = WinHttpSetTimeouts(session, 10_000, 10_000, 20_000, 60_000);

        let host_w = HSTRING::from(host);
        let connect = WinHttpConnect(session, &host_w, port, 0);
        if connect.is_null() {
            return Err(OcrError::RecognitionFailed("WinHttpConnect failed".to_owned()));
        }
        let _conn_guard = WinHttpHandle(connect);

        let path_w = HSTRING::from(path);
        let flags = if https { WINHTTP_FLAG_SECURE } else { Default::default() };
        let request = WinHttpOpenRequest(
            connect,
            w!("POST"),
            &path_w,
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if request.is_null() {
            return Err(OcrError::RecognitionFailed(
                "WinHttpOpenRequest failed".to_owned(),
            ));
        }
        let _req_guard = WinHttpHandle(request);

        let mut header_str =
            "Content-Type: application/json\r\nAccept: application/json\r\n".to_owned();
        let trimmed_key = api_key.trim();
        match protocol {
            AiApiProtocol::Anthropic => {
                header_str.push_str("anthropic-version: 2023-06-01\r\n");
                if !trimmed_key.is_empty() {
                    header_str.push_str(&format!("x-api-key: {trimmed_key}\r\n"));
                }
            }
            AiApiProtocol::OpenAi | AiApiProtocol::Ollama => {
                if !trimmed_key.is_empty() {
                    header_str.push_str(&format!("Authorization: Bearer {trimmed_key}\r\n"));
                }
            }
        }
        let header_wide: Vec<u16> = header_str.encode_utf16().collect();
        let _ = WinHttpAddRequestHeaders(request, &header_wide, WINHTTP_ADDREQ_FLAG_ADD);

        let sent = WinHttpSendRequest(
            request,
            None,
            Some(body.as_ptr().cast()),
            body.len() as u32,
            body.len() as u32,
            0,
        );
        if sent.is_err() || WinHttpReceiveResponse(request, std::ptr::null_mut()).is_err() {
            let code = GetLastError().0;
            return Err(OcrError::RecognitionFailed(format!(
                "AI HTTP request failed (WinHTTP error {code})"
            )));
        }

        let mut status_code: u32 = 0;
        let mut status_size = std::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast()),
            &mut status_size,
            std::ptr::null_mut(),
        );

        let mut resp_bytes = Vec::new();
        loop {
            let mut avail = 0u32;
            if WinHttpQueryDataAvailable(request, &mut avail).is_err() || avail == 0 {
                break;
            }
            let mut chunk = vec![0u8; avail as usize];
            let mut read = 0u32;
            if WinHttpReadData(request, chunk.as_mut_ptr().cast(), avail, &mut read).is_err()
                || read == 0
            {
                break;
            }
            resp_bytes.extend_from_slice(&chunk[..read as usize]);
        }

        Ok((
            status_code,
            String::from_utf8_lossy(&resp_bytes).into_owned(),
        ))
    }
}

pub(crate) fn parse_ai_response_content(protocol: AiApiProtocol, json: &str) -> Option<String> {
    let val: Value = serde_json::from_str(json).ok()?;
    match protocol {
        AiApiProtocol::Anthropic => {
            if let Some(text) = val.get("content").and_then(extract_content_value) {
                return Some(text);
            }
        }
        AiApiProtocol::Ollama => {
            if let Some(text) = val
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(extract_content_value)
            {
                return Some(text);
            }
            if let Some(text) = val.get("response").and_then(Value::as_str)
                && !text.trim().is_empty()
            {
                return Some(text.to_owned());
            }
        }
        AiApiProtocol::OpenAi => {}
    }

    if let Some(first) = val.get("choices").and_then(Value::as_array).and_then(|a| a.first()) {
        if let Some(text) = first
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(extract_content_value)
        {
            return Some(text);
        }
        if let Some(text) = first.get("text").and_then(Value::as_str)
            && !text.trim().is_empty()
        {
            return Some(text.to_owned());
        }
    }
    if let Some(text) = val
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(extract_content_value)
    {
        return Some(text);
    }
    val.get("output_text")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(ToOwned::to_owned)
}

pub(crate) fn extract_error_message(json: &str) -> Option<String> {
    let val: Value = serde_json::from_str(json).ok()?;
    if let Some(err) = val.get("error") {
        if let Some(s) = err.as_str() {
            return Some(s.to_owned());
        }
        if let Some(s) = err.get("message").and_then(Value::as_str) {
            return Some(s.to_owned());
        }
    }
    val.get("message")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
}

fn extract_content_value(val: &Value) -> Option<String> {
    match val {
        Value::String(s) => (!s.trim().is_empty()).then(|| s.clone()),
        Value::Array(items) => {
            let mut joined = String::new();
            for item in items {
                if let Some(t) = item.get("text").and_then(Value::as_str) {
                    if !joined.is_empty() {
                        joined.push('\n');
                    }
                    joined.push_str(t);
                }
            }
            (!joined.trim().is_empty()).then_some(joined)
        }
        _ => None,
    }
}

fn strip_markdown_fence(text: &str) -> String {
    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix("```")
        && let Some(first_nl) = rest.find('\n')
    {
        let body = &rest[first_nl + 1..];
        if let Some(end) = body.rfind("```") {
            return body[..end].trim().to_owned();
        }
    }
    trimmed.to_owned()
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_endpoints_and_parses_three_protocols() {
        assert_eq!(
            normalize_endpoint(AiApiProtocol::OpenAi, "https://example.com/v1"),
            "https://example.com/v1/chat/completions"
        );
        assert_eq!(
            normalize_endpoint(AiApiProtocol::Ollama, "http://127.0.0.1:11434"),
            "http://127.0.0.1:11434/api/chat"
        );
        assert_eq!(
            normalize_endpoint(AiApiProtocol::Anthropic, "https://api.anthropic.com"),
            "https://api.anthropic.com/v1/messages"
        );

        let openai = r#"{"choices":[{"message":{"content":"Line 1\n中文"}}]}"#;
        assert_eq!(
            parse_ai_response_content(AiApiProtocol::OpenAi, openai).as_deref(),
            Some("Line 1\n中文")
        );
        let ollama = r#"{"message":{"content":"Ollama Text"}}"#;
        assert_eq!(
            parse_ai_response_content(AiApiProtocol::Ollama, ollama).as_deref(),
            Some("Ollama Text")
        );
        let anthropic = r#"{"content":[{"type":"text","text":"Claude Text"}]}"#;
        assert_eq!(
            parse_ai_response_content(AiApiProtocol::Anthropic, anthropic).as_deref(),
            Some("Claude Text")
        );
    }
}
