//! Unified Everything-style query DSL parser, pinyin/fuzzy scorer, and visual token extractor (`SR-P0-01`, `SR-P1-02`, `SR-P1-03`).

use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::{
    FileEntry, FileKind, SearchCategoryFilter, SearchFilterToken, SearchMatchSpan, SearchTokenKind,
};

use super::natural_sort::wildcard_match;
use super::search::SearchOptions;

pub use super::search::{
    search_archive_entries, search_directory_streaming, search_entries_in_memory,
    search_global_with_provider,
};

const MAX_NFA_STATES: usize = 1_024;
const MAX_REPEAT_BOUND: usize = 64;
const DEFAULT_REGEX_STEPS: usize = 32_768;
const DAY_SECS: i64 = 86_400;

/// Compilation options controlling how a raw search string is interpreted.
#[derive(Debug, Clone, Default)]
pub struct QueryCompileOptions {
    pub match_case: bool, pub match_path: bool, pub use_regex: bool,
    pub category: SearchCategoryFilter, pub show_hidden: bool,
    pub extension: Option<String>, pub min_size: Option<u64>, pub max_size: Option<u64>,
}

impl QueryCompileOptions {
    /// Builds compilation options directly from [`SearchOptions`].
    #[must_use]
    pub fn from_search_options(o: &SearchOptions) -> Self {
        Self {
            match_case: o.match_case, match_path: o.match_path, use_regex: o.use_regex,
            category: o.category, show_hidden: o.filter.show_hidden,
            extension: o.filter.extension.clone(), min_size: o.filter.min_size, max_size: o.filter.max_size,
        }
    }
}

/// Pre-compiled Everything-style search query usable across local BFS, indexed, archive,
/// and in-memory remote/tag views with 100% consistent semantics (`SR-P0-01`).
#[derive(Debug, Clone)]
pub struct CompiledQuery {
    expr: QueryExpr, opts: QueryCompileOptions, wanted_ext: Option<String>,
    content_needles: Vec<String>, fuzzy_terms: Vec<String>,
    required_ascii_mask: u32, required_exts: Vec<String>,
}

impl CompiledQuery {
    /// Parses and compiles `raw_query` using `opts`.
    #[must_use]
    pub fn parse(raw_query: &str, opts: QueryCompileOptions) -> Self {
        let wanted_ext = opts.extension.as_deref().map(|e| e.trim().trim_start_matches('.')).filter(|e| !e.is_empty()).map(str::to_ascii_lowercase);
        let trimmed = raw_query.trim();
        let (mut content_needles, mut fuzzy_terms, mut required_ascii_mask, mut required_exts) = (Vec::new(), Vec::new(), 0u32, Vec::new());
        let expr = if trimmed.is_empty() {
            QueryExpr::MatchAll
        } else if opts.use_regex {
            QueryExpr::Atom(QueryAtom::Regex { compiled: BoundedRegex::compile(trimmed, !opts.match_case).ok(), match_path: opts.match_path })
        } else {
            let mut parser = ExprParser { tokens: tokenize_expr(trimmed), pos: 0, opts: &opts };
            let ast = parser.parse_and();
            collect_hints(&ast, false, true, &mut content_needles, &mut fuzzy_terms, &mut required_ascii_mask, &mut required_exts);
            ast
        };
        if let Some(ext) = wanted_ext.as_ref() && required_exts.is_empty() { required_exts.push(ext.clone()); }
        Self { expr, opts, wanted_ext, content_needles, fuzzy_terms, required_ascii_mask, required_exts }
    }

    /// Parses and compiles a query directly from [`SearchOptions`].
    #[must_use]
    pub fn parse_for_search(options: &SearchOptions) -> Self { Self::parse(&options.filter.query, QueryCompileOptions::from_search_options(options)) }
    /// Returns extracted `content:"..."` full-text needles required by this query.
    #[must_use]
    pub fn content_needles(&self) -> &[String] { &self.content_needles }
    /// Returns `true` when at least one `content:` predicate was present in the query.
    #[must_use]
    pub fn has_content_needles(&self) -> bool { !self.content_needles.is_empty() }
    /// Returns positive free-text terms suitable for similar/fuzzy fallback scoring.
    #[must_use]
    pub fn fuzzy_terms(&self) -> &[String] { &self.fuzzy_terms }
    /// Returns `true` when hidden and system items should be traversed and matched.
    #[inline] #[must_use]
    pub const fn show_hidden(&self) -> bool { self.opts.show_hidden }

    /// Cheap attribute/size pre-check usable before decoding UTF-16 filenames in tight loops.
    #[inline] #[must_use]
    pub fn can_fast_match_attrs(&self, is_dir: bool, size: Option<u64>, is_hidden: bool, is_system: bool) -> bool {
        if (!self.opts.show_hidden && (is_hidden || is_system))
            || (self.wanted_ext.is_some() && is_dir)
            || (matches!(self.opts.category, SearchCategoryFilter::Folder) && !is_dir)
            || (!matches!(self.opts.category, SearchCategoryFilter::All | SearchCategoryFilter::Folder) && is_dir)
        { return false; }
        if self.opts.min_size.is_some() || self.opts.max_size.is_some() {
            return size.is_some_and(|b| !self.opts.min_size.is_some_and(|m| b < m) && !self.opts.max_size.is_some_and(|m| b > m));
        }
        true
    }

    /// Zero-allocation filename/extension pre-filter (zero false negatives; never rejects CJK).
    #[inline] #[must_use]
    pub fn quick_prefilter(&self, name: &str, is_dir: bool) -> bool {
        if !self.required_exts.is_empty() {
            if is_dir { return false; }
            let Some((_, ext)) = name.rsplit_once('.') else { return false; };
            if !self.required_exts.iter().any(|w| ext.eq_ignore_ascii_case(w)) { return false; }
        }
        self.required_ascii_mask == 0 || !name.is_ascii() || (ascii_char_mask(name) & self.required_ascii_mask) == self.required_ascii_mask
    }

    /// Evaluates `entry` against all DSL & filter constraints, returning highlight spans on match.
    #[must_use]
    pub fn evaluate_entry(&self, entry: &FileEntry, now_unix: i64) -> Option<Vec<SearchMatchSpan>> {
        if !self.matches_outer(entry) { return None; }
        let mut spans = Vec::new();
        let ctx = EvalCtx { entry, now_unix, match_case: self.opts.match_case, metadata_only: false };
        if !eval_expr(&self.expr, &ctx, true, &mut spans) { return None; }
        merge_spans(&mut spans);
        Some(spans)
    }

    /// Evaluates only structural/metadata constraints so fuzzy fallback still obeys DSL filters.
    #[must_use]
    pub fn evaluate_metadata_only(&self, entry: &FileEntry, now_unix: i64) -> bool {
        self.matches_outer(entry) && eval_expr(&self.expr, &EvalCtx { entry, now_unix, match_case: self.opts.match_case, metadata_only: true }, false, &mut Vec::new())
    }

