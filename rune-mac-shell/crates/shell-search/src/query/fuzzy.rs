//! 32-bit ASCII character bitmask pre-filter and fuzzy subsequence scorer with similar-result fallback (`SR-P1-03`).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrd};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::index::arena::GlobalNodeId;
use crate::index::tree_path::{
    build_full_path, build_lower_full_path, build_parent_path, is_under_ancestor, node_depth,
};
use crate::index::volume_index::{PARENT_ROOT, VolumeIndex, VolumeRef, node_attr};
use crate::query::ast::{QueryAtom, QueryExpr};
use crate::query::executor::VolumePreFilter;
use crate::query::frecency::FrecencyStore;
use crate::query::matcher::{
    CompiledVolumeQuery, MatchOptions, MatchScratch, eval_compiled, matches_category, merge_spans,
};
use crate::service::types::{
    MatchSpan, SearchCategory, SearchHit, SearchQueryRequest, SearchResponse,
};

const NEG_INF: i32 = i32::MIN / 4;
const MAX_DP_NEEDLE_CHARS: usize = 64;
const MAX_DP_HAYSTACK_CHARS: usize = 256;
const BASE_MATCH_SCORE: i32 = 16;
const CONSECUTIVE_BONUS: i32 = 28;
const PREFIX_BONUS: i32 = 40;
const WORD_BOUNDARY_BONUS: i32 = 32;
const CAMEL_BOUNDARY_BONUS: i32 = 28;
const EXACT_CASE_BONUS: i32 = 4;
const GAP_START_PENALTY: i32 = 4;
const GAP_EXT_PENALTY: i32 = 1;
const CANCEL_CHECK_MASK: usize = 4_095;
const SIMILAR_CANDIDATE_CAP: usize = 4_096;

/// Result of a fuzzy match against a candidate filename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuzzyMatchResult {
    pub score: i32,
    pub spans: Vec<MatchSpan>,
}

/// Precomputes a compact 32-bit ASCII character presence bitmask for O(1) bitwise query pruning.
///
/// Bit layout:
/// - Bits `0..=25`: ASCII letters `'a'..='z'` (case-insensitive)
/// - Bits `26..=30`: ASCII digits `'0'..='9'` folded in pairs (`0..=1 -> 26`, ..., `8..=9 -> 30`)
/// - Bit `31`: any non-ASCII byte or ASCII punctuation/whitespace/symbol
#[inline]
pub fn ascii_char_mask(text: &str) -> u32 {
    let mut mask = 0u32;
    for &b in text.as_bytes() {
        let lc = b.to_ascii_lowercase();
        if lc.is_ascii_lowercase() {
            mask |= 1u32 << u32::from(lc - b'a');
        } else if lc.is_ascii_digit() {
            mask |= 1u32 << (26 + u32::from((lc - b'0') / 2));
        } else {
            mask |= 1u32 << 31;
        }
    }
    mask
}

#[derive(Clone, Copy)]
struct CharSlot {
    byte_start: usize,
    byte_end: usize,
    orig: char,
    lower: char,
}

/// Performs optimal subsequence fuzzy matching of `needle` inside `haystack` (e.g. `"nftr"` ->
/// `"nanofiles_transfer.rs"`), awarding high bonuses for prefix hits, consecutive runs, word
/// boundaries (`_`, `-`, `/`, `\`, `.`, spaces), and CamelCase transitions.
///
/// Returns `Some(FuzzyMatchResult)` with the final score and merged UTF-8 byte highlight `spans`,
/// or `None` if `needle` is not a case-insensitive subsequence of `haystack`.
pub fn fuzzy_match_subsequence(haystack: &str, needle: &str) -> Option<FuzzyMatchResult> {
    if needle.is_empty() {
        return Some(FuzzyMatchResult {
            score: 0,
            spans: Vec::new(),
        });
    }
    if haystack.is_empty() {
        return None;
    }

    if haystack.is_ascii() && needle.is_ascii() {
        if !ascii_is_subsequence(haystack.as_bytes(), needle.as_bytes()) {
            return None;
        }
        let h_chars: Vec<CharSlot> = haystack
            .as_bytes()
            .iter()
            .enumerate()
            .map(|(i, &b)| CharSlot {
                byte_start: i,
                byte_end: i + 1,
                orig: b as char,
                lower: b.to_ascii_lowercase() as char,
            })
            .collect();
        let n_chars: Vec<(char, char)> = needle
            .as_bytes()
            .iter()
            .map(|&b| (b as char, b.to_ascii_lowercase() as char))
            .collect();
        return score_subsequence_slots(&h_chars, &n_chars);
    }

    let n_chars: Vec<(char, char)> = needle
        .chars()
        .map(|c| (c, c.to_lowercase().next().unwrap_or(c)))
        .collect();
    let h_chars: Vec<CharSlot> = haystack
        .char_indices()
        .map(|(bi, c)| CharSlot {
            byte_start: bi,
            byte_end: bi + c.len_utf8(),
            orig: c,
            lower: c.to_lowercase().next().unwrap_or(c),
        })
        .collect();
    if !slots_is_subsequence(&h_chars, &n_chars) {
        return None;
    }
    score_subsequence_slots(&h_chars, &n_chars)
}

