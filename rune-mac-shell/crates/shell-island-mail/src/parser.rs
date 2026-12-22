//! Safe RFC822 / RFC2047 / MIME email parser wiring together HTML sanitization, OTP extraction,
//! and `.ics` calendar invitation parsing.

use base64::Engine as _;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc2822;

use crate::html_sanitize::{collect_https_urls_from_text, normalize_inline_ws};
use crate::otp::extract_otp;

pub use crate::html_sanitize::{SanitizedHtml, sanitize_html_to_paragraphs};
pub use crate::ics::{IcsInvite, parse_ics_invites};

const MAX_MIME_DEPTH: usize = 8;

/// Fully parsed and sanitized representation of a single RFC822 message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedMail {
    pub sender: String,
    pub subject: String,
    pub received_unix_secs: i64,
    pub received_text: String,
    pub snippet: String,
    pub paragraphs: Vec<String>,
    pub links: Vec<(String, String)>,
    pub otp_code: Option<String>,
    pub invites: Vec<IcsInvite>,
}

/// Parses raw RFC822 bytes into a sanitized [`ParsedMail`] with OTP and `.ics` invite extraction.
pub fn parse_rfc822_message(raw: &[u8]) -> ParsedMail {
    let (headers, body) = split_headers_and_body(raw);
    let sender_raw = find_header(&headers, "from").unwrap_or_default();
    let subject_raw = find_header(&headers, "subject").unwrap_or_default();
    let date_raw = find_header(&headers, "date").unwrap_or_default();

    let sender = clean_sender_display(&decode_rfc2047(&sender_raw));
    let subject = decode_rfc2047(&subject_raw).trim().to_owned();
    let received_unix_secs = parse_rfc2822_timestamp(&date_raw)
        .unwrap_or_else(|| OffsetDateTime::now_utc().unix_timestamp());
    let received_text = format_received_text(received_unix_secs);

    let mut collector = MimeCollector::default();
    collect_mime_entity(&headers, body, 0, &mut collector);

    let mut links = Vec::new();
    let paragraphs = if let Some(html) = collector.html_parts.first() {
        let sanitized = sanitize_html_to_paragraphs(html);
        links = sanitized.links;
        if sanitized.paragraphs.is_empty() && !collector.plain_parts.is_empty() {
            plain_to_paragraphs(&collector.plain_parts.join("\n\n"), &mut links)
        } else {
            sanitized.paragraphs
        }
    } else if !collector.plain_parts.is_empty() {
        plain_to_paragraphs(&collector.plain_parts.join("\n\n"), &mut links)
    } else {
        Vec::new()
    };

    let joined_body = paragraphs.join("\n");
    let plain_for_otp = if collector.plain_parts.is_empty() {
        joined_body.clone()
    } else {
        format!("{}\n{joined_body}", collector.plain_parts.join("\n"))
    };
    let otp_code = extract_otp(&subject, &plain_for_otp);
    let snippet = build_snippet(&paragraphs);

    let mut invites = Vec::new();
    for ics in &collector.ics_parts {
        invites.extend(parse_ics_invites(ics));
    }

    ParsedMail {
        sender,
        subject,
        received_unix_secs,
        received_text,
        snippet,
        paragraphs,
        links,
        otp_code,
        invites,
    }
}

/// Formats a Unix timestamp as `YYYY-MM-DD HH:MM`.
pub fn format_received_text(unix_secs: i64) -> String {
    match OffsetDateTime::from_unix_timestamp(unix_secs) {
        Ok(dt) => format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            dt.year(),
            dt.month() as u8,
            dt.day(),
            dt.hour(),
            dt.minute()
        ),
        Err(_) => String::new(),
    }
}

/// Decodes RFC 2047 encoded-words (`=?UTF-8?B?...?=` and `=?UTF-8?Q?...?=`), folding linear
/// whitespace between adjacent encoded-words per RFC 2047 §6.2.
pub fn decode_rfc2047(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut prev_was_encoded = false;

    while let Some(start) = rest.find("=?") {
        let prefix = &rest[..start];
        if !(prev_was_encoded && prefix.bytes().all(|b| b.is_ascii_whitespace())) {
            out.push_str(prefix);
        }
        let after_open = &rest[start + 2..];
        if let Some((decoded, consumed)) = try_decode_encoded_word(after_open) {
            out.push_str(&decoded);
            rest = &after_open[consumed..];
            prev_was_encoded = true;
        } else {
            out.push_str("=?");
            rest = after_open;
            prev_was_encoded = false;
        }
    }
    out.push_str(rest);
    out
}

