//! Centralized four-locale (`zh-CN`, `zh-TW`, `zh-HK`, `en-US`) NanoIsland labels and common
//! action strings shared by `feat-island` and host settings views.

use crate::UiLocale;

/// Selects the localized string literal for `locale` across all four supported NanoDock locales.
#[inline]
#[must_use]
pub const fn loc4(
    locale: UiLocale,
    zh_cn: &'static str,
    zh_tw: &'static str,
    zh_hk: &'static str,
    en_us: &'static str,
) -> &'static str {
    match locale {
        UiLocale::ZhCn => zh_cn,
        UiLocale::ZhTw => zh_tw,
        UiLocale::ZhHk => zh_hk,
        UiLocale::EnUs => en_us,
    }
}

/// Canonical 14 built-in NanoIsland v3 card/gallery categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IslandCardCategory {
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

impl IslandCardCategory {
    /// All 14 built-in NanoIsland categories in default carousel order.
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

    /// Canonical card ID aligned with `NanoIslandPreferences::card_enabled`.
    #[inline]
    #[must_use]
    pub const fn card_id(self) -> &'static str {
        match self {
            Self::Media => "media",
            Self::Calendar => "calendar",
            Self::Todos => "todos",
            Self::Health => "health",
            Self::Shelf => "shelf",
            Self::Clipboard => "clipboard",
            Self::Mail => "mail",
            Self::AiQuota => "ai_quota",
            Self::AiAgents => "ai_agents",
            Self::Performance => "performance",
            Self::Devices => "devices",
            Self::Network => "network",
            Self::Messages => "messages",
            Self::Privacy => "privacy",
        }
    }

    /// Parses a card ID, legacy `__page__` key, or hyphenated slug into [`IslandCardCategory`].
    #[must_use]
    pub fn from_key(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let stripped = trimmed
            .strip_prefix("__")
            .and_then(|s| s.strip_suffix("__"))
            .unwrap_or(trimmed);
        match stripped.to_ascii_lowercase().as_str() {
            "media" | "media_lyrics" | "media-lyrics" => Some(Self::Media),
            "calendar" => Some(Self::Calendar),
            "todos" => Some(Self::Todos),
            "health" => Some(Self::Health),
            "shelf" => Some(Self::Shelf),
            "clipboard" => Some(Self::Clipboard),
            "mail" => Some(Self::Mail),
            "ai_quota" | "ai-quota" | "ai" => Some(Self::AiQuota),
            "ai_agents" | "ai-agents" => Some(Self::AiAgents),
            "performance" => Some(Self::Performance),
            "devices" => Some(Self::Devices),
            "network" => Some(Self::Network),
            "messages" => Some(Self::Messages),
            "privacy" => Some(Self::Privacy),
            _ => None,
        }
    }

    /// Full localized category title for gallery sidebars, headers, and settings.
    #[must_use]
    pub const fn label(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Media => loc4(locale, "媒体", "媒體", "媒體", "Media"),
            Self::Calendar => loc4(locale, "日程", "行程", "日程", "Calendar"),
            Self::Todos => loc4(locale, "待办", "待辦", "待辦", "Todos"),
            Self::Health => loc4(locale, "健康提醒", "健康提醒", "健康提醒", "Health Rhythm"),
            Self::Shelf => loc4(locale, "置物架", "暫存架", "暫存架", "File Shelf"),
            Self::Clipboard => loc4(locale, "剪贴板", "剪貼簿", "剪貼簿", "Clipboard"),
            Self::Mail => loc4(
                locale,
                "邮箱与验证码",
                "信箱與驗證碼",
                "電郵與驗證碼",
                "Mail & OTP",
            ),
            Self::AiQuota => loc4(locale, "AI 额度", "AI 額度", "AI 額度", "AI Quota"),
            Self::AiAgents => loc4(locale, "Agent 看板", "Agent 看板", "Agent 看板", "AI Agents"),
            Self::Performance => loc4(locale, "系统性能", "系統效能", "系統效能", "Performance"),
            Self::Devices => loc4(
                locale,
                "无线设备",
                "無線裝置",
                "無線裝置",
                "Wireless Devices",
            ),
            Self::Network => loc4(
                locale,
                "网络与代理",
                "網路與代理",
                "網絡與代理",
                "Network & Proxy",
            ),
            Self::Messages => loc4(locale, "IM 消息", "IM 訊息", "IM 訊息", "IM Messages"),
            Self::Privacy => loc4(locale, "隐私守护", "隱私守護", "私隱守護", "Privacy Guard"),
        }
    }

    /// Compact localized label for pills, tabs, and capsule badges.
    #[must_use]
    pub const fn short_label(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Media => loc4(locale, "媒体", "媒體", "媒體", "Media"),
            Self::Calendar => loc4(locale, "日程", "行程", "日程", "Cal"),
            Self::Todos => loc4(locale, "待办", "待辦", "待辦", "Todos"),
            Self::Health => loc4(locale, "健康", "健康", "健康", "Health"),
            Self::Shelf => loc4(locale, "置物", "暫存", "暫存", "Shelf"),
            Self::Clipboard => loc4(locale, "剪贴", "剪貼", "剪貼", "Clip"),
            Self::Mail => loc4(locale, "邮箱", "信箱", "電郵", "Mail"),
            Self::AiQuota => "AI",
            Self::AiAgents => "Agent",
            Self::Performance => loc4(locale, "性能", "效能", "效能", "Perf"),
            Self::Devices => loc4(locale, "外设", "裝置", "裝置", "BT"),
            Self::Network => loc4(locale, "网络", "網路", "網絡", "Net"),
            Self::Messages => loc4(locale, "消息", "訊息", "訊息", "IM"),
            Self::Privacy => loc4(locale, "隐私", "隱私", "私隱", "Guard"),
        }
    }

    /// Localized one-line summary describing this island card's capability.
    #[must_use]
    pub const fn description(self, locale: UiLocale) -> &'static str {
        match self {
            Self::Media => loc4(
                locale,
                "播放控制、进度拖动、多行滚动歌词与岛上单行歌词",
                "播放控制、進度拖曳、多行捲動歌詞與島上單行歌詞",
                "播放控制、進度拖曳、多行捲動歌詞與島上單行歌詞",
                "Playback controls, seekable progress, synced & compact lyrics",
            ),
            Self::Calendar => loc4(
                locale,
                "飞书/企微/钉钉/iCloud 日历同步、月历农历与会议直达",
                "飛書/企微/釘釘/iCloud 行事曆同步、月曆農曆與會議直達",
                "飛書/企微/釘釘/iCloud 日曆同步、月曆農曆與會議直達",
                "Feishu/WeCom/DingTalk/iCloud calendar sync & meeting join",
            ),
            Self::Todos => loc4(
                locale,
                "快捷新建待办、重复周期提醒与专注勿扰联动",
                "快速新增待辦、重複週期提醒與專注勿擾聯動",
                "快速新增待辦、重複週期提醒與專注勿擾聯動",
                "Quick todo capture, repeating rules & focus DND",
            ),
            Self::Health => loc4(
                locale,
                "每日饮水记录、久坐站立与 20-20-20 护眼节奏提醒",
                "每日飲水紀錄、久坐站立與 20-20-20 護眼節奏提醒",
                "每日飲水紀錄、久坐站立與 20-20-20 護眼節奏提醒",
                "Hydration tracker, stand breaks & 20-20-20 eye care",
            ),
            Self::Shelf => loc4(
                locale,
                "文件拖放暂存、一键打包 ZIP 与 NanoFiles 定位",
                "檔案拖放暫存、一鍵封存 ZIP 與 NanoFiles 定位",
                "檔案拖放暫存、一鍵封存 ZIP 與 NanoFiles 定位",
                "Drag-drop file staging, ZIP archive & NanoFiles reveal",
            ),
            Self::Clipboard => loc4(
                locale,
                "文本、截图与文件历史记录，置顶固定与离线 OCR",
                "文字、截圖與檔案歷史紀錄，釘選固定與離線 OCR",
                "文字、截圖與檔案歷史紀錄，釘選固定與離線 OCR",
                "Text, image & file clipboard history with pins & OCR",
            ),
            Self::Mail => loc4(
                locale,
                "多账号 IMAP 实时收信、快捷验证码高亮卡片与一键复制",
                "多帳號 IMAP 即時收信、快速驗證碼高亮卡片與一鍵複製",
                "多帳戶 IMAP 即時收信、快速驗證碼高亮卡片與一鍵複製",
                "Multi-account IMAP inbox & highlighted OTP code card",
            ),
            Self::AiQuota => loc4(
                locale,
                "多模型订阅额度进度环、重置倒计时与常驻槽置顶",
                "多模型訂閱額度進度環、重置倒數與常駐槽釘選",
                "多模型訂閱額度進度環、重置倒數與常駐槽釘選",
                "Multi-provider AI quota rings, reset timers & bar pinning",
            ),
            Self::AiAgents => loc4(
                locale,
                "监控本地 Claude Code / Codex / Antigravity / Cursor 运行状态",
                "監控本機 Claude Code / Codex / Antigravity / Cursor 執行狀態",
                "監控本機 Claude Code / Codex / Antigravity / Cursor 執行狀態",
                "Live local coding agent status & one-click window focus",
            ),
            Self::Performance => loc4(
                locale,
                "CPU / GPU / 内存 / 磁盘实时负载与开发监听端口一键释放",
                "CPU / GPU / 記憶體 / 磁碟即時負載與開發監聽埠一鍵釋放",
                "CPU / GPU / 記憶體 / 磁碟即時負載與開發監聽埠一鍵釋放",
                "Hardware telemetry, top processes & dev port quick release",
            ),
            Self::Devices => loc4(
                locale,
                "蓝牙耳机、键鼠与 2.4G 外设电量环与低电量预警",
                "藍牙耳機、鍵鼠與 2.4G 周邊電量環與低電量預警",
                "藍牙耳機、鍵鼠與 2.4G 周邊電量環與低電量預警",
                "Bluetooth & 2.4G peripheral battery rings & low alerts",
            ),
            Self::Network => loc4(
                locale,
                "实时上下行网速、系统代理/TUN 状态与真实延迟采样",
                "即時上下行網速、系統代理/TUN 狀態與真實延遲採樣",
                "即時上下行網速、系統代理/TUN 狀態與真實延遲採樣",
                "Live throughput, TUN/system proxy status & RTT probe",
            ),
            Self::Messages => loc4(
                locale,
                "微信/QQ/企微/飞书/钉钉未读提醒、侧翼胶囊与安全切窗",
                "微信/QQ/企微/飛書/釘釘未讀提醒、側翼膠囊與安全切窗",
                "微信/QQ/企微/飛書/釘釘未讀提醒、側翼膠囊與安全切窗",
                "WeChat/QQ/WeCom/Feishu/DingTalk unread alerts & side-wing",
            ),
            Self::Privacy => loc4(
                locale,
                "摄像头、麦克风与录屏占用监控、一键静音与防截屏保护",
                "攝影機、麥克風與錄影佔用監控、一鍵靜音與防截圖保護",
                "攝影機、咪高峰與錄影佔用監控、一鍵靜音與防截圖保護",
                "Camera/mic/screen-share guard, mic mute & capture protection",
            ),
        }
    }
}

