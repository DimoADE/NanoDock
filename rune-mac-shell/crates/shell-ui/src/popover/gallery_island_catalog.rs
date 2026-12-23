//! 1:1 catalog of all 14 dedicated real NanoIsland v3 pages inside `gallery_window`.
#![forbid(unsafe_code)]

use macos_kit::icons::MacIcon;
use rune::Icon;
use shell_island_core::{DEFAULT_PAGE_ORDER, expand_legacy_page_order};

use crate::{
    UiLocale,
    island::{
        ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI_QUOTA, ISLAND_PAGE_CALENDAR, ISLAND_PAGE_CLIPBOARD,
        ISLAND_PAGE_DEVICES, ISLAND_PAGE_HEALTH, ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA,
        ISLAND_PAGE_MESSAGES, ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_PRIVACY,
        ISLAND_PAGE_SHELF, ISLAND_PAGE_TODOS,
    },
};

use super::gallery_island::GalleryIslandSettings;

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
        match (self, locale) {
            (Self::Media, UiLocale::ZhCn) => "媒体与歌词",
            (Self::Media, UiLocale::ZhTw | UiLocale::ZhHk) => "媒體與歌詞",
            (Self::Media, UiLocale::EnUs) => "Media & Lyrics",
            (Self::Calendar, UiLocale::ZhCn) => "日程",
            (Self::Calendar, UiLocale::ZhTw) => "行程",
            (Self::Calendar, UiLocale::ZhHk) => "日程",
            (Self::Calendar, UiLocale::EnUs) => "Calendar",
            (Self::Todos, UiLocale::ZhCn) => "待办",
            (Self::Todos, UiLocale::ZhTw | UiLocale::ZhHk) => "待辦",
            (Self::Todos, UiLocale::EnUs) => "Todos",
            (Self::Health, UiLocale::ZhCn) => "健康提醒",
            (Self::Health, UiLocale::ZhTw | UiLocale::ZhHk) => "健康提醒",
            (Self::Health, UiLocale::EnUs) => "Health Rhythm",
            (Self::Shelf, UiLocale::ZhCn) => "置物架",
            (Self::Shelf, UiLocale::ZhTw | UiLocale::ZhHk) => "暫存架",
            (Self::Shelf, UiLocale::EnUs) => "File Shelf",
            (Self::Clipboard, UiLocale::ZhCn) => "剪贴板",
            (Self::Clipboard, UiLocale::ZhTw | UiLocale::ZhHk) => "剪貼簿",
            (Self::Clipboard, UiLocale::EnUs) => "Clipboard",
            (Self::Mail, UiLocale::ZhCn) => "邮箱与验证码",
            (Self::Mail, UiLocale::ZhTw) => "信箱與驗證碼",
            (Self::Mail, UiLocale::ZhHk) => "電郵與驗證碼",
            (Self::Mail, UiLocale::EnUs) => "Mail & OTP",
            (Self::AiQuota, UiLocale::ZhCn) => "AI 额度",
            (Self::AiQuota, UiLocale::ZhTw | UiLocale::ZhHk) => "AI 額度",
            (Self::AiQuota, UiLocale::EnUs) => "AI Quota",
            (Self::AiAgents, UiLocale::ZhCn) => "Agent 看板",
            (Self::AiAgents, UiLocale::ZhTw | UiLocale::ZhHk) => "Agent 看板",
            (Self::AiAgents, UiLocale::EnUs) => "AI Agents",
            (Self::Performance, UiLocale::ZhCn) => "系统性能",
            (Self::Performance, UiLocale::ZhTw | UiLocale::ZhHk) => "系統效能",
            (Self::Performance, UiLocale::EnUs) => "Performance",
            (Self::Devices, UiLocale::ZhCn) => "无线设备",
            (Self::Devices, UiLocale::ZhTw | UiLocale::ZhHk) => "無線裝置",
            (Self::Devices, UiLocale::EnUs) => "Wireless Devices",
            (Self::Network, UiLocale::ZhCn) => "网络与代理",
            (Self::Network, UiLocale::ZhTw) => "網路與代理",
            (Self::Network, UiLocale::ZhHk) => "網絡與代理",
            (Self::Network, UiLocale::EnUs) => "Network & Proxy",
            (Self::Messages, UiLocale::ZhCn) => "IM 消息",
            (Self::Messages, UiLocale::ZhTw | UiLocale::ZhHk) => "IM 訊息",
            (Self::Messages, UiLocale::EnUs) => "IM Messages",
            (Self::Privacy, UiLocale::ZhCn) => "隐私守护",
            (Self::Privacy, UiLocale::ZhTw) => "隱私守護",
            (Self::Privacy, UiLocale::ZhHk) => "私隱守護",
            (Self::Privacy, UiLocale::EnUs) => "Privacy Guard",
        }
    }

    pub const fn short_label(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Media, UiLocale::ZhCn) => "媒体",
            (Self::Media, UiLocale::ZhTw | UiLocale::ZhHk) => "媒體",
            (Self::Media, UiLocale::EnUs) => "Media",
            (Self::Calendar, UiLocale::ZhCn) => "日程",
            (Self::Calendar, UiLocale::ZhTw) => "行程",
            (Self::Calendar, UiLocale::ZhHk) => "日程",
            (Self::Calendar, UiLocale::EnUs) => "Cal",
            (Self::Todos, UiLocale::ZhCn) => "待办",
            (Self::Todos, UiLocale::ZhTw | UiLocale::ZhHk) => "待辦",
            (Self::Todos, UiLocale::EnUs) => "Todos",
            (Self::Health, UiLocale::ZhCn | UiLocale::ZhTw | UiLocale::ZhHk) => "健康",
            (Self::Health, UiLocale::EnUs) => "Health",
            (Self::Shelf, UiLocale::ZhCn) => "置物",
            (Self::Shelf, UiLocale::ZhTw | UiLocale::ZhHk) => "暫存",
            (Self::Shelf, UiLocale::EnUs) => "Shelf",
            (Self::Clipboard, UiLocale::ZhCn) => "剪贴",
            (Self::Clipboard, UiLocale::ZhTw | UiLocale::ZhHk) => "剪貼",
            (Self::Clipboard, UiLocale::EnUs) => "Clip",
            (Self::Mail, UiLocale::ZhCn) => "邮箱",
            (Self::Mail, UiLocale::ZhTw) => "信箱",
            (Self::Mail, UiLocale::ZhHk) => "電郵",
            (Self::Mail, UiLocale::EnUs) => "Mail",
            (Self::AiQuota, _) => "AI",
            (Self::AiAgents, _) => "Agent",
            (Self::Performance, UiLocale::ZhCn) => "性能",
            (Self::Performance, UiLocale::ZhTw | UiLocale::ZhHk) => "效能",
            (Self::Performance, UiLocale::EnUs) => "Perf",
            (Self::Devices, UiLocale::ZhCn) => "外设",
            (Self::Devices, UiLocale::ZhTw | UiLocale::ZhHk) => "裝置",
            (Self::Devices, UiLocale::EnUs) => "BT",
            (Self::Network, UiLocale::ZhCn) => "网络",
            (Self::Network, UiLocale::ZhTw) => "網路",
            (Self::Network, UiLocale::ZhHk) => "網絡",
            (Self::Network, UiLocale::EnUs) => "Net",
            (Self::Messages, UiLocale::ZhCn) => "消息",
            (Self::Messages, UiLocale::ZhTw | UiLocale::ZhHk) => "訊息",
            (Self::Messages, UiLocale::EnUs) => "IM",
            (Self::Privacy, UiLocale::ZhCn) => "隐私",
            (Self::Privacy, UiLocale::ZhTw) => "隱私",
            (Self::Privacy, UiLocale::ZhHk) => "私隱",
            (Self::Privacy, UiLocale::EnUs) => "Guard",
        }
    }

    pub const fn description(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Media, UiLocale::ZhCn) => "播放控制、进度拖动、多行滚动歌词与岛上单行歌词",
            (Self::Media, UiLocale::ZhTw | UiLocale::ZhHk) => "播放控制、進度拖曳、多行捲動歌詞與島上單行歌詞",
            (Self::Media, UiLocale::EnUs) => "Playback controls, seekable progress, synced & compact lyrics",
            (Self::Calendar, UiLocale::ZhCn) => "飞书/企微/钉钉/iCloud 日历同步、月历农历与会议直达",
            (Self::Calendar, UiLocale::ZhTw | UiLocale::ZhHk) => "飛書/企微/釘釘/iCloud 行事曆同步、月曆農曆與會議直達",
            (Self::Calendar, UiLocale::EnUs) => "Feishu/WeCom/DingTalk/iCloud calendar sync & meeting join",
            (Self::Todos, UiLocale::ZhCn) => "快捷新建待办、重复周期提醒与专注勿扰联动",
            (Self::Todos, UiLocale::ZhTw | UiLocale::ZhHk) => "快速新增待辦、重複週期提醒與專注勿擾聯動",
            (Self::Todos, UiLocale::EnUs) => "Quick todo capture, repeating rules & focus DND",
            (Self::Health, UiLocale::ZhCn) => "每日饮水记录、久坐站立与 20-20-20 护眼节奏提醒",
            (Self::Health, UiLocale::ZhTw | UiLocale::ZhHk) => "每日飲水紀錄、久坐站立與 20-20-20 護眼節奏提醒",
            (Self::Health, UiLocale::EnUs) => "Hydration tracker, stand breaks & 20-20-20 eye care",
            (Self::Shelf, UiLocale::ZhCn) => "文件拖放暂存、一键打包 ZIP 与 NanoFiles 定位",
            (Self::Shelf, UiLocale::ZhTw | UiLocale::ZhHk) => "檔案拖放暫存、一鍵封存 ZIP 與 NanoFiles 定位",
            (Self::Shelf, UiLocale::EnUs) => "Drag-drop file staging, ZIP archive & NanoFiles reveal",
            (Self::Clipboard, UiLocale::ZhCn) => "文本、截图与文件历史记录，置顶固定与离线 OCR",
            (Self::Clipboard, UiLocale::ZhTw | UiLocale::ZhHk) => "文字、截圖與檔案歷史紀錄，釘選固定與離線 OCR",
            (Self::Clipboard, UiLocale::EnUs) => "Text, image & file clipboard history with pins & OCR",
            (Self::Mail, UiLocale::ZhCn) => "多账号 IMAP 实时收信、快捷验证码高亮卡片与一键复制",
            (Self::Mail, UiLocale::ZhTw | UiLocale::ZhHk) => "多帳號 IMAP 即時收信、快速驗證碼高亮卡片與一鍵複製",
            (Self::Mail, UiLocale::EnUs) => "Multi-account IMAP inbox & highlighted OTP code card",
            (Self::AiQuota, UiLocale::ZhCn) => "多模型订阅额度进度环、重置倒计时与常驻槽置顶",
            (Self::AiQuota, UiLocale::ZhTw | UiLocale::ZhHk) => "多模型訂閱額度進度環、重置倒數與常駐槽釘選",
            (Self::AiQuota, UiLocale::EnUs) => "Multi-provider AI quota rings, reset timers & bar pinning",
            (Self::AiAgents, UiLocale::ZhCn) => "监控本地 Claude Code / Codex / Antigravity / Cursor 运行状态",
            (Self::AiAgents, UiLocale::ZhTw | UiLocale::ZhHk) => "監控本機 Claude Code / Codex / Antigravity / Cursor 執行狀態",
            (Self::AiAgents, UiLocale::EnUs) => "Live local coding agent status & one-click window focus",
            (Self::Performance, UiLocale::ZhCn) => "CPU / GPU / 内存 / 磁盘实时负载与开发监听端口一键释放",
            (Self::Performance, UiLocale::ZhTw | UiLocale::ZhHk) => "CPU / GPU / 記憶體 / 磁碟即時負載與開發監聽埠一鍵釋放",
            (Self::Performance, UiLocale::EnUs) => "Hardware telemetry, top processes & dev port quick release",
            (Self::Devices, UiLocale::ZhCn) => "蓝牙耳机、键鼠与 2.4G 外设电量环与低电量预警",
            (Self::Devices, UiLocale::ZhTw | UiLocale::ZhHk) => "藍牙耳機、鍵鼠與 2.4G 周邊電量環與低電量預警",
            (Self::Devices, UiLocale::EnUs) => "Bluetooth & 2.4G peripheral battery rings & low alerts",
            (Self::Network, UiLocale::ZhCn) => "实时上下行网速、系统代理/TUN 状态与真实延迟采样",
            (Self::Network, UiLocale::ZhTw | UiLocale::ZhHk) => "即時上下行網速、系統代理/TUN 狀態與真實延遲採樣",
            (Self::Network, UiLocale::EnUs) => "Live throughput, TUN/system proxy status & RTT probe",
            (Self::Messages, UiLocale::ZhCn) => "微信/QQ/企微/飞书/钉钉未读提醒、侧翼胶囊与安全切窗",
            (Self::Messages, UiLocale::ZhTw | UiLocale::ZhHk) => "微信/QQ/企微/飛書/釘釘未讀提醒、側翼膠囊與安全切窗",
            (Self::Messages, UiLocale::EnUs) => "WeChat/QQ/WeCom/Feishu/DingTalk unread alerts & side-wing",
            (Self::Privacy, UiLocale::ZhCn) => "摄像头、麦克风与录屏占用监控、一键静音与防截屏保护",
            (Self::Privacy, UiLocale::ZhTw | UiLocale::ZhHk) => "攝影機、麥克風與錄影佔用監控、一鍵靜音與防截圖保護",
            (Self::Privacy, UiLocale::EnUs) => "Camera/mic/screen-share guard, mic mute & capture protection",
        }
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
            Self::Media => ISLAND_PAGE_MEDIA,
            Self::Calendar => ISLAND_PAGE_CALENDAR,
            Self::Todos => ISLAND_PAGE_TODOS,
            Self::Health => ISLAND_PAGE_HEALTH,
            Self::Shelf => ISLAND_PAGE_SHELF,
            Self::Clipboard => ISLAND_PAGE_CLIPBOARD,
            Self::Mail => ISLAND_PAGE_MAIL,
            Self::AiQuota => ISLAND_PAGE_AI_QUOTA,
            Self::AiAgents => ISLAND_PAGE_AI_AGENTS,
            Self::Performance => ISLAND_PAGE_PERFORMANCE,
            Self::Devices => ISLAND_PAGE_DEVICES,
            Self::Network => ISLAND_PAGE_NETWORK,
            Self::Messages => ISLAND_PAGE_MESSAGES,
            Self::Privacy => ISLAND_PAGE_PRIVACY,
        }
    }

    /// Alias of [`Self::page_id`] for preview routing clarity.
    pub const fn default_preview_page(self) -> &'static str {
        self.page_id()
    }

    /// Maps a canonical 14-island page ID back to its [`IslandCatalogCategory`].
    pub fn from_page_id(page_id: &str) -> Option<Self> {
        match page_id {
            ISLAND_PAGE_MEDIA => Some(Self::Media),
            ISLAND_PAGE_CALENDAR => Some(Self::Calendar),
            ISLAND_PAGE_TODOS => Some(Self::Todos),
            ISLAND_PAGE_HEALTH => Some(Self::Health),
            ISLAND_PAGE_SHELF => Some(Self::Shelf),
            ISLAND_PAGE_CLIPBOARD => Some(Self::Clipboard),
            ISLAND_PAGE_MAIL => Some(Self::Mail),
            ISLAND_PAGE_AI_QUOTA => Some(Self::AiQuota),
            ISLAND_PAGE_AI_AGENTS => Some(Self::AiAgents),
            ISLAND_PAGE_PERFORMANCE => Some(Self::Performance),
            ISLAND_PAGE_DEVICES => Some(Self::Devices),
            ISLAND_PAGE_NETWORK => Some(Self::Network),
            ISLAND_PAGE_MESSAGES => Some(Self::Messages),
            ISLAND_PAGE_PRIVACY => Some(Self::Privacy),
            _ => None,
        }
    }
}

