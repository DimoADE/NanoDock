//! Everything-style query DSL parser, Thompson NFA regex engine, pinyin matcher, frecency, and executor.

pub mod ast;
pub mod executor;
pub mod frecency;
pub mod fuzzy;
pub mod matcher;
pub mod parser;
pub mod pinyin;
pub mod regex_engine;

#[cfg(test)]
mod tests;

pub use ast::{DateRange, DepthFilter, QueryAtom, QueryExpr, SizeFilter};
pub use executor::execute_query;
pub use frecency::{FrecencyEntry, FrecencyStore};
pub use fuzzy::{FuzzyMatchResult, ascii_char_mask, fuzzy_match_subsequence};
pub use matcher::{MatchOptions, MatchScratch, NodeMatchOutcome, eval_query_expr, matches_category};
pub use parser::{ParseOptions, parse_query};
pub use pinyin::{
    extract_pinyin_initials_string, extract_pinyin_with_spans, has_cjk_ideograph,
    is_cjk_ideograph, match_pinyin_query,
};
pub use regex_engine::BoundedRegex;