/// Looks up the localized full label for a built-in island card key.
#[must_use]
pub fn card_label(locale: UiLocale, card_key: &str) -> Option<&'static str> {
    IslandCardCategory::from_key(card_key).map(|cat| cat.label(locale))
}

/// Looks up the localized short label for a built-in island card key.
#[must_use]
pub fn card_short_label(locale: UiLocale, card_key: &str) -> Option<&'static str> {
    IslandCardCategory::from_key(card_key).map(|cat| cat.short_label(locale))
}

/// Looks up the localized one-line description for a built-in island card key.
#[must_use]
pub fn card_description(locale: UiLocale, card_key: &str) -> Option<&'static str> {
    IslandCardCategory::from_key(card_key).map(|cat| cat.description(locale))
}

/// Common four-locale UI action and status labels shared across NanoIsland views.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IslandCommonLabels {
    pub island_title: &'static str,
    pub island_subtitle: &'static str,
    pub gallery_title: &'static str,
    pub back: &'static str,
    pub refresh: &'static str,
    pub save: &'static str,
    pub cancel: &'static str,
    pub settings: &'static str,
    pub close: &'static str,
    pub enabled: &'static str,
    pub disabled: &'static str,
    pub not_configured: &'static str,
    pub open: &'static str,
    pub copy: &'static str,
    pub copied: &'static str,
    pub clear: &'static str,
    pub delete: &'static str,
    pub pin: &'static str,
    pub unpin: &'static str,
    pub loading: &'static str,
    pub empty: &'static str,
    pub retry: &'static str,
    pub detach: &'static str,
    pub merge_back: &'static str,
    pub active: &'static str,
    pub idle: &'static str,
}