/// Returns all 14 canonical NanoIsland page IDs ordered by `settings.page_order` (expanding any
/// legacy v2 keys and appending missing pages in `DEFAULT_PAGE_ORDER`).
pub fn normalized_builtin_page_order(settings: &GalleryIslandSettings) -> Vec<String> {
    let expanded = expand_legacy_page_order(&settings.page_order);
    let mut ordered = Vec::with_capacity(DEFAULT_PAGE_ORDER.len());
    for id in expanded {
        if IslandCatalogCategory::from_page_id(&id).is_some()
            && !ordered.iter().any(|existing| existing == &id)
        {
            ordered.push(id);
        }
    }
    for &id in DEFAULT_PAGE_ORDER {
        if !ordered.iter().any(|existing| existing == id) {
            ordered.push(id.to_owned());
        }
    }
    ordered
}

/// Returns `true` when the given dedicated NanoIsland page is currently enabled in `settings`.
pub fn is_builtin_page_enabled(settings: &GalleryIslandSettings, page_id: &str) -> bool {
    match page_id {
        ISLAND_PAGE_MEDIA => settings.show_media_lyrics,
        ISLAND_PAGE_CALENDAR => settings.enable_calendar,
        ISLAND_PAGE_TODOS => settings.enable_todos,
        ISLAND_PAGE_HEALTH => settings.enable_health,
        ISLAND_PAGE_SHELF => settings.enable_shelf,
        ISLAND_PAGE_CLIPBOARD => settings.enable_clipboard,
        ISLAND_PAGE_MAIL => settings.enable_mail,
        ISLAND_PAGE_AI_QUOTA => settings.enable_ai_quota,
        ISLAND_PAGE_AI_AGENTS => settings.enable_ai_agents,
        ISLAND_PAGE_PERFORMANCE => settings.enable_performance,
        ISLAND_PAGE_DEVICES => settings.enable_devices,
        ISLAND_PAGE_NETWORK => settings.enable_network,
        ISLAND_PAGE_MESSAGES => settings.enable_messages,
        ISLAND_PAGE_PRIVACY => settings.enable_privacy,
        _ => false,
    }
}

