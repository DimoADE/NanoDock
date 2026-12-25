//! [`IslandCardPlugin`] adapter for [`shell_island_sense::SenseService`].

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use nano_shell_api::{
    FeatureId, FeatureRuntimeCtx, IslandCardDescriptor, IslandCardPlugin, IslandCardPriority,
    IslandCardSnapshot, IslandError, IslandPluginAction, IslandRenderCtx,
};
use rune::El;
use shell_island_core::{IslandAction, IslandServiceProvider, SenseAction, SenseDevicesSnapshot};
use shell_island_sense::SenseService;

use crate::plugins::common::{
    bump_revision, decode_json_action, load_revision, new_revision_counter, parse_payload_u8,
    render_compact_capsule, render_expanded_card,
};

/// Stable [`FeatureId`] for the built-in Sense (Wireless/IM/Privacy) island plugin.
pub const SENSE_PLUGIN_ID: FeatureId = FeatureId::new("island.plugin.sense");
/// Canonical plugin key matching `NanoIslandPreferences::card_enabled`.
pub const SENSE_PLUGIN_KEY: &str = "devices";

/// Adapts [`SenseService`] to [`IslandCardPlugin`] with monotonic `AtomicU64` revision tracking.
pub struct SensePlugin {
    service: Arc<SenseService>,
    revision: Arc<AtomicU64>,
}

impl SensePlugin {
    /// Wraps `service` and binds its `on_change` hook to increment [`Self::revision`].
    #[must_use]
    pub fn new(service: Arc<SenseService>) -> Self {
        let revision = new_revision_counter();
        let rev_hook = Arc::clone(&revision);
        service.set_on_change(move || {
            bump_revision(&rev_hook);
        });
        Self { service, revision }
    }

    /// Wraps `service` without overwriting an existing external `on_change` callback.
    #[must_use]
    pub fn without_change_hook(service: Arc<SenseService>) -> Self {
        Self {
            service,
            revision: new_revision_counter(),
        }
    }

    /// Returns the underlying [`SenseService`].
    #[inline]
    #[must_use]
    pub fn service(&self) -> &Arc<SenseService> {
        &self.service
    }

    /// Manually bumps the plugin revision.
    #[inline]
    pub fn notify_changed(&self) -> u64 {
        bump_revision(&self.revision)
    }

    /// Captures the full typed domain snapshot for hub aggregation.
    #[must_use]
    pub fn domain_snapshot(&self) -> SenseDevicesSnapshot {
        self.service.snapshot()
    }
}

fn decode_sense_action(action: &IslandPluginAction) -> Result<SenseAction, IslandError> {
    match action.verb.trim() {
        "json" => decode_json_action("sense", &action.payload),
        "refresh_wireless" => Ok(SenseAction::RefreshWireless),
        "refresh_network_proxy" => Ok(SenseAction::RefreshNetworkProxy),
        "clear_all_im_unreads" => Ok(SenseAction::ClearAllImUnreads),
        "clear_im_unread" => Ok(SenseAction::ClearImUnread(action.payload.clone())),
        "toggle_wireless_pin" => Ok(SenseAction::ToggleWirelessPin(action.payload.clone())),
        "mute_mic" => Ok(SenseAction::MuteMic),
        "toggle_capture_exclude" => Ok(SenseAction::ToggleCaptureExclude),
        "set_devices_subtab" => Ok(SenseAction::SetDevicesSubTab(parse_payload_u8(
            "set_devices_subtab",
            &action.payload,
        )?)),
        "set_messages_subtab" => Ok(SenseAction::SetMessagesSubTab(parse_payload_u8(
            "set_messages_subtab",
            &action.payload,
        )?)),
        other => Err(IslandError::InvalidAction(format!(
            "unsupported sense plugin action `{other}`"
        ))),
    }
}

impl IslandCardPlugin for SensePlugin {
    fn descriptor(&self) -> IslandCardDescriptor {
        IslandCardDescriptor {
            id: SENSE_PLUGIN_ID,
            plugin_key: SENSE_PLUGIN_KEY,
            display_name: "Devices, IM & Privacy".to_owned(),
            default_priority: IslandCardPriority::Normal,
            supports_detach: true,
            supports_live_activity: true,
        }
    }

    fn revision(&self) -> u64 {
        load_revision(&self.revision)
    }

    fn snapshot(&self) -> IslandCardSnapshot {
        let dom = self.service.snapshot();
        let unread_im: u32 = dom
            .im_unreads
            .iter()
            .map(|entry| entry.unread_count.max(1))
            .sum();
        let privacy_active = dom.privacy.any_active();
        let active = privacy_active || unread_im > 0 || !dom.wireless_devices.is_empty();
        let priority = if privacy_active {
            IslandCardPriority::High
        } else if unread_im > 0 {
            IslandCardPriority::Normal
        } else {
            IslandCardPriority::Low
        };
        let subtitle = if privacy_active {
            Some("Privacy active".to_owned())
        } else if unread_im > 0 {
            Some(format!("{unread_im} IM"))
        } else if !dom.wireless_devices.is_empty() {
            Some(format!("{} device(s)", dom.wireless_devices.len()))
        } else {
            None
        };
        IslandCardSnapshot {
            revision: self.revision(),
            visible: true,
            active,
            priority,
            compact_title: "Sense".to_owned(),
            compact_subtitle: subtitle,
            progress: None,
            badge_count: (unread_im > 0).then_some(unread_im),
        }
    }

    fn handle_action(
        &self,
        action: &IslandPluginAction,
        _ctx: &FeatureRuntimeCtx,
    ) -> Result<(), IslandError> {
        let sense_action = decode_sense_action(action)?;
        let handled = self
            .service
            .handle_action(&IslandAction::Sense(sense_action));
        if handled {
            bump_revision(&self.revision);
            Ok(())
        } else {
            Err(IslandError::InvalidAction(format!(
                "sense service declined action `{}`",
                action.verb
            )))
        }
    }

    fn render_compact(&self, ctx: &IslandRenderCtx) -> Option<El> {
        let snap = self.snapshot();
        render_compact_capsule(SENSE_PLUGIN_KEY, &snap, ctx)
    }

    fn render_expanded(&self, ctx: &IslandRenderCtx) -> Option<El> {
        let dom = self.service.snapshot();
        let snap = self.snapshot();
        let detail = format!(
            "wireless: {} | im_unreads: {} | privacy_active: {}",
            dom.wireless_devices.len(),
            dom.im_unreads.len(),
            dom.privacy.any_active()
        );
        render_expanded_card(SENSE_PLUGIN_KEY, &snap, ctx, detail)
    }
}
