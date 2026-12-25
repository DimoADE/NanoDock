//! Data-driven [`IslandPluginRegistry`] and revision-diff [`IslandSnapshotCache`].
//!
//! Replaces hardcoded 14-variant island enums and full-clone polling with an open-closed plugin
//! registry (`Vec<Arc<dyn IslandCardPlugin>>` + O(1) key/ID lookup) and a per-plugin `revision`
//! diff cache that performs **zero deep copies** when all plugins remain idle.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use nano_config::NanoIslandPreferences;
use nano_shell_api::{
    FeatureError, FeatureId, FeatureRuntimeCtx, IslandCardDescriptor, IslandCardPlugin,
    IslandCardPriority, IslandCardSnapshot, IslandError, IslandPluginAction,
};
use serde::{Deserialize, Serialize};
use shell_island_core::IslandHubSnapshot;

/// Sentinel [`FeatureId`] reported in [`IslandError::NotFound`] when routing by an unknown
/// dynamic string key.
pub const UNKNOWN_ISLAND_PLUGIN_ID: FeatureId = FeatureId::new("island.plugin.unknown");

/// Data-driven gallery item derived from a registered [`IslandCardPlugin`] and preferences.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GalleryPluginEntry {
    pub id: String,
    pub plugin_key: String,
    pub display_name: String,
    pub enabled: bool,
    pub default_priority: u8,
    pub supports_detach: bool,
    pub supports_live_activity: bool,
    pub revision: u64,
}

impl GalleryPluginEntry {
    /// Converts [`IslandCardPriority`] to a stable numeric rank (`0..=3`) for serialization.
    #[inline]
    #[must_use]
    pub const fn priority_rank(priority: IslandCardPriority) -> u8 {
        match priority {
            IslandCardPriority::Low => 0,
            IslandCardPriority::Normal => 1,
            IslandCardPriority::High => 2,
            IslandCardPriority::Urgent => 3,
        }
    }
}

#[derive(Default)]
struct RegistryInner {
    plugins: Vec<Arc<dyn IslandCardPlugin>>,
    by_key: HashMap<&'static str, usize>,
    by_id: HashMap<FeatureId, usize>,
}

impl RegistryInner {
    fn rebuild_indices(&mut self) {
        self.by_key.clear();
        self.by_id.clear();
        for (idx, plugin) in self.plugins.iter().enumerate() {
            let desc = plugin.descriptor();
            self.by_key.insert(desc.plugin_key, idx);
            self.by_id.insert(desc.id, idx);
        }
    }
}

/// Thread-safe, open-closed registry of [`IslandCardPlugin`] implementations.
///
/// Registering a new plugin via [`Self::register`] immediately integrates it into carousel
/// scheduling, gallery discovery, snapshot caching, and dynamic action routing without touching
/// any central enum or `match`.
#[derive(Default)]
pub struct IslandPluginRegistry {
    inner: RwLock<RegistryInner>,
}

impl IslandPluginRegistry {
    /// Creates an empty [`IslandPluginRegistry`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a new [`IslandCardPlugin`], rejecting empty or duplicate `plugin_key` / `id`.
    pub fn register(&self, plugin: Arc<dyn IslandCardPlugin>) -> Result<(), FeatureError> {
        let desc = plugin.descriptor();
        if desc.plugin_key.trim().is_empty() {
            return Err(FeatureError::InvalidArgument(
                "island plugin_key must not be empty".to_owned(),
            ));
        }
        let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        if inner.by_key.contains_key(desc.plugin_key) || inner.by_id.contains_key(&desc.id) {
            return Err(FeatureError::AlreadyRegistered(desc.id));
        }
        let idx = inner.plugins.len();
        inner.plugins.push(plugin);
        inner.by_key.insert(desc.plugin_key, idx);
        inner.by_id.insert(desc.id, idx);
        Ok(())
    }

    /// Unregisters a plugin by its `plugin_key`, returning it when present.
    pub fn unregister(&self, plugin_key: &str) -> Option<Arc<dyn IslandCardPlugin>> {
        let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        let idx = inner.by_key.get(plugin_key).copied()?;
        let removed = inner.plugins.remove(idx);
        inner.rebuild_indices();
        Some(removed)
    }

    /// Returns the number of registered plugins.
    #[must_use]
    pub fn len(&self) -> usize {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .plugins
            .len()
    }

    /// Returns `true` when no plugins are registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Looks up a registered plugin by its `plugin_key`.
    #[must_use]
    pub fn get_by_key(&self, plugin_key: &str) -> Option<Arc<dyn IslandCardPlugin>> {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        let idx = inner.by_key.get(plugin_key).copied()?;
        inner.plugins.get(idx).cloned()
    }

    /// Looks up a registered plugin by its [`FeatureId`].
    #[must_use]
    pub fn get_by_id(&self, id: FeatureId) -> Option<Arc<dyn IslandCardPlugin>> {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        let idx = inner.by_id.get(&id).copied()?;
        inner.plugins.get(idx).cloned()
    }

