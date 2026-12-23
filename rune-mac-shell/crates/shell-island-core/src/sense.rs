//! Data contracts for System Performance (NanoMonitor bridge), Developer Process/Port Quick-Fix,
//! Network Proxy Summary, Wireless Peripherals, IM Unread Micro-Alerts, Privacy Indicators,
//! and Global Live Activities.

use serde::{Deserialize, Serialize};

/// Supported IM applications for non-intrusive taskbar-flash / notification unread micro-alerts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImAppKind {
    #[default]
    WeChat,
    Qq,
    Feishu,
    DingTalk,
    WeCom,
}

impl ImAppKind {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::WeChat => "微信",
            Self::Qq => "QQ",
            Self::Feishu => "飞书",
            Self::DingTalk => "钉钉",
            Self::WeCom => "企业微信",
        }
    }
}

/// A single IM window/account unread indicator (supports multi-instance WeChat by `hwnd`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImUnreadEntry {
    pub id: String,
    pub app: ImAppKind,
    pub account_label: String,
    pub unread_count: u32,
    pub preview_text: Option<String>,
    pub target_hwnd: isize,
}

/// Real-time privacy hardware utilization state (Camera / Microphone / Screen Capture).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyIndicatorState {
    pub camera_active: bool,
    pub camera_process: Option<String>,
    pub mic_active: bool,
    pub mic_process: Option<String>,
    pub screen_share_active: bool,
    pub screen_share_process: Option<String>,
}

impl PrivacyIndicatorState {
    #[inline]
    pub const fn any_active(&self) -> bool {
        self.camera_active || self.mic_active || self.screen_share_active
    }
}

/// Wireless transport link kind for peripherals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WirelessTransport {
    #[default]
    Bluetooth,
    Receiver24Ghz,
}

/// Single Bluetooth or 2.4G receiver peripheral battery/connection entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WirelessDeviceEntry {
    pub device_id: String,
    pub name: String,
    pub category: String,
    pub transport: WirelessTransport,
    pub connected: bool,
    pub battery_percent: Option<u8>,
    pub low_battery: bool,
    pub pin_on_resident_bar: bool,
}

/// Top resource consumer row for the Performance -> Process quick view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TopProcessEntry {
    pub pid: u32,
    pub name: String,
    pub cpu_percent: f32,
    pub memory_mb: u32,
}

/// Active local listening TCP/UDP port for Developer Quick-Release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListeningPortEntry {
    pub protocol: String,
    pub port: u16,
    pub pid: u32,
    pub process_name: String,
}

/// Lightweight network exit & TUN proxy summary (bridged from Control Center).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkProxySummary {
    pub tun_active: bool,
    pub proxy_label: String,
    pub exit_region: String,
    pub latency_ms: Option<u32>,
    /// Active physical/OS network name (e.g. Wi-Fi SSID or Ethernet).
    #[serde(default)]
    pub network_name: String,
    /// Detected public exit IP address (e.g. `203.0.113.42`).
    #[serde(default)]
    pub public_ip: String,
    /// Detected geo-location of the exit IP (e.g. `香港 · HK`, `Tokyo, JP`).
    #[serde(default)]
    pub ip_location: String,
}

/// Live system telemetry snapshot bridged directly from `shell-sysmon` (zero duplicate polling).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SysPerfSnapshot {
    pub active_subtab: u8, // 0=Overview, 1=Processes/Ports, 2=Network/Proxy
    pub cpu_percent: f32,
    pub gpu_percent: f32,
    pub gpu_vram_text: String,
    pub memory_percent: f32,
    pub memory_text: String,
    pub disk_percent: f32,
    pub disk_io_text: String,
    pub down_kbps: f32,
    pub up_kbps: f32,
    pub top_processes: Vec<TopProcessEntry>,
    pub dev_ports: Vec<ListeningPortEntry>,
    pub proxy: NetworkProxySummary,
}

/// Ecosystem long-running background task surfaced as an island Live Activity ring.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveActivityKind {
    #[default]
    Archive,
    FileCopy,
    AppUpdate,
    AppClean,
}

/// Single live task progress entry in `LiveActivityBus`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveActivityEntry {
    pub task_id: String,
    pub kind: LiveActivityKind,
    pub title: String,
    pub detail: String,
    pub progress_01: f32,
    pub cancellable: bool,
}

/// Read-only snapshot for Wireless Peripherals, IM Unread, and Privacy Indicators.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SenseDevicesSnapshot {
    /// Active subtab for the Bluetooth & Network page (`0`=Wireless, `1`=Network/Proxy).
    pub active_subtab: u8,
    /// Active subtab for the Messages & Privacy page (`0`=Messages, `1`=Privacy).
    #[serde(default)]
    pub messages_subtab: u8,
    pub wireless_devices: Vec<WirelessDeviceEntry>,
    pub im_unreads: Vec<ImUnreadEntry>,
    pub privacy: PrivacyIndicatorState,
    pub caps_lock_on: bool,
    pub ime_label: String,
}

/// User actions emitted by Performance, Wireless, IM, Privacy, and Live Activity views.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SenseAction {
    SetPerfSubTab(u8),
    SetDevicesSubTab(u8),
    SetMessagesSubTab(u8),
    OpenNanoMonitor,
    ReleaseDevPort { pid: u32, port: u16 },
    FocusImWindow(isize),
    FocusImApp { app: ImAppKind, hwnd: isize },
    ClearImUnread(String),
    ClearAllImUnreads,
    ToggleWirelessPin(String),
    RefreshWireless,
    RefreshNetworkProxy,
    MuteMic,
    ToggleCaptureExclude,
    CancelLiveActivity(String),
}
