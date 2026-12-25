//! Data contracts for the Multi-Account IMAP Mail & OTP Verification Code module.

use serde::{Deserialize, Serialize};

/// Built-in IMAP provider presets matching Daozai coverage plus Outlook and Custom IMAP.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MailProviderKind {
    #[default]
    Qq,
    NetEase163,
    NetEase126,
    TencentExmail,
    ICloud,
    Gmail,
    Outlook,
    CustomImap,
}

impl MailProviderKind {
    pub const fn default_host_port(self) -> (&'static str, u16) {
        match self {
            Self::Qq => ("imap.qq.com", 993),
            Self::NetEase163 => ("imap.163.com", 993),
            Self::NetEase126 => ("imap.126.com", 993),
            Self::TencentExmail => ("imap.exmail.qq.com", 993),
            Self::ICloud => ("imap.mail.me.com", 993),
            Self::Gmail => ("imap.gmail.com", 993),
            Self::Outlook => ("outlook.office365.com", 993),
            Self::CustomImap => ("", 993),
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Qq => "QQ 邮箱",
            Self::NetEase163 => "163 邮箱",
            Self::NetEase126 => "126 邮箱",
            Self::TencentExmail => "腾讯企业邮",
            Self::ICloud => "iCloud",
            Self::Gmail => "Gmail",
            Self::Outlook => "Outlook",
            Self::CustomImap => "自定义 IMAP",
        }
    }

    /// Returns `true` when Microsoft/provider policy requires OAuth2 instead of static passwords.
    pub const fn requires_oauth2(self) -> bool {
        matches!(self, Self::Outlook)
    }

    /// Official webmail / security page URL where the user enables IMAP and generates an app
    /// password or authorization code (aligned with Daozai's quick-jump onboarding links).
    pub const fn setup_url(self) -> Option<&'static str> {
        match self {
            Self::Qq => Some("https://mail.qq.com/"),
            Self::NetEase163 => Some("https://mail.163.com/"),
            Self::NetEase126 => Some("https://mail.126.com/"),
            Self::Gmail => Some("https://myaccount.google.com/apppasswords"),
            Self::Outlook => Some("https://account.microsoft.com/security"),
            Self::ICloud => Some("https://account.apple.com/"),
            Self::TencentExmail => Some("https://exmail.qq.com/"),
            Self::CustomImap => None,
        }
    }
}

/// Non-secret account view model rendered in the Component Library Mail configuration panel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailAccountSummary {
    pub account_id: String,
    pub label: String,
    pub provider: MailProviderKind,
    pub email: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub use_windows_proxy: bool,
    pub enabled: bool,
    pub status_text: String,
    pub healthy: bool,
}

/// Non-secret account metadata persisted in settings (passwords live only in Windows Vault / DPAPI).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailAccountConfig {
    pub account_id: String,
    pub label: String,
    pub provider: MailProviderKind,
    pub email: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub username: String,
    pub use_windows_proxy: bool,
    pub enabled: bool,
}

impl Default for MailAccountConfig {
    fn default() -> Self {
        Self {
            account_id: String::new(),
            label: String::new(),
            provider: MailProviderKind::Qq,
            email: String::new(),
            imap_host: "imap.qq.com".to_owned(),
            imap_port: 993,
            username: String::new(),
            use_windows_proxy: false,
            enabled: true,
        }
    }
}

/// Filter view inside the Mail page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MailFilterMode {
    #[default]
    All,
    Unread,
    Trash,
}

/// Highlighted OTP verification code card extracted from a recent incoming email.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtpCard {
    pub mail_id: String,
    pub account_id: String,
    pub code: String,
    pub sender: String,
    pub subject: String,
    pub received_unix_secs: i64,
    /// Remaining seconds before auto-masking (30 / 60 / 300s policy).
    pub auto_hide_remaining_secs: u32,
    pub masked: bool,
}

/// Compact row summary shown in the island mail list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailSummary {
    pub mail_id: String,
    pub account_id: String,
    pub account_label: String,
    pub uid: u32,
    pub sender: String,
    pub subject: String,
    pub snippet: String,
    pub received_unix_secs: i64,
    pub unread: bool,
    pub in_trash: bool,
    pub otp_code: Option<String>,
    pub has_calendar_invite: bool,
    pub invite_ignored: bool,
}

/// Sanitized full mail detail (remote tracking images blocked by default).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailDetail {
    pub mail_id: String,
    pub sender: String,
    pub subject: String,
    pub received_text: String,
    pub paragraphs: Vec<String>,
    pub links: Vec<(String, String)>,
    pub otp_code: Option<String>,
    pub has_calendar_invite: bool,
}

const fn default_true() -> bool {
    true
}

/// Read-only UI snapshot emitted by `shell-island-mail`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailSnapshot {
    pub connected_accounts: u32,
    pub unread_count: u32,
    pub filter: MailFilterMode,
    pub active_otp: Option<OtpCard>,
    pub messages: Vec<MailSummary>,
    pub selected_detail: Option<MailDetail>,
    pub sync_actions_to_server: bool,
    pub otp_only_notify: bool,
    /// Whether quick OTP extraction & highlight card is enabled.
    #[serde(default = "default_true")]
    pub otp_enabled: bool,
    pub last_sync_status: String,
}

/// User actions emitted by the Mail & OTP UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", content = "payload", rename_all = "snake_case")]
pub enum MailAction {
    RefreshAll,
    SetFilter(MailFilterMode),
    CopyOtp(String),
    RevealOtp(String),
    OpenMessage(String),
    CloseDetail,
    OpenFullReaderWindow(String),
    ToggleRead(String),
    MarkAllRead,
    MoveToTrash(String),
    RestoreFromTrash(String),
    IgnoreInvite(String),
    RestoreInvite(String),
    OpenLink(String),
}
