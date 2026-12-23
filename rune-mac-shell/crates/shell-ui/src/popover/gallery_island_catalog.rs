//! Categorized NanoIsland component catalog aligned 1:1 with the 8 real built-in NanoIsland
//! pages inside `gallery_window`.
#![forbid(unsafe_code)]

use macos_kit::icons::MacIcon;
use rune::Icon;
use shell_island_core::DEFAULT_PAGE_ORDER;

use crate::{
    UiLocale,
    island::{
        ISLAND_PAGE_AI, ISLAND_PAGE_DAILY, ISLAND_PAGE_DEVICES, ISLAND_PAGE_MAIL,
        ISLAND_PAGE_MEDIA, ISLAND_PAGE_MESSAGES, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_SHELF_CLIP,
    },
};

use super::gallery_island::GalleryIslandSettings;

/// Eight user-facing sidebar categories aligned 1:1 with the 8 real built-in NanoIsland pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IslandCatalogCategory {
    Media,
    Daily,
    ShelfClip,
    Mail,
    Ai,
    Performance,
    Devices,
    Messages,
}

impl IslandCatalogCategory {
    pub const ALL: [Self; 8] = [
        Self::Media,
        Self::Daily,
        Self::ShelfClip,
        Self::Mail,
        Self::Ai,
        Self::Performance,
        Self::Devices,
        Self::Messages,
    ];

    pub const fn key_slug(self) -> &'static str {
        match self {
            Self::Media => "media",
            Self::Daily => "daily",
            Self::ShelfClip => "shelf-clip",
            Self::Mail => "mail",
            Self::Ai => "ai",
            Self::Performance => "performance",
            Self::Devices => "devices",
            Self::Messages => "messages",
        }
    }

    pub const fn label(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Media, UiLocale::ZhCn) => "媒体与歌词",
            (Self::Media, UiLocale::ZhTw | UiLocale::ZhHk) => "媒體與歌詞",
            (Self::Media, UiLocale::EnUs) => "Media & Lyrics",
            (Self::Daily, UiLocale::ZhCn) => "日程与健康",
            (Self::Daily, UiLocale::ZhTw) => "行程與健康",
            (Self::Daily, UiLocale::ZhHk) => "日程與健康",
            (Self::Daily, UiLocale::EnUs) => "Daily & Health",
            (Self::ShelfClip, UiLocale::ZhCn) => "置物与剪贴板",
            (Self::ShelfClip, UiLocale::ZhTw | UiLocale::ZhHk) => "暫存架與剪貼簿",
            (Self::ShelfClip, UiLocale::EnUs) => "Shelf & Clipboard",
            (Self::Mail, UiLocale::ZhCn) => "邮箱与验证码",
            (Self::Mail, UiLocale::ZhTw) => "信箱與驗證碼",
            (Self::Mail, UiLocale::ZhHk) => "電郵與驗證碼",
            (Self::Mail, UiLocale::EnUs) => "Mail & OTP",
            (Self::Ai, UiLocale::ZhCn) => "AI 额度与 Token",
            (Self::Ai, UiLocale::ZhTw | UiLocale::ZhHk) => "AI 額度與 Token",
            (Self::Ai, UiLocale::EnUs) => "AI Quota & Tokens",
            (Self::Performance, UiLocale::ZhCn) => "系统性能",
            (Self::Performance, UiLocale::ZhTw | UiLocale::ZhHk) => "系統效能",
            (Self::Performance, UiLocale::EnUs) => "Performance",
            (Self::Devices, UiLocale::ZhCn) => "蓝牙与网络",
            (Self::Devices, UiLocale::ZhTw) => "藍牙與網路",
            (Self::Devices, UiLocale::ZhHk) => "藍牙與網絡",
            (Self::Devices, UiLocale::EnUs) => "Bluetooth & Network",
            (Self::Messages, UiLocale::ZhCn) => "消息与隐私",
            (Self::Messages, UiLocale::ZhTw) => "訊息與隱私",
            (Self::Messages, UiLocale::ZhHk) => "訊息與私隱",
            (Self::Messages, UiLocale::EnUs) => "Messages & Privacy",
        }
    }

    /// Compact label used in pagination pills inside the right live preview pane.
    pub const fn short_label(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Media, UiLocale::ZhCn) => "媒体",
            (Self::Media, UiLocale::ZhTw | UiLocale::ZhHk) => "媒體",
            (Self::Media, UiLocale::EnUs) => "Media",
            (Self::Daily, UiLocale::ZhCn) => "日程",
            (Self::Daily, UiLocale::ZhTw) => "行程",
            (Self::Daily, UiLocale::ZhHk) => "日程",
            (Self::Daily, UiLocale::EnUs) => "Daily",
            (Self::ShelfClip, UiLocale::ZhCn) => "置物",
            (Self::ShelfClip, UiLocale::ZhTw | UiLocale::ZhHk) => "暫存",
            (Self::ShelfClip, UiLocale::EnUs) => "Shelf",
            (Self::Mail, UiLocale::ZhCn) => "邮箱",
            (Self::Mail, UiLocale::ZhTw) => "信箱",
            (Self::Mail, UiLocale::ZhHk) => "電郵",
            (Self::Mail, UiLocale::EnUs) => "Mail",
            (Self::Ai, _) => "AI",
            (Self::Performance, UiLocale::ZhCn) => "性能",
            (Self::Performance, UiLocale::ZhTw | UiLocale::ZhHk) => "效能",
            (Self::Performance, UiLocale::EnUs) => "Perf",
            (Self::Devices, UiLocale::ZhCn) => "连接",
            (Self::Devices, UiLocale::ZhTw | UiLocale::ZhHk) => "連線",
            (Self::Devices, UiLocale::EnUs) => "Net/BT",
            (Self::Messages, UiLocale::ZhCn) => "消息",
            (Self::Messages, UiLocale::ZhTw | UiLocale::ZhHk) => "訊息",
            (Self::Messages, UiLocale::EnUs) => "IM",
        }
    }

    pub fn icon(self) -> &'static Icon {
        match self {
            Self::Media => &MacIcon::WAVEFORM_MUSIC,
            Self::Daily => &MacIcon::CALENDAR_DAY,
            Self::ShelfClip => &MacIcon::SHELF_TRAY,
            Self::Mail => &MacIcon::MAIL_ENVELOPE,
            Self::Ai => &MacIcon::SPARKLES_AI,
            Self::Performance => &MacIcon::CPU_PERF,
            Self::Devices => &MacIcon::HEADPHONES_BT,
            Self::Messages => &MacIcon::MESSAGE_DOT,
        }
    }

    pub const fn accent_rgb(self) -> [u8; 3] {
        match self {
            Self::Media => [255, 55, 95],
            Self::Daily => [175, 82, 222],
            Self::ShelfClip => [10, 132, 255],
            Self::Mail => [234, 67, 53],
            Self::Ai => [99, 102, 241],
            Self::Performance => [48, 209, 88],
            Self::Devices => [10, 132, 255],
            Self::Messages => [7, 193, 96],
        }
    }

    pub const fn default_preview_page(self) -> &'static str {
        match self {
            Self::Media => ISLAND_PAGE_MEDIA,
            Self::Daily => ISLAND_PAGE_DAILY,
            Self::ShelfClip => ISLAND_PAGE_SHELF_CLIP,
            Self::Mail => ISLAND_PAGE_MAIL,
            Self::Ai => ISLAND_PAGE_AI,
            Self::Performance => ISLAND_PAGE_PERFORMANCE,
            Self::Devices => ISLAND_PAGE_DEVICES,
            Self::Messages => ISLAND_PAGE_MESSAGES,
        }
    }

    /// Maps a canonical built-in NanoIsland page ID (`__media__`, `__devices__`, etc.) back to its
    /// matching sidebar catalog category.
    pub fn from_page_id(page_id: &str) -> Option<Self> {
        match page_id {
            ISLAND_PAGE_MEDIA => Some(Self::Media),
            ISLAND_PAGE_DAILY => Some(Self::Daily),
            ISLAND_PAGE_SHELF_CLIP => Some(Self::ShelfClip),
            ISLAND_PAGE_MAIL => Some(Self::Mail),
            ISLAND_PAGE_AI => Some(Self::Ai),
            ISLAND_PAGE_PERFORMANCE => Some(Self::Performance),
            ISLAND_PAGE_DEVICES => Some(Self::Devices),
            ISLAND_PAGE_MESSAGES => Some(Self::Messages),
            _ => None,
        }
    }

    /// Primary catalog card ensured when enabling this page directly from the page organizer.
    pub const fn primary_card_id(self) -> &'static str {
        match self {
            Self::Media => "basic.music",
            Self::Daily => "sched.calendar",
            Self::ShelfClip => "util.shelf",
            Self::Mail => "mail.otp",
            Self::Ai => "ai.quota",
            Self::Performance => "util.hardware",
            Self::Devices => "ctrl.bluetooth",
            Self::Messages => "msg.wechat",
        }
    }
}

