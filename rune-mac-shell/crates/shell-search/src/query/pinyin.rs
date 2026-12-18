//! Chinese Pinyin initial extraction and span-preserving matching.
//!
//! Reuses NanoDock's proven GB2312 code page 936 boundary + Level-2 override strategy
//! from `shell-win32/src/indexer/fuzzy.rs`, extended with UTF-8 byte span tracking for UI highlight.

use windows::Win32::Globalization::{CP_ACP, WideCharToMultiByte};

use crate::service::types::MatchSpan;

/// Returns `true` if `ch` is a CJK Unified Ideograph (Basic + Extension A).
#[inline]
pub fn is_cjk_ideograph(ch: char) -> bool {
    matches!(ch as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF)
}

/// Returns `true` if `text` contains at least one CJK ideograph.
#[inline]
pub fn has_cjk_ideograph(text: &str) -> bool {
    !text.is_ascii() && text.chars().any(is_cjk_ideograph)
}

#[inline]
fn is_word_separator(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '-' | '_' | '.' | '/' | '\\' | '(' | ')' | ':')
}

/// Extracts Pinyin initials for Chinese ideographs combined with ASCII word/CamelCase initials
/// as a compact ASCII lowercase string (empty when `text` has no CJK characters).
pub fn extract_pinyin_initials_string(text: &str) -> String {
    if !has_cjk_ideograph(text) {
        return String::new();
    }
    extract_pinyin_with_spans(text)
        .into_iter()
        .map(|(ch, _, _)| ch)
        .collect()
}

/// Extracts `(initial_char, utf8_byte_start, utf8_byte_end)` entries for `text`.
///
/// Examples:
/// - `"报告.docx"` -> `[('b', 0, 3), ('g', 3, 6), ('d', 7, 8)]`
/// - `"项目计划.xlsx"` -> `[('x', 0, 3), ('m', 3, 6), ('j', 6, 9), ('h', 9, 12), ('x', 13, 14)]`
/// - `"QQ音乐"` -> `[('q', 0, 1), ('q', 1, 2), ('y', 2, 5), ('y', 5, 8)]`
pub fn extract_pinyin_with_spans(text: &str) -> Vec<(char, usize, usize)> {
    let mut out = Vec::new();
    let mut prev_sep = true;
    let mut prev_lower = false;
    let mut prev_upper = false;
    let mut prev_cjk: Option<char> = None;

    for (byte_idx, ch) in text.char_indices() {
        let byte_end = byte_idx + ch.len_utf8();
        if is_word_separator(ch) {
            prev_sep = true;
            prev_lower = false;
            prev_upper = false;
            prev_cjk = None;
            continue;
        }
        if is_cjk_ideograph(ch) {
            let contextual = if ch == '乐'
                && matches!(
                    prev_cjk,
                    Some('音' | '民' | '交' | '声' | '弦' | '管' | '雅' | '礼')
                ) {
                Some('y')
            } else {
                cjk_pinyin_initial(ch)
            };
            if let Some(init) = contextual {
                out.push((init, byte_idx, byte_end));
            }
            prev_sep = true;
            prev_lower = false;
            prev_upper = false;
            prev_cjk = Some(ch);
            continue;
        }
        // Capture word start, CamelCase humps, or consecutive uppercase acronyms (e.g. "QQ音乐").
        if prev_sep || (prev_lower && ch.is_uppercase()) || (prev_upper && ch.is_uppercase()) {
            for lc in ch.to_lowercase() {
                if lc.is_ascii_alphanumeric() {
                    out.push((lc, byte_idx, byte_end));
                }
            }
        }
        prev_sep = false;
        prev_lower = ch.is_lowercase();
        prev_upper = ch.is_uppercase();
        prev_cjk = None;
    }
    out
}

/// Matches a pure-ASCII lowercased query against pre-indexed `pinyin_initials` for `original_name`.
///
/// Returns `(score, highlight_spans_in_original_name)` on match.
pub fn match_pinyin_query(
    query_lower: &str,
    pinyin_initials: &str,
    original_name: &str,
) -> Option<(i32, Vec<MatchSpan>)> {
    if query_lower.is_empty()
        || pinyin_initials.is_empty()
        || !query_lower.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }

    // Fast pre-check against the compact indexed pinyin string (zero allocation).
    let (base_score, match_indices) = find_pinyin_match_positions(query_lower, pinyin_initials)?;

    // Only extract UTF-8 byte spans for matched items.
    let spanned = extract_pinyin_with_spans(original_name);
    let mut spans = Vec::with_capacity(match_indices.len());
    for idx in match_indices {
        if let Some(&(_, start, end)) = spanned.get(idx) {
            spans.push(MatchSpan { start, end });
        }
    }
    Some((base_score, spans))
}

