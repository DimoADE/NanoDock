pub use nano_core::pinyin::extract_pinyin_initials;
use nano_core::pinyin::is_word_separator;

// ---------------------------------------------------------------------------
// Fuzzy Scoring (`fuzzy_score`)
// ---------------------------------------------------------------------------

pub(super) struct PrecomputedQuery {
    pub(super) is_empty: bool,
    pub(super) q_lower: String,
    pub(super) q_char_len: usize,
    pub(super) q_chars: Vec<char>,
    pub(super) all_ascii_alpha: bool,
}

impl PrecomputedQuery {
    pub(super) fn new(query: &str) -> Self {
        let q_trimmed = query.trim();
        if q_trimmed.is_empty() {
            return Self {
                is_empty: true,
                q_lower: String::new(),
                q_char_len: 0,
                q_chars: Vec::new(),
                all_ascii_alpha: false,
            };
        }
        let q_lower = q_trimmed.to_lowercase();
        let q_char_len = q_lower.chars().count();
        let q_chars: Vec<char> = q_lower.chars().filter(|c| !c.is_whitespace()).collect();
        let all_ascii_alpha = q_chars.iter().all(|c| c.is_ascii_alphabetic());
        Self {
            is_empty: false,
            q_lower,
            q_char_len,
            q_chars,
            all_ascii_alpha,
        }
    }
}

#[derive(Clone)]
pub(super) struct PrecomputedText {
    pub(super) lower: String,
    pub(super) chars: Vec<char>,
    pub(super) word_initials: Vec<char>,
    pub(super) has_cjk: bool,
    pub(super) pinyin_initials: Vec<char>,
    pub(super) pinyin_str: String,
}

impl PrecomputedText {
    pub(super) fn new(text: &str) -> Self {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Self {
                lower: String::new(),
                chars: Vec::new(),
                word_initials: Vec::new(),
                has_cjk: false,
                pinyin_initials: Vec::new(),
                pinyin_str: String::new(),
            };
        }
        let lower = trimmed.to_lowercase();
        let chars: Vec<char> = lower.chars().collect();
        let word_initials = extract_word_initials(trimmed);
        let has_cjk = trimmed.chars().any(is_cjk_ideograph);
        let (pinyin_initials, pinyin_str) = if has_cjk {
            let py = extract_pinyin_initials(trimmed);
            let py_s: String = py.iter().collect();
            (py, py_s)
        } else {
            (Vec::new(), String::new())
        };
        Self {
            lower,
            chars,
            word_initials,
            has_cjk,
            pinyin_initials,
            pinyin_str,
        }
    }
}

