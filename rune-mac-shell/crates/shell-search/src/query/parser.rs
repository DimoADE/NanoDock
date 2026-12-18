//! Everything-style query DSL tokenizer and recursive-descent parser.
//!
//! Grammar:
//! - `expr := or_group (WHITESPACE or_group)*`  (space = logical AND)
//! - `or_group := unary ('|' unary)*`           (`|` = logical OR, tighter than space)
//! - `unary := '!' unary | '(' expr ')' | atom` (`!` = logical NOT)

use std::time::{SystemTime, UNIX_EPOCH};

use crate::query::ast::{DateRange, DepthFilter, QueryAtom, QueryExpr, SizeFilter};
use crate::query::regex_engine::BoundedRegex;
use crate::service::types::SearchCategory;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    LParen,
    RParen,
    Pipe,
    Bang,
    Word { text: String, quoted: bool },
}

/// Parser options reflecting toggle buttons in the NanoSearch UI.
#[derive(Debug, Clone, Copy, Default)]
pub struct ParseOptions {
    pub match_case: bool,
    pub match_path: bool,
    pub use_regex: bool,
    pub now_epoch_secs: Option<i64>,
}

/// Parses an Everything-style query string into a [`QueryExpr`] AST.
pub fn parse_query(input: &str, opts: ParseOptions) -> QueryExpr {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return QueryExpr::MatchAll;
    }

    if opts.use_regex {
        let compiled = BoundedRegex::compile(trimmed, !opts.match_case).ok();
        return QueryExpr::Atom(QueryAtom::Regex {
            pattern: trimmed.to_string(),
            compiled,
            match_path: opts.match_path,
        });
    }

    let tokens = tokenize(trimmed);
    if tokens.is_empty() {
        return QueryExpr::MatchAll;
    }

    let now = opts.now_epoch_secs.unwrap_or_else(current_epoch_secs);
    let mut p = ExprParser {
        tokens,
        pos: 0,
        opts,
        now,
    };
    p.parse_and()
}

fn tokenize(input: &str) -> Vec<Token> {
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    let mut out = Vec::new();

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        match ch {
            '(' => {
                out.push(Token::LParen);
                i += 1;
            }
            ')' => {
                out.push(Token::RParen);
                i += 1;
            }
            '|' => {
                out.push(Token::Pipe);
                i += 1;
            }
            '!' => {
                out.push(Token::Bang);
                i += 1;
            }
            '"' => {
                i += 1;
                let mut text = String::new();
                while i < chars.len() && chars[i] != '"' {
                    text.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() && chars[i] == '"' {
                    i += 1;
                }
                if !text.is_empty() {
                    out.push(Token::Word { text, quoted: true });
                }
            }
            _ => {
                let mut text = String::new();
                let mut had_quote = false;
                while i < chars.len() {
                    let c = chars[i];
                    if c.is_whitespace() || matches!(c, '(' | ')' | '|') {
                        break;
                    }
                    if c == '"' {
                        had_quote = true;
                        i += 1;
                        while i < chars.len() && chars[i] != '"' {
                            text.push(chars[i]);
                            i += 1;
                        }
                        if i < chars.len() && chars[i] == '"' {
                            i += 1;
                        }
                        continue;
                    }
                    text.push(c);
                    i += 1;
                }
                if !text.is_empty() {
                    out.push(Token::Word {
                        text,
                        quoted: had_quote,
                    });
                }
            }
        }
    }
    out
}

struct ExprParser {
    tokens: Vec<Token>,
    pos: usize,
    opts: ParseOptions,
    now: i64,
}

