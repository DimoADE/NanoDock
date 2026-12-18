//! Query AST evaluation, wildcard/substring/pinyin scoring, and highlight span collection.

use std::path::Path;

use crate::index::ext_table::cat_mask;
use crate::index::tree_path::{
    build_full_path, build_lower_full_path, find_node_by_path, is_under_ancestor, node_depth,
    normalize_win_path_lower,
};
use crate::index::volume_index::{LazyMeta, PARENT_ROOT, VolumeIndex, node_attr};
use crate::query::ast::{QueryAtom, QueryExpr};
use crate::query::pinyin::{match_pinyin_query, score_pinyin_fast};
use crate::service::types::{MatchSpan, SearchCategory};

/// Evaluation configuration shared across a query scan pass.
#[derive(Debug, Clone, Copy)]
pub struct MatchOptions {
    pub match_case: bool,
    pub match_pinyin: bool,
    pub collect_spans: bool,
    /// When `true`, `Size`/`DateModified` atoms optimistically pass if metadata is not yet cached.
    pub optimistic_missing_meta: bool,
}

/// Evaluation result for a single candidate node.
#[derive(Debug, Default)]
pub struct NodeMatchOutcome {
    pub matched: bool,
    pub score: i32,
    pub name_spans: Vec<MatchSpan>,
    pub path_spans: Vec<MatchSpan>,
}

/// Scratch buffers reused per worker thread across tens of thousands of nodes (zero allocations).
#[derive(Default)]
pub struct MatchScratch {
    pub full_path: String,
    pub lower_full_path: String,
    pub full_path_node: Option<u32>,
    pub lower_path_node: Option<u32>,
}

impl MatchScratch {
    pub fn reset_for(&mut self, local_id: u32) {
        if self.full_path_node != Some(local_id) {
            self.full_path_node = None;
        }
        if self.lower_path_node != Some(local_id) {
            self.lower_path_node = None;
        }
    }

    fn full_path<'a>(&'a mut self, vol: &VolumeIndex, local_id: u32) -> &'a str {
        if self.full_path_node != Some(local_id) {
            build_full_path(vol, local_id, &mut self.full_path);
            self.full_path_node = Some(local_id);
        }
        &self.full_path
    }

    fn lower_full_path<'a>(&'a mut self, vol: &VolumeIndex, local_id: u32) -> &'a str {
        if self.lower_path_node != Some(local_id) {
            build_lower_full_path(vol, local_id, &mut self.lower_full_path);
            self.lower_path_node = Some(local_id);
        }
        &self.lower_full_path
    }
}

/// Evaluates `expr` against node `local_id` inside `vol`.
pub fn eval_query_expr(
    vol: &VolumeIndex,
    local_id: u32,
    expr: &QueryExpr,
    opts: MatchOptions,
    scratch: &mut MatchScratch,
) -> NodeMatchOutcome {
    scratch.reset_for(local_id);
    let mut out = NodeMatchOutcome::default();
    let (matched, score) = eval_inner(vol, local_id, expr, opts, scratch, &mut out);
    out.matched = matched;
    out.score = score;
    if opts.collect_spans {
        merge_spans(&mut out.name_spans);
        merge_spans(&mut out.path_spans);
    }
    out
}

fn eval_inner(
    vol: &VolumeIndex,
    local_id: u32,
    expr: &QueryExpr,
    opts: MatchOptions,
    scratch: &mut MatchScratch,
    out: &mut NodeMatchOutcome,
) -> (bool, i32) {
    match expr {
        QueryExpr::MatchAll => (true, 100),
        QueryExpr::And(children) => {
            let mut total_score = 0i32;
            for child in children {
                let (ok, sc) = eval_inner(vol, local_id, child, opts, scratch, out);
                if !ok {
                    return (false, 0);
                }
                total_score = total_score.saturating_add(sc);
            }
            let avg = if children.is_empty() {
                100
            } else {
                total_score / children.len() as i32
            };
            (true, avg)
        }
        QueryExpr::Or(branches) => {
            let mut best = i32::MIN;
            let mut any = false;
            for branch in branches {
                let (ok, sc) = eval_inner(vol, local_id, branch, opts, scratch, out);
                if ok {
                    any = true;
                    if sc > best {
                        best = sc;
                    }
                    if !opts.collect_spans {
                        break;
                    }
                }
            }
            if any { (true, best) } else { (false, 0) }
        }
        QueryExpr::Not(inner) => {
            let mut dummy = NodeMatchOutcome::default();
            let no_span_opts = MatchOptions {
                collect_spans: false,
                ..opts
            };
            let (ok, _) = eval_inner(vol, local_id, inner, no_span_opts, scratch, &mut dummy);
            (!ok, 0)
        }
        QueryExpr::Atom(atom) => eval_atom(vol, local_id, atom, opts, scratch, out),
    }
}

