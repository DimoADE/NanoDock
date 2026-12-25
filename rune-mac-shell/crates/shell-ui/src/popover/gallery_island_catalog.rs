//! Pure 1:1 category metadata for the 14 dedicated NanoIsland v3 pages shown in `gallery_window`.
//!
//! Full page-order mutation helpers, forms, cards, and live preview views live in Tier 3
//! `feat-island::ui::gallery` to keep `shell-ui` (Tier 1) strictly decoupled from feature crates.
#![forbid(unsafe_code)]

use macos_kit::icons::MacIcon;
use nano_i18n::island::IslandCardCategory;
use rune::Icon;

use crate::UiLocale;

/// All 14 dedicated built-in NanoIsland v3 islands mapped strictly 1:1 to sidebar entries,
/// configuration panels, and live carousel pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IslandCatalogCategory {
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
}

impl IslandCatalogCategory {
    /// Canonical ordered list of all 14 real NanoIsland pages.
    pub const ALL: [Self; 14] = [
        Self::Media,
        Self::Calendar,
        Self::Todos,
        Self::Health,
        Self::Shelf,
        Self::Clipboard,
        Self::Mail,
        Self::AiQuota,
        Self::AiAgents,
        Self::Performance,
        Self::Devices,
        Self::Network,
        Self::Messages,
        Self::Privacy,
    ];

    const fn to_i18n(self) -> IslandCardCategory {
        match self {
            Self::Media => IslandCardCategory::Media,
            Self::Calendar => IslandCardCategory::Calendar,
            Self::Todos => IslandCardCategory::Todos,
            Self::Health => IslandCardCategory::Health,
            Self::Shelf => IslandCardCategory::Shelf,
            Self::Clipboard => IslandCardCategory::Clipboard,
            Self::Mail => IslandCardCategory::Mail,
            Self::AiQuota => IslandCardCategory::AiQuota,
            Self::AiAgents => IslandCardCategory::AiAgents,
            Self::Performance => IslandCardCategory::Performance,
            Self::Devices => IslandCardCategory::Devices,
            Self::Network => IslandCardCategory::Network,
            Self::Messages => IslandCardCategory::Messages,
            Self::Privacy => IslandCardCategory::Privacy,
        }
    }

    pub const fn key_slug(self) -> &'static str {
        match self {
            Self::Media => "media",
            Self::Calendar => "calendar",
            Self::Todos => "todos",
            Self::Health => "health",
            Self::Shelf => "shelf",
            Self::Clipboard => "clipboard",
            Self::Mail => "mail",
            Self::AiQuota => "ai-quota",
            Self::AiAgents => "ai-agents",
            Self::Performance => "performance",
            Self::Devices => "devices",
            Self::Network => "network",
            Self::Messages => "messages",
            Self::Privacy => "privacy",
        }
    }

    pub const fn label(self, locale: UiLocale) -> &'static str {
        self.to_i18n().label(locale)
    }

    pub const fn short_label(self, locale: UiLocale) -> &'static str {
        self.to_i18n().short_label(locale)
    }

    pub const fn description(self, locale: UiLocale) -> &'static str {
        self.to_i18n().description(locale)
    }

    pub fn icon(self) -> &'static Icon {
        match self {
            Self::Media => &MacIcon::WAVEFORM_MUSIC,
            Self::Calendar => &MacIcon::CALENDAR_DAY,
            Self::Todos => &MacIcon::CHECKMARK_CIRCLE,
            Self::Health => &MacIcon::WATER_DROP,
            Self::Shelf => &MacIcon::SHELF_TRAY,
            Self::Clipboard => &MacIcon::CLIPBOARD_TEXT,
            Self::Mail => &MacIcon::MAIL_ENVELOPE,
            Self::AiQuota => &MacIcon::SPARKLES_AI,
            Self::AiAgents => &MacIcon::TERMINAL,
            Self::Performance => &MacIcon::CPU_PERF,
            Self::Devices => &MacIcon::HEADPHONES_BT,
            Self::Network => &MacIcon::SPEED_ARROW_UP_DOWN,
            Self::Messages => &MacIcon::MESSAGE_DOT,
            Self::Privacy => &MacIcon::SHIELD_PRIVACY,
        }
    }

    pub const fn accent_rgb(self) -> [u8; 3] {
        match self {
            Self::Media => [255, 55, 95],
            Self::Calendar => [175, 82, 222],
            Self::Todos => [16, 185, 129],
            Self::Health => [14, 165, 233],
            Self::Shelf => [10, 132, 255],
            Self::Clipboard => [56, 189, 248],
            Self::Mail => [234, 67, 53],
            Self::AiQuota => [99, 102, 241],
            Self::AiAgents => [139, 92, 246],
            Self::Performance => [48, 209, 88],
            Self::Devices => [10, 132, 255],
            Self::Network => [20, 184, 166],
            Self::Messages => [7, 193, 96],
            Self::Privacy => [255, 159, 10],
        }
    }

    /// Canonical built-in NanoIsland page ID (`__media__`, `__calendar__`, ...).
    pub const fn page_id(self) -> &'static str {
        match self {
            Self::Media => "__media__",
            Self::Calendar => "__calendar__",
            Self::Todos => "__todos__",
            Self::Health => "__health__",
            Self::Shelf => "__shelf__",
            Self::Clipboard => "__clipboard__",
            Self::Mail => "__mail__",
            Self::AiQuota => "__ai_quota__",
            Self::AiAgents => "__ai_agents__",
            Self::Performance => "__performance__",
            Self::Devices => "__devices__",
            Self::Network => "__network__",
            Self::Messages => "__messages__",
            Self::Privacy => "__privacy__",
        }
    }

    /// Alias of [`Self::page_id`] for preview routing clarity.
    pub const fn default_preview_page(self) -> &'static str {
        self.page_id()
    }

    /// Maps a canonical 14-island page ID back to its [`IslandCatalogCategory`].
    pub fn from_page_id(page_id: &str) -> Option<Self> {
        match page_id {
            "__media__" => Some(Self::Media),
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
            "__network__" => Some(Self::Network),
            "__messages__" => Some(Self::Messages),
            "__privacy__" => Some(Self::Privacy),
            _ => None,
        }
    }
}