#[inline]
fn is_word_sep(c: char) -> bool {
    c.is_whitespace() || matches!(c, '_' | '-' | '/' | '\\' | '.' | '(' | '[')
}

#[inline]
fn ascii_is_subsequence(hay: &[u8], ndl: &[u8]) -> bool {
    if ndl.len() > hay.len() {
        return false;
    }
    let mut ni = 0usize;
    let mut target = ndl[0].to_ascii_lowercase();
    for &hb in hay {
        if hb.to_ascii_lowercase() == target {
            ni += 1;
            if ni == ndl.len() {
                return true;
            }
            target = ndl[ni].to_ascii_lowercase();
        }
    }
    false
}

#[inline]
fn slots_is_subsequence(hay: &[CharSlot], ndl: &[(char, char)]) -> bool {
    if ndl.len() > hay.len() {
        return false;
    }
    let mut ni = 0usize;
    for slot in hay {
        if slot.lower == ndl[ni].1 {
            ni += 1;
            if ni == ndl.len() {
                return true;
            }
        }
    }
    false
}

fn score_subsequence_slots(h_chars: &[CharSlot], n_chars: &[(char, char)]) -> Option<FuzzyMatchResult> {
    if n_chars.len() > MAX_DP_NEEDLE_CHARS || h_chars.len() > MAX_DP_HAYSTACK_CHARS {
        return run_subsequence_greedy(h_chars, n_chars);
    }
    run_subsequence_dp(h_chars, n_chars)
}

fn compute_position_bonuses(h_chars: &[CharSlot]) -> Vec<i32> {
    let mut bonus = vec![0i32; h_chars.len()];
    if !bonus.is_empty() {
        bonus[0] = PREFIX_BONUS;
    }
    for j in 1..h_chars.len() {
        let prev = h_chars[j - 1].orig;
        let cur = h_chars[j].orig;
        if is_word_sep(prev) {
            bonus[j] = WORD_BOUNDARY_BONUS;
        } else if prev.is_lowercase() && cur.is_uppercase() {
            bonus[j] = CAMEL_BOUNDARY_BONUS;
        }
    }
    bonus
}

fn update_gap_prefix(row: &[i32], gap: &mut [i32], gap_pos: &mut [u16]) {
    for j in 0..row.len() {
        let val = if row[j] > NEG_INF {
            row[j] + GAP_EXT_PENALTY * (j as i32)
        } else {
            NEG_INF
        };
        if j == 0 || val > gap[j - 1] {
            gap[j] = val;
            gap_pos[j] = j as u16;
        } else {
            gap[j] = gap[j - 1];
            gap_pos[j] = gap_pos[j - 1];
        }
    }
}

