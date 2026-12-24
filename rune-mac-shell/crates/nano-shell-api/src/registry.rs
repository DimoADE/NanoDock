//! Thread-safe microkernel extension registration and dispatch center ([`FeatureRegistry`]).

use std::fmt;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use nano_config::ShellSettings;
use nano_i18n::UiLocale;
use rune::El;

use crate::command::{
    AppCommand, CommandHandled, DisplayTopology, FeatureError, FeatureId, FeatureInitCtx,
    FeatureRuntimeCtx,
};
use crate::feature::ShellFeature;
use crate::island::{
    IslandCardDescriptor, IslandCardPlugin, IslandCardSnapshot, IslandError, IslandPluginAction,
    IslandRenderCtx,
};
use crate::menubar::{MenuBarClusterProvider, MenuBarPillEntry, MenuBarRenderCtx};
use crate::minimize::{MinimizeArbitrator, MinimizeDecision, MinimizeSource};
use crate::settings::{SettingsContributor, SettingsNavItem, SettingsRenderCtx};
use crate::spotlight::{SpotlightHit, SpotlightProvider, SpotlightQuery};

#[derive(Default)]
struct RegistryInner {
    features: Vec<(FeatureId, Arc<dyn ShellFeature>)>,
    settings: Vec<(FeatureId, Arc<dyn SettingsContributor>)>,
    spotlight: Vec<(FeatureId, Arc<dyn SpotlightProvider>)>,
    menubar: Vec<(FeatureId, Arc<dyn MenuBarClusterProvider>)>,
    minimize: Vec<(FeatureId, Arc<dyn MinimizeArbitrator>)>,
    island: Vec<(FeatureId, Arc<dyn IslandCardPlugin>)>,
}

fn insert_unique<T: ?Sized>(
    entries: &mut Vec<(FeatureId, Arc<T>)>,
    id: FeatureId,
    item: Arc<T>,
) -> Result<(), FeatureError> {
    if entries.iter().any(|(existing, _)| *existing == id) {
        return Err(FeatureError::AlreadyRegistered(id));
    }
    entries.push((id, item));
    Ok(())
}

/// Central Layer 2 microkernel registry coordinating all 6 extension contracts.
///
/// All extension collections deduplicate by [`FeatureId`] while preserving registration order.
/// Read-side dispatch methods snapshot `Arc` handles and release the internal lock before invoking
/// extension callbacks, preventing lock-reentrancy deadlocks.
#[derive(Default)]
pub struct FeatureRegistry {
    inner: RwLock<RegistryInner>,
}

impl FeatureRegistry {
    /// Creates an empty [`FeatureRegistry`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn read_inner(&self) -> RwLockReadGuard<'_, RegistryInner> {
        self.inner.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write_inner(&self) -> RwLockWriteGuard<'_, RegistryInner> {
        self.inner.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// Registers a [`ShellFeature`], deduplicated by `feature.id()` in registration order.
    pub fn register_feature(&self, feature: Arc<dyn ShellFeature>) -> Result<(), FeatureError> {
        let id = feature.id();
        insert_unique(&mut self.write_inner().features, id, feature)
    }

    /// Registers a [`SettingsContributor`], deduplicated by `id` in registration order.
    pub fn register_settings_contributor(
        &self,
        id: FeatureId,
        contributor: Arc<dyn SettingsContributor>,
    ) -> Result<(), FeatureError> {
        insert_unique(&mut self.write_inner().settings, id, contributor)
    }

    /// Registers a [`SpotlightProvider`], deduplicated by `id` in registration order.
    pub fn register_spotlight_provider(
        &self,
        id: FeatureId,
        provider: Arc<dyn SpotlightProvider>,
    ) -> Result<(), FeatureError> {
        insert_unique(&mut self.write_inner().spotlight, id, provider)
    }

