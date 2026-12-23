//! Account metadata persistence and strictly read-only local AI CLI auto-discovery.

use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use shell_island_core::{AiAccountSummary, AiProviderKind, AiQuotaEntry};

use crate::adapter::{AiAccountConfig, now_unix_secs};
use crate::credentials::AiSecretPayload;
use crate::providers::antigravity_cli::{antigravity_cli_state_dir, find_agy_executable};
use crate::providers::local_clients::has_readable_local_cache;

/// Default JSON file name persisted under `%APPDATA%\rune-mac-shell\`.
pub const DEFAULT_ACCOUNTS_FILE_NAME: &str = "island_ai_accounts.json";

const ACCOUNTS_SCHEMA_VERSION: u32 = 1;

/// Returns the default persistence path (`%APPDATA%\rune-mac-shell\island_ai_accounts.json`).
pub fn default_accounts_storage_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("rune-mac-shell").join(DEFAULT_ACCOUNTS_FILE_NAME)
}

/// Returns `true` when `acc` is a purely auto-discovered local account without custom overrides.
pub(crate) fn is_pure_auto_discovered(acc: &AiAccountConfig) -> bool {
    acc.account_id.starts_with("auto:")
        && acc.local_cache_override.is_none()
        && acc.custom_endpoint.is_none()
        && acc.relay.is_none()
}

/// Returns `true` when a failed quota probe indicates the local AI client/cache is missing.
pub(crate) fn is_missing_local_agent_quota(entry: &AiQuotaEntry) -> bool {
    if entry.healthy || entry.primary_remaining_01.is_some() || !entry.quota_bars.is_empty() {
        return false;
    }
    let combined = format!(
        "{} {}",
        entry.primary_text.trim(),
        entry.error_hint.as_deref().unwrap_or("").trim()
    );
    const MISSING_MARKERS: &[&str] = &[
        "未检测到本地缓存",
        "未检测到",
        "未找到本机",
        "未找到",
        "未登录 / 未配置",
        "not found",
    ];
    MISSING_MARKERS.iter().any(|m| combined.contains(m))
}

