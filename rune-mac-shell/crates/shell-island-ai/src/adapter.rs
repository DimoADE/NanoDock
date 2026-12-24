//! Decoupled [`AiQuotaAdapter`] trait, account configuration, [`AdapterRegistry`],
//! and shared formatting / hardened HTTP helpers.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use shell_island_core::{AiProviderKind, AiQuotaEntry, AiRelayScriptConfig};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use ureq::config::Config;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use uuid::Uuid;

use crate::credentials::CredentialStore;
use crate::providers::api_billing::{
    DeepSeekAdapter, GlmCodingPlanAdapter, MiniMaxCodingPlanAdapter, OpenCodeGoAdapter,
};
use crate::providers::local_clients::{
    AntigravityAdapter, ClaudeAdapter, CodexAdapter, DoubaoAdapter, GeminiAdapter, GrokBotAdapter,
    KimiAdapter, KiroAdapter, WorkBuddyAdapter,
};
use crate::providers::relay::{RelayCustomAdapter, RelayUrlPolicy, validate_relay_url};

const HTTP_TIMEOUT_SECS: u64 = 10;
const MAX_JSON_RESPONSE_BYTES: usize = 256 * 1024;

/// Complete list of all 14 supported [`AiProviderKind`] variants.
pub const ALL_PROVIDERS: [AiProviderKind; 14] = [
    AiProviderKind::Codex,
    AiProviderKind::Claude,
    AiProviderKind::Kimi,
    AiProviderKind::GrokBot,
    AiProviderKind::Gemini,
    AiProviderKind::GlmCodingPlan,
    AiProviderKind::WorkBuddy,
    AiProviderKind::DeepSeek,
    AiProviderKind::Kiro,
    AiProviderKind::Doubao,
    AiProviderKind::OpenCodeGo,
    AiProviderKind::MiniMaxCodingPlan,
    AiProviderKind::Antigravity,
    AiProviderKind::RelayCustom,
];

/// Configuration for one monitored AI account (independent naming, custom accent, resident pin).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiAccountConfig {
    pub account_id: String,
    pub provider: AiProviderKind,
    pub label: String,
    pub accent_rgb: [u8; 3],
    pub pin_on_resident_bar: bool,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_endpoint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_cache_override: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<AiRelayScriptConfig>,
}

impl AiAccountConfig {
    /// Creates a new enabled account with a generated UUID and provider default accent color.
    pub fn new(provider: AiProviderKind, label: impl Into<String>) -> Self {
        Self {
            account_id: Uuid::new_v4().to_string(),
            provider,
            label: label.into(),
            accent_rgb: provider.default_accent_rgb(),
            pin_on_resident_bar: false,
            enabled: true,
            custom_endpoint: None,
            local_cache_override: None,
            relay: None,
        }
    }

    /// Creates a new account with an explicit stable `account_id`.
    pub fn with_id(
        account_id: impl Into<String>,
        provider: AiProviderKind,
        label: impl Into<String>,
    ) -> Self {
        Self {
            account_id: account_id.into(),
            provider,
            label: label.into(),
            accent_rgb: provider.default_accent_rgb(),
            pin_on_resident_bar: false,
            enabled: true,
            custom_endpoint: None,
            local_cache_override: None,
            relay: None,
        }
    }
}

/// Read-only query context passed into every [`AiQuotaAdapter::fetch_quota`] call.
pub struct QuotaQueryContext<'a> {
    pub account: &'a AiAccountConfig,
    pub credentials: &'a dyn CredentialStore,
    pub now_unix_secs: i64,
}

