//! [`IslandCardPlugin`] adapter for [`shell_island_daily::DailyService`].

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use nano_shell_api::{
    FeatureId, FeatureRuntimeCtx, IslandCardDescriptor, IslandCardPlugin, IslandCardPriority,
    IslandCardSnapshot, IslandError, IslandPluginAction, IslandRenderCtx,
};
use rune::El;
use shell_island_core::{DailyAction, DailyHealthSnapshot, IslandAction, IslandServiceProvider};
use shell_island_daily::DailyService;

use crate::plugins::common::{
    bump_revision, decode_json_action, load_revision, new_revision_counter, parse_payload_u8,
    parse_payload_u32, render_compact_capsule, render_expanded_card,
};

/// Stable [`FeatureId`] for the built-in Daily (Calendar/Todos/Health) island plugin.
pub const DAILY_PLUGIN_ID: FeatureId = FeatureId::new("island.plugin.daily");
/// Canonical plugin key matching `NanoIslandPreferences::card_enabled`.
pub const DAILY_PLUGIN_KEY: &str = "calendar";

/// Adapts [`DailyService`] to [`IslandCardPlugin`] with monotonic `AtomicU64` revision tracking.
pub struct DailyPlugin {
    service: Arc<DailyService>,
    revision: Arc<AtomicU64>,
}

impl DailyPlugin {
    /// Wraps `service` and binds its `on_change` hook to increment [`Self::revision`].
    #[must_use]
    pub fn new(service: Arc<DailyService>) -> Self {
        let revision = new_revision_counter();
        let rev_hook = Arc::clone(&revision);
        service.set_on_change(Arc::new(move || {
            bump_revision(&rev_hook);
        }));
        Self { service, revision }
    }

    /// Wraps `service` without overwriting an existing external `on_change` callback.
    #[must_use]
    pub fn without_change_hook(service: Arc<DailyService>) -> Self {
        Self {
            service,
            revision: new_revision_counter(),
        }
    }

    /// Returns the underlying [`DailyService`].
    #[inline]
    #[must_use]
    pub fn service(&self) -> &Arc<DailyService> {
        &self.service
    }

    /// Manually bumps the plugin revision.
    #[inline]
    pub fn notify_changed(&self) -> u64 {
        bump_revision(&self.revision)
    }

    /// Captures the full typed domain snapshot for hub aggregation.
    #[must_use]
    pub fn domain_snapshot(&self) -> DailyHealthSnapshot {
        self.service.snapshot()
    }
}

fn decode_daily_action(action: &IslandPluginAction) -> Result<DailyAction, IslandError> {
    match action.verb.trim() {
        "json" => decode_json_action("daily", &action.payload),
        "refresh_calendars" => Ok(DailyAction::RefreshCalendars),
        "jump_to_today" => Ok(DailyAction::JumpToToday),
        "toggle_focus_dnd" => Ok(DailyAction::ToggleFocusDnd),
        "undo_water" => Ok(DailyAction::UndoWater),
        "log_water" => Ok(DailyAction::LogWater(parse_payload_u32(
            "log_water",
            &action.payload,
        )?)),
        "toggle_todo" => Ok(DailyAction::ToggleTodo(action.payload.clone())),
        "delete_todo" => Ok(DailyAction::DeleteTodo(action.payload.clone())),
        "set_subtab" => Ok(DailyAction::SetSubTab(parse_payload_u8(
            "set_subtab",
            &action.payload,
        )?)),
        other => Err(IslandError::InvalidAction(format!(
            "unsupported daily plugin action `{other}`"
        ))),
    }
}

impl IslandCardPlugin for DailyPlugin {
    fn descriptor(&self) -> IslandCardDescriptor {
        IslandCardDescriptor {
            id: DAILY_PLUGIN_ID,
            plugin_key: DAILY_PLUGIN_KEY,
            display_name: "Calendar, Todos & Health".to_owned(),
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
        let pending_todos = dom.todos.iter().filter(|t| !t.completed).count() as u32;
        let event_count = dom.day_events.len() as u32;
        let water_goal = dom.health.water_goal_ml.max(1);
        let water_progress = (dom.health.water_drank_ml as f32 / water_goal as f32).clamp(0.0, 1.0);
        let active = event_count > 0 || pending_todos > 0 || dom.health.focus_dnd_active;
        let subtitle = if let Some(ev) = dom.day_events.first() {
            Some(ev.title.clone())
        } else if pending_todos > 0 {
            Some(format!("{pending_todos} todo(s)"))
        } else {
            None
        };
        IslandCardSnapshot {
            revision: self.revision(),
            visible: true,
            active,
            priority: if dom.health.focus_dnd_active {
                IslandCardPriority::High
            } else {
                IslandCardPriority::Normal
            },
            compact_title: format!("{:02}/{:02}", dom.selected_month, dom.selected_day),
            compact_subtitle: subtitle,
            progress: Some(water_progress),
            badge_count: (pending_todos > 0).then_some(pending_todos),
        }
    }

    fn handle_action(
        &self,
        action: &IslandPluginAction,
        _ctx: &FeatureRuntimeCtx,
    ) -> Result<(), IslandError> {
        let daily_action = decode_daily_action(action)?;
        let handled = self
            .service
            .handle_action(&IslandAction::Daily(daily_action));
        if handled {
            bump_revision(&self.revision);
            Ok(())
        } else {
            Err(IslandError::InvalidAction(format!(
                "daily service declined action `{}`",
                action.verb
            )))
        }
    }

    fn render_compact(&self, ctx: &IslandRenderCtx) -> Option<El> {
        let snap = self.snapshot();
        render_compact_capsule(DAILY_PLUGIN_KEY, &snap, ctx)
    }

    fn render_expanded(&self, ctx: &IslandRenderCtx) -> Option<El> {
        let dom = self.service.snapshot();
        let snap = self.snapshot();
        let detail = format!(
            "events: {} | todos: {} | water: {}/{}ml",
            dom.day_events.len(),
            dom.todos.len(),
            dom.health.water_drank_ml,
            dom.health.water_goal_ml
        );
        render_expanded_card(DAILY_PLUGIN_KEY, &snap, ctx, detail)
    }
}