impl ExprParser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        if self.pos < self.tokens.len() {
            let tok = self.tokens[self.pos].clone();
            self.pos += 1;
            Some(tok)
        } else {
            None
        }
    }

    fn parse_and(&mut self) -> QueryExpr {
        let mut items = Vec::new();
        while let Some(tok) = self.peek() {
            if matches!(tok, Token::RParen) {
                break;
            }
            if matches!(tok, Token::Pipe) {
                self.next();
                continue;
            }
            let item = self.parse_or();
            if !matches!(item, QueryExpr::MatchAll) {
                items.push(item);
            }
        }
        match items.len() {
            0 => QueryExpr::MatchAll,
            1 => items.pop().unwrap_or(QueryExpr::MatchAll),
            _ => QueryExpr::And(items),
        }
    }

    fn parse_or(&mut self) -> QueryExpr {
        let mut branches = vec![self.parse_unary()];
        while matches!(self.peek(), Some(Token::Pipe)) {
            self.next();
            if self.peek().is_none() || matches!(self.peek(), Some(Token::RParen)) {
                break;
            }
            branches.push(self.parse_unary());
        }
        if branches.len() == 1 {
            branches.pop().unwrap_or(QueryExpr::MatchAll)
        } else {
            QueryExpr::Or(branches)
        }
    }

    fn parse_unary(&mut self) -> QueryExpr {
        match self.next() {
            Some(Token::Bang) => {
                let inner = self.parse_unary();
                if matches!(inner, QueryExpr::MatchAll) {
                    QueryExpr::MatchAll
                } else {
                    QueryExpr::Not(Box::new(inner))
                }
            }
            Some(Token::LParen) => {
                let inner = self.parse_and();
                if matches!(self.peek(), Some(Token::RParen)) {
                    self.next();
                }
                inner
            }
            Some(Token::Word { text, quoted }) => self.parse_word(&text, quoted),
            _ => QueryExpr::MatchAll,
        }
    }

    fn parse_word(&self, text: &str, quoted: bool) -> QueryExpr {
        if !quoted
            && let Some(expr) = self.try_parse_prefixed(text)
        {
            return expr;
        }
        // Also support quoted arguments after a prefix, e.g. `parent:"C:\Program Files"`.
        if let Some((prefix, val)) = text.split_once(':')
            && is_known_prefix(prefix)
            && let Some(expr) = self.parse_prefix_value(prefix, val)
        {
            return expr;
        }

        let norm_raw = if text.contains('/') && !quoted {
            text.replace('/', "\\")
        } else {
            text.to_string()
        };
        let lower = norm_raw.to_lowercase();
        let match_path = self.opts.match_path || norm_raw.contains('\\');
        let is_wildcard = !quoted && (norm_raw.contains('*') || norm_raw.contains('?'));
        QueryExpr::Atom(QueryAtom::Text {
            raw: norm_raw,
            lower,
            match_path,
            is_wildcard,
            quoted,
        })
    }

    fn try_parse_prefixed(&self, text: &str) -> Option<QueryExpr> {
        let (prefix, value) = text.split_once(':')?;
        self.parse_prefix_value(prefix, value)
    }

    fn parse_prefix_value(&self, prefix: &str, value: &str) -> Option<QueryExpr> {
        let p = prefix.to_ascii_lowercase();
        match p.as_str() {
            "file" | "files" => Some(with_optional_text(QueryAtom::FilesOnly, value, self.opts)),
            "folder" | "folders" | "dir" => {
                Some(with_optional_text(QueryAtom::FoldersOnly, value, self.opts))
            }
            "doc" => Some(with_optional_text(
                QueryAtom::Category(SearchCategory::Document),
                value,
                self.opts,
            )),
            "pic" | "img" => Some(with_optional_text(
                QueryAtom::Category(SearchCategory::Picture),
                value,
                self.opts,
            )),
            "video" => Some(with_optional_text(
                QueryAtom::Category(SearchCategory::Video),
                value,
                self.opts,
            )),
            "audio" => Some(with_optional_text(
                QueryAtom::Category(SearchCategory::Audio),
                value,
                self.opts,
            )),
            "zip" | "archive" => Some(with_optional_text(
                QueryAtom::Category(SearchCategory::Archive),
                value,
                self.opts,
            )),
            "exe" | "app" => Some(with_optional_text(
                QueryAtom::Category(SearchCategory::Application),
                value,
                self.opts,
            )),
            "ext" => {
                let exts: Vec<String> = value
                    .split([';', ','])
                    .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect();
                if exts.is_empty() {
                    Some(QueryExpr::MatchAll)
                } else {
                    Some(QueryExpr::Atom(QueryAtom::Ext(exts)))
                }
            }
            "path" => {
                if value.is_empty() {
                    return Some(QueryExpr::MatchAll);
                }
                let raw = value.replace('/', "\\");
                let lower = raw.to_lowercase();
                let is_wildcard = raw.contains('*') || raw.contains('?');
                Some(QueryExpr::Atom(QueryAtom::Text {
                    raw,
                    lower,
                    match_path: true,
                    is_wildcard,
                    quoted: false,
                }))
            }
            "parent" => {
                let cleaned = value.trim().trim_matches('"').replace('/', "\\");
                if cleaned.is_empty() {
                    Some(QueryExpr::MatchAll)
                } else {
                    Some(QueryExpr::Atom(QueryAtom::Parent(cleaned)))
                }
            }
            "size" => parse_size_filter(value).map(|f| QueryExpr::Atom(QueryAtom::Size(f))),
            "dm" | "datemodified" => {
                parse_date_range(value, self.now).map(|r| QueryExpr::Atom(QueryAtom::DateModified(r)))
            }
            "depth" => parse_depth_filter(value).map(|f| QueryExpr::Atom(QueryAtom::Depth(f))),
            "regex" => {
                if value.is_empty() {
                    return Some(QueryExpr::MatchAll);
                }
                let compiled = BoundedRegex::compile(value, !self.opts.match_case).ok();
                Some(QueryExpr::Atom(QueryAtom::Regex {
                    pattern: value.to_string(),
                    compiled,
                    match_path: self.opts.match_path,
                }))
            }
            _ => None,
        }
    }
}