fn run_subsequence_dp(h_chars: &[CharSlot], n_chars: &[(char, char)]) -> Option<FuzzyMatchResult> {
    let h_len = h_chars.len();
    let n_len = n_chars.len();
    let bonus = compute_position_bonuses(h_chars);

    let mut prev_row = vec![NEG_INF; h_len];
    let mut cur_row = vec![NEG_INF; h_len];
    let mut prev_gap = vec![NEG_INF; h_len];
    let mut prev_gap_pos = vec![0u16; h_len];
    let mut back = vec![0u16; n_len * h_len];

    for j in 0..h_len {
        if h_chars[j].lower == n_chars[0].1 {
            let exact = if h_chars[j].orig == n_chars[0].0 { EXACT_CASE_BONUS } else { 0 };
            let lead_pen = if j == 0 { 0 } else { (j as i32).min(24) };
            prev_row[j] = BASE_MATCH_SCORE + bonus[j] + exact - lead_pen;
        }
    }
    update_gap_prefix(&prev_row, &mut prev_gap, &mut prev_gap_pos);

    for (i, &(nc_orig, nc_low)) in n_chars.iter().enumerate().skip(1) {
        let row_off = i * h_len;
        cur_row.fill(NEG_INF);
        for j in i..h_len {
            if h_chars[j].lower != nc_low {
                continue;
            }
            let mut best_prev = NEG_INF;
            let mut best_from = 0u16;
            if prev_row[j - 1] > NEG_INF {
                best_prev = prev_row[j - 1] + CONSECUTIVE_BONUS;
                best_from = (j - 1) as u16;
            }
            if j >= 2 && prev_gap[j - 2] > NEG_INF {
                let g = prev_gap[j - 2] - GAP_START_PENALTY - GAP_EXT_PENALTY * ((j - 1) as i32);
                if g > best_prev {
                    best_prev = g;
                    best_from = prev_gap_pos[j - 2];
                }
            }
            if best_prev > NEG_INF {
                let exact = if h_chars[j].orig == nc_orig { EXACT_CASE_BONUS } else { 0 };
                cur_row[j] = best_prev + BASE_MATCH_SCORE + bonus[j] + exact;
                back[row_off + j] = best_from;
            }
        }
        std::mem::swap(&mut prev_row, &mut cur_row);
        update_gap_prefix(&prev_row, &mut prev_gap, &mut prev_gap_pos);
    }

    let (mut pos, best_score) = prev_row
        .iter()
        .enumerate()
        .skip(n_len - 1)
        .filter(|(_, sc)| **sc > NEG_INF)
        .max_by_key(|(_, sc)| **sc)
        .map(|(j, &sc)| (j, sc))?;

    let mut matched = Vec::with_capacity(n_len);
    for i in (0..n_len).rev() {
        matched.push(pos);
        if i > 0 {
            pos = back[i * h_len + pos] as usize;
        }
    }
    matched.reverse();

    let mut spans: Vec<MatchSpan> = matched
        .into_iter()
        .map(|idx| MatchSpan {
            start: h_chars[idx].byte_start,
            end: h_chars[idx].byte_end,
        })
        .collect();
    merge_spans(&mut spans);
    let len_pen = ((h_len.saturating_sub(n_len)) as i32).min(60);
    Some(FuzzyMatchResult {
        score: best_score - len_pen,
        spans,
    })
}

fn run_subsequence_greedy(h_chars: &[CharSlot], n_chars: &[(char, char)]) -> Option<FuzzyMatchResult> {
    let mut spans = Vec::with_capacity(n_chars.len());
    let mut score = 0i32;
    let mut prev_match: Option<usize> = None;
    let mut hi = 0usize;
    for &(_, nc_low) in n_chars {
        let mut found = None;
        while hi < h_chars.len() {
            if h_chars[hi].lower == nc_low {
                found = Some(hi);
                hi += 1;
                break;
            }
            hi += 1;
        }
        let pos = found?;
        score += BASE_MATCH_SCORE;
        if pos == 0 {
            score += PREFIX_BONUS;
        } else if is_word_sep(h_chars[pos - 1].orig) {
            score += WORD_BOUNDARY_BONUS;
        } else if h_chars[pos - 1].orig.is_lowercase() && h_chars[pos].orig.is_uppercase() {
            score += CAMEL_BOUNDARY_BONUS;
        }
        if let Some(pm) = prev_match {
            if pos == pm + 1 {
                score += CONSECUTIVE_BONUS;
            } else {
                score -= GAP_START_PENALTY + GAP_EXT_PENALTY * ((pos - pm - 1) as i32);
            }
        }
        prev_match = Some(pos);
        spans.push(MatchSpan {
            start: h_chars[pos].byte_start,
            end: h_chars[pos].byte_end,
        });
    }
    merge_spans(&mut spans);
    let len_pen = (h_chars.len().saturating_sub(n_chars.len()) as i32).min(60);
    Some(FuzzyMatchResult {
        score: score - len_pen,
        spans,
    })
}

