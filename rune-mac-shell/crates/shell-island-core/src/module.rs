//! Module identifiers, resident bar slots, skin presets, and page metadata.

use serde::{Deserialize, Serialize};

/// Canonical identifier for every built-in or plugin page inside NanoIsland.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum IslandModuleId {
    Media,
    ShelfClip,
    Mail,
    Daily,
    Ai,
    Performance,
    Devices,
    Messages,
    Network,
    Plugin(String),
}

impl IslandModuleId {
    /// Stable string key used in preferences, page ordering, and UI element keys.
    pub fn key(&self) -> String {
        match self {
            Self::Media => "__media__".to_owned(),
            Self::ShelfClip => "__shelf_clip__".to_owned(),
            Self::Mail => "__mail__".to_owned(),
            Self::Daily => "__daily__".to_owned(),
            Self::Ai => "__ai__".to_owned(),
            Self::Performance => "__performance__".to_owned(),
            Self::Devices => "__devices__".to_owned(),
            Self::Messages => "__messages__".to_owned(),
            Self::Network => "__network__".to_owned(),
            Self::Plugin(id) => format!("plugin:{id}"),
        }
    }

    /// Parses a persisted string key back into [`IslandModuleId`].
    pub fn from_key(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        match trimmed {
            "__media__" => Some(Self::Media),
            "__shelf_clip__" => Some(Self::ShelfClip),
            "__mail__" => Some(Self::Mail),
            "__daily__" => Some(Self::Daily),
            "__ai__" => Some(Self::Ai),
            "__performance__" => Some(Self::Performance),
            "__devices__" => Some(Self::Devices),
            "__messages__" => Some(Self::Messages),
            "__network__" => Some(Self::Network),
            other => {
                let id = other.strip_prefix("plugin:").unwrap_or(other).trim();
                (!id.is_empty()).then(|| Self::Plugin(id.to_owned()))
            }
        }
    }
}

/// Default ordered built-in page keys grouped by cohesion & content volume.
pub const DEFAULT_PAGE_ORDER: &[&str] = &[
    "__media__",
    "__daily__",
    "__shelf_clip__",
    "__mail__",
    "__ai__",
    "__performance__",
    "__devices__",
    "__messages__",
];

/// Resident compact-capsule status slots (reorderable & toggleable, mirroring Daozai `bar_layout`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IslandResidentKind {
    Clock,
    Weather,
    AiQuota,
    MediaLyric,
    Focus,
    Performance,
    Bluetooth,
    ImUnread,
    Privacy,
    LiveActivity,
}

impl IslandResidentKind {
    pub const fn key(self) -> &'static str {
        match self {
            Self::Clock => "clock",
            Self::Weather => "weather",
            Self::AiQuota => "ai_quota",
            Self::MediaLyric => "media_lyric",
            Self::Focus => "focus",
            Self::Performance => "performance",
            Self::Bluetooth => "bluetooth",
            Self::ImUnread => "im_unread",
            Self::Privacy => "privacy",
            Self::LiveActivity => "live_activity",
        }
    }

    pub fn from_key(raw: &str) -> Option<Self> {
        match raw.trim() {
            "clock" => Some(Self::Clock),
            "weather" => Some(Self::Weather),
            "ai_quota" => Some(Self::AiQuota),
            "media_lyric" => Some(Self::MediaLyric),
            "focus" => Some(Self::Focus),
            "performance" => Some(Self::Performance),
            "bluetooth" => Some(Self::Bluetooth),
            "im_unread" => Some(Self::ImUnread),
            "privacy" => Some(Self::Privacy),
            "live_activity" => Some(Self::LiveActivity),
            _ => None,
        }
    }
}

/// Default compact-bar slot sequence.
pub const DEFAULT_RESIDENT_ORDER: &[IslandResidentKind] = &[
    IslandResidentKind::Privacy,
    IslandResidentKind::ImUnread,
    IslandResidentKind::Clock,
    IslandResidentKind::Weather,
    IslandResidentKind::AiQuota,
    IslandResidentKind::MediaLyric,
    IslandResidentKind::Focus,
    IslandResidentKind::Performance,
    IslandResidentKind::Bluetooth,
    IslandResidentKind::LiveActivity,
];

/// Four visual skins matching Daozai + NanoDock Liquid Glass identity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IslandSkinPreset {
    #[default]
    LiquidGlass,
    ObsidianOled,
    CreamWarm,
    FloatingCloud,
}

impl IslandSkinPreset {
    pub const fn from_pref(raw: u32) -> Self {
        match raw {
            1 => Self::ObsidianOled,
            2 => Self::CreamWarm,
            3 => Self::FloatingCloud,
            _ => Self::LiquidGlass,
        }
    }

    pub const fn to_pref(self) -> u32 {
        match self {
            Self::LiquidGlass => 0,
            Self::ObsidianOled => 1,
            Self::CreamWarm => 2,
            Self::FloatingCloud => 3,
        }
    }
}

/// Descriptive metadata for a registered island page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IslandPageMeta {
    pub id: IslandModuleId,
    pub title: String,
    pub badge_count: u32,
    pub accent_rgb: [u8; 3],
    pub enabled: bool,
}
