//! [`IslandCardPlugin`] adapter for [`shell_island_ai::AiHubService`].

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use nano_shell_api::{
    FeatureId, FeatureRuntimeCtx, IslandCardDescriptor, IslandCardPlugin, IslandCardPriority,
    IslandCardSnapshot, IslandError, IslandPluginAction, IslandRenderCtx,
};
use rune::El;
use shell_island_ai::AiHubService;
use shell_island_core::{AiAction, AiHubSnapshot, IslandAction, IslandServiceProvider};

use crate::plugins::common::{
    bump_revision, decode_json_action, load_revision, new_revision_counter, parse_payload_u8,
    render_compact_capsule, render_expanded_card,
};

/// Stable [`FeatureId`] for the built-in AI Hub island plugin.
pub const AI_HUB_PLUGIN_ID: FeatureId = FeatureId::new("island.plugin.ai");
/// Canonical plugin key matching `NanoIslandPreferences::card_enabled`.
pub const AI_HUB_PLUGIN_KEY: &str = "ai_quota";

/// Adapts [`AiHubService`] to [`IslandCardPlugin`] with monotonic `AtomicU64` revision tracking.
pub struct AiHubPlugin {
    service: Arc<AiHubService>,
    revision: Arc<AtomicU64>,
}

impl AiHubPlugin {
    /// Wraps `service` and binds its `on_change` hook so background quota/agent updates increment
    /// [`Self::revision`].
    #[must_use]
    pub fn new(service: Arc<AiHubService>) -> Self {
        let revision = new_revision_counter();
        let rev_hook = Arc::clone(&revision);
        service.set_on_change_arc(Arc::new(move || {
            bump_revision(&rev_hook);
        }));
        Self { service, revision }
    }

    /// Wraps `service` without overwriting an existing external `on_change` callback.
    #[must_use]
    pub fn without_change_hook(service: Arc<AiHubService>) -> Self {
        Self {
            service,
            revision: new_revision_counter(),
        }
    }

    /// Returns the underlying [`AiHubService`].
    #[inline]
    #[must_use]
    pub fn service(&self) -> &Arc<AiHubService> {
        &self.service
    }

    /// Manually bumps the plugin revision (useful when external callers mutate `service` directly).
    #[inline]
    pub fn notify_changed(&self) -> u64 {
        bump_revision(&self.revision)
    }

    /// Captures the full typed domain snapshot for hub aggregation.
    #[must_use]
    pub fn domain_snapshot(&self) -> AiHubSnapshot {
        self.service.snapshot()
    }
}

fn decode_ai_action(action: &IslandPluginAction) -> Result<AiAction, IslandError> {
    match action.verb.trim() {
        "json" => decode_json_action("ai", &action.payload),
        "refresh_all" => Ok(AiAction::RefreshAll),
        "refresh_account" => Ok(AiAction::RefreshAccount(action.payload.clone())),
        "set_subtab" => Ok(AiAction::SetSubTab(parse_payload_u8(
            "set_subtab",
            &action.payload,
        )?)),
        "toggle_resident_pin" => Ok(AiAction::ToggleResidentPin(action.payload.clone())),
        "dismiss_completed_agent" => Ok(AiAction::DismissCompletedAgent(action.payload.clone())),
        "dismiss_terminal_notice" => Ok(AiAction::DismissTerminalNotice(action.payload.clone())),
        "focus_approval_terminal" => Ok(AiAction::FocusApprovalTerminal(action.payload.clone())),
        other => Err(IslandError::InvalidAction(format!(
            "unsupported ai plugin action `{other}`"
        ))),
    }
}

impl IslandCardPlugin for AiHubPlugin {
    fn descriptor(&self) -> IslandCardDescriptor {
        IslandCardDescriptor {
            id: AI_HUB_PLUGIN_ID,
            plugin_key: AI_HUB_PLUGIN_KEY,
            display_name: "AI Quota & Agents".to_owned(),
            default_priority: IslandCardPriority::High,
            supports_detach: true,
            supports_live_activity: true,
        }
    }

    fn revision(&self) -> u64 {
        load_revision(&self.revision)
    }

    fn snapshot(&self) -> IslandCardSnapshot {
        let dom = self.service.snapshot();
        let approval_count = dom.pending_approvals.len() as u32;
        let agent_count = dom.agents.len() as u32;
        let active = !dom.quotas.is_empty()
            || !dom.agents.is_empty()
            || approval_count > 0
            || dom.refreshing;
        let priority = if approval_count > 0 {
            IslandCardPriority::Urgent
        } else if agent_count > 0 {
            IslandCardPriority::High
        } else {
            IslandCardPriority::Normal
        };
        let progress = dom.quotas.first().and_then(|q| {
            q.primary_remaining_01
                .or_else(|| q.quota_bars.first().map(|b| b.remaining_01))
                .map(|v| v.clamp(0.0, 1.0))
        });
        let subtitle = if approval_count > 0 {
            Some(format!("{approval_count} approval(s)"))
        } else if let Some(first) = dom.quotas.first() {
            Some(first.label.clone())
        } else if agent_count > 0 {
            Some(format!("{agent_count} agent(s)"))
        } else {
            None
        };
        IslandCardSnapshot {
            revision: self.revision(),
            visible: true,
            active,
            priority,
            compact_title: "AI".to_owned(),
            compact_subtitle: subtitle,
            progress,
            badge_count: (approval_count > 0).then_some(approval_count),
        }
    }

    fn handle_action(
        &self,
        action: &IslandPluginAction,
        _ctx: &FeatureRuntimeCtx,
    ) -> Result<(), IslandError> {
        let ai_action = decode_ai_action(action)?;
        let handled = self.service.handle_action(&IslandAction::Ai(ai_action));
        if handled {
            bump_revision(&self.revision);
            Ok(())
        } else {
            Err(IslandError::InvalidAction(format!(
                "ai service declined action `{}`",
                action.verb
            )))
        }
    }

    fn render_compact(&self, ctx: &IslandRenderCtx) -> Option<El> {
        let snap = self.snapshot();
        render_compact_capsule(AI_HUB_PLUGIN_KEY, &snap, ctx)
    }

    fn render_expanded(&self, ctx: &IslandRenderCtx) -> Option<El> {
        let dom = self.service.snapshot();
        let snap = self.snapshot();
        let detail = format!(
            "quotas: {} | agents: {} | approvals: {}",
            dom.quotas.len(),
            dom.agents.len(),
            dom.pending_approvals.len()
        );
        render_expanded_card(AI_HUB_PLUGIN_KEY, &snap, ctx, detail)
    }
}