/// Discovers locally installed & logged-in AI CLIs / readable quota caches without mutating files.
pub fn discover_local_ai_accounts() -> Vec<AiAccountConfig> {
    let mut discovered = Vec::new();
    let now = now_unix_secs();

    if find_agy_executable().is_some() && antigravity_cli_state_dir().is_some() {
        let mut antigravity = AiAccountConfig::with_id(
            "auto:antigravity",
            AiProviderKind::Antigravity,
            "Antigravity",
        );
        antigravity.pin_on_resident_bar = true;
        antigravity.custom_endpoint = None;
        discovered.push(antigravity);
    }

    if has_readable_local_cache(AiProviderKind::Claude, now) {
        discovered.push(AiAccountConfig::with_id(
            "auto:claude:local",
            AiProviderKind::Claude,
            "Claude 本地",
        ));
    }
    if has_readable_local_cache(AiProviderKind::Codex, now) {
        discovered.push(AiAccountConfig::with_id(
            "auto:codex:local",
            AiProviderKind::Codex,
            "Codex 本地",
        ));
    }
    if has_readable_local_cache(AiProviderKind::Kiro, now) {
        discovered.push(AiAccountConfig::with_id(
            "auto:kiro:local",
            AiProviderKind::Kiro,
            "Kiro 本地",
        ));
    }

    discovered
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct PersistedAiAccounts {
    #[serde(default = "default_accounts_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub accounts: Vec<AiAccountConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dismissed_auto_ids: Vec<String>,
}

const fn default_accounts_schema_version() -> u32 {
    ACCOUNTS_SCHEMA_VERSION
}

/// Consolidates legacy split `auto:antigravity:gemini` / `auto:antigravity:3p` accounts persisted
/// by older builds into a single unified `auto:antigravity` account so Antigravity renders as one
/// agent card with all 4 quota bars.
fn migrate_legacy_split_antigravity(envelope: &mut PersistedAiAccounts) {
    let has_split = envelope.accounts.iter().any(|a| {
        a.account_id == "auto:antigravity:gemini" || a.account_id == "auto:antigravity:3p"
    });
    if !has_split {
        return;
    }
    let already_unified = envelope
        .accounts
        .iter()
        .any(|a| a.account_id == "auto:antigravity");
    let any_pinned = envelope.accounts.iter().any(|a| {
        (a.account_id == "auto:antigravity:gemini" || a.account_id == "auto:antigravity:3p")
            && a.pin_on_resident_bar
    });
    let first_idx = envelope
        .accounts
        .iter()
        .position(|a| {
            a.account_id == "auto:antigravity:gemini" || a.account_id == "auto:antigravity:3p"
        })
        .unwrap_or(0);
    envelope.accounts.retain(|a| {
        a.account_id != "auto:antigravity:gemini" && a.account_id != "auto:antigravity:3p"
    });
    if !already_unified {
        let mut unified = AiAccountConfig::with_id(
            "auto:antigravity",
            AiProviderKind::Antigravity,
            "Antigravity",
        );
        unified.pin_on_resident_bar = any_pinned;
        unified.custom_endpoint = None;
        let idx = first_idx.min(envelope.accounts.len());
        envelope.accounts.insert(idx, unified);
    }
}

pub(crate) fn load_persisted_accounts_from_file(path: &Path) -> Result<PersistedAiAccounts, String> {
    if !path.exists() {
        return Ok(PersistedAiAccounts {
            schema_version: ACCOUNTS_SCHEMA_VERSION,
            accounts: Vec::new(),
            dismissed_auto_ids: Vec::new(),
        });
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("读取 AI 账号配置失败: {e}"))?;
    let mut envelope = if let Ok(env) = serde_json::from_str::<PersistedAiAccounts>(&raw) {
        env
    } else {
        let accounts = serde_json::from_str::<Vec<AiAccountConfig>>(&raw)
            .map_err(|e| format!("解析 AI 账号配置失败: {e}"))?;
        PersistedAiAccounts {
            schema_version: ACCOUNTS_SCHEMA_VERSION,
            accounts,
            dismissed_auto_ids: Vec::new(),
        }
    };
    migrate_legacy_split_antigravity(&mut envelope);
    Ok(envelope)
}

pub(crate) fn save_accounts_to_file(
    path: &Path,
    accounts: &[AiAccountConfig],
    dismissed_auto_ids: &[String],
) -> Result<(), String> {
    let envelope = PersistedAiAccounts {
        schema_version: ACCOUNTS_SCHEMA_VERSION,
        accounts: accounts.to_vec(),
        dismissed_auto_ids: dismissed_auto_ids.to_vec(),
    };
    let payload = serde_json::to_string_pretty(&envelope)
        .map_err(|e| format!("序列化 AI 账号配置失败: {e}"))?;
    write_atomic(path, payload.as_bytes())
}

/// Builds a non-secret [`AiAccountSummary`] for the Component Library AI configuration panel.
pub(crate) fn build_account_summary(
    acc: &AiAccountConfig,
    quota: Option<&AiQuotaEntry>,
) -> AiAccountSummary {
    let endpoint_url = acc
        .relay
        .as_ref()
        .map(|r| r.endpoint_url.trim())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            acc.custom_endpoint
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .map(ToOwned::to_owned)
        .or_else(|| {
            acc.local_cache_override
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
        })
        .unwrap_or_default();

    let (status_text, healthy) = match quota {
        Some(entry) if entry.healthy => (entry.primary_text.clone(), true),
        Some(entry) => (
            entry
                .error_hint
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| entry.primary_text.clone()),
            false,
        ),
        None if !acc.enabled => ("已停用".to_owned(), true),
        None => ("待刷新".to_owned(), true),
    };

    AiAccountSummary {
        account_id: acc.account_id.clone(),
        label: acc.label.clone(),
        provider: acc.provider,
        endpoint_url,
        enabled: acc.enabled,
        pin_on_resident_bar: acc.pin_on_resident_bar,
        auto_discovered: acc.account_id.starts_with("auto:"),
        status_text,
        healthy,
    }
}

/// Converts a raw Component Library secret input (API key, bearer token, or cookie string)
/// into a structured [`AiSecretPayload`].
pub(crate) fn build_secret_payload_from_input(raw: &str) -> AiSecretPayload {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed
        .strip_prefix("cookie:")
        .or_else(|| trimmed.strip_prefix("Cookie:"))
        .or_else(|| trimmed.strip_prefix("COOKIE:"))
    {
        return AiSecretPayload::with_session(Some(rest.trim().to_owned()), None);
    }
    if trimmed.contains('=') && trimmed.contains(';') && !trimmed.starts_with("sk-") {
        return AiSecretPayload::with_session(Some(trimmed.to_owned()), None);
    }
    AiSecretPayload::with_api_key(trimmed.to_owned())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 AI 配置目录失败: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    {
        let mut file = File::create(&tmp).map_err(|e| format!("创建临时 AI 配置文件失败: {e}"))?;
        file.write_all(bytes)
            .map_err(|e| format!("写入临时 AI 配置文件失败: {e}"))?;
        let _ = file.sync_all();
    }
    if fs::rename(&tmp, path).is_err() {
        fs::write(path, bytes).map_err(|e| format!("写入 AI 配置文件失败: {e}"))?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}
