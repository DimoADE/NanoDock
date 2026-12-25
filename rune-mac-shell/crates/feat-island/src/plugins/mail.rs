//! [`IslandCardPlugin`] adapter for [`shell_island_mail::MailService`].

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use nano_shell_api::{
    FeatureId, FeatureRuntimeCtx, IslandCardDescriptor, IslandCardPlugin, IslandCardPriority,
    IslandCardSnapshot, IslandError, IslandPluginAction, IslandRenderCtx,
};
use rune::El;
use shell_island_core::{IslandAction, IslandServiceProvider, MailAction, MailSnapshot};
use shell_island_mail::MailService;

use crate::plugins::common::{
    bump_revision, decode_json_action, load_revision, new_revision_counter, render_compact_capsule,
    render_expanded_card,
};

/// Stable [`FeatureId`] for the built-in Mail & OTP island plugin.
pub const MAIL_PLUGIN_ID: FeatureId = FeatureId::new("island.plugin.mail");
/// Canonical plugin key matching `NanoIslandPreferences::card_enabled`.
pub const MAIL_PLUGIN_KEY: &str = "mail";

/// Adapts [`MailService`] to [`IslandCardPlugin`] with monotonic `AtomicU64` revision tracking.
pub struct MailPlugin {
    service: Arc<MailService>,
    revision: Arc<AtomicU64>,
}

impl MailPlugin {
    /// Wraps `service` and binds its `on_change` hook to increment [`Self::revision`].
    #[must_use]
    pub fn new(service: Arc<MailService>) -> Self {
        let revision = new_revision_counter();
        let rev_hook = Arc::clone(&revision);
        service.set_on_change(Arc::new(move || {
            bump_revision(&rev_hook);
        }));
        Self { service, revision }
    }

    /// Wraps `service` without overwriting an existing external `on_change` callback.
    #[must_use]
    pub fn without_change_hook(service: Arc<MailService>) -> Self {
        Self {
            service,
            revision: new_revision_counter(),
        }
    }

    /// Returns the underlying [`MailService`].
    #[inline]
    #[must_use]
    pub fn service(&self) -> &Arc<MailService> {
        &self.service
    }

    /// Manually bumps the plugin revision.
    #[inline]
    pub fn notify_changed(&self) -> u64 {
        bump_revision(&self.revision)
    }

    /// Captures the full typed domain snapshot for hub aggregation.
    #[must_use]
    pub fn domain_snapshot(&self) -> MailSnapshot {
        self.service.snapshot()
    }
}

fn decode_mail_action(action: &IslandPluginAction) -> Result<MailAction, IslandError> {
    match action.verb.trim() {
        "json" => decode_json_action("mail", &action.payload),
        "refresh_all" => Ok(MailAction::RefreshAll),
        "mark_all_read" => Ok(MailAction::MarkAllRead),
        "close_detail" => Ok(MailAction::CloseDetail),
        "copy_otp" => Ok(MailAction::CopyOtp(action.payload.clone())),
        "reveal_otp" => Ok(MailAction::RevealOtp(action.payload.clone())),
        "open_message" => Ok(MailAction::OpenMessage(action.payload.clone())),
        "toggle_read" => Ok(MailAction::ToggleRead(action.payload.clone())),
        "move_to_trash" => Ok(MailAction::MoveToTrash(action.payload.clone())),
        "restore_from_trash" => Ok(MailAction::RestoreFromTrash(action.payload.clone())),
        other => Err(IslandError::InvalidAction(format!(
            "unsupported mail plugin action `{other}`"
        ))),
    }
}

impl IslandCardPlugin for MailPlugin {
    fn descriptor(&self) -> IslandCardDescriptor {
        IslandCardDescriptor {
            id: MAIL_PLUGIN_ID,
            plugin_key: MAIL_PLUGIN_KEY,
            display_name: "Mail & OTP".to_owned(),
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
        let has_otp = dom.active_otp.is_some();
        let active = has_otp || dom.unread_count > 0;
        let priority = if has_otp {
            IslandCardPriority::Urgent
        } else if dom.unread_count > 0 {
            IslandCardPriority::High
        } else {
            IslandCardPriority::Normal
        };
        let subtitle = if let Some(otp) = &dom.active_otp {
            Some(format!("OTP {}", otp.code))
        } else if dom.unread_count > 0 {
            Some(format!("{} unread", dom.unread_count))
        } else {
            None
        };
        IslandCardSnapshot {
            revision: self.revision(),
            visible: true,
            active,
            priority,
            compact_title: "Mail".to_owned(),
            compact_subtitle: subtitle,
            progress: None,
            badge_count: (dom.unread_count > 0).then_some(dom.unread_count),
        }
    }

    fn handle_action(
        &self,
        action: &IslandPluginAction,
        _ctx: &FeatureRuntimeCtx,
    ) -> Result<(), IslandError> {
        let mail_action = decode_mail_action(action)?;
        let handled = self.service.handle_action(&IslandAction::Mail(mail_action));
        if handled {
            bump_revision(&self.revision);
            Ok(())
        } else {
            Err(IslandError::InvalidAction(format!(
                "mail service declined action `{}`",
                action.verb
            )))
        }
    }

    fn render_compact(&self, ctx: &IslandRenderCtx) -> Option<El> {
        let snap = self.snapshot();
        render_compact_capsule(MAIL_PLUGIN_KEY, &snap, ctx)
    }

    fn render_expanded(&self, ctx: &IslandRenderCtx) -> Option<El> {
        let dom = self.service.snapshot();
        let snap = self.snapshot();
        let detail = format!(
            "accounts: {} | unread: {} | messages: {}",
            dom.connected_accounts,
            dom.unread_count,
            dom.messages.len()
        );
        render_expanded_card(MAIL_PLUGIN_KEY, &snap, ctx, detail)
    }
}