/// Visual miniature specimen kind drawn inside each component library card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogPreviewKind {
    Music,
    Pomodoro,
    Alarm,
    Calendar,
    Weather,
    ImBadge,
    ScheduleTimeline,
    TodoChecklist,
    TaskIntegration,
    AiQuotaBar,
    AiTokenUsage,
    AiAgentPulse,
    DropShelf,
    ClipboardList,
    HardwareBars,
    SliderMeter,
    BluetoothPill,
    WifiSignal,
    MailInbox,
    OtpCode,
}

/// Static descriptor for a single addable NanoIsland card in the Widget Library.
#[derive(Clone, Copy)]
pub struct IslandCatalogCard {
    pub id: &'static str,
    pub category: IslandCatalogCategory,
    pub title_zh: &'static str,
    pub title_hant: &'static str,
    pub title_en: &'static str,
    pub subtitle_zh: &'static str,
    pub subtitle_hant: &'static str,
    pub subtitle_en: &'static str,
    pub sample_badge: &'static str,
    pub accent_rgb: [u8; 3],
    pub icon: &'static Icon,
    pub preview_kind: CatalogPreviewKind,
    pub preview_page_id: &'static str,
    pub preview_subtab: Option<u8>,
    pub linked_plugin_id: Option<&'static str>,
}

impl IslandCatalogCard {
    pub const fn title(&self, locale: UiLocale) -> &'static str {
        match locale {
            UiLocale::ZhCn => self.title_zh,
            UiLocale::ZhTw | UiLocale::ZhHk => self.title_hant,
            UiLocale::EnUs => self.title_en,
        }
    }

    pub const fn subtitle(&self, locale: UiLocale) -> &'static str {
        match locale {
            UiLocale::ZhCn => self.subtitle_zh,
            UiLocale::ZhTw | UiLocale::ZhHk => self.subtitle_hant,
            UiLocale::EnUs => self.subtitle_en,
        }
    }

    /// Returns a locale-appropriate miniature sample badge for the preview capsule.
    pub fn sample_badge_localized(&self, locale: UiLocale) -> &'static str {
        match (self.id, locale) {
            ("basic.calendar", UiLocale::EnUs) => "Solstice",
            ("basic.weather", UiLocale::EnUs) => "22° Clear",
            ("sched.feishu", UiLocale::ZhTw | UiLocale::ZhHk) => "飛書",
            ("sched.feishu", UiLocale::EnUs) => "Feishu",
            ("sched.dingtalk", UiLocale::ZhTw | UiLocale::ZhHk) => "釘釘",
            ("sched.dingtalk", UiLocale::EnUs) => "DingTalk",
            ("sched.wecom", UiLocale::EnUs) => "WeCom",
            ("ai.claude", UiLocale::ZhTw | UiLocale::ZhHk) => "執行中",
            ("ai.claude", UiLocale::EnUs) => "Running",
            ("ai.antigravity", UiLocale::EnUs) => "Done",
            ("ai.dimo", UiLocale::ZhTw | UiLocale::ZhHk) => "待確認",
            ("ai.dimo", UiLocale::EnUs) => "Pending",
            ("util.shelf", UiLocale::ZhTw | UiLocale::ZhHk) => "3 項",
            ("util.shelf", UiLocale::EnUs) => "3 files",
            ("util.clipboard", UiLocale::ZhTw | UiLocale::ZhHk) => "30 條",
            ("util.clipboard", UiLocale::EnUs) => "30 items",
            ("devices.privacy", UiLocale::ZhTw | UiLocale::ZhHk) => "守護中",
            ("devices.privacy", UiLocale::EnUs) => "Active",
            _ => self.sample_badge,
        }
    }
}

/// Default enabled catalog card IDs matching `shell_win32::DEFAULT_ISLAND_CATALOG_CARDS`.
pub const DEFAULT_CATALOG_CARD_IDS: &[&str] = &[
    "basic.music", "basic.pomodoro", "basic.calendar", "basic.weather",
    "msg.wechat", "msg.qq", "msg.feishu", "sched.calendar", "sched.todos",
    "ai.quota", "ai.claude", "ai.antigravity", "ai.dimo",
    "util.shelf", "util.clipboard", "util.hardware",
    "ctrl.volume", "ctrl.brightness", "ctrl.bluetooth", "ctrl.wifi",
    "mail.otp", "mail.qq",
];