    fn matches_outer(&self, e: &FileEntry) -> bool {
        self.can_fast_match_attrs(e.is_dir, e.size_bytes, e.is_hidden, e.is_system)
            && self.wanted_ext.as_deref().is_none_or(|w| e.extension.eq_ignore_ascii_case(w))
            && matches_category(e, self.opts.category)
    }
}

/// Returns current UTC Unix timestamp in seconds.
#[must_use]
pub fn current_unix_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

#[derive(Debug, Clone)]
enum QueryExpr { MatchAll, And(Vec<QueryExpr>), Or(Vec<QueryExpr>), Not(Box<QueryExpr>), Atom(QueryAtom) }

#[derive(Debug, Clone, Copy)]
enum NumPred { Eq(u64), Gt(u64), Ge(u64), Lt(u64), Le(u64), Range(u64, u64) }

impl NumPred {
    #[inline]
    fn matches(self, v: u64) -> bool {
        match self {
            Self::Eq(x) => v == x, Self::Gt(x) => v > x, Self::Ge(x) => v >= x,
            Self::Lt(x) => v < x, Self::Le(x) => v <= x, Self::Range(lo, hi) => (lo..=hi).contains(&v),
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum DatePred { DayWindow(i64, Option<i64>), LastSecs(i64), Bounds(Option<i64>, Option<i64>) }

impl DatePred {
    fn matches(self, epoch: i64, now: i64) -> bool {
        let day0 = now - now.rem_euclid(DAY_SECS);
        let (min, max) = match self {
            Self::DayWindow(d0, Some(d1)) => (Some(day0 + d0 * DAY_SECS), Some(day0 + d1 * DAY_SECS - 1)),
            Self::DayWindow(d0, None) => (Some(day0 + d0 * DAY_SECS), Some(now + DAY_SECS)),
            Self::LastSecs(s) => (Some(now - s.max(0)), Some(now + 3_600)),
            Self::Bounds(lo, hi) => (lo, hi),
        };
        !min.is_some_and(|lo| epoch < lo) && !max.is_some_and(|hi| epoch > hi)
    }
}

#[derive(Debug, Clone)]
enum QueryAtom {
    Text { raw: String, lower: String, ascii_lower: Option<Vec<u8>>, match_path: bool, is_wildcard: bool },
    Ext(Vec<String>), Categories(Vec<SearchCategoryFilter>), FilesOnly, FoldersOnly,
    Size(NumPred), DateModified(DatePred), Tag(Vec<String>), Parent(String), Depth(NumPred),
    Content(String), Regex { compiled: Option<BoundedRegex>, match_path: bool },
}

#[derive(Debug, Clone)]
enum ExprTok { LParen, RParen, Pipe, Bang, Word { text: String, quoted: bool } }

fn tokenize_expr(input: &str) -> Vec<ExprTok> {
    let chars: Vec<char> = input.chars().collect();
    let (mut i, mut out) = (0usize, Vec::new());
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() { i += 1; continue; }
        match ch {
            '(' => { out.push(ExprTok::LParen); i += 1; }
            ')' => { out.push(ExprTok::RParen); i += 1; }
            '|' => { out.push(ExprTok::Pipe); i += 1; }
            '!' => { out.push(ExprTok::Bang); i += 1; }
            _ => {
                let (mut text, mut quoted) = (String::new(), false);
                while i < chars.len() && !chars[i].is_whitespace() && !matches!(chars[i], '(' | ')' | '|') {
                    if chars[i] == '"' {
                        quoted = true;
                        i += 1;
                        while i < chars.len() && chars[i] != '"' { text.push(chars[i]); i += 1; }
                        if i < chars.len() { i += 1; }
                    } else { text.push(chars[i]); i += 1; }
                }
                if !text.is_empty() { out.push(ExprTok::Word { text, quoted }); }
            }
        }
    }
    out
}

struct ExprParser<'a> { tokens: Vec<ExprTok>, pos: usize, opts: &'a QueryCompileOptions }

impl ExprParser<'_> {
    fn peek(&self) -> Option<&ExprTok> { self.tokens.get(self.pos) }
    fn next(&mut self) -> Option<ExprTok> { let t = self.peek().cloned()?; self.pos += 1; Some(t) }

    fn parse_and(&mut self) -> QueryExpr {
        let mut items = Vec::new();
        while let Some(tok) = self.peek() {
            if matches!(tok, ExprTok::RParen) { break; }
            if matches!(tok, ExprTok::Pipe) { self.next(); continue; }
            let item = self.parse_or();
            if !matches!(item, QueryExpr::MatchAll) { items.push(item); }
        }
        match items.len() { 0 => QueryExpr::MatchAll, 1 => items.pop().unwrap_or(QueryExpr::MatchAll), _ => QueryExpr::And(items) }
    }

    fn parse_or(&mut self) -> QueryExpr {
        let mut bs = vec![self.parse_unary()];
        while matches!(self.peek(), Some(ExprTok::Pipe)) {
            self.next();
            if self.peek().is_none() || matches!(self.peek(), Some(ExprTok::RParen)) { break; }
            bs.push(self.parse_unary());
        }
        if bs.len() == 1 { bs.pop().unwrap_or(QueryExpr::MatchAll) } else { QueryExpr::Or(bs) }
    }

    fn parse_unary(&mut self) -> QueryExpr {
        match self.next() {
            Some(ExprTok::Bang) => match self.parse_unary() { QueryExpr::MatchAll => QueryExpr::MatchAll, inner => QueryExpr::Not(Box::new(inner)) },
            Some(ExprTok::LParen) => { let inner = self.parse_and(); if matches!(self.peek(), Some(ExprTok::RParen)) { self.next(); } inner }
            Some(ExprTok::Word { text, quoted }) => self.parse_word(&text, quoted),
            _ => QueryExpr::MatchAll,
        }
    }

    fn parse_word(&self, text: &str, quoted: bool) -> QueryExpr {
        if let Some((p, v)) = text.split_once(':') && (!quoted || is_known_prefix(p)) && let Some(e) = self.parse_prefixed(p, v) { return e; }
        QueryExpr::Atom(make_text_atom(text, quoted, self.opts.match_path))
    }