/// Sets a dedicated NanoIsland page enabled/disabled and synchronizes legacy derived flags.
pub fn set_builtin_page_enabled(
    settings: &mut GalleryIslandSettings,
    page_id: &str,
    enabled: bool,
) -> bool {
    match page_id {
        ISLAND_PAGE_MEDIA => settings.show_media_lyrics = enabled,
        ISLAND_PAGE_CALENDAR => settings.enable_calendar = enabled,
        ISLAND_PAGE_TODOS => settings.enable_todos = enabled,
        ISLAND_PAGE_HEALTH => settings.enable_health = enabled,
        ISLAND_PAGE_SHELF => settings.enable_shelf = enabled,
        ISLAND_PAGE_CLIPBOARD => settings.enable_clipboard = enabled,
        ISLAND_PAGE_MAIL => settings.enable_mail = enabled,
        ISLAND_PAGE_AI_QUOTA => settings.enable_ai_quota = enabled,
        ISLAND_PAGE_AI_AGENTS => settings.enable_ai_agents = enabled,
        ISLAND_PAGE_PERFORMANCE => settings.enable_performance = enabled,
        ISLAND_PAGE_DEVICES => settings.enable_devices = enabled,
        ISLAND_PAGE_NETWORK => settings.enable_network = enabled,
        ISLAND_PAGE_MESSAGES => settings.enable_messages = enabled,
        ISLAND_PAGE_PRIVACY => settings.enable_privacy = enabled,
        _ => return false,
    }
    settings.sync_derived_switches();
    enabled
}