/// Complete 36-card NanoIsland component catalog aligned 1:1 with the 7 real NanoIsland pages.
pub const ISLAND_CATALOG: &[IslandCatalogCard] = &[
    // 1. 媒体与歌词 (__media__)
    IslandCatalogCard {
        id: "basic.music", category: IslandCatalogCategory::Media,
        title_zh: "音乐与歌词", title_hant: "音樂與歌詞", title_en: "Music & Lyrics",
        subtitle_zh: "专辑封面、播放控制与实时同步歌词",
        subtitle_hant: "專輯封面、播放控制與即時同步歌詞",
        subtitle_en: "Now playing controls & live lyrics",
        sample_badge: "01:38", accent_rgb: [255, 55, 95], icon: &MacIcon::WAVEFORM_MUSIC,
        preview_kind: CatalogPreviewKind::Music, preview_page_id: ISLAND_PAGE_MEDIA,
        preview_subtab: None, linked_plugin_id: Some("desk_hub"),
    },
    IslandCatalogCard {
        id: "ctrl.volume", category: IslandCatalogCategory::Media,
        title_zh: "声音控制", title_hant: "聲音控制", title_en: "Volume Control",
        subtitle_zh: "系统音量胶囊提示、静音与快速调节",
        subtitle_hant: "系統音量膠囊提示、靜音與快速調整",
        subtitle_en: "Volume HUD pill & quick mute control",
        sample_badge: "68%", accent_rgb: [255, 55, 95], icon: &MacIcon::WAVEFORM_MUSIC,
        preview_kind: CatalogPreviewKind::SliderMeter, preview_page_id: ISLAND_PAGE_MEDIA,
        preview_subtab: None, linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ctrl.brightness", category: IslandCatalogCategory::Media,
        title_zh: "亮度控制", title_hant: "亮度控制", title_en: "Brightness Control",
        subtitle_zh: "显示器亮度灵动胶囊提示与平滑调节",
        subtitle_hant: "顯示器亮度動態膠囊提示與平滑調整",
        subtitle_en: "Display brightness pill & smooth HUD",
        sample_badge: "80%", accent_rgb: [255, 179, 0], icon: &MacIcon::SUN,
        preview_kind: CatalogPreviewKind::SliderMeter, preview_page_id: ISLAND_PAGE_MEDIA,
        preview_subtab: None, linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "basic.weather", category: IslandCatalogCategory::Media,
        title_zh: "常驻天气", title_hant: "常駐天氣", title_en: "Resident Weather",
        subtitle_zh: "常驻胶囊实时温度、降水与空气质量",
        subtitle_hant: "常駐膠囊即時溫度、降水與空氣品質",
        subtitle_en: "Compact bar temperature & AQI",
        sample_badge: "22° 晴", accent_rgb: [56, 189, 248], icon: &MacIcon::SUN,
        preview_kind: CatalogPreviewKind::Weather, preview_page_id: ISLAND_PAGE_MEDIA,
        preview_subtab: None, linked_plugin_id: Some("weather_air"),
    },
    // 2. 日程与健康 (__daily__)
    IslandCatalogCard {
        id: "basic.calendar", category: IslandCatalogCategory::Daily,
        title_zh: "月历与节气", title_hant: "月曆與節氣", title_en: "Calendar & Lunar",
        subtitle_zh: "月历视图、公历农历节气与倒数日",
        subtitle_hant: "月曆檢視、公曆農曆節氣與倒數日",
        subtitle_en: "Month grid, lunar terms & countdowns",
        sample_badge: "冬至", accent_rgb: [175, 82, 222], icon: &MacIcon::CALENDAR_DAY,
        preview_kind: CatalogPreviewKind::Calendar, preview_page_id: ISLAND_PAGE_DAILY,
        preview_subtab: Some(0), linked_plugin_id: Some("holidays_countdown"),
    },
    IslandCatalogCard {
        id: "sched.calendar", category: IslandCatalogCategory::Daily,
        title_zh: "日程安排", title_hant: "行程安排", title_en: "Daily Schedule",
        subtitle_zh: "当日时间线、跨天会议与提前提醒",
        subtitle_hant: "當日時間軸、跨天會議與提前提醒",
        subtitle_en: "Timeline view & meeting advance alerts",
        sample_badge: "15:30", accent_rgb: [139, 92, 246], icon: &MacIcon::CALENDAR_DAY,
        preview_kind: CatalogPreviewKind::ScheduleTimeline, preview_page_id: ISLAND_PAGE_DAILY,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "sched.todos", category: IslandCatalogCategory::Daily,
        title_zh: "待办清单", title_hant: "待辦清單", title_en: "Todo Checklist",
        subtitle_zh: "单次、每天及每周重复待办与提醒",
        subtitle_hant: "單次、每天及每週重複待辦與提醒",
        subtitle_en: "One-off, daily & weekly repeating todos",
        sample_badge: "2/5", accent_rgb: [16, 185, 129], icon: &MacIcon::CHECKMARK_CIRCLE,
        preview_kind: CatalogPreviewKind::TodoChecklist, preview_page_id: ISLAND_PAGE_DAILY,
        preview_subtab: Some(1), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "daily.health", category: IslandCatalogCategory::Daily,
        title_zh: "饮水与护眼健康", title_hant: "飲水與護眼健康", title_en: "Hydration & Eye Care",
        subtitle_zh: "每日饮水记录、久坐站立与 20-20-20 护眼",
        subtitle_hant: "每日飲水紀錄、久坐站立與 20-20-20 護眼",
        subtitle_en: "Water tracker, stand breaks & 20-20-20",
        sample_badge: "1250ml", accent_rgb: [16, 185, 129], icon: &MacIcon::WATER_DROP,
        preview_kind: CatalogPreviewKind::Alarm, preview_page_id: ISLAND_PAGE_DAILY,
        preview_subtab: Some(2), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "basic.pomodoro", category: IslandCatalogCategory::Daily,
        title_zh: "番茄时钟", title_hant: "番茄時鐘", title_en: "Pomodoro Timer",
        subtitle_zh: "专注计时、休息轮换与自动勿扰",
        subtitle_hant: "專注計時、休息輪換與自動勿擾",
        subtitle_en: "Focus sessions & break countdowns",
        sample_badge: "24:18", accent_rgb: [255, 149, 0], icon: &MacIcon::TIMER_RING,
        preview_kind: CatalogPreviewKind::Pomodoro, preview_page_id: ISLAND_PAGE_DAILY,
        preview_subtab: Some(2), linked_plugin_id: Some("focus_pomodoro"),
    },
    IslandCatalogCard {
        id: "basic.alarm", category: IslandCatalogCategory::Daily,
        title_zh: "健康与定时提醒", title_hant: "健康與定時提醒", title_en: "Alarm & Health Chime",
        subtitle_zh: "定时闹钟、饮水与久坐健康提醒",
        subtitle_hant: "定時鬧鐘、飲水與久坐健康提醒",
        subtitle_en: "Alarms, hydration & break chimes",
        sample_badge: "09:30", accent_rgb: [245, 158, 11], icon: &MacIcon::BELL,
        preview_kind: CatalogPreviewKind::Alarm, preview_page_id: ISLAND_PAGE_DAILY,
        preview_subtab: Some(2), linked_plugin_id: Some("world_clock"),
    },
    IslandCatalogCard {
        id: "sched.feishu", category: IslandCatalogCategory::Daily,
        title_zh: "飞书日历与任务", title_hant: "飛書行事曆與任務", title_en: "Feishu Tasks & Cal",
        subtitle_zh: "飞书日历与任务只读同步及会议直达",
        subtitle_hant: "飛書行事曆與任務唯讀同步及會議直達",
        subtitle_en: "Feishu calendar & task sync",
        sample_badge: "飞书", accent_rgb: [51, 112, 255], icon: &MacIcon::CALENDAR_DAY,
        preview_kind: CatalogPreviewKind::TaskIntegration, preview_page_id: ISLAND_PAGE_DAILY,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "sched.dingtalk", category: IslandCatalogCategory::Daily,
        title_zh: "钉钉日历与任务", title_hant: "釘釘行事曆與任務", title_en: "DingTalk Tasks & Cal",
        subtitle_zh: "钉钉日程、会议与待办任务聚合",
        subtitle_hant: "釘釘行程、會議與待辦任務整合",
        subtitle_en: "DingTalk calendar & task sync",
        sample_badge: "钉钉", accent_rgb: [0, 127, 255], icon: &MacIcon::CALENDAR_DAY,
        preview_kind: CatalogPreviewKind::TaskIntegration, preview_page_id: ISLAND_PAGE_DAILY,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "sched.wecom", category: IslandCatalogCategory::Daily,
        title_zh: "企微日历与任务", title_hant: "企微行事曆與任務", title_en: "WeCom Tasks & Cal",
        subtitle_zh: "企业微信日程同步与会议提醒合并",
        subtitle_hant: "企業微信行程同步與會議提醒合併",
        subtitle_en: "WeCom schedule & task sync",
        sample_badge: "企微", accent_rgb: [37, 99, 235], icon: &MacIcon::CALENDAR_DAY,
        preview_kind: CatalogPreviewKind::TaskIntegration, preview_page_id: ISLAND_PAGE_DAILY,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    // 3. 置物与剪贴板 (__shelf_clip__)
    IslandCatalogCard {
        id: "util.shelf", category: IslandCatalogCategory::ShelfClip,
        title_zh: "文件暂存架", title_hant: "檔案暫存架", title_en: "File Drop Shelf",
        subtitle_zh: "拖入暂存、一键打包 ZIP 与 NanoFiles 同步",
        subtitle_hant: "拖入暫存、一鍵封存 ZIP 與 NanoFiles 同步",
        subtitle_en: "Drag-drop staging, ZIP & NanoFiles sync",
        sample_badge: "3 项", accent_rgb: [10, 132, 255], icon: &MacIcon::SHELF_TRAY,
        preview_kind: CatalogPreviewKind::DropShelf, preview_page_id: ISLAND_PAGE_SHELF_CLIP,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "util.clipboard", category: IslandCatalogCategory::ShelfClip,
        title_zh: "剪贴板历史", title_hant: "剪貼簿歷史", title_en: "Clipboard History",
        subtitle_zh: "图文历史、置顶固定、离线 OCR 与防密跳过",
        subtitle_hant: "圖文歷史、釘選固定、離線 OCR 與防密略過",
        subtitle_en: "30-item text/image history, pins & OCR",
        sample_badge: "30 条", accent_rgb: [56, 189, 248], icon: &MacIcon::CLIPBOARD_TEXT,
        preview_kind: CatalogPreviewKind::ClipboardList, preview_page_id: ISLAND_PAGE_SHELF_CLIP,
        preview_subtab: Some(1), linked_plugin_id: Some("quick_translate"),
    },
    // 4. 邮箱与验证码 (__mail__)
    IslandCatalogCard {
        id: "mail.otp", category: IslandCatalogCategory::Mail,
        title_zh: "验证码卡片", title_hant: "驗證碼卡片", title_en: "OTP Code Card",
        subtitle_zh: "自动识别验证码、一键复制与定时脱敏隐藏",
        subtitle_hant: "自動辨識驗證碼、一鍵複製與定時遮蔽隱藏",
        subtitle_en: "Auto OTP extraction, 1-click copy & mask",
        sample_badge: "482910", accent_rgb: [255, 214, 10], icon: &MacIcon::KEY_OTP,
        preview_kind: CatalogPreviewKind::OtpCode, preview_page_id: ISLAND_PAGE_MAIL,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "mail.qq", category: IslandCatalogCategory::Mail,
        title_zh: "QQ 邮箱", title_hant: "QQ 信箱", title_en: "QQ Mail",
        subtitle_zh: "QQ 邮箱与腾讯企业邮授权码极速收信",
        subtitle_hant: "QQ 信箱與騰訊企業郵授權碼極速收信",
        subtitle_en: "QQ Mail & Exmail IMAP sync",
        sample_badge: "QQ", accent_rgb: [18, 183, 245], icon: &MacIcon::MAIL_ENVELOPE,
        preview_kind: CatalogPreviewKind::MailInbox, preview_page_id: ISLAND_PAGE_MAIL,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "mail.gmail", category: IslandCatalogCategory::Mail,
        title_zh: "谷歌邮箱 (Gmail)", title_hant: "Google 信箱 (Gmail)", title_en: "Gmail",
        subtitle_zh: "IMAP IDLE 实时收信，支持 Windows 代理",
        subtitle_hant: "IMAP IDLE 即時收信，支援 Windows 代理",
        subtitle_en: "IMAP IDLE inbox with proxy support",
        sample_badge: "Gmail", accent_rgb: [234, 67, 53], icon: &MacIcon::MAIL_ENVELOPE,
        preview_kind: CatalogPreviewKind::MailInbox, preview_page_id: ISLAND_PAGE_MAIL,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "mail.netease", category: IslandCatalogCategory::Mail,
        title_zh: "网易邮箱 (163/126)", title_hant: "網易信箱 (163/126)", title_en: "NetEase Mail",
        subtitle_zh: "163 / 126 邮箱授权码接入与正文阅读",
        subtitle_hant: "163 / 126 信箱授權碼接入與正文閱讀",
        subtitle_en: "163 / 126 IMAP sync & safe reader",
        sample_badge: "163", accent_rgb: [220, 38, 38], icon: &MacIcon::MAIL_ENVELOPE,
        preview_kind: CatalogPreviewKind::MailInbox, preview_page_id: ISLAND_PAGE_MAIL,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "mail.outlook", category: IslandCatalogCategory::Mail,
        title_zh: "Outlook 邮箱", title_hant: "Outlook 信箱", title_en: "Outlook Mail",
        subtitle_zh: "Outlook / Exchange 邮件与会议邀请接入",
        subtitle_hant: "Outlook / Exchange 郵件與會議邀請接入",
        subtitle_en: "Outlook inbox & calendar invite bridge",
        sample_badge: "Outlook", accent_rgb: [0, 120, 212], icon: &MacIcon::MAIL_ENVELOPE,
        preview_kind: CatalogPreviewKind::MailInbox, preview_page_id: ISLAND_PAGE_MAIL,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    // 5. AI 中心 (__ai__)
    IslandCatalogCard {
        id: "ai.quota", category: IslandCatalogCategory::Ai,
        title_zh: "订阅额度监控", title_hant: "訂閱額度監控", title_en: "Subscription Quotas",
        subtitle_zh: "多账号 5h / 周额度进度与重置倒计时",
        subtitle_hant: "多帳號 5h / 週額度進度與重置倒數",
        subtitle_en: "5h / weekly quota bars & reset timers",
        sample_badge: "78%", accent_rgb: [99, 102, 241], icon: &MacIcon::SPARKLES_AI,
        preview_kind: CatalogPreviewKind::AiQuotaBar, preview_page_id: ISLAND_PAGE_AI,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ai.tokens", category: IslandCatalogCategory::Ai,
        title_zh: "Token 消耗记录", title_hant: "Token 消耗紀錄", title_en: "Token Usage & Balance",
        subtitle_zh: "DeepSeek / 中转站余额与 Token 统计",
        subtitle_hant: "DeepSeek / 中轉站餘額與 Token 統計",
        subtitle_en: "API balance & token consumption log",
        sample_badge: "128K", accent_rgb: [20, 184, 166], icon: &MacIcon::GAUGE_SPEED,
        preview_kind: CatalogPreviewKind::AiTokenUsage, preview_page_id: ISLAND_PAGE_AI,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ai.claude", category: IslandCatalogCategory::Ai,
        title_zh: "Claude Agent 状态", title_hant: "Claude Agent 狀態", title_en: "Claude Code",
        subtitle_zh: "Claude 额度缓存与审批/完工状态脉冲",
        subtitle_hant: "Claude 額度快取與核准/完工狀態脈衝",
        subtitle_en: "Claude usage & approval/done pulses",
        sample_badge: "运行中", accent_rgb: [217, 119, 87], icon: &MacIcon::SPARKLES_AI,
        preview_kind: CatalogPreviewKind::AiAgentPulse, preview_page_id: ISLAND_PAGE_AI,
        preview_subtab: Some(1), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ai.chatgpt", category: IslandCatalogCategory::Ai,
        title_zh: "ChatGPT / Codex", title_hant: "ChatGPT / Codex", title_en: "ChatGPT / Codex",
        subtitle_zh: "Codex / ChatGPT 额度与运行状态提示",
        subtitle_hant: "Codex / ChatGPT 額度與執行狀態提示",
        subtitle_en: "ChatGPT & Codex quota and run alerts",
        sample_badge: "92%", accent_rgb: [16, 163, 127], icon: &MacIcon::SPARKLES_AI,
        preview_kind: CatalogPreviewKind::AiAgentPulse, preview_page_id: ISLAND_PAGE_AI,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ai.antigravity", category: IslandCatalogCategory::Ai,
        title_zh: "Antigravity 状态", title_hant: "Antigravity 狀態", title_en: "Antigravity",
        subtitle_zh: "Antigravity 额度监控与任务完成提醒",
        subtitle_hant: "Antigravity 額度監控與任務完成提醒",
        subtitle_en: "Antigravity CLI quota & task alerts",
        sample_badge: "已完成", accent_rgb: [99, 102, 241], icon: &MacIcon::SPARKLES_AI,
        preview_kind: CatalogPreviewKind::AiAgentPulse, preview_page_id: ISLAND_PAGE_AI,
        preview_subtab: Some(1), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ai.dimo", category: IslandCatalogCategory::Ai,
        title_zh: "Dimo Agent 状态", title_hant: "Dimo Agent 狀態", title_en: "Dimo Agent",
        subtitle_zh: "Dimo 工作流、待审批与多 Agent 完工提醒",
        subtitle_hant: "Dimo 工作流、待核准與多 Agent 完工提醒",
        subtitle_en: "Dimo workflow & agent status alerts",
        sample_badge: "待确认", accent_rgb: [59, 130, 246], icon: &MacIcon::SPARKLES_AI,
        preview_kind: CatalogPreviewKind::AiAgentPulse, preview_page_id: ISLAND_PAGE_AI,
        preview_subtab: Some(1), linked_plugin_id: None,
    },
    // 6. 系统性能 (__performance__)
    IslandCatalogCard {
        id: "util.hardware", category: IslandCatalogCategory::Performance,
        title_zh: "硬件状态总览", title_hant: "硬體狀態總覽", title_en: "Hardware Telemetry",
        subtitle_zh: "CPU / GPU / 内存 / 磁盘实时负载监控",
        subtitle_hant: "CPU / GPU / 記憶體 / 磁碟即時負載監控",
        subtitle_en: "Live CPU, GPU, RAM & Disk gauges",
        sample_badge: "22%", accent_rgb: [48, 209, 88], icon: &MacIcon::CPU_PERF,
        preview_kind: CatalogPreviewKind::HardwareBars, preview_page_id: ISLAND_PAGE_PERFORMANCE,
        preview_subtab: Some(0), linked_plugin_id: Some("system_pulse"),
    },
    IslandCatalogCard {
        id: "perf.ports", category: IslandCatalogCategory::Performance,
        title_zh: "进程与开发端口", title_hant: "程序與開發埠", title_en: "Procs & Dev Ports",
        subtitle_zh: "高载进程排行与本地监听端口一键释放",
        subtitle_hant: "高負載程序排行與本機監聽埠一鍵釋放",
        subtitle_en: "Top processes & 1-click dev port release",
        sample_badge: ":5173", accent_rgb: [245, 158, 11], icon: &MacIcon::PORT_PLUG,
        preview_kind: CatalogPreviewKind::HardwareBars, preview_page_id: ISLAND_PAGE_PERFORMANCE,
        preview_subtab: Some(1), linked_plugin_id: None,
    },
    // 7. 蓝牙与网络 (__devices__)
    IslandCatalogCard {
        id: "ctrl.bluetooth", category: IslandCatalogCategory::Devices,
        title_zh: "无线外设电量", title_hant: "無線裝置電量", title_en: "Bluetooth & 2.4G Devices",
        subtitle_zh: "蓝牙耳机/键鼠与 2.4G 接收器电量监控",
        subtitle_hant: "藍牙耳機/鍵鼠與 2.4G 接收器電量監控",
        subtitle_en: "Bluetooth & 2.4G peripheral battery",
        sample_badge: "86%", accent_rgb: [10, 132, 255], icon: &MacIcon::HEADPHONES_BT,
        preview_kind: CatalogPreviewKind::BluetoothPill, preview_page_id: ISLAND_PAGE_DEVICES,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ctrl.wifi", category: IslandCatalogCategory::Devices,
        title_zh: "Wi-Fi 与网络代理", title_hant: "Wi-Fi 與網路代理", title_en: "Wi-Fi & Network Proxy",
        subtitle_zh: "实时网速、Wi-Fi 状态与 TUN 代理延迟",
        subtitle_hant: "即時網速、Wi-Fi 狀態與 TUN 代理延遲",
        subtitle_en: "Live throughput, Wi-Fi & TUN proxy",
        sample_badge: "TUN", accent_rgb: [48, 209, 88], icon: &MacIcon::SPEED_ARROW_UP_DOWN,
        preview_kind: CatalogPreviewKind::WifiSignal, preview_page_id: ISLAND_PAGE_DEVICES,
        preview_subtab: Some(1), linked_plugin_id: None,
    },
    // 8. 消息与隐私 (__messages__)
    IslandCatalogCard {
        id: "msg.wechat", category: IslandCatalogCategory::Messages,
        title_zh: "微信消息", title_hant: "微信訊息", title_en: "WeChat Alerts",
        subtitle_zh: "支持微信多开分开显示与托盘唤起",
        subtitle_hant: "支援微信多開分開顯示與系統匣喚起",
        subtitle_en: "Multi-instance WeChat unread alerts",
        sample_badge: "3", accent_rgb: [7, 193, 96], icon: &MacIcon::MESSAGE_DOT,
        preview_kind: CatalogPreviewKind::ImBadge, preview_page_id: ISLAND_PAGE_MESSAGES,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "msg.qq", category: IslandCatalogCategory::Messages,
        title_zh: "QQ 消息", title_hant: "QQ 訊息", title_en: "QQ Alerts",
        subtitle_zh: "QQ 未读红点提醒与一键切窗",
        subtitle_hant: "QQ 未讀紅點提醒與一鍵切窗",
        subtitle_en: "QQ unread badge & instant focus",
        sample_badge: "2", accent_rgb: [18, 183, 245], icon: &MacIcon::MESSAGE_DOT,
        preview_kind: CatalogPreviewKind::ImBadge, preview_page_id: ISLAND_PAGE_MESSAGES,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "msg.feishu", category: IslandCatalogCategory::Messages,
        title_zh: "飞书消息", title_hant: "飛書訊息", title_en: "Feishu Alerts",
        subtitle_zh: "飞书新消息脉冲提醒与一键跳转",
        subtitle_hant: "飛書新訊息脈衝提醒與一鍵跳轉",
        subtitle_en: "Feishu unread alerts & jump-to-window",
        sample_badge: "5", accent_rgb: [51, 112, 255], icon: &MacIcon::MESSAGE_DOT,
        preview_kind: CatalogPreviewKind::ImBadge, preview_page_id: ISLAND_PAGE_MESSAGES,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "msg.wecom", category: IslandCatalogCategory::Messages,
        title_zh: "企业微信消息", title_hant: "企業微信訊息", title_en: "WeCom Alerts",
        subtitle_zh: "企业微信新消息提示与快捷切换",
        subtitle_hant: "企業微信新訊息提示與快捷切換",
        subtitle_en: "WeCom workspace unread alerts",
        sample_badge: "1", accent_rgb: [43, 127, 255], icon: &MacIcon::MESSAGE_DOT,
        preview_kind: CatalogPreviewKind::ImBadge, preview_page_id: ISLAND_PAGE_MESSAGES,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "msg.dingtalk", category: IslandCatalogCategory::Messages,
        title_zh: "钉钉消息", title_hant: "釘釘訊息", title_en: "DingTalk Alerts",
        subtitle_zh: "钉钉消息闪动感知与快速直达",
        subtitle_hant: "釘釘訊息閃動感知與快速直達",
        subtitle_en: "DingTalk unread badge & quick focus",
        sample_badge: "4", accent_rgb: [0, 127, 255], icon: &MacIcon::MESSAGE_DOT,
        preview_kind: CatalogPreviewKind::ImBadge, preview_page_id: ISLAND_PAGE_MESSAGES,
        preview_subtab: Some(0), linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "devices.privacy", category: IslandCatalogCategory::Messages,
        title_zh: "硬件隐私守护", title_hant: "硬體隱私守護", title_en: "Hardware Privacy Guard",
        subtitle_zh: "摄像头、麦克风、屏幕共享占用指示与一键静音",
        subtitle_hant: "攝影機、麥克風、螢幕分享佔用指示與一鍵靜音",
        subtitle_en: "Camera, mic & screen share indicator + mute",
        sample_badge: "守护中", accent_rgb: [255, 159, 10], icon: &MacIcon::MIC_CAPSULE,
        preview_kind: CatalogPreviewKind::BluetoothPill, preview_page_id: ISLAND_PAGE_MESSAGES,
        preview_subtab: Some(1), linked_plugin_id: None,
    },
];

/// Looks up a catalog card by its stable ID.
pub fn find_catalog_card(id: &str) -> Option<&'static IslandCatalogCard> {
    ISLAND_CATALOG
        .iter()
        .find(|card| card.id.eq_ignore_ascii_case(id))
}

/// Returns all catalog cards matching an optional category filter and search query (including real
/// NanoIsland page names such as `"外设与消息"` or `"邮箱与验证码"`).
pub fn filter_catalog_cards(
    category: Option<IslandCatalogCategory>,
    query: &str,
    locale: UiLocale,
) -> Vec<&'static IslandCatalogCard> {
    let q = query.trim().to_ascii_lowercase();
    ISLAND_CATALOG
        .iter()
        .filter(|card| category.is_none_or(|c| card.category == c))
        .filter(|card| {
            if q.is_empty() {
                return true;
            }
            card.title(locale).to_ascii_lowercase().contains(&q)
                || card.subtitle(locale).to_ascii_lowercase().contains(&q)
                || card.title_zh.to_ascii_lowercase().contains(&q)
                || card.title_hant.to_ascii_lowercase().contains(&q)
                || card.title_en.to_ascii_lowercase().contains(&q)
                || card.category.label(locale).to_ascii_lowercase().contains(&q)
                || card.category.label(UiLocale::ZhCn).to_ascii_lowercase().contains(&q)
                || card.category.label(UiLocale::ZhTw).to_ascii_lowercase().contains(&q)
                || card.category.label(UiLocale::EnUs).to_ascii_lowercase().contains(&q)
                || card.preview_page_id.to_ascii_lowercase().contains(&q)
                || card.id.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

/// Returns the ordered 7 built-in NanoIsland page IDs from `settings.page_order`, appending any
/// missing built-in pages in canonical default order.
pub fn normalized_builtin_page_order(settings: &GalleryIslandSettings) -> Vec<String> {
    let mut ordered = Vec::with_capacity(DEFAULT_PAGE_ORDER.len());
    for id in &settings.page_order {
        if IslandCatalogCategory::from_page_id(id).is_some()
            && !ordered.iter().any(|existing| existing == id)
        {
            ordered.push(id.clone());
        }
    }
    for &id in DEFAULT_PAGE_ORDER {
        if !ordered.iter().any(|existing| existing == id) {
            ordered.push(id.to_owned());
        }
    }
    ordered
}

/// Returns `true` when the given built-in NanoIsland page is currently enabled in `settings`.
pub fn is_builtin_page_enabled(settings: &GalleryIslandSettings, page_id: &str) -> bool {
    match page_id {
        ISLAND_PAGE_MEDIA => {
            settings.show_media_lyrics || is_catalog_card_enabled(settings, "basic.music")
        }
        ISLAND_PAGE_SHELF_CLIP => settings.enable_shelf_clip,
        ISLAND_PAGE_MAIL => settings.enable_mail,
        ISLAND_PAGE_DAILY => settings.enable_daily,
        ISLAND_PAGE_AI => settings.enable_ai,
        ISLAND_PAGE_PERFORMANCE => settings.enable_performance,
        ISLAND_PAGE_DEVICES => settings.enable_devices,
        ISLAND_PAGE_MESSAGES => settings.enable_messages,
        _ => false,
    }
}

/// Toggles a built-in NanoIsland page on or off, synchronizing its module switch and ensuring at
/// least its primary catalog card is enabled when turned on.
pub fn toggle_builtin_page(settings: &mut GalleryIslandSettings, page_id: &str) -> bool {
    let next = !is_builtin_page_enabled(settings, page_id);
    match page_id {
        ISLAND_PAGE_MEDIA => {
            settings.show_media_lyrics = next;
            if next {
                if !is_catalog_card_enabled(settings, "basic.music") {
                    settings.enabled_catalog_cards.push("basic.music".to_owned());
                }
            } else {
                settings
                    .enabled_catalog_cards
                    .retain(|id| !id.eq_ignore_ascii_case("basic.music"));
            }
        }
        ISLAND_PAGE_SHELF_CLIP => settings.enable_shelf_clip = next,
        ISLAND_PAGE_MAIL => settings.enable_mail = next,
        ISLAND_PAGE_DAILY => settings.enable_daily = next,
        ISLAND_PAGE_AI => settings.enable_ai = next,
        ISLAND_PAGE_PERFORMANCE => settings.enable_performance = next,
        ISLAND_PAGE_DEVICES => {
            settings.enable_devices = next;
            settings.show_network_speed = next;
        }
        ISLAND_PAGE_MESSAGES => settings.enable_messages = next,
        _ => return false,
    }
    if next && let Some(cat) = IslandCatalogCategory::from_page_id(page_id) {
        let has_any_card = ISLAND_CATALOG
            .iter()
            .filter(|c| c.category == cat)
            .any(|c| is_catalog_card_enabled(settings, c.id));
        if !has_any_card {
            settings
                .enabled_catalog_cards
                .push(cat.primary_card_id().to_owned());
        }
    }
    next
}

/// Moves a built-in NanoIsland page up (`delta = -1`) or down (`delta = 1`) in `settings.page_order`.
pub fn move_builtin_page(settings: &mut GalleryIslandSettings, page_id: &str, delta: isize) -> bool {
    let mut order = normalized_builtin_page_order(settings);
    let Some(pos) = order.iter().position(|id| id == page_id) else {
        return false;
    };
    let next = pos as isize + delta;
    if next < 0 || (next as usize) >= order.len() {
        return false;
    }
    order.swap(pos, next as usize);
    settings.page_order = order;
    true
}

/// Returns `true` when `card_id` is currently mounted in `settings.enabled_catalog_cards`.
pub fn is_catalog_card_enabled(settings: &GalleryIslandSettings, card_id: &str) -> bool {
    settings
        .enabled_catalog_cards
        .iter()
        .any(|id| id.eq_ignore_ascii_case(card_id))
}

/// Toggles a single catalog card on or off, synchronizing linked backend module switches and any
/// plugin directly attached to `card_id`.
pub fn toggle_catalog_card(settings: &mut GalleryIslandSettings, card_id: &str) -> bool {
    let added = if let Some(pos) = settings
        .enabled_catalog_cards
        .iter()
        .position(|id| id.eq_ignore_ascii_case(card_id))
    {
        settings.enabled_catalog_cards.remove(pos);
        false
    } else {
        settings.enabled_catalog_cards.push(card_id.to_owned());
        true
    };
    if let Some(plugin_id) = find_catalog_card(card_id).and_then(|c| c.linked_plugin_id) {
        let exists = settings
            .mounted_plugins
            .iter()
            .position(|p| p.eq_ignore_ascii_case(plugin_id));
        match (added, exists) {
            (true, None) => settings.mounted_plugins.push(plugin_id.to_owned()),
            (false, Some(idx)) => {
                settings.mounted_plugins.remove(idx);
            }
            _ => {}
        }
    }
    sync_settings_from_catalog_cards_for_change(settings, Some(card_id));
    added
}

/// Moves an enabled catalog card up (`delta = -1`) or down (`delta = 1`) in display order.
pub fn move_catalog_card(settings: &mut GalleryIslandSettings, card_id: &str, delta: isize) -> bool {
    let Some(pos) = settings
        .enabled_catalog_cards
        .iter()
        .position(|id| id.eq_ignore_ascii_case(card_id))
    else {
        return false;
    };
    let next = pos as isize + delta;
    if next < 0 || (next as usize) >= settings.enabled_catalog_cards.len() {
        return false;
    }
    settings.enabled_catalog_cards.swap(pos, next as usize);
    true
}

/// Synchronizes high-level backend module switches from `enabled_catalog_cards`.
/// When `changed_card` is `Some(id)`, only switches owned by `id`'s bucket are updated so user
/// overrides in Settings (such as `show_resident_weather = false`) are never clobbered by toggling
/// an unrelated card.
pub fn sync_settings_from_catalog_cards_for_change(
    settings: &mut GalleryIslandSettings,
    changed_card: Option<&str>,
) {
    let has_any = |cards: &[String], ids: &[&str]| {
        ids.iter()
            .any(|id| cards.iter().any(|c| c.eq_ignore_ascii_case(id)))
    };
    let affects = |ids: &[&str]| {
        changed_card.is_none_or(|changed| ids.iter().any(|id| changed.eq_ignore_ascii_case(id)))
    };
    let cards = &settings.enabled_catalog_cards;

    const MEDIA_IDS: &[&str] = &["basic.music"];
    const WEATHER_IDS: &[&str] = &["basic.weather"];
    const PERF_IDS: &[&str] = &["util.hardware", "perf.ports"];
    const NET_IDS: &[&str] = &["ctrl.wifi"];
    const HUD_IDS: &[&str] = &["ctrl.volume", "ctrl.brightness", "ctrl.bluetooth"];
    const SHELF_IDS: &[&str] = &["util.shelf", "util.clipboard"];
    const MAIL_IDS: &[&str] = &["mail.gmail", "mail.qq", "mail.netease", "mail.outlook", "mail.otp"];
    const DAILY_IDS: &[&str] = &[
        "basic.pomodoro", "basic.alarm", "basic.calendar", "daily.health",
        "sched.calendar", "sched.todos", "sched.feishu", "sched.dingtalk", "sched.wecom",
    ];
    const AI_IDS: &[&str] = &[
        "ai.quota", "ai.tokens", "ai.chatgpt", "ai.claude", "ai.antigravity", "ai.dimo",
    ];
    const DEVICES_IDS: &[&str] = &["ctrl.bluetooth", "ctrl.wifi"];
    const MESSAGES_IDS: &[&str] = &[
        "msg.qq", "msg.wechat", "msg.feishu", "msg.wecom", "msg.dingtalk", "devices.privacy",
    ];

    if affects(MEDIA_IDS) {
        settings.show_media_lyrics = has_any(cards, MEDIA_IDS);
    }
    if affects(WEATHER_IDS) {
        settings.show_resident_weather = has_any(cards, WEATHER_IDS);
    }
    if affects(PERF_IDS) {
        settings.enable_performance = has_any(cards, PERF_IDS);
    }
    if affects(NET_IDS) {
        settings.show_network_speed = has_any(cards, NET_IDS);
    }
    if affects(HUD_IDS) {
        settings.show_system_hud = has_any(cards, HUD_IDS);
    }
    if affects(SHELF_IDS) {
        settings.enable_shelf_clip = has_any(cards, SHELF_IDS);
    }
    if affects(MAIL_IDS) {
        settings.enable_mail = has_any(cards, MAIL_IDS);
    }
    if affects(DAILY_IDS) {
        settings.enable_daily = has_any(cards, DAILY_IDS);
    }
    if affects(AI_IDS) {
        settings.enable_ai = has_any(cards, AI_IDS);
    }
    if affects(DEVICES_IDS) {
        settings.enable_devices = has_any(cards, DEVICES_IDS);
    }
    if affects(MESSAGES_IDS) {
        settings.enable_messages = has_any(cards, MESSAGES_IDS);
    }
}

/// Synchronizes all high-level backend module switches from `enabled_catalog_cards`.
pub fn sync_settings_from_catalog_cards(settings: &mut GalleryIslandSettings) {
    sync_settings_from_catalog_cards_for_change(settings, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_matches_all_seven_real_nano_island_pages_with_unique_ids() {
        let mut seen = std::collections::HashSet::new();
        for card in ISLAND_CATALOG {
            assert!(seen.insert(card.id), "duplicate catalog card id: {}", card.id);
            assert_eq!(
                card.preview_page_id,
                card.category.default_preview_page(),
                "card {} preview_page_id must match its category's real NanoIsland page",
                card.id
            );
        }
        for cat in IslandCatalogCategory::ALL {
            let cards = filter_catalog_cards(Some(cat), "", UiLocale::ZhCn);
            assert!(!cards.is_empty(), "category {cat:?} must not be empty");
            assert_eq!(
                IslandCatalogCategory::from_page_id(cat.default_preview_page()),
                Some(cat)
            );
        }
        // Searching real NanoIsland page titles ("蓝牙与网络", "消息与隐私", "AI 额度与 Token") must return cards.
        assert!(!filter_catalog_cards(None, "蓝牙与网络", UiLocale::ZhCn).is_empty());
        assert!(!filter_catalog_cards(None, "消息与隐私", UiLocale::ZhCn).is_empty());
        assert!(!filter_catalog_cards(None, "AI 额度与 Token", UiLocale::ZhCn).is_empty());
        assert!(!filter_catalog_cards(None, "邮箱与验证码", UiLocale::ZhCn).is_empty());
        assert!(!filter_catalog_cards(None, "置物与剪贴板", UiLocale::ZhCn).is_empty());
        for &default_id in DEFAULT_CATALOG_CARD_IDS {
            assert!(
                find_catalog_card(default_id).is_some(),
                "default catalog card id {default_id} must exist"
            );
        }
    }

    #[test]
    fn toggle_and_reorder_cards_and_pages_sync_correctly() {
        let mut settings = GalleryIslandSettings::default();
        assert!(is_catalog_card_enabled(&settings, "ai.dimo"));
        assert!(!toggle_catalog_card(&mut settings, "ai.dimo"));
        assert!(!is_catalog_card_enabled(&settings, "ai.dimo"));
        assert!(toggle_catalog_card(&mut settings, "ai.dimo"));
        assert!(is_catalog_card_enabled(&settings, "ai.dimo"));

        // Reorder built-in pages in page_order.
        assert_eq!(settings.page_order[0], ISLAND_PAGE_MEDIA);
        assert!(move_builtin_page(&mut settings, ISLAND_PAGE_DEVICES, -1));
        assert_eq!(settings.page_order[5], ISLAND_PAGE_DEVICES);
        assert!(!toggle_builtin_page(&mut settings, ISLAND_PAGE_MAIL));
        assert!(!settings.enable_mail);
        assert!(toggle_builtin_page(&mut settings, ISLAND_PAGE_MAIL));
        assert!(settings.enable_mail);

        // Moving the last enabled card up swaps it cleanly.
        let last_id = settings.enabled_catalog_cards.last().unwrap().clone();
        let len = settings.enabled_catalog_cards.len();
        assert!(move_catalog_card(&mut settings, &last_id, -1));
        assert_eq!(settings.enabled_catalog_cards[len - 2], last_id);
    }

    #[test]
    fn toggling_unrelated_card_preserves_resident_weather_override() {
        let mut settings = GalleryIslandSettings::default();
        assert!(is_catalog_card_enabled(&settings, "basic.weather"));
        settings.show_resident_weather = false;

        assert!(!toggle_catalog_card(&mut settings, "ai.dimo"));
        assert!(!settings.show_resident_weather);
        assert!(toggle_catalog_card(&mut settings, "ai.dimo"));
        assert!(!settings.show_resident_weather);

        assert!(!toggle_catalog_card(&mut settings, "basic.weather"));
        assert!(!settings.show_resident_weather);
        assert!(toggle_catalog_card(&mut settings, "basic.weather"));
        assert!(settings.show_resident_weather);
    }
}
