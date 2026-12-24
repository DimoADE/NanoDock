//! Chinese Pinyin initial extraction and span-preserving matching.
//!
//! Delegates all GB2312/CJK Pinyin initial extraction and scoring to [`nano_core::pinyin`] (zero
//! Win32 calls, zero `unsafe`, shared single source of truth with `shell-win32`).

pub use nano_core::pinyin::{
    extract_pinyin_initials_string, extract_pinyin_with_spans, has_cjk_ideograph,
    is_cjk_ideograph, score_pinyin_fast,
};

use crate::service::types::MatchSpan;

/// Matches a pure-ASCII lowercased query against pre-indexed `pinyin_initials` for `original_name`.
///
/// Returns `(score, highlight_spans_in_original_name)` on match.
pub fn match_pinyin_query(
    query_lower: &str,
    pinyin_initials: &str,
    original_name: &str,
) -> Option<(i32, Vec<MatchSpan>)> {
    let (base_score, raw_spans) =
        nano_core::pinyin::match_pinyin_byte_spans(query_lower, pinyin_initials, original_name)?;
    let spans = raw_spans
        .into_iter()
        .map(|(start, end)| MatchSpan { start, end })
        .collect();
    Some((base_score, spans))
}