/// Typo-tolerant similarity match using bounded Optimal String Alignment (Damerau-Levenshtein)
/// against the filename stem or full name for queries of length >= 4.
fn fuzzy_match_typo(haystack: &str, needle: &str, max_edits: usize) -> Option<FuzzyMatchResult> {
    let ndl: Vec<char> = needle.chars().flat_map(char::to_lowercase).collect();
    if ndl.len() < 4 || max_edits == 0 {
        return None;
    }
    let stem = haystack
        .rfind('.')
        .filter(|&dot| dot > 0)
        .map_or(haystack, |dot| &haystack[..dot]);

    let best_stem = typo_distance_on_slice(stem, &ndl, max_edits);
    let best_full = if stem.len() != haystack.len() {
        typo_distance_on_slice(haystack, &ndl, max_edits)
    } else {
        None
    };

    let (dist, slice_len) = match (best_stem, best_full) {
        (Some(d1), Some(d2)) if d1 <= d2 => (d1, stem.len()),
        (Some(_), Some(d2)) => (d2, haystack.len()),
        (Some(d1), None) => (d1, stem.len()),
        (None, Some(d2)) => (d2, haystack.len()),
        (None, None) => return None,
    };

    let mut spans = Vec::new();
    let mut ni = 0usize;
    for (bi, ch) in haystack[..slice_len].char_indices() {
        let lc = ch.to_lowercase().next().unwrap_or(ch);
        if ni < ndl.len() && lc == ndl[ni] {
            spans.push(MatchSpan {
                start: bi,
                end: bi + ch.len_utf8(),
            });
            ni += 1;
        }
    }
    if spans.is_empty() && slice_len > 0 {
        spans.push(MatchSpan {
            start: 0,
            end: slice_len,
        });
    }
    merge_spans(&mut spans);

    let base = 240 - (dist as i32) * 80;
    let len_pen = (haystack.len().saturating_sub(needle.len()) as i32).min(40);
    Some(FuzzyMatchResult {
        score: base - len_pen,
        spans,
    })
}

fn typo_distance_on_slice(target: &str, ndl: &[char], max_edits: usize) -> Option<usize> {
    let hay: Vec<char> = target.chars().flat_map(char::to_lowercase).collect();
    let (m, n) = (ndl.len(), hay.len());
    if m.abs_diff(n) > max_edits || n == 0 || m > 64 || n > 64 {
        return None;
    }

    let mut prev2 = [0usize; 65];
    let mut prev1 = [0usize; 65];
    let mut curr = [0usize; 65];
    for (j, slot) in prev1.iter_mut().enumerate().take(n + 1) {
        *slot = j;
    }
    for i in 1..=m {
        curr[0] = i;
        let mut row_min = curr[0];
        for j in 1..=n {
            let cost = usize::from(ndl[i - 1] != hay[j - 1]);
            let mut val = (prev1[j] + 1).min(curr[j - 1] + 1).min(prev1[j - 1] + cost);
            if i > 1 && j > 1 && ndl[i - 1] == hay[j - 2] && ndl[i - 2] == hay[j - 1] {
                val = val.min(prev2[j - 2] + 1);
            }
            curr[j] = val;
            row_min = row_min.min(val);
        }
        if row_min > max_edits {
            return None;
        }
        prev2[..=n].copy_from_slice(&prev1[..=n]);
        prev1[..=n].copy_from_slice(&curr[..=n]);
    }
    let dist = prev1[n];
    (dist <= max_edits && dist * 3 <= m).then_some(dist)
}

pub(crate) struct FuzzyFallbackPlan {
    pub(crate) terms: Vec<String>,
    pub(crate) term_masks: Vec<u32>,
    pub(crate) combined_mask: u32,
    pub(crate) filter_expr: Option<QueryExpr>,
}

pub(crate) fn extract_fuzzy_fallback_plan(expr: &QueryExpr) -> Option<FuzzyFallbackPlan> {
    let mut terms = Vec::new();
    let mut filters = Vec::new();
    if !collect_fallback_parts(expr, &mut terms, &mut filters) || terms.is_empty() {
        return None;
    }
    let term_masks: Vec<u32> = terms.iter().map(|t| ascii_char_mask(t)).collect();
    let combined_mask = term_masks.iter().copied().fold(0u32, |acc, m| acc | m);
    let filter_expr = match filters.len() {
        0 => None,
        1 => filters.pop(),
        _ => Some(QueryExpr::And(filters)),
    };
    Some(FuzzyFallbackPlan {
        terms,
        term_masks,
        combined_mask,
        filter_expr,
    })
}

