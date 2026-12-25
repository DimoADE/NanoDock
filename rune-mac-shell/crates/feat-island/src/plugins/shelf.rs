//! [`IslandCardPlugin`] adapter for [`shell_island_shelf::ShelfService`].

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use nano_shell_api::{
    FeatureId, FeatureRuntimeCtx, IslandCardDescriptor, IslandCardPlugin, IslandCardPriority,
    IslandCardSnapshot, IslandError, IslandPluginAction, IslandRenderCtx,
};
use rune::El;
use shell_island_core::{IslandAction, IslandServiceProvider, ShelfAction, ShelfClipSnapshot};
use shell_island_shelf::ShelfService;

use crate::plugins::common::{
    bump_revision, decode_json_action, load_revision, new_revision_counter, render_compact_capsule,
    render_expanded_card,
};

/// Stable [`FeatureId`] for the built-in File Shelf & Clipboard island plugin.
pub const SHELF_PLUGIN_ID: FeatureId = FeatureId::new("island.plugin.shelf");
/// Canonical plugin key matching `NanoIslandPreferences::card_enabled`.
pub const SHELF_PLUGIN_KEY: &str = "shelf";

/// Adapts [`ShelfService`] to [`IslandCardPlugin`] with monotonic `AtomicU64` revision tracking.
pub struct ShelfPlugin {
    service: Arc<ShelfService>,
    revision: Arc<AtomicU64>,
}

impl ShelfPlugin {
    /// Wraps `service` and binds its `on_change` hook to increment [`Self::revision`].
    #[must_use]
    pub fn new(service: Arc<ShelfService>) -> Self {
        let revision = new_revision_counter();
        let rev_hook = Arc::clone(&revision);
        service.set_on_change(move || {
            bump_revision(&rev_hook);
        });
        Self { service, revision }
    }

    /// Wraps `service` without overwriting an existing external `on_change` callback.
    #[must_use]
    pub fn without_change_hook(service: Arc<ShelfService>) -> Self {
        Self {
            service,
            revision: new_revision_counter(),
        }
    }

    /// Returns the underlying [`ShelfService`].
    #[inline]
    #[must_use]
    pub fn service(&self) -> &Arc<ShelfService> {
        &self.service
    }

    /// Manually bumps the plugin revision.
    #[inline]
    pub fn notify_changed(&self) -> u64 {
        bump_revision(&self.revision)
    }

    /// Captures the full typed domain snapshot for hub aggregation.
    #[must_use]
    pub fn domain_snapshot(&self) -> ShelfClipSnapshot {
        self.service.snapshot()
    }
}

fn decode_shelf_action(action: &IslandPluginAction) -> Result<ShelfAction, IslandError> {
    match action.verb.trim() {
        "json" => decode_json_action("shelf", &action.payload),
        "add_file" => Ok(ShelfAction::AddFiles(vec![action.payload.clone()])),
        "remove_file" => Ok(ShelfAction::RemoveFile(action.payload.clone())),
        "clear_files" => Ok(ShelfAction::ClearFiles),
        "copy_clip_item" => Ok(ShelfAction::CopyClipItem(action.payload.clone())),
        "toggle_pin_clip_item" => Ok(ShelfAction::TogglePinClipItem(action.payload.clone())),
        "delete_clip_item" => Ok(ShelfAction::DeleteClipItem(action.payload.clone())),
        "clear_unpinned_clips" => Ok(ShelfAction::ClearUnpinnedClips),
        other => Err(IslandError::InvalidAction(format!(
            "unsupported shelf plugin action `{other}`"
        ))),
    }
}

impl IslandCardPlugin for ShelfPlugin {
    fn descriptor(&self) -> IslandCardDescriptor {
        IslandCardDescriptor {
            id: SHELF_PLUGIN_ID,
            plugin_key: SHELF_PLUGIN_KEY,
            display_name: "File Shelf & Clipboard".to_owned(),
            default_priority: IslandCardPriority::Normal,
            supports_detach: true,
            supports_live_activity: false,
        }
    }

    fn revision(&self) -> u64 {
        load_revision(&self.revision)
    }

    fn snapshot(&self) -> IslandCardSnapshot {
        let dom = self.service.snapshot();
        let file_count = dom.files.len() as u32;
        let clip_count = dom.clipboard_items.len() as u32;
        let active = file_count > 0 || clip_count > 0;
        let subtitle = if file_count > 0 {
            Some(format!("{file_count} file(s)"))
        } else if clip_count > 0 {
            Some(format!("{clip_count} clip(s)"))
        } else {
            None
        };
        IslandCardSnapshot {
            revision: self.revision(),
            visible: true,
            active,
            priority: IslandCardPriority::Normal,
            compact_title: "Shelf".to_owned(),
            compact_subtitle: subtitle,
            progress: None,
            badge_count: (file_count > 0).then_some(file_count),
        }
    }

    fn handle_action(
        &self,
        action: &IslandPluginAction,
        _ctx: &FeatureRuntimeCtx,
    ) -> Result<(), IslandError> {
        let shelf_action = decode_shelf_action(action)?;
        let handled = self
            .service
            .handle_action(&IslandAction::Shelf(shelf_action));
        if handled {
            bump_revision(&self.revision);
            Ok(())
        } else {
            Err(IslandError::InvalidAction(format!(
                "shelf service declined action `{}`",
                action.verb
            )))
        }
    }

    fn render_compact(&self, ctx: &IslandRenderCtx) -> Option<El> {
        let snap = self.snapshot();
        render_compact_capsule(SHELF_PLUGIN_KEY, &snap, ctx)
    }

    fn render_expanded(&self, ctx: &IslandRenderCtx) -> Option<El> {
        let dom = self.service.snapshot();
        let snap = self.snapshot();
        let detail = format!(
            "files: {} | clipboard: {}",
            dom.files.len(),
            dom.clipboard_items.len()
        );
        render_expanded_card(SHELF_PLUGIN_KEY, &snap, ctx, detail)
    }
}
