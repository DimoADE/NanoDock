//! Data contracts for the 13+ Provider AI Quota Monitor & Local AI Coding Agent Watcher.

use serde::{Deserialize, Serialize};

/// Supported AI subscription & API quota providers (full parity with Daozai + Relay scripts).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    #[default]
    Codex,
    Claude,
    Kimi,
    GrokBot,
    Gemini,
    GlmCodingPlan,
    WorkBuddy,
    DeepSeek,
    Kiro,
    Doubao,
    OpenCodeGo,
    MiniMaxCodingPlan,
    Antigravity,
    RelayCustom,
}

impl AiProviderKind {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::Claude => "Claude",
            Self::Kimi => "Kimi",
            Self::GrokBot => "Grok Bot",
            Self::Gemini => "Gemini",
            Self::GlmCodingPlan => "GLM Coding",
            Self::WorkBuddy => "WorkBuddy",
            Self::DeepSeek => "DeepSeek",
            Self::Kiro => "Kiro",
            Self::Doubao => "豆包",
            Self::OpenCodeGo => "OpenCode Go",
            Self::MiniMaxCodingPlan => "MiniMax",
            Self::Antigravity => "Antigravity",
            Self::RelayCustom => "中转站",
        }
    }

    pub const fn default_accent_rgb(self) -> [u8; 3] {
        match self {
            Self::Codex => [16, 163, 127],
            Self::Claude => [217, 119, 87],
            Self::Kimi => [59, 130, 246],
            Self::GrokBot => [168, 85, 247],
            Self::Gemini => [66, 133, 244],
            Self::GlmCodingPlan => [14, 165, 233],
            Self::WorkBuddy => [34, 197, 94],
            Self::DeepSeek => [79, 70, 229],
            Self::Kiro => [139, 92, 246],
            Self::Doubao => [244, 63, 94],
            Self::OpenCodeGo => [245, 158, 11],
            Self::MiniMaxCodingPlan => [236, 72, 153],
            Self::Antigravity => [99, 102, 241],
            Self::RelayCustom => [20, 184, 166],
        }
    }
}

/// Optional custom query rule for One API / New API / Sub2API / localhost relays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiRelayScriptConfig {
    pub endpoint_url: String,
    pub json_remaining_path: String,
    pub json_used_path: String,
    pub currency_symbol: String,
    pub allow_localhost: bool,
}

/// Structured single quota window progress bar rendered inside an [`AiQuotaEntry`] card
/// (e.g. `Gemini 5h`, `Gemini 1 week`, `Claude & GPT 5h`, `Claude & GPT 1 week`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiQuotaBar {
    pub label: String,
    pub remaining_01: f32,
    pub percent_text: String,
    #[serde(default)]
    pub reset_countdown_text: String,
    #[serde(default)]
    pub accent_rgb: Option<[u8; 3]>,
}

/// Normalized quota/balance card for a single configured AI account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AiQuotaEntry {
    pub account_id: String,
    pub provider: AiProviderKind,
    pub label: String,
    pub accent_rgb: [u8; 3],
    pub pin_on_resident_bar: bool,
    /// Primary remaining ratio `0.0..=1.0` (`None` if balance-only API like DeepSeek).
    pub primary_remaining_01: Option<f32>,
    /// Primary label (e.g. `5h 剩余 78%`, `余额 ¥42.50`, `剩余 1,240 积分`).
    pub primary_text: String,
    /// Secondary window or breakdown (e.g. `周额度 64% · 2h15m 重置`).
    pub secondary_text: String,
    pub reset_countdown_text: String,
    /// Optional structured multi-window bars rendered in a 2-column grid under a unified agent card.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quota_bars: Vec<AiQuotaBar>,
    pub healthy: bool,
    pub error_hint: Option<String>,
    pub updated_unix_secs: i64,
}

/// Local AI Coding Agent family monitored by `AiAgentWatcher`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiAgentKind {
    #[default]
    ClaudeCode,
    CodexCli,
    Cursor,
    Antigravity,
    Windsurf,
}

/// Live execution state of a detected local AI Coding Agent session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiAgentStatus {
    #[default]
    Idle,
    Thinking,
    NeedsApproval,
    Completed,
}

/// Single local AI agent instance surfaced in the island for instant window switching.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiAgentEntry {
    pub session_id: String,
    pub kind: AiAgentKind,
    pub title: String,
    pub workspace_name: String,
    pub status: AiAgentStatus,
    pub status_detail: String,
    pub target_hwnd: isize,
    pub updated_unix_secs: i64,
}

/// Non-secret AI account summary rendered in the Component Library AI Quota configuration panel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiAccountSummary {
    pub account_id: String,
    pub label: String,
    pub provider: AiProviderKind,
    pub endpoint_url: String,
    pub enabled: bool,
    pub pin_on_resident_bar: bool,
    pub auto_discovered: bool,
    pub status_text: String,
    pub healthy: bool,
}

/// Read-only UI snapshot emitted by `shell-island-ai`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AiHubSnapshot {
    pub active_subtab: u8, // 0=Quota, 1=Agents
    pub quotas: Vec<AiQuotaEntry>,
    pub agents: Vec<AiAgentEntry>,
    pub refreshing: bool,
}

/// User actions emitted by the AI Hub UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum AiAction {
    SetSubTab(u8),
    RefreshAll,
    RefreshAccount(String),
    ToggleResidentPin(String),
    FocusAgentWindow(isize),
    DismissCompletedAgent(String),
}