    /// Returns all registered plugins in registration order.
    #[must_use]
    pub fn list_plugins(&self) -> Vec<Arc<dyn IslandCardPlugin>> {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .plugins
            .clone()
    }

    /// Returns metadata descriptors for all registered plugins in registration order.
    #[must_use]
    pub fn list_descriptors(&self) -> Vec<IslandCardDescriptor> {
        self.inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .plugins
            .iter()
            .map(|p| p.descriptor())
            .collect()
    }

    /// Returns plugins enabled by `prefs.is_card_enabled(plugin_key)` ordered for the island
    /// carousel: higher [`IslandCardPriority`] first, breaking ties by `prefs.page_order` and
    /// finally registration order.
    #[must_use]
    pub fn visible_in_carousel(
        &self,
        prefs: &NanoIslandPreferences,
    ) -> Vec<Arc<dyn IslandCardPlugin>> {
        type RankedPlugin = (
            Reverse<IslandCardPriority>,
            usize,
            usize,
            Arc<dyn IslandCardPlugin>,
        );
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        let mut ranked: Vec<RankedPlugin> = inner
            .plugins
            .iter()
            .enumerate()
            .filter_map(|(reg_idx, plugin)| {
                let desc = plugin.descriptor();
                if !prefs.is_card_enabled(desc.plugin_key) {
                    return None;
                }
                let order_idx = page_order_position(&prefs.page_order, desc.plugin_key);
                Some((
                    Reverse(desc.default_priority),
                    order_idx,
                    reg_idx,
                    Arc::clone(plugin),
                ))
            })
            .collect();
        ranked.sort_by_key(|(prio, order_idx, reg_idx, _)| (*prio, *order_idx, *reg_idx));
        ranked.into_iter().map(|(_, _, _, plugin)| plugin).collect()
    }

    /// Builds the data-driven gallery entry list reflecting each plugin's descriptor, current
    /// enabled toggle from `prefs`, and live `revision`.
    #[must_use]
    pub fn gallery_entries(&self, prefs: &NanoIslandPreferences) -> Vec<GalleryPluginEntry> {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        inner
            .plugins
            .iter()
            .map(|plugin| {
                let desc = plugin.descriptor();
                GalleryPluginEntry {
                    id: desc.id.as_str().to_owned(),
                    plugin_key: desc.plugin_key.to_owned(),
                    display_name: desc.display_name,
                    enabled: prefs.is_card_enabled(desc.plugin_key),
                    default_priority: GalleryPluginEntry::priority_rank(desc.default_priority),
                    supports_detach: desc.supports_detach,
                    supports_live_activity: desc.supports_live_activity,
                    revision: plugin.revision(),
                }
            })
            .collect()
    }

    /// Dynamically routes an [`IslandPluginAction`] to the plugin matching `plugin_key`.
    pub fn route_action(
        &self,
        plugin_key: &str,
        action: &IslandPluginAction,
        ctx: &FeatureRuntimeCtx,
    ) -> Result<(), IslandError> {
        let plugin = self
            .get_by_key(plugin_key)
            .ok_or(IslandError::NotFound(UNKNOWN_ISLAND_PLUGIN_ID))?;
        plugin.handle_action(action, ctx)
    }

    /// Dynamically routes an [`IslandPluginAction`] to the plugin matching `id`.
    pub fn route_action_by_id(
        &self,
        id: FeatureId,
        action: &IslandPluginAction,
        ctx: &FeatureRuntimeCtx,
    ) -> Result<(), IslandError> {
        let plugin = self.get_by_id(id).ok_or(IslandError::NotFound(id))?;
        plugin.handle_action(action, ctx)
    }
}

fn page_order_position(page_order: &[String], plugin_key: &str) -> usize {
    let wrapped = format!("__{plugin_key}__");
    page_order
        .iter()
        .position(|entry| {
            let trimmed = entry.trim();
            trimmed.eq_ignore_ascii_case(plugin_key) || trimmed.eq_ignore_ascii_case(&wrapped)
        })
        .unwrap_or(usize::MAX)
}

/// Outcome returned by [`IslandSnapshotCache::poll_if_changed`].
#[derive(Clone, Debug)]
pub struct IslandPollSnapshot {
    /// Monotonic aggregated hub revision incremented only when at least one plugin changed.
    pub hub_revision: u64,
    /// `true` when at least one plugin revision changed or the plugin set changed.
    pub changed: bool,
    /// Plugin keys whose snapshots were refreshed during this poll.
    pub updated_plugins: Vec<String>,
    /// Shared immutable hub snapshot (`Arc::ptr_eq` stays `true` across idle polls).
    pub hub: Arc<IslandHubSnapshot>,
}

struct SnapshotCacheInner {
    cards: HashMap<String, (u64, Arc<IslandCardSnapshot>)>,
    hub_snapshot: Arc<IslandHubSnapshot>,
    hub_revision: u64,
    initialized: bool,
}

impl Default for SnapshotCacheInner {
    fn default() -> Self {
        Self {
            cards: HashMap::new(),
            hub_snapshot: Arc::new(IslandHubSnapshot::default()),
            hub_revision: 0,
            initialized: false,
        }
    }
}