fn try_decode_encoded_word(after_open: &str) -> Option<(String, usize)> {
    let q1 = after_open.find('?')?;
    let charset = &after_open[..q1];
    if charset.is_empty() || charset.bytes().any(|b| b.is_ascii_whitespace()) {
        return None;
    }
    let after_q1 = &after_open[q1 + 1..];
    let q2 = after_q1.find('?')?;
    let encoding = &after_q1[..q2];
    if encoding.len() != 1 {
        return None;
    }
    let after_q2 = &after_q1[q2 + 1..];
    let end = after_q2.find("?=")?;
    let payload = &after_q2[..end];
    if payload.bytes().any(|b| b.is_ascii_whitespace()) {
        return None;
    }

    let bytes = match encoding.as_bytes()[0].to_ascii_uppercase() {
        b'B' => decode_base64_lenient(payload)?,
        b'Q' => decode_quoted_printable_bytes(payload.as_bytes(), true),
        _ => return None,
    };
    let text = decode_bytes_with_charset(&bytes, charset);
    let consumed = q1 + 1 + q2 + 1 + end + 2;
    Some((text, consumed))
}

fn decode_base64_lenient(payload: &str) -> Option<Vec<u8>> {
    let cleaned: String = payload
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    let padded = match cleaned.len() % 4 {
        0 => cleaned,
        2 => format!("{cleaned}=="),
        3 => format!("{cleaned}="),
        _ => cleaned,
    };
    base64::engine::general_purpose::STANDARD.decode(padded).ok()
}

fn decode_quoted_printable_bytes(bytes: &[u8], underscore_as_space: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'_' if underscore_as_space => {
                out.push(b' ');
                i += 1;
            }
            b'=' if i + 1 < bytes.len() && bytes[i + 1] == b'\n' => {
                i += 2;
            }
            b'=' if i + 2 < bytes.len() && bytes[i + 1] == b'\r' && bytes[i + 2] == b'\n' => {
                i += 3;
            }
            b'=' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'=');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn decode_bytes_with_charset(bytes: &[u8], charset: &str) -> String {
    let norm = charset.trim().trim_matches('"').to_ascii_lowercase();
    if matches!(norm.as_str(), "iso-8859-1" | "latin1" | "latin-1") {
        return bytes.iter().map(|&b| b as char).collect();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

#[derive(Default)]
struct MimeCollector {
    plain_parts: Vec<String>,
    html_parts: Vec<String>,
    ics_parts: Vec<String>,
}

fn split_headers_and_body(raw: &[u8]) -> (Vec<(String, String)>, &[u8]) {
    let (header_bytes, body) = if let Some(pos) = find_subslice(raw, b"\r\n\r\n") {
        (&raw[..pos], &raw[pos + 4..])
    } else if let Some(pos) = find_subslice(raw, b"\n\n") {
        (&raw[..pos], &raw[pos + 2..])
    } else {
        (raw, &[][..])
    };

    let header_str = String::from_utf8_lossy(header_bytes);
    let mut headers: Vec<(String, String)> = Vec::new();
    for raw_line in header_str.lines() {
        let line = raw_line.trim_end_matches('\r');
        if (line.starts_with(' ') || line.starts_with('\t'))
            && let Some((_, val)) = headers.last_mut()
        {
            val.push(' ');
            val.push_str(line.trim());
            continue;
        }
        if let Some((name, val)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), val.trim().to_owned()));
        }
    }
    (headers, body)
}

fn find_header(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
}

