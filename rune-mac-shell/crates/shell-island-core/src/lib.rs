#![forbid(unsafe_code)]
#![cfg_attr(not(test), warn(clippy::too_many_lines))]
//! Pure, zero-Win32 domain contracts for NanoIsland v2 modular architecture.
//!
//! All decoupled island domain service crates (`shell-island-shelf`, `shell-island-mail`,
//! `shell-island-daily`, `shell-island-ai`, `shell-island-sense`) and the pure declarative
//! Rune UI (`shell-ui::island`) communicate exclusively through the snapshots, actions,
//! alerts, and provider traits defined here.

pub mod ai;
pub mod bridge_ipc;
pub mod bus;
pub mod daily;
pub mod mail;
pub mod module;
pub mod sense;
pub mod shelf;

pub use ai::{
    AgentApprovalCard, AgentApprovalChoice, AgentApprovalKind, AgentHookInstallStatus,
    AiAccountSummary, AiAction, AiAgentEntry, AiAgentKind, AiAgentStatus, AiHubSnapshot,
    AiProviderKind, AiQuotaBar, AiQuotaEntry, AiRelayScriptConfig, TerminalCommandNotice,
};
pub use bridge_ipc::{
    AgentHookEnvelope, BRIDGE_MAX_PAYLOAD_BYTES, BRIDGE_PROTOCOL_VERSION, BridgeAgentSource,
    BridgeFrame, BridgeProcessOrigin, BridgeRequest, BridgeResponse, CliActivityPhase,
    CliActivityUpdate, ShellFinishedReport, bridge_pipe_name_for_user, default_bridge_pipe_name,
    sanitize_bridge_text, sanitize_bridge_token,
};
pub use bus::{
    IslandAction, IslandAlertBanner, IslandAlertKind, IslandHubSnapshot, IslandServiceProvider,
    IslandServiceStatus,
};
pub use daily::{
    CalendarAccountSummary, CalendarEvent, CalendarProviderKind, DailyAction, DailyHealthSnapshot,
    HealthKind, HealthReminderConfig, HealthState, LunarInfo, TodoItem, TodoRepeatRule,
};
pub use mail::{
    MailAccountConfig, MailAccountSummary, MailAction, MailDetail, MailFilterMode,
    MailProviderKind, MailSnapshot, MailSummary, OtpCard,
};
pub use module::{
    DEFAULT_PAGE_ORDER, DEFAULT_RESIDENT_ORDER, IslandModuleId, IslandPageMeta,
    IslandResidentKind, IslandSkinPreset, expand_legacy_page_order,
};
pub use sense::{
    AudioAppSessionEntry, ImAppKind, ImUnreadEntry, LiveActivityEntry, LiveActivityKind,
    ListeningPortEntry, NetworkProxySummary, PrivacyIndicatorState, SenseAction,
    SenseDevicesSnapshot, SysPerfSnapshot, TopProcessEntry, WirelessDeviceEntry, WirelessTransport,
};
pub use shelf::{
    ClipboardItem, ClipboardKind, ShelfAction, ShelfClipSnapshot, ShelfFileEntry, ShelfSubTab,
};
