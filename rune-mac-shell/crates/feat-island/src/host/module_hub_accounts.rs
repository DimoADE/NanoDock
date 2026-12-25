//! Runtime account CRUD & sync bridge methods on [`IslandModuleHub`] for Mail (IMAP),
//! Calendar (CalDAV / Exchange ActiveSync / ICS), and AI Quota accounts.

use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use shell_island_ai::AiAccountConfig;
use shell_island_core::{
    AiAccountSummary, AiProviderKind, AiRelayScriptConfig, CalendarAccountSummary,
    CalendarProviderKind, DailyAction, IslandAction, IslandServiceProvider, MailAccountConfig,
    MailAccountSummary, MailAction,
};
use shell_island_daily::{CalendarAccountConfig, CalendarAuthKind};

use super::module_hub::IslandModuleHub;

fn generate_account_id(prefix: &str, hint: &str) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let slug: String = hint
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(16)
        .collect();
    if slug.is_empty() {
        format!("{prefix}-{ts}")
    } else {
        format!("{prefix}-{}-{ts}", slug.to_ascii_lowercase())
    }
}

impl IslandModuleHub {
    /// Returns non-secret summaries of all configured IMAP mail accounts.
    #[must_use]
    pub fn mail_account_summaries(&self) -> Vec<MailAccountSummary> {
        self.mail.account_summaries()
    }

    /// Creates or updates a mail account, stores its password/app-code in Windows Credential
    /// Manager, and triggers an asynchronous sync.
    pub fn upsert_mail_account(
        &self,
        mut config: MailAccountConfig,
        password: String,
    ) -> Result<(), String> {
        if config.account_id.trim().is_empty() {
            let hint = if !config.email.trim().is_empty() {
                config.email.as_str()
            } else {
                config.label.as_str()
            };
            config.account_id = generate_account_id("mail", hint);
        }
        let secret_opt = {
            let trimmed = password.trim();
            (!trimmed.is_empty()).then_some(trimmed)
        };
        self.mail.upsert_account(config, secret_opt)?;
        let _ = self.builtin_plugins.mail.notify_changed();
        self.sync_mail_now();
        self.push_snapshot_to_ui();
        Ok(())
    }

    /// Removes a mail account and its stored credential.
    pub fn delete_mail_account(&self, account_id: &str) {
        let _ = self.mail.delete_account(account_id);
        let _ = self.builtin_plugins.mail.notify_changed();
        self.push_snapshot_to_ui();
    }

    /// Triggers an immediate non-blocking IMAP sync across all enabled mail accounts.
    pub fn sync_mail_now(&self) {
        if self.mail.status().running {
            let _ = self
                .mail
                .handle_action(&IslandAction::Mail(MailAction::RefreshAll));
            return;
        }
        if self.is_headless {
            let _ = self.mail.sync_all_now();
            let _ = self.builtin_plugins.mail.notify_changed();
            self.drain_mail_side_effects();
            self.push_snapshot_to_ui();
            return;
        }
        let mail = std::sync::Arc::clone(&self.mail);
        let _ = thread::Builder::new()
            .name("nanoisland-mail-sync-now".to_owned())
            .spawn(move || {
                let _ = mail.sync_all_now();
            });
    }

    /// Returns non-secret summaries of all configured remote calendar accounts.
    #[must_use]
    pub fn calendar_account_summaries(&self) -> Vec<CalendarAccountSummary> {
        self.daily.account_summaries()
    }

    /// Creates or updates a remote read-only calendar account (Feishu / WeCom / DingTalk /
    /// iCloud / CalDAV / EAS / ICS), storing credentials securely in Windows Vault.
    pub fn upsert_calendar_account(
        &self,
        account_id: String,
        label: String,
        provider: CalendarProviderKind,
        endpoint_url: String,
        username: String,
        password: String,
    ) -> Result<(), String> {
        let id = if account_id.trim().is_empty() {
            generate_account_id(
                "cal",
                if !label.trim().is_empty() {
                    &label
                } else {
                    &username
                },
            )
        } else {
            account_id.trim().to_owned()
        };
        let existing_accent = self
            .daily
            .calendar_accounts()
            .into_iter()
            .find(|a| a.id == id)
            .map(|a| a.accent_rgb)
            .unwrap_or([0, 0, 0]);
        let clean_user = username.trim().to_owned();
        let clean_pass = password.trim();
        let auth = if !clean_user.is_empty() || !clean_pass.is_empty() {
            CalendarAuthKind::Basic {
                username: clean_user,
                password: String::new(),
            }
        } else {
            CalendarAuthKind::None
        };
        let cfg = CalendarAccountConfig {
            id,
            provider,
            label: label.trim().to_owned(),
            endpoint_url: endpoint_url.trim().to_owned(),
            auth,
            accent_rgb: existing_accent,
            enabled: true,
        };
        let secret_opt = (!clean_pass.is_empty()).then_some(clean_pass);
        self.daily.upsert_calendar_account(cfg, secret_opt)?;
        let _ = self.builtin_plugins.daily.notify_changed();
        if !self.daily.status().running {
            self.sync_calendar_now();
        }
        self.push_snapshot_to_ui();
        Ok(())
    }

