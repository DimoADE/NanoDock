//! Pure-Rust Chinese Pinyin initial extraction and span-preserving matching.
//!
//! Uses a static Unicode-to-GB2312 (Code Page 936) lookup table (`pinyin_table.rs`) combined with
//! Level-2/polyphonic overrides and contextual `'乐'` disambiguation — zero Win32 calls, zero
//! `unsafe`, and O(1) per-character lookup shared by `shell-win32` and `shell-search`.

use crate::pinyin_table::{CJK_GB2312_INITIALS, CJK_TABLE_END, CJK_TABLE_START};

/// Canonical GB2312 Level-1 phonetic section start boundaries (`0xB0A1..=0xD7F9`).
pub const GB2312_BOUNDARIES: &[(u16, char)] = &[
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

/// Returns `true` if `ch` is a CJK Unified Ideograph (Basic + Extension A).
#[inline]
#[must_use]
pub const fn is_cjk_ideograph(ch: char) -> bool {
    matches!(ch as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF)
}

/// Returns `true` if `text` contains at least one CJK ideograph.
#[inline]
#[must_use]
pub fn has_cjk_ideograph(text: &str) -> bool {
    !text.is_ascii() && text.chars().any(is_cjk_ideograph)
}

/// Returns `true` if `ch` acts as a word boundary separator during initial extraction.
#[inline]
#[must_use]
pub fn is_word_separator(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '-' | '_' | '.' | '/' | '\\' | '(' | ')' | ':')
}