    /// Registers a [`MenuBarClusterProvider`], deduplicated by `id` in registration order.
    pub fn register_menubar_provider(
        &self,
        id: FeatureId,
        provider: Arc<dyn MenuBarClusterProvider>,
    ) -> Result<(), FeatureError> {
        insert_unique(&mut self.write_inner().menubar, id, provider)
    }

    /// Registers a [`MinimizeArbitrator`], deduplicated by `id` in registration order.
    pub fn register_minimize_arbitrator(
        &self,
        id: FeatureId,
        arbitrator: Arc<dyn MinimizeArbitrator>,
    ) -> Result<(), FeatureError> {
        insert_unique(&mut self.write_inner().minimize, id, arbitrator)
    }

    /// Registers an [`IslandCardPlugin`], deduplicated by `plugin.descriptor().id`.
    pub fn register_island_plugin(
        &self,
        plugin: Arc<dyn IslandCardPlugin>,
    ) -> Result<(), FeatureError> {
        let id = plugin.descriptor().id;
        insert_unique(&mut self.write_inner().island, id, plugin)
    }

    /// Returns registered [`ShellFeature`] identifiers in registration order.
    #[must_use]
    pub fn feature_ids(&self) -> Vec<FeatureId> {
        self.read_inner()
            .features
            .iter()
            .map(|(id, _)| *id)
            .collect()
    }

    /// Returns the number of registered [`ShellFeature`] instances.
    #[must_use]
    pub fn feature_count(&self) -> usize {
        self.read_inner().features.len()
    }

    /// Initializes all registered [`ShellFeature`]s in registration order.
    ///
    /// If any feature fails to initialize, previously initialized features are shut down in
    /// strict reverse order before returning the error.
    pub fn init_all(&self, ctx: &FeatureInitCtx) -> Result<(), FeatureError> {
        let features = self.snapshot_features();
        let mut initialized: Vec<Arc<dyn ShellFeature>> = Vec::with_capacity(features.len());
        for feature in features {
            if let Err(err) = feature.init(ctx) {
                for started in initialized.into_iter().rev() {
                    started.shutdown();
                }
                return Err(err);
            }
            initialized.push(feature);
        }
        Ok(())
    }

    /// Dispatches `cmd` across registered [`ShellFeature`]s in registration order,
    /// short-circuiting on the first [`CommandHandled::Handled`].
    #[must_use]
    pub fn dispatch_command(&self, cmd: &AppCommand, ctx: &FeatureRuntimeCtx) -> CommandHandled {
        for feature in self.snapshot_features() {
            if feature.handle_command(cmd, ctx).is_handled() {
                return CommandHandled::Handled;
            }
        }
        CommandHandled::Ignored
    }

    /// Broadcasts an immutable [`ShellSettings`] snapshot to all registered [`ShellFeature`]s.
    pub fn broadcast_settings(&self, settings: &Arc<ShellSettings>) {
        for feature in self.snapshot_features() {
            feature.on_settings_changed(settings);
        }
    }

    /// Broadcasts a [`DisplayTopology`] update to all registered [`ShellFeature`]s.
    pub fn broadcast_display_topology(&self, topology: &DisplayTopology) {
        for feature in self.snapshot_features() {
            feature.on_display_topology_changed(topology);
        }
    }

    /// Collects localized navigation items from all registered [`SettingsContributor`]s,
    /// sorted deterministically by `(group.order_key(), order, page_id)`.
    #[must_use]
    pub fn settings_nav_items(&self, locale: UiLocale) -> Vec<SettingsNavItem> {
        let contributors = self.snapshot_settings();
        let mut items = Vec::new();
        for contributor in contributors {
            items.extend(contributor.nav_items(locale));
        }
        items.sort_by(|a, b| {
            (a.group.order_key(), a.order, a.page_id.as_str()).cmp(&(
                b.group.order_key(),
                b.order,
                b.page_id.as_str(),
            ))
        });
        items
    }