fn collect_mime_entity(
    headers: &[(String, String)],
    body: &[u8],
    depth: usize,
    out: &mut MimeCollector,
) {
    if depth > MAX_MIME_DEPTH {
        return;
    }
    let content_type = find_header(headers, "content-type")
        .unwrap_or_else(|| "text/plain; charset=utf-8".to_owned());
    let mime_type = content_type
        .split(';')
        .next()
        .unwrap_or("text/plain")
        .trim()
        .to_ascii_lowercase();
    let charset =
        extract_header_param(&content_type, "charset").unwrap_or_else(|| "utf-8".to_owned());

    if mime_type.starts_with("multipart/") {
        if let Some(boundary) = extract_header_param(&content_type, "boundary") {
            for part in split_multipart_body(body, &boundary) {
                let (part_headers, part_body) = split_headers_and_body(part);
                collect_mime_entity(&part_headers, part_body, depth + 1, out);
            }
        }
        return;
    }

    let encoding = find_header(headers, "content-transfer-encoding")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let decoded_bytes = match encoding.as_str() {
        "base64" => {
            let text = String::from_utf8_lossy(body);
            decode_base64_lenient(&text).unwrap_or_else(|| body.to_vec())
        }
        "quoted-printable" => decode_quoted_printable_bytes(body, false),
        _ => body.to_vec(),
    };
    let decoded_text = decode_bytes_with_charset(&decoded_bytes, &charset);

    let disposition = find_header(headers, "content-disposition").unwrap_or_default();
    let filename = extract_header_param(&disposition, "filename")
        .or_else(|| extract_header_param(&content_type, "name"))
        .unwrap_or_default()
        .to_ascii_lowercase();

    if mime_type == "text/calendar"
        || mime_type == "application/ics"
        || filename.ends_with(".ics")
    {
        out.ics_parts.push(decoded_text);
    } else if mime_type == "text/html" {
        out.html_parts.push(decoded_text);
    } else if mime_type == "text/plain" {
        out.plain_parts.push(decoded_text);
    }
}

fn split_multipart_body<'a>(body: &'a [u8], boundary: &str) -> Vec<&'a [u8]> {
    let marker = format!("--{boundary}");
    let marker_bytes = marker.as_bytes();
    let mut parts = Vec::new();
    let mut cursor = 0;

    while let Some(rel) = find_subslice(&body[cursor..], marker_bytes) {
        let start = cursor + rel + marker_bytes.len();
        if body.get(start..start + 2) == Some(b"--") {
            break;
        }
        let content_start = if body.get(start..start + 2) == Some(b"\r\n") {
            start + 2
        } else if body.get(start) == Some(&b'\n') {
            start + 1
        } else {
            start
        };
        let next_rel = find_subslice(&body[content_start..], marker_bytes);
        let content_end = match next_rel {
            Some(off) => {
                let mut end = content_start + off;
                if end >= 2 && &body[end - 2..end] == b"\r\n" {
                    end -= 2;
                } else if end >= 1 && body[end - 1] == b'\n' {
                    end -= 1;
                }
                end
            }
            None => body.len(),
        };
        if content_end > content_start {
            parts.push(&body[content_start..content_end]);
        }
        match next_rel {
            Some(off) => cursor = content_start + off,
            None => break,
        }
    }
    parts
}

fn extract_header_param(header: &str, key: &str) -> Option<String> {
    for segment in header.split(';').skip(1) {
        let Some((k, v)) = segment.split_once('=') else {
            continue;
        };
        if k.trim().eq_ignore_ascii_case(key) {
            let trimmed = v.trim();
            let unquoted = trimmed
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(trimmed);
            return Some(unquoted.to_owned());
        }
    }
    None
}

fn parse_rfc2822_timestamp(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = OffsetDateTime::parse(trimmed, &Rfc2822) {
        return Some(dt.unix_timestamp());
    }
    if let Some(paren) = trimmed.rfind('(') {
        let without_comment = trimmed[..paren].trim();
        if let Ok(dt) = OffsetDateTime::parse(without_comment, &Rfc2822) {
            return Some(dt.unix_timestamp());
        }
    }
    None
}

fn plain_to_paragraphs(plain: &str, links: &mut Vec<(String, String)>) -> Vec<String> {
    let mut paragraphs = Vec::new();
    for raw_line in plain.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        collect_https_urls_from_text(trimmed, links);
        paragraphs.push(trimmed.to_owned());
    }
    paragraphs
}

fn build_snippet(paragraphs: &[String]) -> String {
    let joined = paragraphs.join(" ");
    let clean = normalize_inline_ws(&joined);
    if clean.chars().count() <= 120 {
        clean
    } else {
        let prefix: String = clean.chars().take(119).collect();
        format!("{prefix}…")
    }
}

fn clean_sender_display(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some((name, _addr)) = trimmed.split_once('<') {
        let clean_name = name.trim().trim_matches('"').trim();
        if !clean_name.is_empty() {
            return clean_name.to_owned();
        }
    }
    trimmed.trim_matches(['<', '>', '"']).to_owned()
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}