/// Isolated quota/balance adapter contract implemented independently by each AI provider.
pub trait AiQuotaAdapter: Send + Sync {
    fn provider(&self) -> AiProviderKind;
    fn fetch_quota(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry;
}

/// Registry routing each [`AiProviderKind`] to its decoupled [`AiQuotaAdapter`].
#[derive(Default)]
pub struct AdapterRegistry {
    adapters: HashMap<AiProviderKind, Arc<dyn AiQuotaAdapter>>,
}

impl AdapterRegistry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self {
            adapters: HashMap::new(),
        }
    }

    /// Creates a registry pre-populated with all 14 built-in provider adapters.
    pub fn with_builtin_adapters() -> Self {
        let mut reg = Self::new();
        reg.register(Arc::new(CodexAdapter));
        reg.register(Arc::new(ClaudeAdapter));
        reg.register(Arc::new(KimiAdapter));
        reg.register(Arc::new(GrokBotAdapter));
        reg.register(Arc::new(GeminiAdapter));
        reg.register(Arc::new(GlmCodingPlanAdapter));
        reg.register(Arc::new(WorkBuddyAdapter));
        reg.register(Arc::new(DeepSeekAdapter));
        reg.register(Arc::new(KiroAdapter));
        reg.register(Arc::new(DoubaoAdapter));
        reg.register(Arc::new(OpenCodeGoAdapter));
        reg.register(Arc::new(MiniMaxCodingPlanAdapter));
        reg.register(Arc::new(AntigravityAdapter));
        reg.register(Arc::new(RelayCustomAdapter));
        reg
    }

    /// Registers or overrides the adapter handling `adapter.provider()`.
    pub fn register(&mut self, adapter: Arc<dyn AiQuotaAdapter>) {
        self.adapters.insert(adapter.provider(), adapter);
    }

    /// Looks up the adapter registered for `provider`.
    pub fn adapter(&self, provider: AiProviderKind) -> Option<&Arc<dyn AiQuotaAdapter>> {
        self.adapters.get(&provider)
    }

    /// Returns all currently registered provider kinds in canonical order.
    pub fn supported_providers(&self) -> Vec<AiProviderKind> {
        ALL_PROVIDERS
            .into_iter()
            .filter(|kind| self.adapters.contains_key(kind))
            .collect()
    }

    /// Executes the matching provider adapter or returns a structured unavailable card.
    pub fn fetch_for_account(&self, ctx: &QuotaQueryContext<'_>) -> AiQuotaEntry {
        match self.adapters.get(&ctx.account.provider) {
            Some(adapter) => adapter.fetch_quota(ctx),
            None => build_error_entry(
                ctx,
                "未注册适配器",
                format!(
                    "未找到 {} 的额度适配器",
                    ctx.account.provider.display_name()
                ),
            ),
        }
    }
}

/// Returns current UTC Unix timestamp in seconds.
pub fn now_unix_secs() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

/// Parses an RFC 3339 timestamp string or Unix epoch seconds/milliseconds into Unix seconds.
pub fn parse_reset_timestamp(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = OffsetDateTime::parse(trimmed, &Rfc3339) {
        return Some(dt.unix_timestamp());
    }
    if let Ok(num) = trimmed.parse::<i64>() {
        return Some(normalize_epoch_secs(num));
    }
    None
}

/// Parses a JSON value (`string` RFC 3339 or integer/float Unix epoch) into Unix seconds.
pub(crate) fn parse_reset_value(val: &Value) -> Option<i64> {
    if let Some(s) = val.as_str() {
        return parse_reset_timestamp(s);
    }
    if let Some(n) = val.as_i64() {
        return Some(normalize_epoch_secs(n));
    }
    val.as_f64().map(|f| normalize_epoch_secs(f.round() as i64))
}

fn normalize_epoch_secs(raw: i64) -> i64 {
    if raw.unsigned_abs() >= 100_000_000_000 {
        raw / 1000
    } else {
        raw
    }
}

/// Formats remaining time until `reset_unix_secs` relative to `now_unix_secs`.
pub fn format_reset_countdown(reset_unix_secs: i64, now_unix_secs: i64) -> String {
    let delta = reset_unix_secs - now_unix_secs;
    if delta <= 0 {
        return "已重置".to_owned();
    }
    format_duration_secs(delta)
}

/// Formats a positive countdown duration in seconds (e.g. `2h15m 重置`, `45m 重置`, `3d4h 重置`).
pub fn format_duration_secs(delta_secs: i64) -> String {
    if delta_secs <= 0 {
        return "已重置".to_owned();
    }
    let total_mins = (delta_secs.saturating_add(59)) / 60;
    let days = total_mins / (24 * 60);
    let hours = (total_mins % (24 * 60)) / 60;
    let mins = total_mins % 60;
    if days > 0 {
        if hours > 0 {
            format!("{days}d{hours}h 重置")
        } else {
            format!("{days}d 重置")
        }
    } else if hours > 0 {
        if mins > 0 {
            format!("{hours}h{mins}m 重置")
        } else {
            format!("{hours}h 重置")
        }
    } else {
        format!("{mins}m 重置")
    }
}