fn is_known_prefix(prefix: &str) -> bool {
    matches!(
        prefix.to_ascii_lowercase().as_str(),
        "file"
            | "files"
            | "folder"
            | "folders"
            | "dir"
            | "doc"
            | "pic"
            | "img"
            | "video"
            | "audio"
            | "zip"
            | "archive"
            | "exe"
            | "app"
            | "ext"
            | "path"
            | "parent"
            | "size"
            | "dm"
            | "datemodified"
            | "depth"
            | "regex"
    )
}

fn with_optional_text(atom: QueryAtom, trailing: &str, opts: ParseOptions) -> QueryExpr {
    if trailing.is_empty() {
        return QueryExpr::Atom(atom);
    }
    let raw = trailing.replace('/', "\\");
    let lower = raw.to_lowercase();
    let is_wildcard = raw.contains('*') || raw.contains('?');
    let text_atom = QueryAtom::Text {
        match_path: opts.match_path || raw.contains('\\'),
        raw,
        lower,
        is_wildcard,
        quoted: false,
    };
    QueryExpr::And(vec![QueryExpr::Atom(atom), QueryExpr::Atom(text_atom)])
}

pub(crate) fn parse_size_filter(raw: &str) -> Option<SizeFilter> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    if let Some((a, b)) = s.split_once("..") {
        let lo = parse_size_bytes(a)?;
        let hi = parse_size_bytes(b)?;
        return Some(SizeFilter::Range(lo.min(hi), lo.max(hi)));
    }
    if let Some(rest) = s.strip_prefix(">=") {
        return Some(SizeFilter::Ge(parse_size_bytes(rest)?));
    }
    if let Some(rest) = s.strip_prefix("<=") {
        return Some(SizeFilter::Le(parse_size_bytes(rest)?));
    }
    if let Some(rest) = s.strip_prefix('>') {
        return Some(SizeFilter::Gt(parse_size_bytes(rest)?));
    }
    if let Some(rest) = s.strip_prefix('<') {
        return Some(SizeFilter::Lt(parse_size_bytes(rest)?));
    }
    let rest = s.strip_prefix('=').unwrap_or(&s);
    Some(SizeFilter::Eq(parse_size_bytes(rest)?))
}

fn parse_size_bytes(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let split = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len());
    let num: f64 = s[..split].parse().ok()?;
    let unit = s[split..].trim();
    let mult: f64 = match unit {
        "" | "b" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((num * mult).max(0.0) as u64)
}

pub(crate) fn parse_depth_filter(raw: &str) -> Option<DepthFilter> {
    let s = raw.trim();
    if let Some((a, b)) = s.split_once("..") {
        let lo: usize = a.trim().parse().ok()?;
        let hi: usize = b.trim().parse().ok()?;
        return Some(DepthFilter::Range(lo.min(hi), lo.max(hi)));
    }
    if let Some(rest) = s.strip_prefix(">=") {
        return Some(DepthFilter::Ge(rest.trim().parse().ok()?));
    }
    if let Some(rest) = s.strip_prefix("<=") {
        return Some(DepthFilter::Le(rest.trim().parse().ok()?));
    }
    if let Some(rest) = s.strip_prefix('>') {
        return Some(DepthFilter::Gt(rest.trim().parse().ok()?));
    }
    if let Some(rest) = s.strip_prefix('<') {
        return Some(DepthFilter::Lt(rest.trim().parse().ok()?));
    }
    let rest = s.strip_prefix('=').unwrap_or(s);
    Some(DepthFilter::Eq(rest.trim().parse().ok()?))
}

