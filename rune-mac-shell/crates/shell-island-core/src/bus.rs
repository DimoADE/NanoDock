//! Unified action bus, high-priority alert banner queue, aggregated UI snapshot,
//! and decoupled service provider trait.

use serde::{Deserialize, Serialize};

use crate::ai::{AiAction, AiHubSnapshot};
use crate::daily::{DailyAction, DailyHealthSnapshot};
use crate::mail::{MailAction, MailSnapshot};
use crate::module::IslandModuleId;
use crate::sense::{
    AudioAppSessionEntry, LiveActivityEntry, SenseAction, SenseDevicesSnapshot, SysPerfSnapshot,
};
use crate::shelf::{ShelfAction, ShelfClipSnapshot};

/// Priority category for transient floating island banners (e.g. OTP when auto-avoiding).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IslandAlertKind {
    /// Highest priority: still surfaces briefly even when main island is auto-avoiding.
    OtpVerification,
    /// Coding Agent permission/question/plan request awaiting user decision.
    AiAgentApproval,
    MeetingReminder,
    PrivacyWarning,
    AiAgentDone,
    /// Long-running terminal command finished while its terminal was in the background.
    TerminalCommandDone,
    HealthReminder,
    ImMessage,
    InputHud,
    #[default]
    Info,
}

impl IslandAlertKind {
    pub const fn priority(self) -> u8 {
        match self {
            Self::OtpVerification => 100,
            Self::AiAgentApproval => 95,
            Self::PrivacyWarning => 90,
            Self::MeetingReminder => 80,
            Self::AiAgentDone => 70,
            Self::TerminalCommandDone => 65,
            Self::HealthReminder => 60,
            Self::ImMessage => 50,
            Self::InputHud => 40,
            Self::Info => 10,
        }
    }

    pub const fn pierces_avoidance(self) -> bool {
        matches!(
            self,
            Self::OtpVerification | Self::AiAgentApproval | Self::MeetingReminder
        )
    }
}

/// A transient alert banner surfaced on or alongside the island.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IslandAlertBanner {
    pub id: String,
    pub kind: IslandAlertKind,
    pub title: String,
    pub body: String,
    /// Optional quick-action button label (e.g. `复制 482910`, `切回终端`, `喝水 +250ml`).
    pub action_label: Option<String>,
    pub action_payload: Option<String>,
    pub ttl_secs: u32,
}

/// Unified command dispatched from pure Rune UI to `shell-app`'s `ModuleHub`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "module", content = "payload", rename_all = "snake_case")]
pub enum IslandAction {
    ToggleKeepExpanded,
    /// Seek active media session to normalized ratio in basis points (`0..=10000`).
    MediaSeekBps(u16),
    /// Set active media app (or fallback master) volume in percent (`0..=100`).
    MediaSetVolumePercent(u8),
    MediaToggleMute,
    /// Set a specific audio mixer app session's volume in percent (`0..=100`).
    MediaSetAppVolume { group_id: u64, percent: u8 },
    /// Toggle mute for a specific audio mixer app session.
    MediaToggleAppMute(u64),
    MediaToggleLyricsPanel,
    MediaToggleIslandLyrics,
    MediaAdjustLyricOffsetMs(i32),
    MediaRetryLyrics,
    MediaLaunchPlayer,
    Shelf(ShelfAction),
    Mail(MailAction),
    Daily(DailyAction),
    Ai(AiAction),
    Sense(SenseAction),
    DismissAlert(String),
    TriggerAlertAction { alert_id: String, payload: String },
}

/// Full aggregated read-only state pushed into `NanoIslandState` by `ModuleHub`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IslandHubSnapshot {
    pub shelf: ShelfClipSnapshot,
    pub mail: MailSnapshot,
    pub daily: DailyHealthSnapshot,
    pub ai: AiHubSnapshot,
    pub perf: SysPerfSnapshot,
    pub devices: SenseDevicesSnapshot,
    pub live_activities: Vec<LiveActivityEntry>,
    #[serde(default)]
    pub audio_sessions: Vec<AudioAppSessionEntry>,
    pub active_alert: Option<IslandAlertBanner>,
    /// Compact bar quick summary strings (clock/lunar/weather supplied by host).
    pub clock_text: String,
    pub lunar_short: String,
    pub weather_text: String,
    pub focus_remaining_text: String,
    pub album_accent_rgb: Option<[u8; 3]>,
}

/// Health summary reported by each decoupled service provider.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IslandServiceStatus {
    pub running: bool,
    pub healthy: bool,
    pub message: String,
}

/// Decoupled lifecycle contract implemented by every independent island service crate.
pub trait IslandServiceProvider: Send + Sync {
    fn module_id(&self) -> IslandModuleId;
    fn start(&self);
    fn stop(&self);
    fn status(&self) -> IslandServiceStatus;
    fn handle_action(&self, action: &IslandAction) -> bool;
}