    fn parse_prefixed(&self, prefix: &str, value: &str) -> Option<QueryExpr> {
        let p = prefix.to_ascii_lowercase();
        if let Some(atom) = shorthand_type_atom(&p) {
            return Some(if value.is_empty() { QueryExpr::Atom(atom) } else {
                QueryExpr::And(vec![QueryExpr::Atom(atom), QueryExpr::Atom(make_text_atom(value, false, self.opts.match_path))])
            });
        }
        let atom_or_all = |cond: bool, a: QueryAtom| Some(if cond { QueryExpr::MatchAll } else { QueryExpr::Atom(a) });
        match p.as_str() {
            "type" => { let c: Vec<_> = value.split([';', ',']).filter_map(parse_category_name).collect(); atom_or_all(c.is_empty(), QueryAtom::Categories(c)) }
            "ext" => { let xs = split_lower(value, true); atom_or_all(xs.is_empty(), QueryAtom::Ext(xs)) }
            "tag" | "tags" => { let xs = split_lower(value, false); atom_or_all(xs.is_empty(), QueryAtom::Tag(xs)) }
            "size" => parse_size_pred(value).map(|pr| QueryExpr::Atom(QueryAtom::Size(pr))),
            "dm" | "datemodified" => parse_date_pred(value).map(|pr| QueryExpr::Atom(QueryAtom::DateModified(pr))),
            "content" => { let n = value.trim().trim_matches('"').to_string(); atom_or_all(n.is_empty(), QueryAtom::Content(n)) }
            "path" => atom_or_all(value.is_empty(), make_text_atom(value, false, true)),
            "parent" => { let n = value.trim().trim_matches('"').replace('/', "\\").to_lowercase(); atom_or_all(n.is_empty(), QueryAtom::Parent(n)) }
            "depth" => parse_num_pred(value, |s| s.trim().parse().ok()).map(|d| QueryExpr::Atom(QueryAtom::Depth(d))),
            "regex" => atom_or_all(value.is_empty(), QueryAtom::Regex { compiled: BoundedRegex::compile(value, !self.opts.match_case).ok(), match_path: self.opts.match_path }),
            _ => None,
        }
    }
}

fn split_lower(val: &str, strip_dot: bool) -> Vec<String> {
    val.split([';', ','])
        .map(|s| { let t = s.trim(); if strip_dot { t.trim_start_matches('.') } else { t }.to_ascii_lowercase() })
        .filter(|s| !s.is_empty())
        .collect()
}

fn shorthand_type_atom(p: &str) -> Option<QueryAtom> {
    Some(match p {
        "file" | "files" => QueryAtom::FilesOnly,
        "folder" | "folders" | "dir" => QueryAtom::FoldersOnly,
        "doc" => QueryAtom::Categories(vec![SearchCategoryFilter::Document]),
        "pic" | "img" => QueryAtom::Categories(vec![SearchCategoryFilter::Picture]),
        "video" => QueryAtom::Categories(vec![SearchCategoryFilter::Video]),
        "audio" => QueryAtom::Categories(vec![SearchCategoryFilter::Audio]),
        "zip" | "archive" => QueryAtom::Categories(vec![SearchCategoryFilter::Archive]),
        "exe" | "app" => QueryAtom::Categories(vec![SearchCategoryFilter::Application]),
        _ => return None,
    })
}

fn is_known_prefix(prefix: &str) -> bool {
    let p = prefix.to_ascii_lowercase();
    shorthand_type_atom(&p).is_some()
        || matches!(p.as_str(), "type" | "ext" | "size" | "dm" | "datemodified" | "content" | "tag" | "tags" | "path" | "parent" | "depth" | "regex")
}

fn make_text_atom(text: &str, quoted: bool, default_match_path: bool) -> QueryAtom {
    let raw = if text.contains('/') && !quoted { text.replace('/', "\\") } else { text.to_string() };
    let lower = raw.to_lowercase();
    let ascii_lower = lower.is_ascii().then(|| lower.as_bytes().to_vec());
    QueryAtom::Text { match_path: default_match_path || raw.contains('\\'), is_wildcard: !quoted && (raw.contains('*') || raw.contains('?')), raw, lower, ascii_lower }
}

fn collect_hints(
    expr: &QueryExpr, neg: bool, top_and: bool,
    content: &mut Vec<String>, fuzzy: &mut Vec<String>, ascii_mask: &mut u32, exts: &mut Vec<String>,
) {
    match expr {
        QueryExpr::MatchAll => {}
        QueryExpr::And(xs) => xs.iter().for_each(|x| collect_hints(x, neg, top_and, content, fuzzy, ascii_mask, exts)),
        QueryExpr::Or(xs) => xs.iter().for_each(|x| collect_hints(x, neg, false, content, fuzzy, ascii_mask, exts)),
        QueryExpr::Not(inner) => collect_hints(inner, !neg, false, content, fuzzy, ascii_mask, exts),
        QueryExpr::Atom(QueryAtom::Content(n)) if !neg && !content.iter().any(|c| c == n) => content.push(n.clone()),
        QueryExpr::Atom(QueryAtom::Ext(list)) if !neg && top_and && exts.is_empty() => exts.extend(list.iter().cloned()),
        QueryExpr::Atom(QueryAtom::Text { raw, is_wildcard: false, match_path: false, .. }) if !neg && !raw.is_empty() => {
            fuzzy.push(raw.clone());
            if top_and && raw.is_ascii() { *ascii_mask |= ascii_char_mask(raw); }
        }
        QueryExpr::Atom(_) => {}
    }
}

fn parse_category_name(raw: &str) -> Option<SearchCategoryFilter> {
    Some(match raw.trim().to_ascii_lowercase().as_str() {
        "all" => SearchCategoryFilter::All,
        "folder" | "folders" | "dir" | "directory" => SearchCategoryFilter::Folder,
        "doc" | "docs" | "document" | "documents" | "text" | "code" => SearchCategoryFilter::Document,
        "pic" | "pics" | "picture" | "pictures" | "img" | "image" | "images" | "photo" | "photos" => SearchCategoryFilter::Picture,
        "vid" | "video" | "videos" | "movie" | "movies" => SearchCategoryFilter::Video,
        "aud" | "audio" | "music" | "sound" => SearchCategoryFilter::Audio,
        "zip" | "archive" | "archives" | "compressed" => SearchCategoryFilter::Archive,
        "exe" | "app" | "apps" | "application" | "applications" | "program" => SearchCategoryFilter::Application,
        _ => return None,
    })
}

fn parse_num_pred(raw: &str, parse_val: impl Fn(&str) -> Option<u64>) -> Option<NumPred> {
    let s = raw.trim();
    if s.is_empty() { return None; }
    if let Some((a, b)) = s.split_once("..") { let (lo, hi) = (parse_val(a)?, parse_val(b)?); return Some(NumPred::Range(lo.min(hi), lo.max(hi))); }
    if let Some(r) = s.strip_prefix(">=") { return Some(NumPred::Ge(parse_val(r)?)); }
    if let Some(r) = s.strip_prefix("<=") { return Some(NumPred::Le(parse_val(r)?)); }
    if let Some(r) = s.strip_prefix('>') { return Some(NumPred::Gt(parse_val(r)?)); }
    if let Some(r) = s.strip_prefix('<') { return Some(NumPred::Lt(parse_val(r)?)); }
    Some(NumPred::Eq(parse_val(s.strip_prefix('=').unwrap_or(s))?))
}

