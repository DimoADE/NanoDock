//! High-level `SearchEngine` service coordinator and public query/status contracts.

pub mod engine;
pub mod tier_a;
pub mod tier_b;
pub mod types;

#[cfg(test)]
mod tests;

pub use engine::SearchEngine;
pub use types::{
    IndexBackendTier, IndexStatusSnapshot, MatchSpan, SearchCategory, SearchEngineConfig,
    SearchHit, SearchQueryRequest, SearchQueryResponse, SearchResponse, SearchSortColumn,
    VolumeStatusEntry,
};
