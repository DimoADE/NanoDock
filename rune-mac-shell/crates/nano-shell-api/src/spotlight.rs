//! Contract #3: [`SpotlightProvider`] search aggregation and activation contract.

use std::sync::atomic::{AtomicU64, Ordering};

use nano_i18n::UiLocale;

use crate::command::{FeatureError, FeatureRuntimeCtx};

/// Search request dispatched to all registered [`SpotlightProvider`] implementations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpotlightQuery {
    pub text: String,
    pub locale: UiLocale,
    pub max_results: usize,
    /// Expected cancellation token generation; if `cancel.load(Ordering::Acquire) != generation`,
    /// the query has been superseded and must stop early.
    pub generation: u64,
}

impl SpotlightQuery {
    /// Creates a new [`SpotlightQuery`].
    #[must_use]
    pub fn new(
        text: impl Into<String>,
        locale: UiLocale,
        max_results: usize,
        generation: u64,
    ) -> Self {
        Self {
            text: text.into(),
            locale,
            max_results,
            generation,
        }
    }

    /// Returns `true` when the external atomic cancellation counter no longer matches
    /// [`Self::generation`].
    #[inline]
    #[must_use]
    pub fn is_cancelled(&self, cancel: &AtomicU64) -> bool {
        cancel.load(Ordering::Acquire) != self.generation
    }
}

/// Semantic category badge for a [`SpotlightHit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpotlightHitKind {
    App,
    File,
    Setting,
    Command,
    Calculator,
    Web,
    Plugin,
}

/// Single ranked search hit returned by a [`SpotlightProvider`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpotlightHit {
    pub provider_id: &'static str,
    pub item_id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub icon_hint: Option<String>,
    pub kind: SpotlightHitKind,
    /// Higher score ranks first during multi-provider aggregation.
    pub score: i64,
    pub payload: String,
}

/// Microkernel contract for pluggable Spotlight search result providers.
pub trait SpotlightProvider: Send + Sync {
    /// Stable provider identifier matching [`SpotlightHit::provider_id`].
    fn provider_id(&self) -> &'static str;

    /// Evaluates `req` and returns ranked hits, periodically polling `cancel` to abort when
    /// [`SpotlightQuery::is_cancelled`] becomes `true`.
    fn query(&self, req: &SpotlightQuery, cancel: &AtomicU64) -> Vec<SpotlightHit>;

    /// Executes the primary activation action for a hit previously returned by this provider.
    fn activate(&self, hit: &SpotlightHit, ctx: &FeatureRuntimeCtx) -> Result<(), FeatureError>;
}