    /// Removes a configured remote calendar account and deletes its stored credential.
    pub fn delete_calendar_account(&self, account_id: &str) {
        let _ = self.daily.delete_calendar_account(account_id);
        let _ = self.builtin_plugins.daily.notify_changed();
        self.push_snapshot_to_ui();
    }

    /// Triggers an immediate non-blocking sync across all enabled remote calendar sources.
    pub fn sync_calendar_now(&self) {
        if self.daily.status().running {
            let _ = self
                .daily
                .handle_action(&IslandAction::Daily(DailyAction::RefreshCalendars));
            return;
        }
        if self.is_headless {
            self.daily.refresh_calendars();
            let _ = self.builtin_plugins.daily.notify_changed();
            self.push_snapshot_to_ui();
            return;
        }
        let daily = std::sync::Arc::clone(&self.daily);
        let _ = thread::Builder::new()
            .name("nanoisland-cal-sync-now".to_owned())
            .spawn(move || {
                daily.refresh_calendars();
            });
    }

    /// Returns non-secret summaries of all configured / auto-discovered AI quota accounts.
    #[must_use]
    pub fn ai_account_summaries(&self) -> Vec<AiAccountSummary> {
        self.ai.account_summaries()
    }

    /// Creates or updates an AI quota account, persisting its API key / token securely in
    /// Windows Credential Manager and triggering a quota refresh.
    pub fn upsert_ai_account(
        &self,
        account_id: String,
        label: String,
        provider: AiProviderKind,
        endpoint_url: String,
        api_key: String,
        pin_on_resident_bar: bool,
    ) -> Result<(), String> {
        let id = if account_id.trim().is_empty() {
            generate_account_id("ai", provider.display_name())
        } else {
            account_id.trim().to_owned()
        };
        let existing = self
            .ai
            .accounts()
            .into_iter()
            .find(|a| a.account_id == id);
        let trimmed_endpoint = endpoint_url.trim();
        let custom_endpoint = (!trimmed_endpoint.is_empty()).then(|| trimmed_endpoint.to_owned());
        let relay = if provider == AiProviderKind::RelayCustom {
            if let Some(mut prev_relay) = existing.as_ref().and_then(|e| e.relay.clone()) {
                if !trimmed_endpoint.is_empty() {
                    prev_relay.endpoint_url = trimmed_endpoint.to_owned();
                }
                Some(prev_relay)
            } else if !trimmed_endpoint.is_empty() {
                Some(AiRelayScriptConfig {
                    endpoint_url: trimmed_endpoint.to_owned(),
                    ..AiRelayScriptConfig::default()
                })
            } else {
                None
            }
        } else {
            existing.as_ref().and_then(|e| e.relay.clone())
        };
        let display_label = if label.trim().is_empty() {
            provider.display_name().to_owned()
        } else {
            label.trim().to_owned()
        };
        let cfg = AiAccountConfig {
            account_id: id,
            provider,
            label: display_label,
            accent_rgb: existing
                .as_ref()
                .map(|e| e.accent_rgb)
                .unwrap_or_else(|| provider.default_accent_rgb()),
            pin_on_resident_bar,
            enabled: true,
            custom_endpoint,
            local_cache_override: existing.and_then(|e| e.local_cache_override),
            relay,
        };
        let secret_opt = {
            let trimmed = api_key.trim();
            (!trimmed.is_empty()).then_some(trimmed)
        };
        self.ai.upsert_account_with_secret(cfg, secret_opt)?;
        let _ = self.builtin_plugins.ai.notify_changed();
        if !self.ai.status().running {
            self.sync_ai_now();
        }
        self.push_snapshot_to_ui();
        Ok(())
    }

    /// Removes an AI quota account and its stored credential.
    pub fn delete_ai_account(&self, account_id: &str) {
        let _ = self.ai.delete_account(account_id);
        let _ = self.builtin_plugins.ai.notify_changed();
        self.push_snapshot_to_ui();
    }

    /// Triggers an immediate non-blocking quota refresh across all enabled AI accounts.
    pub fn sync_ai_now(&self) {
        if self.is_headless {
            let _ = self.ai.refresh_all_sync();
            let _ = self.builtin_plugins.ai.notify_changed();
            self.push_snapshot_to_ui();
            return;
        }
        let ai = std::sync::Arc::clone(&self.ai);
        let _ = thread::Builder::new()
            .name("nanoisland-ai-sync-now".to_owned())
            .spawn(move || {
                let _ = ai.refresh_all_sync();
            });
    }
}