/// Returns all common four-locale NanoIsland action and status labels for `locale`.
#[must_use]
pub const fn common_labels(locale: UiLocale) -> IslandCommonLabels {
    IslandCommonLabels {
        island_title: loc4(locale, "灵动岛", "靈動島", "靈動島", "NanoIsland"),
        island_subtitle: loc4(
            locale,
            "动态胶囊、实时活动与多模块插件中心",
            "動態膠囊、即時活動與多模組外掛中心",
            "動態膠囊、即時活動與多模組外掛中心",
            "Dynamic capsule, live activities & modular plugin hub",
        ),
        gallery_title: loc4(
            locale,
            "灵动岛组件库",
            "靈動島元件庫",
            "靈動島組件庫",
            "NanoIsland Gallery",
        ),
        back: loc4(locale, "返回", "返回", "返回", "Back"),
        refresh: loc4(locale, "刷新", "重新整理", "重新整理", "Refresh"),
        save: loc4(locale, "保存", "儲存", "儲存", "Save"),
        cancel: loc4(locale, "取消", "取消", "取消", "Cancel"),
        settings: loc4(locale, "设置", "設定", "設定", "Settings"),
        close: loc4(locale, "关闭", "關閉", "關閉", "Close"),
        enabled: loc4(locale, "已启用", "已啟用", "已啟用", "Enabled"),
        disabled: loc4(locale, "未启用", "未啟用", "未啟用", "Disabled"),
        not_configured: loc4(locale, "未配置", "尚未設定", "尚未設定", "Not Configured"),
        open: loc4(locale, "打开", "開啟", "開啟", "Open"),
        copy: loc4(locale, "复制", "複製", "複製", "Copy"),
        copied: loc4(locale, "已复制", "已複製", "已複製", "Copied"),
        clear: loc4(locale, "清空", "清除", "清除", "Clear"),
        delete: loc4(locale, "删除", "刪除", "刪除", "Delete"),
        pin: loc4(locale, "置顶", "釘選", "釘選", "Pin"),
        unpin: loc4(locale, "取消置顶", "取消釘選", "取消釘選", "Unpin"),
        loading: loc4(locale, "加载中…", "載入中…", "載入中…", "Loading..."),
        empty: loc4(locale, "暂无内容", "尚無內容", "尚無內容", "Nothing here yet"),
        retry: loc4(locale, "重试", "重試", "重試", "Retry"),
        detach: loc4(locale, "分离浮窗", "分離浮窗", "分離浮窗", "Detach"),
        merge_back: loc4(locale, "合并回岛", "合併回島", "合併回島", "Merge Back"),
        active: loc4(locale, "活跃", "運作中", "運作中", "Active"),
        idle: loc4(locale, "空闲", "閒置", "閒置", "Idle"),
    }
}