fn eval_atom(
    vol: &VolumeIndex,
    local_id: u32,
    atom: &QueryAtom,
    opts: MatchOptions,
    scratch: &mut MatchScratch,
    out: &mut NodeMatchOutcome,
) -> (bool, i32) {
    let idx = local_id as usize;
    let attrs = vol.attr_bits[idx];
    let is_dir = (attrs & node_attr::DIR) != 0;

    match atom {
        QueryAtom::FilesOnly => (!is_dir, 0),
        QueryAtom::FoldersOnly => (is_dir, 0),
        QueryAtom::Category(cat) => (matches_category(vol, local_id, *cat), 0),
        QueryAtom::Ext(exts) => {
            if is_dir {
                return (false, 0);
            }
            let ext_id = vol.ext_ids[idx];
            let matched = exts
                .iter()
                .any(|e| vol.ext_table.find_id(e) == Some(ext_id));
            (matched, if matched { 50 } else { 0 })
        }
        QueryAtom::Depth(filter) => {
            let d = node_depth(vol, local_id);
            (filter.matches(d), 0)
        }
        QueryAtom::Parent(parent_str) => {
            if let Some(anc) = find_node_by_path(vol, Path::new(parent_str)) {
                if anc == PARENT_ROOT {
                    return (true, 0);
                }
                return (is_under_ancestor(vol, local_id, anc, None), 0);
            }
            let norm = normalize_win_path_lower(parent_str);
            let full_l = scratch.lower_full_path(vol, local_id);
            let prefix_ok = full_l.starts_with(&norm)
                && (full_l.len() > norm.len())
                && (norm.ends_with('\\') || full_l.as_bytes().get(norm.len()) == Some(&b'\\'));
            (prefix_ok, 0)
        }
        QueryAtom::Size(filter) => {
            if is_dir {
                return (false, 0);
            }
            match vol.meta_of(local_id) {
                Some(LazyMeta { size_bytes, .. }) => (filter.matches(size_bytes), 0),
                None => (opts.optimistic_missing_meta, 0),
            }
        }
        QueryAtom::DateModified(range) => match vol.meta_of(local_id) {
            Some(LazyMeta {
                modified_epoch_secs,
                ..
            }) => (range.matches(modified_epoch_secs), 0),
            None => (opts.optimistic_missing_meta, 0),
        },
        QueryAtom::Regex {
            compiled,
            match_path,
            ..
        } => {
            let Some(re) = compiled else {
                return (false, 0);
            };
            if *match_path {
                let target = scratch.full_path(vol, local_id);
                if let Some((start, end)) = re.find(target) {
                    if opts.collect_spans {
                        out.path_spans.push(MatchSpan { start, end });
                    }
                    return (true, 760);
                }
            } else {
                let name = vol.name_of(local_id);
                if let Some((start, end)) = re.find(name) {
                    if opts.collect_spans {
                        out.name_spans.push(MatchSpan { start, end });
                    }
                    return (true, 800);
                }
            }
            (false, 0)
        }
        QueryAtom::Text {
            raw,
            lower,
            match_path,
            is_wildcard,
            ..
        } => eval_text_atom(vol, local_id, raw, lower, *match_path, *is_wildcard, opts, scratch, out),
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_text_atom(
    vol: &VolumeIndex,
    local_id: u32,
    raw: &str,
    lower: &str,
    match_path: bool,
    is_wildcard: bool,
    opts: MatchOptions,
    scratch: &mut MatchScratch,
    out: &mut NodeMatchOutcome,
) -> (bool, i32) {
    if raw.is_empty() {
        return (true, 0);
    }

    if match_path {
        let text_raw = scratch.full_path(vol, local_id).to_string();
        let text_lower = scratch.lower_full_path(vol, local_id);
        let res = if is_wildcard {
            match_wildcard(raw, lower, &text_raw, text_lower, opts.match_case, opts.collect_spans)
        } else {
            match_substring(raw, lower, &text_raw, text_lower, opts.match_case, opts.collect_spans)
        };
        if let Some((sc, spans)) = res {
            if opts.collect_spans {
                out.path_spans.extend(spans);
            }
            return (true, sc - 80);
        }
        return (false, 0);
    }

    let name_raw = vol.name_of(local_id);
    let name_lower = vol.lower_name_of(local_id);
    let res = if is_wildcard {
        match_wildcard(raw, lower, name_raw, name_lower, opts.match_case, opts.collect_spans)
    } else {
        match_substring(raw, lower, name_raw, name_lower, opts.match_case, opts.collect_spans)
    };
    if let Some((sc, spans)) = res {
        if opts.collect_spans {
            out.name_spans.extend(spans);
        }
        return (true, sc);
    }

    // Fallback: Chinese Pinyin initials matching on non-ASCII filenames.
    if opts.match_pinyin
        && !is_wildcard
        && (vol.attr_bits[local_id as usize] & node_attr::NON_ASCII) != 0
        && let Some(py) = vol.pinyin_of(local_id)
    {
        if opts.collect_spans {
            if let Some((sc, spans)) = match_pinyin_query(lower, py, name_raw) {
                out.name_spans.extend(spans);
                return (true, sc);
            }
        } else if let Some(sc) = score_pinyin_fast(lower, py) {
            return (true, sc);
        }
    }

    (false, 0)
}

/// Checks whether a node matches a built-in [`SearchCategory`] in O(1).
#[inline]
pub fn matches_category(vol: &VolumeIndex, local_id: u32, category: SearchCategory) -> bool {
    let idx = local_id as usize;
    let is_dir = (vol.attr_bits[idx] & node_attr::DIR) != 0;
    let mask = vol.ext_table.category_mask(vol.ext_ids[idx]);
    match category {
        SearchCategory::All => true,
        SearchCategory::Folder => is_dir,
        SearchCategory::Document => !is_dir && (mask & cat_mask::DOCUMENT) != 0,
        SearchCategory::Picture => !is_dir && (mask & cat_mask::PICTURE) != 0,
        SearchCategory::Video => !is_dir && (mask & cat_mask::VIDEO) != 0,
        SearchCategory::Audio => !is_dir && (mask & cat_mask::AUDIO) != 0,
        SearchCategory::Archive => !is_dir && (mask & cat_mask::ARCHIVE) != 0,
        SearchCategory::Application => !is_dir && (mask & cat_mask::APPLICATION) != 0,
    }
}

fn match_substring(
    needle_raw: &str,
    needle_lower: &str,
    text_raw: &str,
    text_lower: &str,
    case_sensitive: bool,
    collect_spans: bool,
) -> Option<(i32, Vec<MatchSpan>)> {
    let (hay, ndl) = if case_sensitive {
        (text_raw, needle_raw)
    } else {
        (text_lower, needle_lower)
    };

    let pos = hay.find(ndl)?;
    let score = if hay == ndl {
        1200
    } else if pos == 0 {
        let len_pen = (hay.len().saturating_sub(ndl.len()) as i32 * 2).min(200);
        1000 - len_pen
    } else {
        let prev_char = hay[..pos].chars().next_back();
        let boundary = prev_char.is_some_and(|c| {
            c.is_whitespace() || matches!(c, '-' | '_' | '.' | '/' | '\\' | '(' | '[')
        });
        let base = if boundary { 860 } else { 720 };
        let pos_pen = (pos as i32 * 3).min(160);
        let len_pen = (hay.len() as i32).min(80);
        base - pos_pen - len_pen
    };

    let spans = if collect_spans {
        let (start, end) = map_lower_span_to_raw(text_raw, text_lower, pos, pos + ndl.len());
        vec![MatchSpan { start, end }]
    } else {
        Vec::new()
    };
    Some((score, spans))
}

fn match_wildcard(
    pat_raw: &str,
    pat_lower: &str,
    text_raw: &str,
    text_lower: &str,
    case_sensitive: bool,
    collect_spans: bool,
) -> Option<(i32, Vec<MatchSpan>)> {
    let (pat_str, txt_str) = if case_sensitive {
        (pat_raw, text_raw)
    } else {
        (pat_lower, text_lower)
    };

    let p: Vec<char> = pat_str.chars().collect();
    let t: Vec<(usize, char)> = txt_str.char_indices().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti].1) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            pi += 1;
            star_ti = ti;
        } else {
            let sp = star_pi?;
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    if pi != p.len() {
        return None;
    }

    let spans = if collect_spans {
        // Highlight non-wildcard literal segments inside the matched text.
        let mut out = Vec::new();
        let mut search_from = 0usize;
        for seg in pat_str.split(['*', '?']).filter(|s| !s.is_empty()) {
            if let Some(rel) = txt_str[search_from..].find(seg) {
                let lo = search_from + rel;
                let hi = lo + seg.len();
                let (s, e) = map_lower_span_to_raw(text_raw, text_lower, lo, hi);
                out.push(MatchSpan { start: s, end: e });
                search_from = hi;
            }
        }
        out
    } else {
        Vec::new()
    };

    Some((900, spans))
}