fn collect_fallback_parts(
    expr: &QueryExpr,
    terms: &mut Vec<String>,
    filters: &mut Vec<QueryExpr>,
) -> bool {
    match expr {
        QueryExpr::MatchAll | QueryExpr::Or(_) => false,
        QueryExpr::And(children) => children
            .iter()
            .all(|c| collect_fallback_parts(c, terms, filters)),
        QueryExpr::Not(_) => {
            filters.push(expr.clone());
            true
        }
        QueryExpr::Atom(QueryAtom::Text {
            raw,
            match_path,
            is_wildcard,
            quoted,
            ..
        }) => {
            if *match_path || *is_wildcard || *quoted || raw.is_empty() {
                return false;
            }
            terms.push(raw.clone());
            true
        }
        QueryExpr::Atom(QueryAtom::Regex { .. }) => false,
        QueryExpr::Atom(_) => {
            filters.push(expr.clone());
            true
        }
    }
}

struct FuzzyCandidate {
    vol_idx: usize,
    local_id: u32,
    score: i32,
    run_count: u32,
    spans: Vec<MatchSpan>,
}

/// Runs the two-stage bitmask-pruned similar-results fallback when an exact query yields 0 hits.
#[allow(clippy::too_many_arguments)]
pub(crate) fn try_similar_fallback(
    volumes: &[VolumeRef],
    prefilters: &[VolumePreFilter],
    req: &SearchQueryRequest,
    expr: &QueryExpr,
    frecency: &FrecencyStore,
    match_pinyin: bool,
    generation_counter: &AtomicU64,
    my_generation: u64,
    started: Instant,
    deadline: Option<Instant>,
    offset: usize,
    end_limit: usize,
) -> Option<SearchResponse> {
    if !req.fuzzy || req.use_regex {
        return None;
    }
    let plan = extract_fuzzy_fallback_plan(expr)?;

    let guards: Vec<_> = volumes.iter().map(VolumeRef::read).collect();
    let vol_slices: Vec<&VolumeIndex> = guards.iter().map(|g| &**g).collect();
    let filter_plans: Option<Vec<CompiledVolumeQuery>> = plan.filter_expr.as_ref().map(|fe| {
        vol_slices
            .iter()
            .map(|v| CompiledVolumeQuery::compile(v, fe))
            .collect()
    });
    let filter_opts = MatchOptions {
        match_case: req.match_case,
        match_pinyin,
        collect_spans: false,
        optimistic_missing_meta: false,
    };

    let mut candidates = scan_subsequence_candidates(
        &vol_slices,
        prefilters,
        req,
        &plan,
        filter_plans.as_deref(),
        filter_opts,
        generation_counter,
        my_generation,
        deadline,
    )?;
    if candidates.is_empty() && plan.terms.len() == 1 {
        candidates = scan_typo_candidates(
            &vol_slices,
            prefilters,
            req,
            &plan.terms[0],
            plan.term_masks[0],
            filter_plans.as_deref(),
            filter_opts,
            generation_counter,
            my_generation,
            deadline,
        )?;
    }
    if candidates.is_empty() {
        return None;
    }

    apply_fuzzy_frecency(&vol_slices, &mut candidates, frecency);
    let total_matched = candidates.len();
    let take_n = total_matched.min(end_limit);
    let cmp = |a: &FuzzyCandidate, b: &FuzzyCandidate| {
        b.score
            .cmp(&a.score)
            .then_with(|| (a.vol_idx, a.local_id).cmp(&(b.vol_idx, b.local_id)))
    };
    if take_n < candidates.len() {
        candidates.select_nth_unstable_by(take_n, cmp);
    }
    candidates[..take_n].sort_unstable_by(cmp);

    let mut needs_hydration = false;
    let hits = materialize_fuzzy_hits(
        &vol_slices,
        &candidates[offset.min(take_n)..take_n],
        &mut needs_hydration,
    );
    Some(SearchResponse {
        generation: my_generation,
        hits,
        total_matched,
        elapsed_us: started.elapsed().as_micros() as u64,
        truncated: total_matched > take_n,
        needs_hydration,
        timed_out: false,
        cancelled: false,
        is_similar_fallback: true,
    })
}