fn parse_size_pred(raw: &str) -> Option<NumPred> {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "empty" => Some(NumPred::Eq(0)), "tiny" => Some(NumPred::Range(1, 10_240)),
        "small" => Some(NumPred::Range(10_241, 102_400)), "medium" => Some(NumPred::Range(102_401, 1_048_576)),
        "large" => Some(NumPred::Range(1_048_577, 16_777_216)), "huge" => Some(NumPred::Range(16_777_217, 134_217_728)),
        "gigantic" => Some(NumPred::Gt(134_217_728)), _ => parse_num_pred(&s, parse_size_bytes),
    }
}

fn parse_size_bytes(raw: &str) -> Option<u64> {
    let s = raw.trim();
    let split = s.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(s.len());
    let num: f64 = s[..split].parse().ok()?;
    let mult: f64 = match s[split..].trim() {
        "" | "b" => 1.0, "k" | "kb" | "kib" => 1024.0, "m" | "mb" | "mib" => 1_048_576.0,
        "g" | "gb" | "gib" => 1_073_741_824.0, "t" | "tb" | "tib" => 1_099_511_627_776.0,
        _ => return None,
    };
    Some((num * mult).max(0.0) as u64)
}

fn parse_date_pred(raw: &str) -> Option<DatePred> {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "" => return None, "today" => return Some(DatePred::DayWindow(0, Some(1))),
        "yesterday" => return Some(DatePred::DayWindow(-1, Some(0))), "thisweek" => return Some(DatePred::DayWindow(-6, None)),
        "thismonth" => return Some(DatePred::DayWindow(-30, None)), "thisyear" => return Some(DatePred::DayWindow(-365, None)),
        _ => {}
    }
    let rel = s.strip_prefix("last").unwrap_or(&s);
    if let Some(d) = rel.strip_suffix('d') && let Ok(n) = d.parse::<i64>() { return Some(DatePred::LastSecs(n.max(0) * DAY_SECS)); }
    if let Some(h) = rel.strip_suffix('h') && let Ok(n) = h.parse::<i64>() { return Some(DatePred::LastSecs(n.max(0) * 3_600)); }
    if let Some(w) = rel.strip_suffix('w') && let Ok(n) = w.parse::<i64>() { return Some(DatePred::LastSecs(n.max(0) * 7 * DAY_SECS)); }
    if let Some((a, b)) = s.split_once("..") { return Some(DatePred::Bounds(Some(parse_iso_bounds(a)?.0), Some(parse_iso_bounds(b)?.1))); }
    if let Some(r) = s.strip_prefix(">=") { return Some(DatePred::Bounds(Some(parse_iso_bounds(r)?.0), None)); }
    if let Some(r) = s.strip_prefix('>') { return Some(DatePred::Bounds(Some(parse_iso_bounds(r)?.1 + 1), None)); }
    if let Some(r) = s.strip_prefix("<=") { return Some(DatePred::Bounds(None, Some(parse_iso_bounds(r)?.1))); }
    if let Some(r) = s.strip_prefix('<') { return Some(DatePred::Bounds(None, Some(parse_iso_bounds(r)?.0 - 1))); }
    let (lo, hi) = parse_iso_bounds(&s)?;
    Some(DatePred::Bounds(Some(lo), Some(hi)))
}

fn parse_iso_bounds(raw: &str) -> Option<(i64, i64)> {
    let parts: Vec<&str> = raw.trim().split('-').collect();
    match parts.as_slice() {
        [y] => { let yr: i32 = y.parse().ok()?; Some((civil_to_unix(yr, 1, 1)?, civil_to_unix(yr + 1, 1, 1)? - 1)) }
        [y, m] => {
            let (yr, mo): (i32, u32) = (y.parse().ok()?, m.parse().ok()?);
            let (ny, nm) = if mo == 12 { (yr + 1, 1) } else { (yr, mo + 1) };
            Some((civil_to_unix(yr, mo, 1)?, civil_to_unix(ny, nm, 1)? - 1))
        }
        [y, m, d] => { let lo = civil_to_unix(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)?; Some((lo, lo + DAY_SECS - 1)) }
        _ => None,
    }
}

fn civil_to_unix(year: i32, month: u32, day: u32) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) { return None; }
    let y = i64::from(year) - i64::from(month <= 2);
    let (era, yoe, m) = (y.div_euclid(400), y.rem_euclid(400) as u64, u64::from(month));
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + u64::from(day) - 1;
    Some((era * 146_097 + (yoe * 365 + yoe / 4 - yoe / 100 + doy) as i64 - 719_468) * DAY_SECS)
}

#[derive(Clone, Copy)]
struct EvalCtx<'a> { entry: &'a FileEntry, now_unix: i64, match_case: bool, metadata_only: bool }

fn eval_expr(expr: &QueryExpr, ctx: &EvalCtx<'_>, collect: bool, spans: &mut Vec<SearchMatchSpan>) -> bool {
    match expr {
        QueryExpr::MatchAll => true,
        QueryExpr::And(xs) => xs.iter().all(|x| eval_expr(x, ctx, collect, spans)),
        QueryExpr::Or(xs) => {
            let mut any = false;
            for x in xs {
                let mut br = Vec::new();
                if eval_expr(x, ctx, collect, &mut br) {
                    any = true;
                    spans.extend(br);
                    if !collect { break; }
                }
            }
            any
        }
        QueryExpr::Not(inner) => !eval_expr(inner, &EvalCtx { metadata_only: false, ..*ctx }, false, &mut Vec::new()),
        QueryExpr::Atom(atom) => eval_atom(atom, ctx, collect, spans),
    }
}