/// Per-plugin revision diff cache holding `Arc<IslandCardSnapshot>` entries and a shared
/// `Arc<IslandHubSnapshot>`.
///
/// When every registered plugin reports the same `revision()` as cached, [`Self::poll_if_changed`]
/// returns an `Arc::clone` of the existing [`IslandHubSnapshot`] with **zero** `snapshot()` calls
/// and **zero** deep copies.
#[derive(Default)]
pub struct IslandSnapshotCache {
    inner: Mutex<SnapshotCacheInner>,
}

impl IslandSnapshotCache {
    /// Creates an empty [`IslandSnapshotCache`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Polls `registry` by comparing each plugin's `revision()` against cached revisions.
    ///
    /// - If no plugin changed and the cache is already initialized, returns the cached
    ///   `Arc<IslandHubSnapshot>` directly (`changed = false`) without calling `plugin.snapshot()`
    ///   or `rebuild_hub`.
    /// - Otherwise, refreshes only dirty plugins' snapshots, keeps unchanged plugins' cached
    ///   `Arc<IslandCardSnapshot>` pointers intact, invokes `rebuild_hub`, increments
    ///   `hub_revision`, and returns the newly shared `Arc<IslandHubSnapshot>`.
    pub fn poll_if_changed<F>(
        &self,
        registry: &IslandPluginRegistry,
        rebuild_hub: F,
    ) -> IslandPollSnapshot
    where
        F: FnOnce(&HashMap<String, Arc<IslandCardSnapshot>>, &IslandHubSnapshot) -> IslandHubSnapshot,
    {
        let plugins = registry.list_plugins();
        let mut active_keys = HashSet::with_capacity(plugins.len());
        let mut observed: Vec<(&'static str, u64, Arc<dyn IslandCardPlugin>)> =
            Vec::with_capacity(plugins.len());
        for plugin in plugins {
            let key = plugin.descriptor().plugin_key;
            let rev = plugin.revision();
            active_keys.insert(key);
            observed.push((key, rev, plugin));
        }

        let (dirty, removed_any, prev_hub) = {
            let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            let before_len = inner.cards.len();
            inner
                .cards
                .retain(|key, _| active_keys.contains(key.as_str()));
            let removed_any = inner.cards.len() != before_len;

            let mut dirty = Vec::new();
            for (key, rev, plugin) in observed {
                let unchanged = inner
                    .cards
                    .get(key)
                    .is_some_and(|(cached_rev, _)| *cached_rev == rev);
                if !unchanged {
                    dirty.push((key, rev, plugin));
                }
            }

            if inner.initialized && !removed_any && dirty.is_empty() {
                return IslandPollSnapshot {
                    hub_revision: inner.hub_revision,
                    changed: false,
                    updated_plugins: Vec::new(),
                    hub: Arc::clone(&inner.hub_snapshot),
                };
            }

            (dirty, removed_any, Arc::clone(&inner.hub_snapshot))
        };

        let mut updated_plugins = Vec::with_capacity(dirty.len());
        let mut fresh_cards = Vec::with_capacity(dirty.len());
        for (key, rev, plugin) in dirty {
            let snap = Arc::new(plugin.snapshot());
            updated_plugins.push(key.to_owned());
            fresh_cards.push((key.to_owned(), rev, snap));
        }

        let card_views = {
            let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            for (key, rev, snap) in fresh_cards {
                inner.cards.insert(key, (rev, snap));
            }
            inner
                .cards
                .iter()
                .map(|(k, (_, snap))| (k.clone(), Arc::clone(snap)))
                .collect::<HashMap<String, Arc<IslandCardSnapshot>>>()
        };

        let _ = removed_any;
        let rebuilt = Arc::new(rebuild_hub(&card_views, &prev_hub));

        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.hub_snapshot = Arc::clone(&rebuilt);
        inner.hub_revision = inner.hub_revision.wrapping_add(1).max(1);
        inner.initialized = true;
        IslandPollSnapshot {
            hub_revision: inner.hub_revision,
            changed: true,
            updated_plugins,
            hub: rebuilt,
        }
    }

    /// Returns the cached [`IslandCardSnapshot`] `Arc` for `plugin_key`, if present.
    #[must_use]
    pub fn card_snapshot(&self, plugin_key: &str) -> Option<Arc<IslandCardSnapshot>> {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .cards
            .get(plugin_key)
            .map(|(_, snap)| Arc::clone(snap))
    }

    /// Returns the current `(hub_revision, Arc<IslandHubSnapshot>)`.
    #[must_use]
    pub fn hub_snapshot(&self) -> (u64, Arc<IslandHubSnapshot>) {
        let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        (inner.hub_revision, Arc::clone(&inner.hub_snapshot))
    }

    /// Returns the current aggregated hub revision.
    #[must_use]
    pub fn hub_revision(&self) -> u64 {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .hub_revision
    }

    /// Marks the cache uninitialized so the next [`Self::poll_if_changed`] rebuilds the hub
    /// snapshot even if individual plugin revisions have not changed.
    pub fn invalidate(&self) {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .initialized = false;
    }
}