    /// Renders the settings page matching `page_id` from the owning [`SettingsContributor`].
    #[must_use]
    pub fn render_settings_page(&self, page_id: &str, ctx: &SettingsRenderCtx) -> Option<El> {
        for contributor in self.snapshot_settings() {
            if contributor.owns_page(page_id) {
                return Some(contributor.render_page(page_id, ctx));
            }
        }
        None
    }

    /// Queries all registered [`SpotlightProvider`]s, aggregating and sorting hits by descending
    /// score while honoring `cancel` for early cancellation.
    #[must_use]
    pub fn query_spotlight(&self, req: &SpotlightQuery, cancel: &AtomicU64) -> Vec<SpotlightHit> {
        if req.is_cancelled(cancel) || req.max_results == 0 {
            return Vec::new();
        }
        let providers = self.snapshot_spotlight();
        let mut hits = Vec::new();
        for provider in providers {
            if req.is_cancelled(cancel) {
                return Vec::new();
            }
            let batch = provider.query(req, cancel);
            if req.is_cancelled(cancel) {
                return Vec::new();
            }
            hits.extend(batch);
        }
        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.title.cmp(&b.title))
                .then_with(|| a.item_id.cmp(&b.item_id))
        });
        hits.truncate(req.max_results);
        hits
    }

    /// Routes activation of `hit` to the [`SpotlightProvider`] matching `hit.provider_id`.
    pub fn activate_spotlight_hit(
        &self,
        hit: &SpotlightHit,
        ctx: &FeatureRuntimeCtx,
    ) -> Result<(), FeatureError> {
        for provider in self.snapshot_spotlight() {
            if provider.provider_id() == hit.provider_id {
                return provider.activate(hit, ctx);
            }
        }
        Err(FeatureError::NotFound(format!(
            "spotlight provider `{}`",
            hit.provider_id
        )))
    }

    /// Renders all visible MenuBar status pills sorted by `(side, priority, slot_id)`.
    #[must_use]
    pub fn render_menubar_pills(&self, ctx: &MenuBarRenderCtx) -> Vec<MenuBarPillEntry> {
        let providers = self.snapshot_menubar();
        let mut pills = Vec::new();
        for provider in providers {
            if let Some(element) = provider.render_pill(ctx) {
                pills.push(MenuBarPillEntry {
                    slot_id: provider.slot_id(),
                    side: provider.side(),
                    priority: provider.priority(),
                    revision: provider.revision(),
                    element,
                });
            }
        }
        pills.sort_by(|a, b| {
            (a.side, a.priority, a.slot_id).cmp(&(b.side, b.priority, b.slot_id))
        });
        pills
    }

    /// Arbitrates a window minimize request across registered [`MinimizeArbitrator`]s,
    /// short-circuiting on the first non-[`MinimizeDecision::PassThrough`] decision.
    #[must_use]
    pub fn arbitrate_minimize(&self, hwnd: isize, source: MinimizeSource) -> MinimizeDecision {
        for arbitrator in self.snapshot_minimize() {
            let decision = arbitrator.claim_minimize(hwnd, source);
            if !decision.is_pass_through() {
                return decision;
            }
        }
        MinimizeDecision::PassThrough
    }

    /// Returns `true` if any registered [`MinimizeArbitrator`] manages `hwnd`.
    #[must_use]
    pub fn is_window_managed(&self, hwnd: isize) -> bool {
        self.snapshot_minimize()
            .into_iter()
            .any(|arbitrator| arbitrator.is_window_managed(hwnd))
    }

    /// Returns descriptors for all registered [`IslandCardPlugin`]s in registration order.
    #[must_use]
    pub fn island_descriptors(&self) -> Vec<IslandCardDescriptor> {
        self.snapshot_island()
            .into_iter()
            .map(|plugin| plugin.descriptor())
            .collect()
    }

    /// Looks up a registered [`IslandCardPlugin`] by [`FeatureId`].
    #[must_use]
    pub fn island_plugin(&self, id: FeatureId) -> Option<Arc<dyn IslandCardPlugin>> {
        self.read_inner()
            .island
            .iter()
            .find(|(existing, _)| *existing == id)
            .map(|(_, plugin)| Arc::clone(plugin))
    }

    /// Collects current snapshots from all registered [`IslandCardPlugin`]s.
    #[must_use]
    pub fn island_snapshots(&self) -> Vec<(FeatureId, IslandCardSnapshot)> {
        let entries: Vec<(FeatureId, Arc<dyn IslandCardPlugin>)> = self
            .read_inner()
            .island
            .iter()
            .map(|(id, plugin)| (*id, Arc::clone(plugin)))
            .collect();
        entries
            .into_iter()
            .map(|(id, plugin)| (id, plugin.snapshot()))
            .collect()
    }

    /// Dispatches an [`IslandPluginAction`] to the target [`IslandCardPlugin`].
    pub fn dispatch_island_action(
        &self,
        id: FeatureId,
        action: &IslandPluginAction,
        ctx: &FeatureRuntimeCtx,
    ) -> Result<(), IslandError> {
        let Some(plugin) = self.island_plugin(id) else {
            return Err(IslandError::NotFound(id));
        };
        plugin.handle_action(action, ctx)
    }

    /// Renders the compact capsule element for the target [`IslandCardPlugin`].
    #[must_use]
    pub fn render_island_compact(&self, id: FeatureId, ctx: &IslandRenderCtx) -> Option<El> {
        self.island_plugin(id)?.render_compact(ctx)
    }

    /// Renders the expanded card element for the target [`IslandCardPlugin`].
    #[must_use]
    pub fn render_island_expanded(&self, id: FeatureId, ctx: &IslandRenderCtx) -> Option<El> {
        self.island_plugin(id)?.render_expanded(ctx)
    }

    /// Shuts down all registered [`ShellFeature`]s in **strict reverse registration order**.
    pub fn shutdown_all(&self) {
        let features = self.snapshot_features();
        for feature in features.into_iter().rev() {
            feature.shutdown();
        }
    }

    fn snapshot_features(&self) -> Vec<Arc<dyn ShellFeature>> {
        self.read_inner()
            .features
            .iter()
            .map(|(_, item)| Arc::clone(item))
            .collect()
    }

    fn snapshot_settings(&self) -> Vec<Arc<dyn SettingsContributor>> {
        self.read_inner()
            .settings
            .iter()
            .map(|(_, item)| Arc::clone(item))
            .collect()
    }

    fn snapshot_spotlight(&self) -> Vec<Arc<dyn SpotlightProvider>> {
        self.read_inner()
            .spotlight
            .iter()
            .map(|(_, item)| Arc::clone(item))
            .collect()
    }

    fn snapshot_menubar(&self) -> Vec<Arc<dyn MenuBarClusterProvider>> {
        self.read_inner()
            .menubar
            .iter()
            .map(|(_, item)| Arc::clone(item))
            .collect()
    }

    fn snapshot_minimize(&self) -> Vec<Arc<dyn MinimizeArbitrator>> {
        self.read_inner()
            .minimize
            .iter()
            .map(|(_, item)| Arc::clone(item))
            .collect()
    }

    fn snapshot_island(&self) -> Vec<Arc<dyn IslandCardPlugin>> {
        self.read_inner()
            .island
            .iter()
            .map(|(_, item)| Arc::clone(item))
            .collect()
    }
}

impl fmt::Debug for FeatureRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let guard = self.read_inner();
        f.debug_struct("FeatureRegistry")
            .field("features", &guard.features.len())
            .field("settings", &guard.settings.len())
            .field("spotlight", &guard.spotlight.len())
            .field("menubar", &guard.menubar.len())
            .field("minimize", &guard.minimize.len())
            .field("island", &guard.island.len())
            .finish()
    }
}