pub(crate) fn parse_date_range(raw: &str, now: i64) -> Option<DateRange> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    const DAY: i64 = 86_400;
    let today_start = now - now.rem_euclid(DAY);
    match s.as_str() {
        "today" => {
            return Some(DateRange {
                min_epoch: Some(today_start),
                max_epoch: Some(today_start + DAY - 1),
            });
        }
        "yesterday" => {
            return Some(DateRange {
                min_epoch: Some(today_start - DAY),
                max_epoch: Some(today_start - 1),
            });
        }
        "thisweek" => {
            return Some(DateRange {
                min_epoch: Some(today_start - 6 * DAY),
                max_epoch: Some(now + DAY),
            });
        }
        "thismonth" => {
            return Some(DateRange {
                min_epoch: Some(today_start - 30 * DAY),
                max_epoch: Some(now + DAY),
            });
        }
        "thisyear" => {
            return Some(DateRange {
                min_epoch: Some(today_start - 365 * DAY),
                max_epoch: Some(now + DAY),
            });
        }
        _ => {}
    }

    if let Some(rest) = s.strip_prefix("last") {
        if let Some(days_s) = rest.strip_suffix('d')
            && let Ok(days) = days_s.parse::<i64>()
        {
            return Some(DateRange {
                min_epoch: Some(now - days.max(0) * DAY),
                max_epoch: Some(now + DAY),
            });
        }
        if let Some(hrs_s) = rest.strip_suffix('h')
            && let Ok(hrs) = hrs_s.parse::<i64>()
        {
            return Some(DateRange {
                min_epoch: Some(now - hrs.max(0) * 3600),
                max_epoch: Some(now + 3600),
            });
        }
    }

    if let Some((a, b)) = s.split_once("..") {
        let (lo, _) = parse_iso_date_bounds(a)?;
        let (_, hi) = parse_iso_date_bounds(b)?;
        return Some(DateRange {
            min_epoch: Some(lo),
            max_epoch: Some(hi),
        });
    }
    if let Some(rest) = s.strip_prefix(">=") {
        let (lo, _) = parse_iso_date_bounds(rest)?;
        return Some(DateRange {
            min_epoch: Some(lo),
            max_epoch: None,
        });
    }
    if let Some(rest) = s.strip_prefix('>') {
        let (_, hi) = parse_iso_date_bounds(rest)?;
        return Some(DateRange {
            min_epoch: Some(hi + 1),
            max_epoch: None,
        });
    }
    if let Some(rest) = s.strip_prefix("<=") {
        let (_, hi) = parse_iso_date_bounds(rest)?;
        return Some(DateRange {
            min_epoch: None,
            max_epoch: Some(hi),
        });
    }
    if let Some(rest) = s.strip_prefix('<') {
        let (lo, _) = parse_iso_date_bounds(rest)?;
        return Some(DateRange {
            min_epoch: None,
            max_epoch: Some(lo - 1),
        });
    }

    let (lo, hi) = parse_iso_date_bounds(&s)?;
    Some(DateRange {
        min_epoch: Some(lo),
        max_epoch: Some(hi),
    })
}

fn parse_iso_date_bounds(raw: &str) -> Option<(i64, i64)> {
    let parts: Vec<&str> = raw.trim().split('-').collect();
    match parts.as_slice() {
        [y] => {
            let year: i32 = y.parse().ok()?;
            let lo = civil_to_epoch_secs(year, 1, 1)?;
            let hi = civil_to_epoch_secs(year + 1, 1, 1)? - 1;
            Some((lo, hi))
        }
        [y, m] => {
            let year: i32 = y.parse().ok()?;
            let month: u32 = m.parse().ok()?;
            if !(1..=12).contains(&month) {
                return None;
            }
            let lo = civil_to_epoch_secs(year, month, 1)?;
            let (ny, nm) = if month == 12 {
                (year + 1, 1)
            } else {
                (year, month + 1)
            };
            let hi = civil_to_epoch_secs(ny, nm, 1)? - 1;
            Some((lo, hi))
        }
        [y, m, d] => {
            let year: i32 = y.parse().ok()?;
            let month: u32 = m.parse().ok()?;
            let day: u32 = d.parse().ok()?;
            let lo = civil_to_epoch_secs(year, month, day)?;
            Some((lo, lo + 86_399))
        }
        _ => None,
    }
}

/// Howard Hinnant's civil-from-days inverse algorithm converting UTC `YYYY-MM-DD` to Unix epoch seconds.
fn civil_to_epoch_secs(year: i32, month: u32, day: u32) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe as i64 - 719_468;
    Some(days * 86_400)
}

fn current_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