fn map_lower_span_to_raw(raw: &str, lower: &str, lo: usize, hi: usize) -> (usize, usize) {
    if raw.len() == lower.len() && raw.is_char_boundary(lo) && raw.is_char_boundary(hi) {
        return (lo, hi);
    }
    // Fallback for rare Unicode case-folding length changes (e.g. 'İ').
    let char_start = lower[..lo.min(lower.len())].chars().count();
    let char_end = lower[..hi.min(lower.len())].chars().count();
    let mut raw_start = raw.len();
    let mut raw_end = raw.len();
    for (ci, (bi, ch)) in raw.char_indices().enumerate() {
        if ci == char_start {
            raw_start = bi;
        }
        if ci + 1 == char_end {
            raw_end = bi + ch.len_utf8();
            break;
        }
    }
    if raw_start > raw_end {
        (0, raw.len())
    } else {
        (raw_start, raw_end)
    }
}

/// Sorts and merges overlapping or adjacent highlight spans.
pub fn merge_spans(spans: &mut Vec<MatchSpan>) {
    if spans.len() <= 1 {
        return;
    }
    spans.sort_by_key(|s| (s.start, s.end));
    let mut write = 0usize;
    for i in 1..spans.len() {
        if spans[i].start <= spans[write].end {
            spans[write].end = spans[write].end.max(spans[i].end);
        } else {
            write += 1;
            spans[write] = spans[i].clone();
        }
    }
    spans.truncate(write + 1);
}