fn eval_atom(atom: &QueryAtom, ctx: &EvalCtx<'_>, collect: bool, spans: &mut Vec<SearchMatchSpan>) -> bool {
    let e = ctx.entry;
    match atom {
        QueryAtom::FilesOnly => !e.is_dir,
        QueryAtom::FoldersOnly => e.is_dir,
        QueryAtom::Ext(exts) => !e.is_dir && exts.iter().any(|x| e.extension.eq_ignore_ascii_case(x)),
        QueryAtom::Categories(cats) => cats.iter().any(|&c| matches_category(e, c)),
        QueryAtom::Size(pred) => !e.is_dir && e.size_bytes.is_some_and(|s| pred.matches(s)),
        QueryAtom::DateModified(pred) => pred.matches(e.modified_unix_secs, ctx.now_unix),
        QueryAtom::Tag(wanted) => e.tags.iter().any(|t| wanted.iter().any(|w| t.eq_ignore_ascii_case(w))),
        QueryAtom::Parent(prefix) => {
            let full = e.path.to_string_lossy().replace('/', "\\").to_lowercase();
            full.starts_with(prefix) && (full.len() == prefix.len() || prefix.ends_with('\\') || full.as_bytes().get(prefix.len()) == Some(&b'\\'))
        }
        QueryAtom::Depth(pred) => pred.matches(u64::from(e.depth)),
        QueryAtom::Content(_) => ctx.metadata_only || !e.is_dir,
        QueryAtom::Regex { compiled, match_path } => compiled.as_ref().is_some_and(|re| {
            if *match_path { re.is_match(&e.path.to_string_lossy()) }
            else if let Some((start, end)) = re.find(&e.name) { if collect { spans.push(SearchMatchSpan { start, end }); } true }
            else { false }
        }),
        QueryAtom::Text { raw, lower, ascii_lower, match_path, is_wildcard } => {
            if raw.is_empty() || (ctx.metadata_only && !match_path) { return true; }
            if *match_path {
                let p = e.path.to_string_lossy();
                return match_text(&p, raw, lower, ascii_lower.as_deref(), *is_wildcard, ctx.match_case, false, spans);
            }
            if match_text(&e.name, raw, lower, ascii_lower.as_deref(), *is_wildcard, ctx.match_case, collect, spans) { return true; }
            if !is_wildcard && !ctx.match_case && !e.name.is_ascii() && let Some(py) = match_pinyin_spans(lower, &e.name) {
                if collect { spans.extend(py); }
                return true;
            }
            false
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn match_text(text: &str, raw: &str, lower: &str, ascii: Option<&[u8]>, is_wc: bool, mc: bool, collect: bool, spans: &mut Vec<SearchMatchSpan>) -> bool {
    if is_wc {
        let ok = if !mc { wildcard_match(raw, text) } else { wildcard_case_sensitive(raw, text) };
        if ok && collect {
            for seg in raw.split(['*', '?']).filter(|s| !s.is_empty()) {
                let sl = seg.to_lowercase();
                if let Some((start, end)) = find_substr_span(text, seg, &sl, sl.is_ascii().then_some(sl.as_bytes()), mc) {
                    spans.push(SearchMatchSpan { start, end });
                }
            }
        }
        return ok;
    }
    if let Some((start, end)) = find_substr_span(text, raw, lower, ascii, mc) {
        if collect { spans.push(SearchMatchSpan { start, end }); }
        return true;
    }
    false
}

fn find_substr_span(text: &str, raw: &str, lower: &str, ascii: Option<&[u8]>, mc: bool) -> Option<(usize, usize)> {
    if mc { let pos = text.find(raw)?; return Some((pos, pos + raw.len())); }
    if let Some(ndl) = ascii && text.is_ascii() {
        let first = *ndl.first()?;
        let pos = text.as_bytes().windows(ndl.len()).position(|w| w[0].to_ascii_lowercase() == first && w.eq_ignore_ascii_case(ndl))?;
        return Some((pos, pos + ndl.len()));
    }
    let tl = text.to_lowercase();
    let pos = tl.find(lower)?;
    if text.len() == tl.len() && text.is_char_boundary(pos) && text.is_char_boundary(pos + lower.len()) {
        return Some((pos, pos + lower.len()));
    }
    let (c0, c1) = (tl[..pos].chars().count(), tl[..pos + lower.len()].chars().count());
    let (mut s, mut e) = (text.len(), text.len());
    for (ci, (bi, ch)) in text.char_indices().enumerate() {
        if ci == c0 { s = bi; }
        if ci + 1 == c1 { e = bi + ch.len_utf8(); break; }
    }
    Some(if s > e { (0, text.len()) } else { (s, e) })
}

fn wildcard_case_sensitive(pat: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pat.chars().collect(), text.chars().collect());
    let (mut pi, mut ti, mut star, mut saved) = (0usize, 0usize, None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) { pi += 1; ti += 1; }
        else if pi < p.len() && p[pi] == '*' { star = Some(pi); saved = ti; pi += 1; }
        else if let Some(s) = star { pi = s + 1; saved += 1; ti = saved; }
        else { return false; }
    }
    while pi < p.len() && p[pi] == '*' { pi += 1; }
    pi == p.len()
}

fn matches_category(e: &FileEntry, cat: SearchCategoryFilter) -> bool {
    match cat {
        SearchCategoryFilter::All => true,
        SearchCategoryFilter::Folder => e.is_dir,
        SearchCategoryFilter::Document => !e.is_dir && (matches!(e.kind, FileKind::Document | FileKind::Code)
            || matches!(e.extension.as_str(), "doc" | "docx" | "pdf" | "txt" | "md" | "rtf" | "odt" | "xls" | "xlsx" | "csv" | "tsv" | "ppt" | "pptx" | "wps" | "epub" | "json" | "toml" | "yaml" | "yml" | "xml" | "html" | "htm" | "log" | "ini" | "cfg")),
        SearchCategoryFilter::Picture => !e.is_dir && (e.kind == FileKind::Image
            || matches!(e.extension.as_str(), "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "ico" | "tif" | "tiff" | "heic" | "heif" | "avif" | "raw" | "dng" | "psd")),
        SearchCategoryFilter::Video => !e.is_dir && e.kind == FileKind::Video,
        SearchCategoryFilter::Audio => !e.is_dir && e.kind == FileKind::Audio,
        SearchCategoryFilter::Archive => !e.is_dir && (e.is_archive || e.kind == FileKind::Archive),
        SearchCategoryFilter::Application => !e.is_dir && (e.kind == FileKind::Application || matches!(e.extension.as_str(), "bat" | "cmd" | "scr" | "vbs")),
    }
}

/// Sorts and merges overlapping or adjacent highlight spans.
pub fn merge_spans(spans: &mut Vec<SearchMatchSpan>) {
    if spans.len() <= 1 { return; }
    spans.sort_by_key(|s| (s.start, s.end));
    let mut w = 0usize;
    for i in 1..spans.len() {
        if spans[i].start <= spans[w].end { spans[w].end = spans[w].end.max(spans[i].end); }
        else { w += 1; spans[w] = spans[i]; }
    }
    spans.truncate(w + 1);
}

/// Extracts lowercase ASCII Pinyin initial letters for `text` (empty if `text` has no CJK chars).
#[must_use]
pub fn extract_pinyin_initials(text: &str) -> String {
    nano_core::pinyin::extract_pinyin_initials_string(text)
}

fn match_pinyin_spans(ql: &str, name: &str) -> Option<Vec<SearchMatchSpan>> {
    if ql.is_empty()
        || !ql.bytes().all(|b| b.is_ascii_alphanumeric())
        || !nano_core::pinyin::has_cjk_ideograph(name)
    {
        return None;
    }
    let sp = nano_core::pinyin::extract_pinyin_with_spans(name);
    let init: Vec<u8> = sp.iter().map(|&(c, _, _)| c as u8).collect();
    let q = ql.as_bytes();
    if q.len() > init.len() { return None; }
    if let Some(pos) = init.windows(q.len()).position(|w| w == q) {
        let mut out: Vec<_> = sp[pos..pos + q.len()].iter().map(|&(_, start, end)| SearchMatchSpan { start, end }).collect();
        merge_spans(&mut out);
        return Some(out);
    }
    let (mut qi, mut out) = (0usize, Vec::with_capacity(q.len()));
    for &(ch, start, end) in &sp {
        if qi < q.len() && ch as u8 == q[qi] { out.push(SearchMatchSpan { start, end }); qi += 1; }
    }
    (qi == q.len()).then(|| { merge_spans(&mut out); out })
}

/// Extracts visual filter tokens (`ext:`, `size:`, `dm:`, `type:`, `content:`, `tag:`, `regex:`, `!exclude`).
#[must_use]
pub fn parse_search_tokens(raw_query: &str) -> Vec<SearchFilterToken> {
    scan_raw_fragments(raw_query).into_iter().filter_map(|(s, e)| classify_fragment(&raw_query[s..e])).collect()
}

/// Removes the exact token fragment `raw_fragment` from `raw_query` and normalizes spacing.
#[must_use]
pub fn remove_search_token(raw_query: &str, raw_fragment: &str) -> String {
    let target = raw_fragment.trim();
    if target.is_empty() { return raw_query.trim().to_string(); }
    let (mut kept, mut removed) = (Vec::new(), false);
    for (s, e) in scan_raw_fragments(raw_query) {
        let frag = &raw_query[s..e];
        if !removed && frag == target { removed = true; } else { kept.push(frag); }
    }
    kept.join(" ")
}

/// Appends a DSL filter fragment to `raw_query`, avoiding exact duplicates and keeping spacing clean.
#[must_use]
pub fn append_search_token(raw_query: &str, fragment: &str) -> String {
    let (frag, base) = (fragment.trim(), raw_query.trim());
    if frag.is_empty() { return base.to_string(); }
    if base.is_empty() { return frag.to_string(); }
    if scan_raw_fragments(base).into_iter().any(|(s, e)| &base[s..e] == frag) { return base.to_string(); }
    format!("{base} {frag}")
}

fn scan_raw_fragments(input: &str) -> Vec<(usize, usize)> {
    let (b, mut i, mut out) = (input.as_bytes(), 0usize, Vec::new());
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() { i += 1; }
        if i >= b.len() { break; }
        let (start, mut in_q) = (i, false);
        while i < b.len() && (in_q || !b[i].is_ascii_whitespace()) {
            if b[i] == b'"' { in_q = !in_q; }
            i += 1;
        }
        out.push((start, i));
    }
    out
}

fn classify_fragment(frag: &str) -> Option<SearchFilterToken> {
    if let Some(rest) = frag.strip_prefix('!') && !rest.is_empty() {
        return Some(SearchFilterToken { kind: SearchTokenKind::Exclude, raw_fragment: frag.to_string(), display_label: format!("Exclude: {}", rest.trim_matches('"')) });
    }
    let (prefix, val) = frag.split_once(':')?;
    let (clean, p) = (val.trim_matches('"'), prefix.to_ascii_lowercase());
    let (kind, display_label) = match p.as_str() {
        "ext" if !clean.is_empty() => (SearchTokenKind::Ext, format!("Ext: {}", clean.replace(';', ", "))),
        "size" if !clean.is_empty() => (SearchTokenKind::Size, format!("Size: {clean}")),
        "dm" | "datemodified" if !clean.is_empty() => (SearchTokenKind::DateModified, format!("Modified: {clean}")),
        "type" if !clean.is_empty() => (SearchTokenKind::Category, format!("Type: {}", clean.replace(';', ", "))),
        "content" if !clean.is_empty() => (SearchTokenKind::Content, format!("Content: {clean}")),
        "tag" | "tags" if !clean.is_empty() => (SearchTokenKind::Tag, format!("Tag: {}", clean.replace(';', ", "))),
        "regex" if !clean.is_empty() => (SearchTokenKind::Regex, format!("Regex: {clean}")),
        _ if shorthand_type_atom(&p).is_some() => (SearchTokenKind::Category, if clean.is_empty() { format!("Type: {p}") } else { format!("Type: {p} ({clean})") }),
        _ => return None,
    };
    Some(SearchFilterToken { kind, raw_fragment: frag.to_string(), display_label })
}

/// Computes a 32-bit case-insensitive ASCII character presence mask (`a..z` -> bits `0..25`,
/// `0..9` folded into bits `26..31`).
#[inline]
#[must_use]
pub fn ascii_char_mask(s: &str) -> u32 {
    let mut mask = 0u32;
    for &b in s.as_bytes() {
        let lb = b.to_ascii_lowercase();
        if lb.is_ascii_lowercase() { mask |= 1u32 << (lb - b'a'); }
        else if lb.is_ascii_digit() { mask |= 1u32 << (26 + ((lb - b'0') % 6)); }
    }
    mask
}

/// Scores `needle` as a fuzzy subsequence of `name`, returning `(score, merged_utf8_spans)`.
#[must_use]
pub fn fuzzy_score_and_spans(name: &str, needle: &str) -> Option<(i32, Vec<SearchMatchSpan>)> {
    let needle = needle.trim();
    if needle.is_empty() || name.is_empty() { return None; }
    let nmask = ascii_char_mask(needle);
    if (nmask & ascii_char_mask(name)) != nmask {
        return (!name.is_ascii()).then(|| match_pinyin_spans(&needle.to_lowercase(), name).map(|s| (640, s))).flatten();
    }
    let hay: Vec<_> = name.char_indices().map(|(bi, ch)| (bi, ch, ch.to_lowercase().next().unwrap_or(ch))).collect();
    let ndl: Vec<_> = needle.chars().map(|ch| (ch, ch.to_lowercase().next().unwrap_or(ch))).collect();
    if ndl.len() > hay.len() { return None; }
    let (score, pos) = fuzzy_align(&hay, &ndl)?;
    if ndl.len() >= 3 && score <= 0 { return None; }
    let mut spans: Vec<_> = pos.into_iter().map(|i| SearchMatchSpan { start: hay[i].0, end: hay[i].0 + hay[i].1.len_utf8() }).collect();
    merge_spans(&mut spans);
    Some((score, spans))
}

fn boundary_bonus(hay: &[(usize, char, char)], idx: usize) -> i32 {
    if idx == 0 { 24 }
    else if matches!(hay[idx - 1].1, '_' | '-' | '.' | ' ' | '/' | '\\' | '(' | '[') { 18 }
    else if hay[idx - 1].1.is_lowercase() && hay[idx].1.is_uppercase() { 14 }
    else { 0 }
}

fn fuzzy_align(hay: &[(usize, char, char)], ndl: &[(char, char)]) -> Option<(i32, Vec<usize>)> {
    let (n, m) = (ndl.len(), hay.len());
    if m > 128 || n > 48 {
        let (mut ni, mut prev, mut sc, mut pos) = (0usize, None, 0i32, Vec::with_capacity(n));
        for (hi, &(_, rc, lc)) in hay.iter().enumerate() {
            if ni < n && lc == ndl[ni].1 {
                sc += 12 + boundary_bonus(hay, hi) + i32::from(rc == ndl[ni].0) * 2
                    + prev.map_or(0, |p| if hi == p + 1 { 16 } else { -((hi - p - 1) as i32 * 3).min(24) });
                prev = Some(hi); pos.push(hi); ni += 1;
            }
        }
        return (ni == n).then_some((sc - ((m - n) as i32).min(40), pos));
    }
    const NEG: i32 = i32::MIN / 4;
    let (mut dp, mut prev) = (vec![NEG; n * m], vec![usize::MAX; n * m]);
    for j in 0..m { if hay[j].2 == ndl[0].1 { dp[j] = 16 + boundary_bonus(hay, j) + i32::from(hay[j].1 == ndl[0].0) * 2 - (j as i32).min(24); } }
    for i in 1..n {
        let (mut bp, mut bk) = (NEG, usize::MAX);
        for j in i..m {
            let cand = dp[(i - 1) * m + (j - 1)];
            if cand > bp { bp = cand; bk = j - 1; }
            if hay[j].2 != ndl[i].1 || bp <= NEG / 2 { continue; }
            let cb = i32::from(hay[j].1 == ndl[i].0) * 2;
            let (mut sc, mut ch) = (bp + 12 + boundary_bonus(hay, j) + cb - ((j - bk - 1) as i32 * 3).min(24), bk);
            if cand > NEG / 2 && cand + 28 + cb >= sc { sc = cand + 28 + cb; ch = j - 1; }
            dp[i * m + j] = sc; prev[i * m + j] = ch;
        }
    }
    let (best_end, best_sc) = ((n - 1)..m).map(|j| (j, dp[(n - 1) * m + j])).max_by_key(|&(_, s)| s)?;
    if best_sc <= NEG / 2 { return None; }
    let (mut pos, mut cur) = (vec![0usize; n], best_end);
    for i in (0..n).rev() { pos[i] = cur; cur = prev[i * m + cur]; }
    Some((best_sc - ((m - n) as i32).min(40), pos))
}

#[derive(Debug, Clone)]
struct BoundedRegex { states: Vec<NfaState>, start: usize, ci: bool }

#[derive(Debug, Clone)]
enum NfaState { Char(CharMatcher, usize), AnchorStart(usize), AnchorEnd(usize), Split(usize, usize), Match }

#[derive(Debug, Clone)]
enum CharMatcher { Any, Lit(char), Short(u8), Class { neg: bool, ranges: Vec<(char, char)>, shorts: Vec<u8> } }

impl CharMatcher {
    fn matches(&self, ch: char, ci: bool) -> bool {
        match self {
            Self::Any => ch != '\n',
            Self::Lit(l) => if ci { ch.to_lowercase().next() == l.to_lowercase().next() } else { ch == *l },
            Self::Short(s) => match_short(*s, ch),
            Self::Class { neg, ranges, shorts } => {
                let hit = shorts.iter().any(|&s| match_short(s, ch)) || ranges.iter().any(|&(lo, hi)| {
                    if ci {
                        let (c, a, b) = (ch.to_lowercase().next().unwrap_or(ch), lo.to_lowercase().next().unwrap_or(lo), hi.to_lowercase().next().unwrap_or(hi));
                        (a..=b).contains(&c)
                    } else { (lo..=hi).contains(&ch) }
                });
                if *neg { !hit } else { hit }
            }
        }
    }
}

fn match_short(code: u8, ch: char) -> bool {
    match code {
        b'd' => ch.is_ascii_digit(), b'D' => !ch.is_ascii_digit(),
        b'w' => ch.is_alphanumeric() || ch == '_', b'W' => !(ch.is_alphanumeric() || ch == '_'),
        b's' => ch.is_whitespace(), b'S' => !ch.is_whitespace(), _ => false,
    }
}

#[derive(Clone)]
enum ReAst { Empty, Mat(CharMatcher), Start, End, Seq(Vec<ReAst>), Alt(Vec<ReAst>), Rep(Box<ReAst>, usize, Option<usize>) }
struct ReParser { chars: Vec<char>, pos: usize }

impl ReParser {
    fn peek(&self) -> Option<char> { self.chars.get(self.pos).copied() }
    fn next(&mut self) -> Option<char> { let c = self.peek()?; self.pos += 1; Some(c) }
    fn parse_alt(&mut self) -> Result<ReAst, ()> {
        let mut bs = vec![self.parse_seq()?];
        while self.peek() == Some('|') { self.next(); bs.push(self.parse_seq()?); }
        Ok(if bs.len() == 1 { bs.pop().unwrap_or(ReAst::Empty) } else { ReAst::Alt(bs) })
    }
    fn parse_seq(&mut self) -> Result<ReAst, ()> {
        let mut xs = Vec::new();
        while let Some(c) = self.peek() {
            if matches!(c, '|' | ')') { break; }
            let atom = self.parse_atom()?;
            xs.push(self.parse_quant(atom)?);
        }
        Ok(match xs.len() { 0 => ReAst::Empty, 1 => xs.pop().unwrap_or(ReAst::Empty), _ => ReAst::Seq(xs) })
    }
    fn parse_atom(&mut self) -> Result<ReAst, ()> {
        match self.next().ok_or(())? {
            '.' => Ok(ReAst::Mat(CharMatcher::Any)), '^' => Ok(ReAst::Start), '$' => Ok(ReAst::End),
            '(' => {
                if self.peek() == Some('?') && self.chars.get(self.pos + 1) == Some(&':') { self.pos += 2; }
                let inner = self.parse_alt()?;
                if self.next() != Some(')') { return Err(()); }
                Ok(inner)
            }
            '[' => self.parse_class(),
            '\\' => self.parse_esc().map(ReAst::Mat),
            '*' | '+' | '?' => Err(()),
            lit => Ok(ReAst::Mat(CharMatcher::Lit(lit))),
        }
    }
    fn parse_esc(&mut self) -> Result<CharMatcher, ()> {
        Ok(match self.next().ok_or(())? {
            c @ ('d' | 'D' | 'w' | 'W' | 's' | 'S') => CharMatcher::Short(c as u8),
            't' => CharMatcher::Lit('\t'), 'n' => CharMatcher::Lit('\n'), 'r' => CharMatcher::Lit('\r'),
            other => CharMatcher::Lit(other),
        })
    }
    fn parse_class(&mut self) -> Result<ReAst, ()> {
        let neg = if self.peek() == Some('^') { self.next(); true } else { false };
        let (mut ranges, mut shorts, mut first) = (Vec::new(), Vec::new(), true);
        while let Some(ch) = self.next() {
            if ch == ']' && !first { return Ok(ReAst::Mat(CharMatcher::Class { neg, ranges, shorts })); }
            first = false;
            if ch == '\\' {
                match self.parse_esc()? { CharMatcher::Short(s) => shorts.push(s), CharMatcher::Lit(l) => ranges.push((l, l)), _ => {} }
            } else if self.peek() == Some('-') && self.chars.get(self.pos + 1).is_some_and(|&c| c != ']') {
                self.next();
                let hi = self.next().ok_or(())?;
                ranges.push((ch.min(hi), ch.max(hi)));
            } else { ranges.push((ch, ch)); }
        }
        Err(())
    }
    fn parse_quant(&mut self, mut atom: ReAst) -> Result<ReAst, ()> {
        while let Some(ch) = self.peek() {
            let (min, max) = match ch {
                '*' => { self.next(); (0, None) } '+' => { self.next(); (1, None) } '?' => { self.next(); (0, Some(1)) }
                '{' => match self.try_braced() { Some(b) => b, None => break }, _ => break,
            };
            if self.peek() == Some('?') { self.next(); }
            atom = ReAst::Rep(Box::new(atom), min, max);
        }
        Ok(atom)
    }
    fn try_braced(&mut self) -> Option<(usize, Option<usize>)> {
        let saved = self.pos;
        self.next()?;
        let min = self.read_num()?;
        let max = match self.peek() {
            Some('}') => { self.next(); Some(min) }
            Some(',') => {
                self.next();
                if self.peek() == Some('}') { self.next(); None } else {
                    let hi = self.read_num()?;
                    if self.next() != Some('}') || hi < min { self.pos = saved; return None; }
                    Some(hi)
                }
            }
            _ => { self.pos = saved; return None; }
        };
        if min > MAX_REPEAT_BOUND || max.is_some_and(|m| m > MAX_REPEAT_BOUND) { self.pos = saved; return None; }
        Some((min, max))
    }
    fn read_num(&mut self) -> Option<usize> {
        let s = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) { self.pos += 1; }
        (self.pos > s).then(|| self.chars[s..self.pos].iter().collect::<String>().parse().ok()).flatten()
    }
}

impl BoundedRegex {
    fn compile(pattern: &str, ci: bool) -> Result<Self, ()> {
        let mut p = ReParser { chars: pattern.chars().collect(), pos: 0 };
        let ast = p.parse_alt()?;
        if p.pos < p.chars.len() { return Err(()); }
        let mut states = vec![NfaState::Match];
        let start = compile_nfa(&mut states, &ast, 0)?;
        Ok(Self { states, start, ci })
    }
    fn is_match(&self, text: &str) -> bool { self.find(text).is_some() }
    fn find(&self, text: &str) -> Option<(usize, usize)> {
        let (mut cur_s, mut nxt_s) = (vec![None; self.states.len()], vec![None; self.states.len()]);
        let (mut cur_l, mut nxt_l, mut steps, mut best) = (Vec::new(), Vec::new(), 0usize, None);
        let (mut iter, mut pos, total) = (text.char_indices(), 0usize, text.len());
        loop {
            if best.is_none() { self.add(self.start, pos, pos == 0, pos == total, &mut cur_s, &mut cur_l, &mut steps); }
            if let Some(ms) = cur_s[0] { best = Some((ms, pos)); }
            let Some((ci, ch)) = iter.next() else { break; };
            let npos = ci + ch.len_utf8();
            for &st in &cur_l {
                steps += 1;
                if steps > DEFAULT_REGEX_STEPS { return best; }
                if let Some(org) = cur_s[st] && let NfaState::Char(ref m, tgt) = self.states[st] && m.matches(ch, self.ci) {
                    self.add(tgt, org, false, npos == total, &mut nxt_s, &mut nxt_l, &mut steps);
                }
            }
            cur_s.fill(None);
            cur_l.clear();
            std::mem::swap(&mut cur_s, &mut nxt_s);
            std::mem::swap(&mut cur_l, &mut nxt_l);
            pos = npos;
            if (best.is_some() && cur_l.is_empty()) || steps > DEFAULT_REGEX_STEPS { break; }
        }
        cur_s[0].map(|ms| (ms, total)).or(best)
    }
    #[allow(clippy::too_many_arguments)]
    fn add(&self, state: usize, org: usize, at_start: bool, at_end: bool, starts: &mut [Option<usize>], list: &mut Vec<usize>, steps: &mut usize) {
        let (mut stack, mut top) = ([0usize; 128], 1usize);
        stack[0] = state;
        while top > 0 {
            top -= 1;
            let st = stack[top];
            *steps += 1;
            if *steps > DEFAULT_REGEX_STEPS || starts[st].is_some_and(|ex| ex <= org) { continue; }
            starts[st] = Some(org);
            match self.states[st] {
                NfaState::Split(a, b) if top + 2 <= stack.len() => { stack[top] = b; stack[top + 1] = a; top += 2; }
                NfaState::AnchorStart(t) if at_start && top < stack.len() => { stack[top] = t; top += 1; }
                NfaState::AnchorEnd(t) if at_end && top < stack.len() => { stack[top] = t; top += 1; }
                NfaState::Char(_, _) | NfaState::Match => list.push(st),
                _ => {}
            }
        }
    }
}

fn push_nfa(states: &mut Vec<NfaState>, st: NfaState) -> Result<usize, ()> {
    if states.len() >= MAX_NFA_STATES { return Err(()); }
    states.push(st);
    Ok(states.len() - 1)
}

fn compile_nfa(states: &mut Vec<NfaState>, ast: &ReAst, next: usize) -> Result<usize, ()> {
    match ast {
        ReAst::Empty => Ok(next),
        ReAst::Mat(m) => push_nfa(states, NfaState::Char(m.clone(), next)),
        ReAst::Start => push_nfa(states, NfaState::AnchorStart(next)),
        ReAst::End => push_nfa(states, NfaState::AnchorEnd(next)),
        ReAst::Seq(xs) => xs.iter().rev().try_fold(next, |cur, x| compile_nfa(states, x, cur)),
        ReAst::Alt(bs) => {
            let mut cur = compile_nfa(states, bs.last().unwrap_or(&ReAst::Empty), next)?;
            for b in bs.iter().rev().skip(1) { let s = compile_nfa(states, b, next)?; cur = push_nfa(states, NfaState::Split(s, cur))?; }
            Ok(cur)
        }
        ReAst::Rep(inner, min, max) => {
            let mut tail = next;
            match max {
                None => { let sp = push_nfa(states, NfaState::Split(0, tail))?; let body = compile_nfa(states, inner, sp)?; states[sp] = NfaState::Split(body, tail); tail = sp; }
                Some(hi) => for _ in *min..*hi { let body = compile_nfa(states, inner, tail)?; tail = push_nfa(states, NfaState::Split(body, tail))?; },
            }
            for _ in 0..*min { tail = compile_nfa(states, inner, tail)?; }
            Ok(tail)
        }
    }
}