/// Zero-allocation fuzzy scorer over precomputed query & candidate text, mathematically identical
/// to [`fuzzy_score`].
pub(super) fn fuzzy_score_precomputed(
    q: &PrecomputedQuery,
    cand: &PrecomputedText,
) -> Option<i32> {
    if q.is_empty {
        return (!cand.lower.is_empty()).then_some(0);
    }
    if cand.lower.is_empty() {
        return None;
    }

    // 1. Exact match
    if q.q_lower == cand.lower {
        return Some(1200);
    }

    // 2. Prefix match
    if cand.lower.starts_with(&q.q_lower) {
        let len_penalty = cand.chars.len().saturating_sub(q.q_char_len) as i32;
        return Some(1000 - (len_penalty * 2).min(200));
    }

    // 3. Substring match (higher bonus if starting at a word boundary)
    if let Some(byte_idx) = cand.lower.find(&q.q_lower) {
        let char_idx = cand.lower[..byte_idx].chars().count();
        let at_word_boundary = char_idx == 0
            || cand.lower[..byte_idx]
                .chars()
                .next_back()
                .is_some_and(is_word_separator);
        let base = if at_word_boundary { 860 } else { 720 };
        let pos_penalty = (char_idx as i32 * 4).min(160);
        let len_penalty = (cand.chars.len() as i32).min(80);
        return Some(base - pos_penalty - len_penalty);
    }

    // 4. Word-initial acronym match
    if q.q_chars.is_empty() {
        return Some(0);
    }

    if cand.word_initials.len() >= q.q_chars.len()
        && let Some(gap) = ordered_subsequence_gap(&q.q_chars, &cand.word_initials)
    {
        let exact_acronym_bonus = if cand.word_initials.len() == q.q_chars.len() {
            80
        } else {
            0
        };
        return Some(780 + exact_acronym_bonus - (gap as i32 * 12).min(150));
    }

    // 4b. Chinese Pinyin initial acronym match
    if q.all_ascii_alpha && cand.has_cjk && cand.pinyin_initials.len() >= q.q_chars.len() {
        if cand.pinyin_str == q.q_lower {
            return Some(960);
        }
        if cand.pinyin_str.starts_with(&q.q_lower) {
            let len_penalty = (cand.pinyin_initials.len() - q.q_chars.len()) as i32 * 4;
            return Some((920 - len_penalty).max(760));
        }
        if let Some(gap) = ordered_subsequence_gap(&q.q_chars, &cand.pinyin_initials) {
            return Some((820 - (gap as i32 * 12).min(150)).max(600));
        }
    }

    // 5. Ordered fuzzy subsequence across candidate characters
    let mut qi = 0usize;
    let mut prev_match: Option<usize> = None;
    let mut score: i32 = 420;

    for (ci, &ch) in cand.chars.iter().enumerate() {
        if qi < q.q_chars.len() && ch == q.q_chars[qi] {
            if ci == 0 || is_word_separator(cand.chars[ci - 1]) {
                score += 24;
            }
            if let Some(prev) = prev_match {
                if ci == prev + 1 {
                    score += 18;
                } else {
                    score -= ((ci - prev - 1) as i32 * 3).min(45);
                }
            } else {
                score -= (ci as i32 * 2).min(40);
            }
            prev_match = Some(ci);
            qi += 1;
        }
    }

    if qi == q.q_chars.len() {
        let len_penalty = (cand.chars.len() as i32).min(60);
        Some((score - len_penalty).max(1))
    } else {
        None
    }
}

/// Case-insensitive fuzzy scorer combining exact, prefix, word-boundary substring,
/// word-initial acronym (e.g. `"vsc"` -> `"Visual Studio Code"`), and subsequence matching.
///
/// Higher scores indicate stronger matches; returns `None` when `query` does not match.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    let q_trimmed = query.trim();
    if q_trimmed.is_empty() {
        return (!candidate.trim().is_empty()).then_some(0);
    }
    let c_trimmed = candidate.trim();
    if c_trimmed.is_empty() {
        return None;
    }

    let q_lower = q_trimmed.to_lowercase();
    let c_lower = c_trimmed.to_lowercase();

    // 1. Exact match
    if q_lower == c_lower {
        return Some(1200);
    }

    // 2. Prefix match
    if c_lower.starts_with(&q_lower) {
        let len_penalty = (c_lower.chars().count().saturating_sub(q_lower.chars().count())) as i32;
        return Some(1000 - (len_penalty * 2).min(200));
    }

    // 3. Substring match (higher bonus if starting at a word boundary)
    if let Some(byte_idx) = c_lower.find(&q_lower) {
        let char_idx = c_lower[..byte_idx].chars().count();
        let at_word_boundary = char_idx == 0
            || c_lower[..byte_idx]
                .chars()
                .next_back()
                .is_some_and(is_word_separator);
        let base = if at_word_boundary { 860 } else { 720 };
        let pos_penalty = (char_idx as i32 * 4).min(160);
        let len_penalty = (c_lower.chars().count() as i32).min(80);
        return Some(base - pos_penalty - len_penalty);
    }

    // 4. Word-initial acronym match (e.g. "vsc" -> "Visual Studio Code", "erb" -> "Empty Recycle Bin")
    let q_chars: Vec<char> = q_lower.chars().filter(|c| !c.is_whitespace()).collect();
    if q_chars.is_empty() {
        return Some(0);
    }

    let initials: Vec<char> = extract_word_initials(c_trimmed);
    if initials.len() >= q_chars.len()
        && let Some(gap) = ordered_subsequence_gap(&q_chars, &initials)
    {
        let exact_acronym_bonus = if initials.len() == q_chars.len() { 80 } else { 0 };
        return Some(780 + exact_acronym_bonus - (gap as i32 * 12).min(150));
    }

    // 4b. Chinese Pinyin initial acronym match (e.g. "wx" -> "微信", "jsq" -> "计算器", "qqyy" -> "QQ音乐")
    if q_chars.iter().all(|c| c.is_ascii_alphabetic())
        && c_trimmed.chars().any(is_cjk_ideograph)
    {
        let py_initials: Vec<char> = extract_pinyin_initials(c_trimmed);
        if py_initials.len() >= q_chars.len() {
            let py_str: String = py_initials.iter().collect();
            if py_str == q_lower {
                return Some(960);
            }
            if py_str.starts_with(&q_lower) {
                let len_penalty = (py_initials.len() - q_chars.len()) as i32 * 4;
                return Some((920 - len_penalty).max(760));
            }
            if let Some(gap) = ordered_subsequence_gap(&q_chars, &py_initials) {
                return Some((820 - (gap as i32 * 12).min(150)).max(600));
            }
        }
    }

    // 5. Ordered fuzzy subsequence across candidate characters
    let c_chars: Vec<char> = c_lower.chars().collect();
    let mut qi = 0usize;
    let mut prev_match: Option<usize> = None;
    let mut score: i32 = 420;

    for (ci, &ch) in c_chars.iter().enumerate() {
        if qi < q_chars.len() && ch == q_chars[qi] {
            if ci == 0 || is_word_separator(c_chars[ci - 1]) {
                score += 24;
            }
            if let Some(prev) = prev_match {
                if ci == prev + 1 {
                    score += 18;
                } else {
                    score -= ((ci - prev - 1) as i32 * 3).min(45);
                }
            } else {
                score -= (ci as i32 * 2).min(40);
            }
            prev_match = Some(ci);
            qi += 1;
        }
    }

    if qi == q_chars.len() {
        let len_penalty = (c_chars.len() as i32).min(60);
        Some((score - len_penalty).max(1))
    } else {
        None
    }
}