/// Formats an integer with ASCII comma thousands separators (e.g. `1240` -> `"1,240"`).
pub fn format_thousands(n: i64) -> String {
    let negative = n < 0;
    let digits = n.unsigned_abs().to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3 + usize::from(negative));
    if negative {
        out.push('-');
    }
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub(crate) fn build_quota_entry(
    ctx: &QuotaQueryContext<'_>,
    primary_remaining_01: Option<f32>,
    primary_text: impl Into<String>,
    secondary_text: impl Into<String>,
    reset_countdown_text: impl Into<String>,
) -> AiQuotaEntry {
    AiQuotaEntry {
        account_id: ctx.account.account_id.clone(),
        provider: ctx.account.provider,
        label: ctx.account.label.clone(),
        accent_rgb: ctx.account.accent_rgb,
        pin_on_resident_bar: ctx.account.pin_on_resident_bar,
        primary_remaining_01: primary_remaining_01.map(|v| v.clamp(0.0, 1.0)),
        primary_text: primary_text.into(),
        secondary_text: secondary_text.into(),
        reset_countdown_text: reset_countdown_text.into(),
        quota_bars: Vec::new(),
        healthy: true,
        error_hint: None,
        updated_unix_secs: ctx.now_unix_secs,
    }
}

pub(crate) fn build_error_entry(
    ctx: &QuotaQueryContext<'_>,
    summary: &str,
    hint: impl Into<String>,
) -> AiQuotaEntry {
    AiQuotaEntry {
        account_id: ctx.account.account_id.clone(),
        provider: ctx.account.provider,
        label: ctx.account.label.clone(),
        accent_rgb: ctx.account.accent_rgb,
        pin_on_resident_bar: ctx.account.pin_on_resident_bar,
        primary_remaining_01: None,
        primary_text: summary.to_owned(),
        secondary_text: ctx.account.provider.display_name().to_owned(),
        reset_countdown_text: String::new(),
        quota_bars: Vec::new(),
        healthy: false,
        error_hint: Some(hint.into()),
        updated_unix_secs: ctx.now_unix_secs,
    }
}

fn shared_http_agent(allow_localhost: bool) -> &'static ureq::Agent {
    static HTTPS_ONLY: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    static ALLOW_LOCAL: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    let slot = if allow_localhost {
        &ALLOW_LOCAL
    } else {
        &HTTPS_ONLY
    };
    slot.get_or_init(|| {
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        Config::builder()
            .https_only(!allow_localhost)
            .http_status_as_error(false)
            .tls_config(tls)
            .timeout_global(Some(Duration::from_secs(HTTP_TIMEOUT_SECS)))
            .max_redirects(3)
            .build()
            .into()
    })
}

pub(crate) fn http_get_json(
    url: &str,
    headers: &[(&str, &str)],
    allow_localhost: bool,
) -> Result<(u16, Value), String> {
    let safe_url = validate_relay_url(url, RelayUrlPolicy { allow_localhost })?;
    let agent = shared_http_agent(allow_localhost);

    let mut req = agent
        .get(&safe_url)
        .header("User-Agent", concat!("NanoDock/", env!("CARGO_PKG_VERSION")))
        .header("Accept", "application/json");
    for &(name, value) in headers {
        req = req.header(name, value);
    }

    let resp = req.call().map_err(|e| format!("网络请求失败: {e}"))?;
    let status = resp.status().as_u16();
    let mut reader = resp
        .into_body()
        .into_reader()
        .take((MAX_JSON_RESPONSE_BYTES + 1) as u64);
    let mut buf = Vec::new();
    reader
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取响应体失败: {e}"))?;
    if buf.len() > MAX_JSON_RESPONSE_BYTES {
        return Err("响应体积超过 256 KiB 安全上限".to_owned());
    }
    let parsed = serde_json::from_slice::<Value>(&buf)
        .map_err(|e| format!("接口返回非 JSON 数据 (HTTP {status}): {e}"))?;
    Ok((status, parsed))
}