/// Fast check-only pinyin match used in tight scan loops before span materialization.
#[inline]
pub fn score_pinyin_fast(query_lower: &str, pinyin_initials: &str) -> Option<i32> {
    if query_lower.is_empty()
        || pinyin_initials.is_empty()
        || !query_lower.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    let q = query_lower.as_bytes();
    let p = pinyin_initials.as_bytes();
    if q.len() > p.len() {
        return None;
    }
    if p == q {
        return Some(900);
    }
    if p.starts_with(q) {
        let penalty = ((p.len() - q.len()) as i32 * 4).min(140);
        return Some(860 - penalty);
    }
    if let Some(pos) = find_subslice(p, q) {
        let penalty = (pos as i32 * 8).min(140);
        return Some(780 - penalty);
    }
    ordered_subseq_gap(q, p).map(|gap| (700 - (gap as i32 * 10).min(160)).max(520))
}

fn find_pinyin_match_positions(query_lower: &str, pinyin_initials: &str) -> Option<(i32, Vec<usize>)> {
    let q = query_lower.as_bytes();
    let p = pinyin_initials.as_bytes();
    if q.len() > p.len() {
        return None;
    }
    if p == q {
        return Some((900, (0..q.len()).collect()));
    }
    if p.starts_with(q) {
        let penalty = ((p.len() - q.len()) as i32 * 4).min(140);
        return Some((860 - penalty, (0..q.len()).collect()));
    }
    if let Some(pos) = find_subslice(p, q) {
        let penalty = (pos as i32 * 8).min(140);
        return Some((780 - penalty, (pos..pos + q.len()).collect()));
    }
    let mut qi = 0usize;
    let mut gap = 0usize;
    let mut prev: Option<usize> = None;
    let mut indices = Vec::with_capacity(q.len());
    for (pi, &b) in p.iter().enumerate() {
        if qi < q.len() && b == q[qi] {
            if let Some(last) = prev {
                gap += pi - last - 1;
            } else {
                gap += pi;
            }
            prev = Some(pi);
            indices.push(pi);
            qi += 1;
        }
    }
    if qi == q.len() {
        Some(((700 - (gap as i32 * 10).min(160)).max(520), indices))
    } else {
        None
    }
}

#[inline]
fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[inline]
fn ordered_subseq_gap(needle: &[u8], haystack: &[u8]) -> Option<usize> {
    let mut ni = 0usize;
    let mut gap = 0usize;
    let mut prev: Option<usize> = None;
    for (hi, &b) in haystack.iter().enumerate() {
        if ni < needle.len() && b == needle[ni] {
            if let Some(last) = prev {
                gap += hi - last - 1;
            } else {
                gap += hi;
            }
            prev = Some(hi);
            ni += 1;
        }
    }
    (ni == needle.len()).then_some(gap)
}

fn cjk_pinyin_initial(ch: char) -> Option<char> {
    match ch {
        '讯' | '迅' => return Some('x'),
        '哔' => return Some('b'),
        '哩' | '联' | '浏' => return Some('l'),
        '酷' | '夸' => return Some('k'),
        '搜' => return Some('s'),
        '剪' => return Some('j'),
        '钉' | '度' => return Some('d'),
        '飞' => return Some('f'),
        '腾' => return Some('t'),
        '网' | '微' => return Some('w'),
        '易' | '映' => return Some('y'),
        _ => {}
    }

    let mut u16_buf = [0u16; 2];
    let u16_slice = ch.encode_utf16(&mut u16_buf);
    let mut gbk_buf = [0u8; 4];
    let mut used_default = windows::core::BOOL::default();
    let written = unsafe {
        WideCharToMultiByte(
            936,
            0,
            u16_slice,
            Some(&mut gbk_buf),
            None,
            Some(&mut used_default),
        )
    };
    let written = if written == 0 {
        unsafe { WideCharToMultiByte(CP_ACP, 0, u16_slice, Some(&mut gbk_buf), None, None) }
    } else {
        written
    };
    if written < 2 || used_default.as_bool() {
        return None;
    }
    let code = u16::from_be_bytes([gbk_buf[0], gbk_buf[1]]);
    const GB2312_BOUNDARIES: &[(u16, char)] = &[
        (0xB0A1, 'a'),
        (0xB0C5, 'b'),
        (0xB2C1, 'c'),
        (0xB4EE, 'd'),
        (0xB6EA, 'e'),
        (0xB7A2, 'f'),
        (0xB8C1, 'g'),
        (0xB9FE, 'h'),
        (0xBBF7, 'j'),
        (0xBFA6, 'k'),
        (0xC0AC, 'l'),
        (0xC2E8, 'm'),
        (0xC4C3, 'n'),
        (0xC5B6, 'o'),
        (0xC5BE, 'p'),
        (0xC6DA, 'q'),
        (0xC8BB, 'r'),
        (0xC8F6, 's'),
        (0xCBF0, 't'),
        (0xCDDA, 'w'),
        (0xCEF4, 'x'),
        (0xD1B9, 'y'),
        (0xD4D1, 'z'),
    ];
    if !(0xB0A1..=0xD7F9).contains(&code) {
        return None;
    }
    let mut found = None;
    for &(start, letter) in GB2312_BOUNDARIES {
        if code >= start {
            found = Some(letter);
        } else {
            break;
        }
    }
    found
}
