//! Decoupled 14-provider AI Quota Monitor & Local AI Coding Agent Watcher crate for NanoIsland v2.

pub mod adapter;
pub mod agent_watcher;
pub mod credentials;
pub mod providers;
pub mod service;

pub use adapter::{
    ALL_PROVIDERS, AdapterRegistry, AiAccountConfig, AiQuotaAdapter, QuotaQueryContext,
    format_duration_secs, format_reset_countdown, format_thousands, now_unix_secs,
    parse_reset_timestamp,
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
    RelayDialect, RelayUrlPolicy, WorkBuddyAdapter, detect_relay_dialect, extract_json_f64,
    extract_json_path, is_blocked_ip, parse_relay_response, validate_relay_url,
};
pub use service::{AiHubService, DEFAULT_ACCOUNTS_FILE_NAME, default_accounts_storage_path};

#[cfg(test)]
mod tests;
