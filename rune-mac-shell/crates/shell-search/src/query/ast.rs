//! Abstract Syntax Tree definitions for NanoSearch Everything-style queries.

use crate::query::regex_engine::BoundedRegex;
use crate::service::types::SearchCategory;

/// Parsed boolean query expression tree.
#[derive(Debug, Clone)]
pub enum QueryExpr {
    MatchAll,
    And(Vec<QueryExpr>),
    Or(Vec<QueryExpr>),
    Not(Box<QueryExpr>),
    Atom(QueryAtom),
}

/// File size filter predicate (`size:>50mb`, `size:1mb..10mb`, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SizeFilter {
    Eq(u64),
    Gt(u64),
    Ge(u64),
    Lt(u64),
    Le(u64),
    Range(u64, u64),
}

impl SizeFilter {
    #[inline]
    pub fn matches(self, size: u64) -> bool {
        match self {
            Self::Eq(v) => size == v,
            Self::Gt(v) => size > v,
            Self::Ge(v) => size >= v,
            Self::Lt(v) => size < v,
            Self::Le(v) => size <= v,
            Self::Range(lo, hi) => size >= lo && size <= hi,
        }
    }
}

/// Inclusive UTC epoch-second range for `dm:` date-modified filters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateRange {
    pub min_epoch: Option<i64>,
    pub max_epoch: Option<i64>,
}

impl DateRange {
    #[inline]
    pub fn matches(self, epoch_secs: i64) -> bool {
        if let Some(lo) = self.min_epoch
            && epoch_secs < lo
        {
            return false;
        }
        if let Some(hi) = self.max_epoch
            && epoch_secs > hi
        {
            return false;
        }
        true
    }
}

/// Directory depth filter predicate (`depth:<=2`, `depth:1..3`, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepthFilter {
    Eq(usize),
    Gt(usize),
    Ge(usize),
    Lt(usize),
    Le(usize),
    Range(usize, usize),
}

impl DepthFilter {
    #[inline]
    pub fn matches(self, depth: usize) -> bool {
        match self {
            Self::Eq(v) => depth == v,
            Self::Gt(v) => depth > v,
            Self::Ge(v) => depth >= v,
            Self::Lt(v) => depth < v,
            Self::Le(v) => depth <= v,
            Self::Range(lo, hi) => depth >= lo && depth <= hi,
        }
    }
}

/// Atomic query filter or text term.
#[derive(Debug, Clone)]
pub enum QueryAtom {
    Text {
        raw: String,
        lower: String,
        match_path: bool,
        is_wildcard: bool,
        quoted: bool,
    },
    Ext(Vec<String>),
    Category(SearchCategory),
    FilesOnly,
    FoldersOnly,
    Size(SizeFilter),
    DateModified(DateRange),
    Parent(String),
    Depth(DepthFilter),
    Regex {
        pattern: String,
        compiled: Option<BoundedRegex>,
        match_path: bool,
    },
}

impl QueryExpr {
    /// Returns `true` if evaluating this query requires lazily hydrated file metadata.
    pub fn needs_metadata(&self) -> bool {
        match self {
            Self::MatchAll => false,
            Self::And(xs) | Self::Or(xs) => xs.iter().any(Self::needs_metadata),
            Self::Not(inner) => inner.needs_metadata(),
            Self::Atom(QueryAtom::Size(_) | QueryAtom::DateModified(_)) => true,
            Self::Atom(_) => false,
        }
    }

    /// Returns `true` if any atom inspects full/parent paths.
    pub fn needs_path(&self) -> bool {
        match self {
            Self::MatchAll => false,
            Self::And(xs) | Self::Or(xs) => xs.iter().any(Self::needs_path),
            Self::Not(inner) => inner.needs_path(),
            Self::Atom(QueryAtom::Text { match_path, .. }) => *match_path,
            Self::Atom(QueryAtom::Parent(_)) => true,
            Self::Atom(QueryAtom::Regex { match_path, .. }) => *match_path,
            Self::Atom(_) => false,
        }
    }

    /// Extracts all top-level positive `parent:` constraints for fast integer ancestor pruning.
    pub fn top_level_parents(&self) -> Vec<&str> {
        let mut out = Vec::new();
        match self {
            Self::Atom(QueryAtom::Parent(p)) => out.push(p.as_str()),
            Self::And(xs) => {
                for x in xs {
                    if let Self::Atom(QueryAtom::Parent(p)) = x {
                        out.push(p.as_str());
                    }
                }
            }
            _ => {}
        }
        out
    }
}