/// Toggles a dedicated NanoIsland page on or off and synchronizes derived compatibility switches.
pub fn toggle_builtin_page(settings: &mut GalleryIslandSettings, page_id: &str) -> bool {
    let next = !is_builtin_page_enabled(settings, page_id);
    set_builtin_page_enabled(settings, page_id, next)
}

/// Moves a dedicated NanoIsland page up (`delta = -1`) or down (`delta = 1`) in `settings.page_order`.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_fourteen_categories_map_strictly_one_to_one_with_default_page_order() {
        assert_eq!(IslandCatalogCategory::ALL.len(), 14);
        assert_eq!(DEFAULT_PAGE_ORDER.len(), 14);
        let mut slugs = std::collections::HashSet::new();
        for (cat, &expected_page) in IslandCatalogCategory::ALL.iter().zip(DEFAULT_PAGE_ORDER) {
            assert_eq!(cat.page_id(), expected_page);
            assert_eq!(IslandCatalogCategory::from_page_id(expected_page), Some(*cat));
            assert!(slugs.insert(cat.key_slug()));
            for &locale in UiLocale::ALL {
                assert!(!cat.label(locale).trim().is_empty());
                assert!(!cat.short_label(locale).trim().is_empty());
                assert!(!cat.description(locale).trim().is_empty());
            }
        }
    }

    #[test]
    fn toggle_and_reorder_sync_derived_switches_cleanly() {
        let mut settings = GalleryIslandSettings::default();
        assert!(settings.mounted_plugins.is_empty());
        assert!(settings.enable_daily && settings.enable_shelf_clip && settings.enable_ai);

        // Disabling Calendar/Todos leaves enable_daily true until Health is also disabled.
        assert!(!toggle_builtin_page(&mut settings, ISLAND_PAGE_CALENDAR));
        assert!(!toggle_builtin_page(&mut settings, ISLAND_PAGE_TODOS));
        assert!(settings.enable_daily);
        assert!(!toggle_builtin_page(&mut settings, ISLAND_PAGE_HEALTH));
        assert!(!settings.enable_daily);
        assert!(toggle_builtin_page(&mut settings, ISLAND_PAGE_CALENDAR));
        assert!(settings.enable_daily);

        // Reordering moves Calendar directly ahead of Media.
        assert_eq!(settings.page_order[0], ISLAND_PAGE_MEDIA);
        assert!(move_builtin_page(&mut settings, ISLAND_PAGE_CALENDAR, -1));
        assert_eq!(settings.page_order[0], ISLAND_PAGE_CALENDAR);
        assert_eq!(settings.page_order[1], ISLAND_PAGE_MEDIA);
    }
}