/// Maps a raw big-endian GB2312 two-byte code (`0xB0A1..=0xD7F9`) to its Pinyin initial letter.
#[must_use]
pub fn gb2312_code_to_pinyin_initial(code: u16) -> Option<char> {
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

/// Explicit Level-2 / polyphonic character overrides for common Windows app and document names.
#[inline]
#[must_use]
pub const fn cjk_override_pinyin_initial(ch: char) -> Option<char> {
    match ch {
        '讯' | '迅' => Some('x'),
        '哔' => Some('b'),
        '哩' | '联' | '浏' => Some('l'),
        '酷' | '夸' => Some('k'),
        '搜' => Some('s'),
        '剪' => Some('j'),
        '钉' | '度' => Some('d'),
        '飞' => Some('f'),
        '腾' => Some('t'),
        '网' | '微' => Some('w'),
        '易' | '映' => Some('y'),
        _ => None,
    }
}

/// Resolves the Pinyin initial letter for a single CJK ideograph in O(1) time without OS calls.
#[inline]
#[must_use]
pub const fn cjk_pinyin_initial(ch: char) -> Option<char> {
    if let Some(overridden) = cjk_override_pinyin_initial(ch) {
        return Some(overridden);
    }
    let cp = ch as u32;
    if cp < CJK_TABLE_START || cp > CJK_TABLE_END {
        return None;
    }
    let b = CJK_GB2312_INITIALS[(cp - CJK_TABLE_START) as usize];
    if b == b'.' { None } else { Some(b as char) }
}

/// Resolves the Pinyin initial letter for `ch` taking the immediately preceding CJK ideograph
/// into account (e.g. `'音' + '乐'` -> `'y'` instead of `'l'`).
#[inline]
#[must_use]
pub const fn cjk_pinyin_initial_with_context(ch: char, prev_cjk: Option<char>) -> Option<char> {
    if ch == '乐'
        && matches!(
            prev_cjk,
            Some('音' | '民' | '交' | '声' | '弦' | '管' | '雅' | '礼')
        )
    {
        return Some('y');
    }
    cjk_pinyin_initial(ch)
}

/// Extracts `(initial_char, utf8_byte_start, utf8_byte_end)` entries for `text`.
///
/// Combines CJK Pinyin initials with ASCII word starts, CamelCase humps, and consecutive uppercase
/// acronyms:
/// - `"报告.docx"` -> `[('b', 0, 3), ('g', 3, 6), ('d', 7, 8)]`
/// - `"项目计划.xlsx"` -> `[('x', 0, 3), ('m', 3, 6), ('j', 6, 9), ('h', 9, 12), ('x', 13, 14)]`
/// - `"QQ音乐"` -> `[('q', 0, 1), ('q', 1, 2), ('y', 2, 5), ('y', 5, 8)]`
#[must_use]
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
            if let Some(init) = cjk_pinyin_initial_with_context(ch, prev_cjk) {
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

/// Extracts Pinyin initial letters for Chinese ideographs combined with ASCII word/CamelCase
/// initials as a `Vec<char>` (e.g. `"微信"` -> `['w', 'x']`, `"QQ音乐"` -> `['q', 'q', 'y', 'y']`).
#[must_use]
pub fn extract_pinyin_initials(text: &str) -> Vec<char> {
    extract_pinyin_with_spans(text)
        .into_iter()
        .map(|(ch, _, _)| ch)
        .collect()
}

/// Extracts Pinyin initials as a compact ASCII lowercase string (empty when `text` has no CJK
/// characters).
#[must_use]
pub fn extract_pinyin_initials_string(text: &str) -> String {
    if !has_cjk_ideograph(text) {
        return String::new();
    }
    extract_pinyin_with_spans(text)
        .into_iter()
        .map(|(ch, _, _)| ch)
        .collect()
}

/// Fast check-only pinyin match score used in tight scan loops before span materialization.
#[inline]
#[must_use]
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

/// Matches a pure-ASCII lowercased query against pre-indexed `pinyin_initials`, returning
/// `(score, matched_pinyin_indices)` on match.
#[must_use]
pub fn find_pinyin_match_positions(
    query_lower: &str,
    pinyin_initials: &str,
) -> Option<(i32, Vec<usize>)> {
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

/// Matches a pure-ASCII lowercased query against pre-indexed `pinyin_initials` for `original_name`,
/// returning `(score, utf8_byte_spans)` in `original_name`.
#[must_use]
pub fn match_pinyin_byte_spans(
    query_lower: &str,
    pinyin_initials: &str,
    original_name: &str,
) -> Option<(i32, Vec<(usize, usize)>)> {
    let (base_score, match_indices) = find_pinyin_match_positions(query_lower, pinyin_initials)?;
    let spanned = extract_pinyin_with_spans(original_name);
    let mut spans = Vec::with_capacity(match_indices.len());
    for idx in match_indices {
        if let Some(&(_, start, end)) = spanned.get(idx) {
            spans.push((start, end));
        }
    }
    Some((base_score, spans))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_common_chinese_apps_files_and_contextual_yue() {
        assert_eq!(extract_pinyin_initials_string("微信"), "wx");
        assert_eq!(extract_pinyin_initials_string("腾讯会议"), "txhy");
        assert_eq!(extract_pinyin_initials_string("计算器"), "jsq");
        assert_eq!(extract_pinyin_initials_string("网易云音乐"), "wyyyy");
        assert_eq!(extract_pinyin_initials_string("QQ音乐"), "qqyy");
        assert_eq!(extract_pinyin_initials_string("任务管理器"), "rwglq");
        assert_eq!(extract_pinyin_initials_string("记事本"), "jsb");
        assert_eq!(extract_pinyin_initials_string("哔哩哔哩"), "blbl");
        assert_eq!(extract_pinyin_initials_string("项目计划.xlsx"), "xmjhx");
        assert_eq!(extract_pinyin_initials_string("季度报告.docx"), "jdbgd");
        assert_eq!(extract_pinyin_initials_string("快乐"), "kl");
        assert_eq!(extract_pinyin_initials_string("Visual Studio Code"), "");
        assert_eq!(extract_pinyin_initials("QQ音乐"), vec!['q', 'q', 'y', 'y']);
    }

    #[test]
    fn match_spans_and_fast_scoring_agree() {
        let name = "项目计划.xlsx";
        let py = extract_pinyin_initials_string(name);
        let fast = score_pinyin_fast("xmjh", &py).expect("fast match");
        let (score, spans) = match_pinyin_byte_spans("xmjh", &py, name).expect("span match");
        assert_eq!(fast, score);
        assert_eq!(spans.len(), 4);
        assert_eq!(&name[spans[0].0..spans[0].1], "项");
        assert_eq!(&name[spans[3].0..spans[3].1], "划");

        assert_eq!(score_pinyin_fast("xmjhx", &py), Some(900));
        assert!(score_pinyin_fast("jh", &py).is_some());
        assert!(score_pinyin_fast("xh", &py).is_some());
        assert!(score_pinyin_fast("zz", &py).is_none());
        assert!(score_pinyin_fast("", &py).is_none());
        assert!(score_pinyin_fast("项目", &py).is_none());
    }

    #[test]
    fn gb2312_boundaries_cover_valid_range_only() {
        assert_eq!(gb2312_code_to_pinyin_initial(0xB0A0), None);
        assert_eq!(gb2312_code_to_pinyin_initial(0xB0A1), Some('a'));
        assert_eq!(gb2312_code_to_pinyin_initial(0xB0C5), Some('b'));
        assert_eq!(gb2312_code_to_pinyin_initial(0xD4D1), Some('z'));
        assert_eq!(gb2312_code_to_pinyin_initial(0xD7F9), Some('z'));
        assert_eq!(gb2312_code_to_pinyin_initial(0xD7FA), None);
    }
}