fn apply_fuzzy_frecency(
    vol_slices: &[&VolumeIndex],
    candidates: &mut [FuzzyCandidate],
    frecency: &FrecencyStore,
) {
    if frecency.is_empty() {
        return;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let mut path_buf = String::with_capacity(256);
    for cand in candidates {
        build_lower_full_path(vol_slices[cand.vol_idx], cand.local_id, &mut path_buf);
        let (rc, bonus) = frecency.lookup_bonus(&path_buf, now);
        if rc > 0 {
            cand.run_count = rc;
            cand.score = cand.score.saturating_add(bonus);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn scan_subsequence_candidates(
    vol_slices: &[&VolumeIndex],
    prefilters: &[VolumePreFilter],
    req: &SearchQueryRequest,
    plan: &FuzzyFallbackPlan,
    filter_plans: Option<&[CompiledVolumeQuery]>,
    filter_opts: MatchOptions,
    gen_counter: &AtomicU64,
    my_gen: u64,
    deadline: Option<Instant>,
) -> Option<Vec<FuzzyCandidate>> {
    let mut out = Vec::new();
    let mut scratch = MatchScratch::default();
    let hidden_mask = node_attr::HIDDEN | node_attr::SYSTEM;

    for (vol_idx, (&vol, pf)) in vol_slices.iter().zip(prefilters).enumerate() {
        if pf.skip_volume {
            continue;
        }
        let filter_plan = filter_plans.map(|fp| &fp[vol_idx]);
        for idx in 0..vol.len() {
            if (idx & CANCEL_CHECK_MASK) == 0 && is_aborted(gen_counter, my_gen, deadline) {
                return None;
            }
            let bits = vol.attr_bits[idx];
            if (bits & node_attr::DELETED) != 0 || (!req.show_hidden && (bits & hidden_mask) != 0) {
                continue;
            }
            if plan.combined_mask != 0
                && (bits & node_attr::NON_ASCII) == 0
                && (vol.char_mask_of(idx as u32) & plan.combined_mask) != plan.combined_mask
            {
                continue;
            }
            let local_id = idx as u32;
            if !passes_scope_and_filters(vol, local_id, *pf, req.category, filter_plan, filter_opts, &mut scratch) {
                continue;
            }
            if let Some(res) = score_all_terms_subsequence(vol.name_of(local_id), &plan.terms) {
                out.push(FuzzyCandidate {
                    vol_idx,
                    local_id,
                    score: res.score,
                    run_count: 0,
                    spans: res.spans,
                });
                if out.len() >= SIMILAR_CANDIDATE_CAP {
                    return Some(out);
                }
            }
        }
    }
    Some(out)
}

#[allow(clippy::too_many_arguments)]
fn scan_typo_candidates(
    vol_slices: &[&VolumeIndex],
    prefilters: &[VolumePreFilter],
    req: &SearchQueryRequest,
    term: &str,
    term_mask: u32,
    filter_plans: Option<&[CompiledVolumeQuery]>,
    filter_opts: MatchOptions,
    gen_counter: &AtomicU64,
    my_gen: u64,
    deadline: Option<Instant>,
) -> Option<Vec<FuzzyCandidate>> {
    let char_len = term.chars().count();
    if char_len < 4 {
        return Some(Vec::new());
    }
    let max_edits = if char_len >= 7 { 2 } else { 1 };
    let hidden_mask = node_attr::HIDDEN | node_attr::SYSTEM;
    let mut out = Vec::new();
    let mut scratch = MatchScratch::default();

    for (vol_idx, (&vol, pf)) in vol_slices.iter().zip(prefilters).enumerate() {
        if pf.skip_volume {
            continue;
        }
        let filter_plan = filter_plans.map(|fp| &fp[vol_idx]);
        for idx in 0..vol.len() {
            if (idx & CANCEL_CHECK_MASK) == 0 && is_aborted(gen_counter, my_gen, deadline) {
                return None;
            }
            let bits = vol.attr_bits[idx];
            if (bits & node_attr::DELETED) != 0 || (!req.show_hidden && (bits & hidden_mask) != 0) {
                continue;
            }
            if term_mask != 0
                && (bits & node_attr::NON_ASCII) == 0
                && (term_mask & !vol.char_mask_of(idx as u32)).count_ones() > max_edits as u32
            {
                continue;
            }
            let local_id = idx as u32;
            if !passes_scope_and_filters(vol, local_id, *pf, req.category, filter_plan, filter_opts, &mut scratch) {
                continue;
            }
            if let Some(res) = fuzzy_match_typo(vol.name_of(local_id), term, max_edits) {
                out.push(FuzzyCandidate {
                    vol_idx,
                    local_id,
                    score: res.score,
                    run_count: 0,
                    spans: res.spans,
                });
                if out.len() >= SIMILAR_CANDIDATE_CAP {
                    return Some(out);
                }
            }
        }
    }
    Some(out)
}

fn score_all_terms_subsequence(name: &str, terms: &[String]) -> Option<FuzzyMatchResult> {
    if terms.len() == 1 {
        return fuzzy_match_subsequence(name, &terms[0]);
    }
    let mut total_score = 0i32;
    let mut spans = Vec::new();
    for term in terms {
        let m = fuzzy_match_subsequence(name, term)?;
        total_score = total_score.saturating_add(m.score);
        spans.extend(m.spans);
    }
    merge_spans(&mut spans);
    Some(FuzzyMatchResult {
        score: total_score / terms.len() as i32,
        spans,
    })
}

fn passes_scope_and_filters(
    vol: &VolumeIndex,
    local_id: u32,
    pf: VolumePreFilter,
    category: SearchCategory,
    filter_plan: Option<&CompiledVolumeQuery>,
    filter_opts: MatchOptions,
    scratch: &mut MatchScratch,
) -> bool {
    if category != SearchCategory::All && !matches_category(vol, local_id, category) {
        return false;
    }
    if let Some(anc) = pf.ancestor_local_id {
        if anc == PARENT_ROOT {
            if let Some(max_d) = pf.max_depth
                && node_depth(vol, local_id) > max_d
            {
                return false;
            }
        } else if !is_under_ancestor(vol, local_id, anc, pf.max_depth) {
            return false;
        }
    } else if let Some(max_d) = pf.max_depth
        && node_depth(vol, local_id) > max_d
    {
        return false;
    }
    filter_plan.is_none_or(|fp| eval_compiled(vol, local_id, fp, filter_opts, scratch).matched)
}

fn materialize_fuzzy_hits(
    volumes: &[&VolumeIndex],
    slice: &[FuzzyCandidate],
    needs_hydration: &mut bool,
) -> Vec<SearchHit> {
    let mut hits = Vec::with_capacity(slice.len());
    let mut parent_buf = String::with_capacity(256);
    let mut full_buf = String::with_capacity(256);

    for cand in slice {
        let vol = volumes[cand.vol_idx];
        let local_id = cand.local_id;
        build_parent_path(vol, local_id, &mut parent_buf);
        build_full_path(vol, local_id, &mut full_buf);

        let is_dir = vol.is_dir(local_id);
        let meta = vol.meta_of(local_id);
        let size_bytes = if is_dir {
            None
        } else {
            meta.map(|m| m.size_bytes)
                .or_else(|| vol.size_bytes_of(local_id))
        };
        let modified_epoch_secs = meta
            .map(|m| m.modified_epoch_secs)
            .or_else(|| vol.modified_epoch_of(local_id));
        if modified_epoch_secs.is_none() || (!is_dir && size_bytes.is_none()) {
            *needs_hydration = true;
        }

        hits.push(SearchHit {
            node_id: GlobalNodeId::new(vol.volume_id, local_id).raw(),
            name: vol.name_of(local_id).to_string(),
            parent_path: parent_buf.clone(),
            full_path: PathBuf::from(&full_buf),
            extension: vol.ext_table.resolve(vol.ext_ids[local_id as usize]).to_string(),
            is_dir,
            is_hidden: vol.is_hidden_or_system(local_id),
            size_bytes,
            modified_epoch_secs,
            score: cand.score,
            run_count: cand.run_count,
            name_spans: cand.spans.clone(),
            path_spans: Vec::new(),
        });
    }
    hits
}

#[inline]
fn is_aborted(gen_counter: &AtomicU64, my_gen: u64, deadline: Option<Instant>) -> bool {
    gen_counter.load(AtomicOrd::Acquire) != my_gen || deadline.is_some_and(|d| Instant::now() >= d)
}
