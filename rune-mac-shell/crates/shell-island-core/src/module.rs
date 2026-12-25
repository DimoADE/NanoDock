//! Module identifiers, resident bar slots, skin presets, and page metadata.

use serde::{Deserialize, Serialize};

/// Canonical identifier for every built-in or plugin page inside NanoIsland.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum IslandModuleId {
    Media,
    Calendar,
    Todos,
    Health,
    Shelf,
    Clipboard,
    Mail,
    AiQuota,
    AiAgents,
    Performance,
    Devices,
    Network,
    Messages,
    Privacy,
    /// Legacy combined identifiers kept for service-provider registration & v2 migration.
    ShelfClip,
    Daily,
    Ai,
    Plugin(String),
}

impl IslandModuleId {
    /// Stable string key used in preferences, page ordering, and UI element keys.
    pub fn key(&self) -> String {
        match self {
            Self::Media => "__media__".to_owned(),
            Self::Calendar => "__calendar__".to_owned(),
            Self::Todos => "__todos__".to_owned(),
            Self::Health => "__health__".to_owned(),
            Self::Shelf => "__shelf__".to_owned(),
            Self::Clipboard => "__clipboard__".to_owned(),
            Self::Mail => "__mail__".to_owned(),
            Self::AiQuota => "__ai_quota__".to_owned(),
            Self::AiAgents => "__ai_agents__".to_owned(),
            Self::Performance => "__performance__".to_owned(),
            Self::Devices => "__devices__".to_owned(),
            Self::Network => "__network__".to_owned(),
            Self::Messages => "__messages__".to_owned(),
            Self::Privacy => "__privacy__".to_owned(),
            Self::ShelfClip => "__shelf_clip__".to_owned(),
            Self::Daily => "__daily__".to_owned(),
            Self::Ai => "__ai__".to_owned(),
            Self::Plugin(id) => format!("plugin:{id}"),
        }
    }

    /// Parses a persisted string key back into [`IslandModuleId`].
    pub fn from_key(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        match trimmed {
            "__media__" | "media" => Some(Self::Media),
            "__calendar__" => Some(Self::Calendar),
            "__todos__" => Some(Self::Todos),
            "__health__" => Some(Self::Health),
            "__shelf__" => Some(Self::Shelf),
            "__clipboard__" => Some(Self::Clipboard),
            "__mail__" => Some(Self::Mail),
            "__ai_quota__" => Some(Self::AiQuota),
            "__ai_agents__" => Some(Self::AiAgents),
            "__performance__" => Some(Self::Performance),
            "__devices__" => Some(Self::Devices),
            "__network__" | "network" => Some(Self::Network),
            "__messages__" => Some(Self::Messages),
            "__privacy__" => Some(Self::Privacy),
            "__shelf_clip__" => Some(Self::ShelfClip),
            "__daily__" => Some(Self::Daily),
            "__ai__" => Some(Self::Ai),
            other => {
                let id = other.strip_prefix("plugin:").unwrap_or(other).trim();
                (!id.is_empty()).then(|| Self::Plugin(id.to_owned()))
            }
        }
    }
}

/// Default ordered 14 dedicated built-in NanoIsland page keys (v3 split architecture).
pub const DEFAULT_PAGE_ORDER: &[&str] = &[
    "__media__",
    "__calendar__",
    "__todos__",
    "__health__",
    "__shelf__",
    "__clipboard__",
    "__mail__",
    "__ai_quota__",
    "__ai_agents__",
    "__performance__",
    "__devices__",
    "__network__",
    "__messages__",
    "__privacy__",
];

/// Migrates legacy v2 combined page keys (`__daily__`, `__shelf_clip__`, `__ai__`) into their
/// dedicated v3 split keys in place while preserving user ordering, deduplicating entries, and
/// appending any missing built-in v3 page keys from [`DEFAULT_PAGE_ORDER`] in default order so
/// every one of the 14 dedicated islands remains addressable by its independent enable toggle.
pub fn expand_legacy_page_order(raw: &[String]) -> Vec<String> {
    let has_v3_split_keys = raw.iter().any(|k| {
        matches!(
            k.trim(),
            "__calendar__"
                | "__todos__"
                | "__health__"
                | "__shelf__"
                | "__clipboard__"
                | "__ai_quota__"
                | "__ai_agents__"
                | "__network__"
                | "__privacy__"
        )
    });
    let mut out = Vec::with_capacity(raw.len().max(DEFAULT_PAGE_ORDER.len()));
    let mut push_unique = |id: &str| {
        if !out
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(id))
        {
            out.push(id.to_owned());
        }
    };
    for entry in raw {
        match entry.trim() {
            "" => {}
            other if other.eq_ignore_ascii_case("desk_hub") => {}
            "__daily__" => {
                push_unique("__calendar__");
                push_unique("__todos__");
                push_unique("__health__");
            }
            "__shelf_clip__" => {
                push_unique("__shelf__");
                push_unique("__clipboard__");
            }
            "__ai__" => {
                push_unique("__ai_quota__");
                push_unique("__ai_agents__");
            }
            "__devices__" => {
                push_unique("__devices__");
                if !has_v3_split_keys {
                    push_unique("__network__");
                }
            }
            "__messages__" => {
                push_unique("__messages__");
                if !has_v3_split_keys {
                    push_unique("__privacy__");
                }
            }
            other => push_unique(other),
        }
    }
    for &builtin in DEFAULT_PAGE_ORDER {
        push_unique(builtin);
    }
    out
}

/// Resident compact-capsule status slots (reorderable & toggleable, mirroring Daozai `bar_layout`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IslandResidentKind {
    Pet,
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
            Self::Pet => "pet",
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
            "pet" => Some(Self::Pet),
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
    IslandResidentKind::Pet,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_legacy_page_order_appends_all_missing_builtin_keys() {
        let empty = expand_legacy_page_order(&[]);
        assert_eq!(empty.len(), DEFAULT_PAGE_ORDER.len());
        assert_eq!(
            empty,
            DEFAULT_PAGE_ORDER.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()
        );

        let partial = vec![
            "__mail__".to_owned(),
            "__ai_quota__".to_owned(),
            "desk_hub".to_owned(),
            "custom_plugin".to_owned(),
            "__MAIL__".to_owned(),
        ];
        let expanded = expand_legacy_page_order(&partial);
        assert_eq!(expanded.len(), DEFAULT_PAGE_ORDER.len() + 1);
        assert_eq!(&expanded[..3], &["__mail__", "__ai_quota__", "custom_plugin"]);
        for &builtin in DEFAULT_PAGE_ORDER {
            assert!(
                expanded.iter().any(|k| k == builtin),
                "missing builtin key {builtin} in {expanded:?}"
            );
        }
        assert!(!expanded.iter().any(|k| k.eq_ignore_ascii_case("desk_hub")));

        let legacy_v2 = vec![
            "__daily__".to_owned(),
            "__shelf_clip__".to_owned(),
            "__ai__".to_owned(),
        ];
        let migrated = expand_legacy_page_order(&legacy_v2);
        assert_eq!(migrated.len(), DEFAULT_PAGE_ORDER.len());
        assert_eq!(
            &migrated[..7],
            &[
                "__calendar__",
                "__todos__",
                "__health__",
                "__shelf__",
                "__clipboard__",
                "__ai_quota__",
                "__ai_agents__",
            ]
        );
    }
}