fn extract_word_initials(text: &str) -> Vec<char> {
    let mut out = Vec::new();
    let mut prev_sep = true;
    let mut prev_lower = false;
    for ch in text.chars() {
        if is_word_separator(ch) {
            prev_sep = true;
            prev_lower = false;
            continue;
        }
        // Capture start of word OR CamelCase humps (e.g. "OneDrive" -> ['o', 'd']).
        if prev_sep || (prev_lower && ch.is_uppercase()) {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
        }
        prev_sep = false;
        prev_lower = ch.is_lowercase();
    }
    out
}

fn ordered_subsequence_gap(needle: &[char], haystack: &[char]) -> Option<usize> {
    let mut ni = 0usize;
    let mut total_gap = 0usize;
    let mut last_idx: Option<usize> = None;
    for (hi, &ch) in haystack.iter().enumerate() {
        if ni < needle.len() && ch == needle[ni] {
            if let Some(prev) = last_idx {
                total_gap += hi - prev - 1;
            } else {
                total_gap += hi;
            }
            last_idx = Some(hi);
            ni += 1;
        }
    }
    (ni == needle.len()).then_some(total_gap)
}

#[inline]
pub(super) fn is_cjk_ideograph(ch: char) -> bool {
    nano_core::pinyin::is_cjk_ideograph(ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn precomputed_fuzzy_score_matches_unprecomputed_exactly() {
        let candidates = [
            "Visual Studio Code",
            "OneDrive",
            "微信",
            "QQ音乐",
            "计算器",
            "Google Chrome",
            "   ",
            "Application — chrome.exe",
        ];
        let queries = [
            "",
            "   ",
            "vsc",
            "visual",
            "code",
            "od",
            "wx",
            "qqyy",
            "jsq",
            "js",
            "gch",
            "xyz-nonmatch",
            "微信",
        ];
        for cand in candidates {
            let pre_c = PrecomputedText::new(cand);
            for q in queries {
                let pre_q = PrecomputedQuery::new(q);
                assert_eq!(
                    fuzzy_score_precomputed(&pre_q, &pre_c),
                    fuzzy_score(q, cand),
                    "mismatch for query={q:?} cand={cand:?}"
                );
            }
        }
    }
}
