#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Decoupled 14-provider AI Quota Monitor & Local AI Coding Agent Watcher crate for NanoIsland v2.

pub mod account_store;
pub mod adapter;
pub mod agent_probe_win;
pub mod agent_watcher;
pub mod approval;
pub mod credentials;
pub mod providers;
pub mod secrets;
pub mod service;
mod worker;

pub use approval::{
    ApprovalCenter, HookTarget, detect_hook_install_status, focus_origin, is_origin_in_front,
    locate_bridge_executable, pick_terminal_window, toggle_hook_install,
};
pub use secrets::{SECRET_MASK, looks_secret, mask_secrets};

pub use adapter::{
    ALL_PROVIDERS, AdapterRegistry, AiAccountConfig, AiQuotaAdapter, QuotaQueryContext,
    format_duration_secs, format_reset_countdown, format_thousands, now_unix_secs,
    parse_reset_timestamp,
};
pub use agent_probe_win::{
    AGENT_THINKING_MTIME_SECS, ProcessAgentSpec, build_process_activity_hint,
    latest_activity_mtime_secs, probe_local_agent_activity,
};
pub use agent_watcher::{
    AgentHintSignal, AiAgentWatcher, ObservedWindow, agent_kind_label, classify_window,
    enumerate_top_level_windows, focus_agent_window, read_hint_files_in_dir,
};
pub use credentials::{
    AiSecretPayload, CREDENTIAL_TARGET_PREFIX, CredentialStore, EncryptedSessionEnvelope,
    MemoryCredentialStore, WindowsCredentialStore, credential_target_name,
    delete_windows_credential, dpapi_protect, dpapi_unprotect, read_encrypted_session_file,
    read_windows_credential, write_encrypted_session_file, write_windows_credential,
};
pub use providers::{
    AntigravityAdapter, ClaudeAdapter, CodexAdapter, DeepSeekAdapter, DoubaoAdapter,
    GeminiAdapter, GlmCodingPlanAdapter, GrokBotAdapter, KimiAdapter, KiroAdapter,
    MiniMaxCodingPlanAdapter, OpenCodeGoAdapter, ParsedRelayQuota, RelayCustomAdapter,
    RelayDialect, RelayUrlPolicy, WorkBuddyAdapter, agy_group_selector_for_account,
    antigravity_cli_state_dir, detect_relay_dialect, extract_json_f64, extract_json_path,
    find_agy_executable, find_codex_executable, is_blocked_ip, parse_agy_usage_json,
    parse_codex_cache_json, parse_relay_response, validate_relay_url,
};
pub use service::{
    AiHubService, DEFAULT_ACCOUNTS_FILE_NAME, default_accounts_storage_path,
    discover_local_ai_accounts,
};

#[cfg(test)]
mod agent_watcher_tests;
#[cfg(test)]
mod tests;
