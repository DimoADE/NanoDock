//! Categorized NanoIsland component catalog (7 groups, 33 cards) mirroring the Notification Center
//! & Desktop Widgets library navigation model inside `gallery_window`.
#![forbid(unsafe_code)]

use macos_kit::icons::MacIcon;
use rune::Icon;

use crate::{
    UiLocale,
    island::{
        ISLAND_PAGE_AI, ISLAND_PAGE_DAILY, ISLAND_PAGE_DEVICES, ISLAND_PAGE_MAIL,
        ISLAND_PAGE_MEDIA, ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_SHELF_CLIP,
    },
};

use super::gallery_island::GalleryIslandSettings;

/// Seven user-facing sidebar categories under the collapsible `NanoIsland` library group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IslandCatalogCategory {
    Basic,
    Messages,
    Schedule,
    Ai,
    Utility,
    Control,
    Mail,
}

impl IslandCatalogCategory {
    pub const ALL: [Self; 7] = [
        Self::Basic,
        Self::Messages,
        Self::Schedule,
        Self::Ai,
        Self::Utility,
        Self::Control,
        Self::Mail,
    ];

    pub const fn key_slug(self) -> &'static str {
        match self {
            Self::Basic => "basic",
            Self::Messages => "messages",
            Self::Schedule => "schedule",
            Self::Ai => "ai",
            Self::Utility => "utility",
            Self::Control => "control",
            Self::Mail => "mail",
        }
    }

    pub const fn label(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Basic, UiLocale::ZhCn) => "基础组件",
            (Self::Basic, UiLocale::ZhTw | UiLocale::ZhHk) => "基礎組件",
            (Self::Basic, UiLocale::EnUs) => "Essentials",
            (Self::Messages, UiLocale::ZhCn) => "消息组件",
            (Self::Messages, UiLocale::ZhTw | UiLocale::ZhHk) => "訊息組件",
            (Self::Messages, UiLocale::EnUs) => "Messages",
            (Self::Schedule, UiLocale::ZhCn) => "行程组件",
            (Self::Schedule, UiLocale::ZhTw | UiLocale::ZhHk) => "行程組件",
            (Self::Schedule, UiLocale::EnUs) => "Schedule & Tasks",
            (Self::Ai, UiLocale::ZhCn) => "AI 组件",
            (Self::Ai, UiLocale::ZhTw | UiLocale::ZhHk) => "AI 組件",
            (Self::Ai, UiLocale::EnUs) => "AI Suite",
            (Self::Utility, UiLocale::ZhCn) => "实用组件",
            (Self::Utility, UiLocale::ZhTw | UiLocale::ZhHk) => "實用組件",
            (Self::Utility, UiLocale::EnUs) => "Utilities",
            (Self::Control, UiLocale::ZhCn) => "控制组件",
            (Self::Control, UiLocale::ZhTw | UiLocale::ZhHk) => "控制組件",
            (Self::Control, UiLocale::EnUs) => "Controls",
            (Self::Mail, UiLocale::ZhCn) => "邮箱组件",
            (Self::Mail, UiLocale::ZhTw | UiLocale::ZhHk) => "信箱組件",
            (Self::Mail, UiLocale::EnUs) => "Mail & OTP",
        }
    }

    pub fn icon(self) -> &'static Icon {
        match self {
            Self::Basic => &MacIcon::WAVEFORM_MUSIC,
            Self::Messages => &MacIcon::MESSAGE_DOT,
            Self::Schedule => &MacIcon::CALENDAR_DAY,
            Self::Ai => &MacIcon::SPARKLES_AI,
            Self::Utility => &MacIcon::SHELF_TRAY,
            Self::Control => &MacIcon::SLIDERS_HORIZONTAL,
            Self::Mail => &MacIcon::MAIL_ENVELOPE,
        }
    }

    pub const fn default_preview_page(self) -> &'static str {
        match self {
            Self::Basic => ISLAND_PAGE_MEDIA,
            Self::Messages => ISLAND_PAGE_DEVICES,
            Self::Schedule => ISLAND_PAGE_DAILY,
            Self::Ai => ISLAND_PAGE_AI,
            Self::Utility => ISLAND_PAGE_SHELF_CLIP,
            Self::Control => ISLAND_PAGE_DEVICES,
            Self::Mail => ISLAND_PAGE_MAIL,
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
    pub title_en: &'static str,
    pub subtitle_zh: &'static str,
    pub subtitle_en: &'static str,
    pub sample_badge: &'static str,
    pub accent_rgb: [u8; 3],
    pub icon: &'static Icon,
    pub preview_kind: CatalogPreviewKind,
    pub preview_page_id: &'static str,
    pub linked_plugin_id: Option<&'static str>,
}

impl IslandCatalogCard {
    pub const fn title(&self, locale: UiLocale) -> &'static str {
        if locale.is_chinese() {
            self.title_zh
        } else {
            self.title_en
        }
    }

    pub const fn subtitle(&self, locale: UiLocale) -> &'static str {
        if locale.is_chinese() {
            self.subtitle_zh
        } else {
            self.subtitle_en
        }
    }
}

/// Default enabled catalog card IDs matching `shell_win32::DEFAULT_ISLAND_CATALOG_CARDS`.
pub const DEFAULT_CATALOG_CARD_IDS: &[&str] = &[
    "basic.music",
    "basic.pomodoro",
    "basic.calendar",
    "basic.weather",
    "msg.wechat",
    "msg.qq",
    "msg.feishu",
    "sched.calendar",
    "sched.todos",
    "ai.quota",
    "ai.claude",
    "ai.antigravity",
    "ai.dimo",
    "util.shelf",
    "util.clipboard",
    "util.hardware",
    "ctrl.volume",
    "ctrl.brightness",
    "ctrl.bluetooth",
    "ctrl.wifi",
    "mail.otp",
    "mail.qq",
];

/// Complete 33-card NanoIsland component catalog across all 7 user-defined groups.
pub const ISLAND_CATALOG: &[IslandCatalogCard] = &[
    // 1. 基础组件
    IslandCatalogCard {
        id: "basic.music",
        category: IslandCatalogCategory::Basic,
        title_zh: "音乐",
        title_en: "Music & Lyrics",
        subtitle_zh: "专辑封面、播放控制与实时同步歌词",
        subtitle_en: "Now playing controls & live lyrics",
        sample_badge: "01:38",
        accent_rgb: [255, 55, 95],
        icon: &MacIcon::WAVEFORM_MUSIC,
        preview_kind: CatalogPreviewKind::Music,
        preview_page_id: ISLAND_PAGE_MEDIA,
        linked_plugin_id: Some("desk_hub"),
    },
    IslandCatalogCard {
        id: "basic.pomodoro",
        category: IslandCatalogCategory::Basic,
        title_zh: "番茄时钟",
        title_en: "Pomodoro Timer",
        subtitle_zh: "专注计时、休息轮换与自动勿扰",
        subtitle_en: "Focus sessions & break countdowns",
        sample_badge: "24:18",
        accent_rgb: [255, 149, 0],
        icon: &MacIcon::TIMER_RING,
        preview_kind: CatalogPreviewKind::Pomodoro,
        preview_page_id: ISLAND_PAGE_DAILY,
        linked_plugin_id: Some("focus_pomodoro"),
    },
    IslandCatalogCard {
        id: "basic.alarm",
        category: IslandCatalogCategory::Basic,
        title_zh: "闹钟",
        title_en: "Alarm & Chime",
        subtitle_zh: "定时闹钟、饮水与久坐健康提醒",
        subtitle_en: "Alarms, hydration & break chimes",
        sample_badge: "09:30",
        accent_rgb: [245, 158, 11],
        icon: &MacIcon::BELL,
        preview_kind: CatalogPreviewKind::Alarm,
        preview_page_id: ISLAND_PAGE_DAILY,
        linked_plugin_id: Some("world_clock"),
    },
    IslandCatalogCard {
        id: "basic.calendar",
        category: IslandCatalogCategory::Basic,
        title_zh: "日历",
        title_en: "Calendar",
        subtitle_zh: "月历视图、公历农历节气与倒数日",
        subtitle_en: "Month grid, lunar terms & countdowns",
        sample_badge: "冬至",
        accent_rgb: [175, 82, 222],
        icon: &MacIcon::CALENDAR_DAY,
        preview_kind: CatalogPreviewKind::Calendar,
        preview_page_id: ISLAND_PAGE_DAILY,
        linked_plugin_id: Some("holidays_countdown"),
    },
    IslandCatalogCard {
        id: "basic.weather",
        category: IslandCatalogCategory::Basic,
        title_zh: "天气",
        title_en: "Weather",
        subtitle_zh: "实时温度、降水提醒与七日天气",
        subtitle_en: "Live temperature & 7-day forecast",
        sample_badge: "22° 晴",
        accent_rgb: [56, 189, 248],
        icon: &MacIcon::SUN,
        preview_kind: CatalogPreviewKind::Weather,
        preview_page_id: ISLAND_PAGE_MEDIA,
        linked_plugin_id: Some("weather_air"),
    },
    // 2. 消息组件
    IslandCatalogCard {
        id: "msg.qq",
        category: IslandCatalogCategory::Messages,
        title_zh: "QQ 消息",
        title_en: "QQ Alerts",
        subtitle_zh: "QQ 未读红点提醒与一键切窗",
        subtitle_en: "QQ unread badge & instant focus",
        sample_badge: "3",
        accent_rgb: [18, 183, 245],
        icon: &MacIcon::MESSAGE_DOT,
        preview_kind: CatalogPreviewKind::ImBadge,
        preview_page_id: ISLAND_PAGE_DEVICES,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "msg.wechat",
        category: IslandCatalogCategory::Messages,
        title_zh: "微信消息",
        title_en: "WeChat Alerts",
        subtitle_zh: "支持微信多开分开显示与托盘唤起",
        subtitle_en: "Multi-instance WeChat unread alerts",
        sample_badge: "2",
        accent_rgb: [7, 193, 96],
        icon: &MacIcon::MESSAGE_DOT,
        preview_kind: CatalogPreviewKind::ImBadge,
        preview_page_id: ISLAND_PAGE_DEVICES,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "msg.feishu",
        category: IslandCatalogCategory::Messages,
        title_zh: "飞书消息",
        title_en: "Feishu Alerts",
        subtitle_zh: "飞书新消息脉冲提醒与一键跳转",
        subtitle_en: "Feishu unread alerts & jump-to-window",
        sample_badge: "5",
        accent_rgb: [51, 112, 255],
        icon: &MacIcon::MESSAGE_DOT,
        preview_kind: CatalogPreviewKind::ImBadge,
        preview_page_id: ISLAND_PAGE_DEVICES,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "msg.wecom",
        category: IslandCatalogCategory::Messages,
        title_zh: "企业微信消息",
        title_en: "WeCom Alerts",
        subtitle_zh: "企业微信新消息提示与快捷切换",
        subtitle_en: "WeCom workspace unread alerts",
        sample_badge: "1",
        accent_rgb: [43, 127, 255],
        icon: &MacIcon::MESSAGE_DOT,
        preview_kind: CatalogPreviewKind::ImBadge,
        preview_page_id: ISLAND_PAGE_DEVICES,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "msg.dingtalk",
        category: IslandCatalogCategory::Messages,
        title_zh: "钉钉消息",
        title_en: "DingTalk Alerts",
        subtitle_zh: "钉钉消息闪动感知与快速直达",
        subtitle_en: "DingTalk unread badge & quick focus",
        sample_badge: "4",
        accent_rgb: [0, 127, 255],
        icon: &MacIcon::MESSAGE_DOT,
        preview_kind: CatalogPreviewKind::ImBadge,
        preview_page_id: ISLAND_PAGE_DEVICES,
        linked_plugin_id: None,
    },
    // 3. 行程组件
    IslandCatalogCard {
        id: "sched.calendar",
        category: IslandCatalogCategory::Schedule,
        title_zh: "日程安排",
        title_en: "Daily Schedule",
        subtitle_zh: "当日时间线、跨天会议与提前提醒",
        subtitle_en: "Timeline view & meeting advance alerts",
        sample_badge: "14:00",
        accent_rgb: [139, 92, 246],
        icon: &MacIcon::CALENDAR_DAY,
        preview_kind: CatalogPreviewKind::ScheduleTimeline,
        preview_page_id: ISLAND_PAGE_DAILY,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "sched.todos",
        category: IslandCatalogCategory::Schedule,
        title_zh: "待办清单",
        title_en: "Todo Checklist",
        subtitle_zh: "单次、每天及每周重复待办与提醒",
        subtitle_en: "One-off, daily & weekly repeating todos",
        sample_badge: "2/5",
        accent_rgb: [16, 185, 129],
        icon: &MacIcon::CHECKMARK_CIRCLE,
        preview_kind: CatalogPreviewKind::TodoChecklist,
        preview_page_id: ISLAND_PAGE_DAILY,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "sched.feishu",
        category: IslandCatalogCategory::Schedule,
        title_zh: "飞书任务列表",
        title_en: "Feishu Tasks & Cal",
        subtitle_zh: "飞书日历与任务只读同步及会议直达",
        subtitle_en: "Feishu calendar & task sync",
        sample_badge: "飞书",
        accent_rgb: [51, 112, 255],
        icon: &MacIcon::CALENDAR_DAY,
        preview_kind: CatalogPreviewKind::TaskIntegration,
        preview_page_id: ISLAND_PAGE_DAILY,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "sched.dingtalk",
        category: IslandCatalogCategory::Schedule,
        title_zh: "钉钉任务列表",
        title_en: "DingTalk Tasks & Cal",
        subtitle_zh: "钉钉日程、会议与待办任务聚合",
        subtitle_en: "DingTalk calendar & task sync",
        sample_badge: "钉钉",
        accent_rgb: [0, 127, 255],
        icon: &MacIcon::CALENDAR_DAY,
        preview_kind: CatalogPreviewKind::TaskIntegration,
        preview_page_id: ISLAND_PAGE_DAILY,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "sched.wecom",
        category: IslandCatalogCategory::Schedule,
        title_zh: "企业微信任务列表",
        title_en: "WeCom Tasks & Cal",
        subtitle_zh: "企业微信日程同步与会议提醒合并",
        subtitle_en: "WeCom schedule & task sync",
        sample_badge: "企微",
        accent_rgb: [37, 99, 235],
        icon: &MacIcon::CALENDAR_DAY,
        preview_kind: CatalogPreviewKind::TaskIntegration,
        preview_page_id: ISLAND_PAGE_DAILY,
        linked_plugin_id: None,
    },
    // 4. AI 组件
    IslandCatalogCard {
        id: "ai.quota",
        category: IslandCatalogCategory::Ai,
        title_zh: "订阅额度",
        title_en: "Subscription Quotas",
        subtitle_zh: "多账号 5h / 周额度进度与重置倒计时",
        subtitle_en: "5h / weekly quota bars & reset timers",
        sample_badge: "78%",
        accent_rgb: [99, 102, 241],
        icon: &MacIcon::SPARKLES_AI,
        preview_kind: CatalogPreviewKind::AiQuotaBar,
        preview_page_id: ISLAND_PAGE_AI,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ai.tokens",
        category: IslandCatalogCategory::Ai,
        title_zh: "Token 消耗记录",
        title_en: "Token Usage & Balance",
        subtitle_zh: "DeepSeek / 中转站余额与 Token 统计",
        subtitle_en: "API balance & token consumption log",
        sample_badge: "128K",
        accent_rgb: [20, 184, 166],
        icon: &MacIcon::GAUGE_SPEED,
        preview_kind: CatalogPreviewKind::AiTokenUsage,
        preview_page_id: ISLAND_PAGE_AI,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ai.chatgpt",
        category: IslandCatalogCategory::Ai,
        title_zh: "ChatGPT 消息提示",
        title_en: "ChatGPT / Codex",
        subtitle_zh: "Codex / ChatGPT 额度与运行状态提示",
        subtitle_en: "ChatGPT & Codex quota and run alerts",
        sample_badge: "92%",
        accent_rgb: [16, 163, 127],
        icon: &MacIcon::SPARKLES_AI,
        preview_kind: CatalogPreviewKind::AiAgentPulse,
        preview_page_id: ISLAND_PAGE_AI,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ai.claude",
        category: IslandCatalogCategory::Ai,
        title_zh: "Claude 消息提示",
        title_en: "Claude Code",
        subtitle_zh: "Claude 额度缓存与审批/完工状态脉冲",
        subtitle_en: "Claude usage & approval/done pulses",
        sample_badge: "运行中",
        accent_rgb: [217, 119, 87],
        icon: &MacIcon::SPARKLES_AI,
        preview_kind: CatalogPreviewKind::AiAgentPulse,
        preview_page_id: ISLAND_PAGE_AI,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ai.antigravity",
        category: IslandCatalogCategory::Ai,
        title_zh: "Antigravity 消息提示",
        title_en: "Antigravity",
        subtitle_zh: "Antigravity 额度监控与任务完成提醒",
        subtitle_en: "Antigravity CLI quota & task alerts",
        sample_badge: "已完成",
        accent_rgb: [99, 102, 241],
        icon: &MacIcon::SPARKLES_AI,
        preview_kind: CatalogPreviewKind::AiAgentPulse,
        preview_page_id: ISLAND_PAGE_AI,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ai.dimo",
        category: IslandCatalogCategory::Ai,
        title_zh: "Dimo 消息提示",
        title_en: "Dimo Agent",
        subtitle_zh: "Dimo 工作流、待审批与多 Agent 完工提醒",
        subtitle_en: "Dimo workflow & agent status alerts",
        sample_badge: "待确认",
        accent_rgb: [59, 130, 246],
        icon: &MacIcon::SPARKLES_AI,
        preview_kind: CatalogPreviewKind::AiAgentPulse,
        preview_page_id: ISLAND_PAGE_AI,
        linked_plugin_id: None,
    },
    // 5. 实用组件
    IslandCatalogCard {
        id: "util.shelf",
        category: IslandCatalogCategory::Utility,
        title_zh: "文件暂存架",
        title_en: "File Drop Shelf",
        subtitle_zh: "拖入暂存、一键打包 ZIP 与 NanoFiles 同步",
        subtitle_en: "Drag-drop staging, ZIP & NanoFiles sync",
        sample_badge: "2 项",
        accent_rgb: [10, 132, 255],
        icon: &MacIcon::SHELF_TRAY,
        preview_kind: CatalogPreviewKind::DropShelf,
        preview_page_id: ISLAND_PAGE_SHELF_CLIP,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "util.clipboard",
        category: IslandCatalogCategory::Utility,
        title_zh: "剪切板",
        title_en: "Clipboard History",
        subtitle_zh: "图文历史、置顶固定、离线 OCR 与防密跳过",
        subtitle_en: "30-item text/image history, pins & OCR",
        sample_badge: "30 条",
        accent_rgb: [56, 189, 248],
        icon: &MacIcon::CLIPBOARD_TEXT,
        preview_kind: CatalogPreviewKind::ClipboardList,
        preview_page_id: ISLAND_PAGE_SHELF_CLIP,
        linked_plugin_id: Some("quick_translate"),
    },
    IslandCatalogCard {
        id: "util.hardware",
        category: IslandCatalogCategory::Utility,
        title_zh: "硬件状态信息",
        title_en: "Hardware Telemetry",
        subtitle_zh: "CPU/GPU/内存/磁盘、Top 进程与端口急救",
        subtitle_en: "CPU/GPU/RAM/Disk, top procs & dev ports",
        sample_badge: "25%",
        accent_rgb: [48, 209, 88],
        icon: &MacIcon::CPU_PERF,
        preview_kind: CatalogPreviewKind::HardwareBars,
        preview_page_id: ISLAND_PAGE_PERFORMANCE,
        linked_plugin_id: Some("system_pulse"),
    },
    // 6. 控制组件
    IslandCatalogCard {
        id: "ctrl.volume",
        category: IslandCatalogCategory::Control,
        title_zh: "声音控制",
        title_en: "Volume Control",
        subtitle_zh: "系统音量胶囊提示、静音与快速调节",
        subtitle_en: "Volume HUD pill & quick mute control",
        sample_badge: "68%",
        accent_rgb: [255, 55, 95],
        icon: &MacIcon::WAVEFORM_MUSIC,
        preview_kind: CatalogPreviewKind::SliderMeter,
        preview_page_id: ISLAND_PAGE_MEDIA,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ctrl.brightness",
        category: IslandCatalogCategory::Control,
        title_zh: "亮度控制",
        title_en: "Brightness Control",
        subtitle_zh: "显示器亮度灵动胶囊提示与平滑调节",
        subtitle_en: "Display brightness pill & smooth HUD",
        sample_badge: "80%",
        accent_rgb: [255, 179, 0],
        icon: &MacIcon::SUN,
        preview_kind: CatalogPreviewKind::SliderMeter,
        preview_page_id: ISLAND_PAGE_MEDIA,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ctrl.bluetooth",
        category: IslandCatalogCategory::Control,
        title_zh: "蓝牙设备",
        title_en: "Bluetooth Devices",
        subtitle_zh: "蓝牙耳机/键鼠与 2.4G 接收器电量监控",
        subtitle_en: "Bluetooth & 2.4G peripheral battery",
        sample_badge: "85%",
        accent_rgb: [10, 132, 255],
        icon: &MacIcon::HEADPHONES_BT,
        preview_kind: CatalogPreviewKind::BluetoothPill,
        preview_page_id: ISLAND_PAGE_DEVICES,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "ctrl.wifi",
        category: IslandCatalogCategory::Control,
        title_zh: "Wi-Fi 与网络",
        title_en: "Wi-Fi & Network",
        subtitle_zh: "实时网速、Wi-Fi 状态与 TUN 代理速览",
        subtitle_en: "Live throughput, Wi-Fi & TUN proxy",
        sample_badge: "TUN",
        accent_rgb: [48, 209, 88],
        icon: &MacIcon::SPEED_ARROW_UP_DOWN,
        preview_kind: CatalogPreviewKind::WifiSignal,
        preview_page_id: ISLAND_PAGE_NETWORK,
        linked_plugin_id: None,
    },
    // 7. 邮箱组件
    IslandCatalogCard {
        id: "mail.gmail",
        category: IslandCatalogCategory::Mail,
        title_zh: "谷歌邮箱 (Gmail)",
        title_en: "Gmail",
        subtitle_zh: "IMAP IDLE 实时收信，支持 Windows 代理",
        subtitle_en: "IMAP IDLE inbox with proxy support",
        sample_badge: "Gmail",
        accent_rgb: [234, 67, 53],
        icon: &MacIcon::MAIL_ENVELOPE,
        preview_kind: CatalogPreviewKind::MailInbox,
        preview_page_id: ISLAND_PAGE_MAIL,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "mail.qq",
        category: IslandCatalogCategory::Mail,
        title_zh: "QQ 邮箱",
        title_en: "QQ Mail",
        subtitle_zh: "QQ 邮箱与腾讯企业邮授权码极速收信",
        subtitle_en: "QQ Mail & Exmail IMAP sync",
        sample_badge: "QQ",
        accent_rgb: [18, 183, 245],
        icon: &MacIcon::MAIL_ENVELOPE,
        preview_kind: CatalogPreviewKind::MailInbox,
        preview_page_id: ISLAND_PAGE_MAIL,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "mail.netease",
        category: IslandCatalogCategory::Mail,
        title_zh: "网易邮箱 (163/126)",
        title_en: "NetEase Mail",
        subtitle_zh: "163 / 126 邮箱授权码接入与正文阅读",
        subtitle_en: "163 / 126 IMAP sync & safe reader",
        sample_badge: "163",
        accent_rgb: [220, 38, 38],
        icon: &MacIcon::MAIL_ENVELOPE,
        preview_kind: CatalogPreviewKind::MailInbox,
        preview_page_id: ISLAND_PAGE_MAIL,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "mail.outlook",
        category: IslandCatalogCategory::Mail,
        title_zh: "Outlook 邮箱",
        title_en: "Outlook Mail",
        subtitle_zh: "Outlook / Exchange 邮件与会议邀请接入",
        subtitle_en: "Outlook inbox & calendar invite bridge",
        sample_badge: "Outlook",
        accent_rgb: [0, 120, 212],
        icon: &MacIcon::MAIL_ENVELOPE,
        preview_kind: CatalogPreviewKind::MailInbox,
        preview_page_id: ISLAND_PAGE_MAIL,
        linked_plugin_id: None,
    },
    IslandCatalogCard {
        id: "mail.otp",
        category: IslandCatalogCategory::Mail,
        title_zh: "验证码卡片",
        title_en: "OTP Code Card",
        subtitle_zh: "自动识别验证码、一键复制与定时脱敏隐藏",
        subtitle_en: "Auto OTP extraction, 1-click copy & mask",
        sample_badge: "482910",
        accent_rgb: [255, 214, 10],
        icon: &MacIcon::KEY_OTP,
        preview_kind: CatalogPreviewKind::OtpCode,
        preview_page_id: ISLAND_PAGE_MAIL,
        linked_plugin_id: None,
    },
];

/// Looks up a catalog card by its stable ID.
pub fn find_catalog_card(id: &str) -> Option<&'static IslandCatalogCard> {
    ISLAND_CATALOG
        .iter()
        .find(|card| card.id.eq_ignore_ascii_case(id))
}

/// Returns all catalog cards matching an optional category filter and search query.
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
                || card.title_en.to_ascii_lowercase().contains(&q)
                || card.id.to_ascii_lowercase().contains(&q)
        })
        .collect()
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
    sync_settings_from_catalog_cards(settings);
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

/// Synchronizes high-level backend module switches and linked `.rn` plugins from the fine-grained
/// `enabled_catalog_cards` list so adding/removing any card immediately updates NanoIsland.
pub fn sync_settings_from_catalog_cards(settings: &mut GalleryIslandSettings) {
    let has_any = |cards: &[String], ids: &[&str]| {
        ids.iter()
            .any(|id| cards.iter().any(|c| c.eq_ignore_ascii_case(id)))
    };
    let cards = &settings.enabled_catalog_cards;
    settings.show_media_lyrics = has_any(cards, &["basic.music"]);
    settings.show_resident_weather = has_any(cards, &["basic.weather"]);
    settings.show_network_speed = has_any(cards, &["ctrl.wifi", "util.hardware"]);
    settings.show_system_hud = has_any(cards, &["ctrl.volume", "ctrl.brightness", "ctrl.bluetooth"]);
    settings.enable_shelf_clip = has_any(cards, &["util.shelf", "util.clipboard"]);
    settings.enable_performance = has_any(cards, &["util.hardware", "ctrl.wifi"]);
    settings.enable_mail = has_any(
        cards,
        &[
            "mail.gmail",
            "mail.qq",
            "mail.netease",
            "mail.outlook",
            "mail.otp",
        ],
    );
    settings.enable_daily = has_any(
        cards,
        &[
            "basic.pomodoro",
            "basic.alarm",
            "basic.calendar",
            "sched.calendar",
            "sched.todos",
            "sched.feishu",
            "sched.dingtalk",
            "sched.wecom",
        ],
    );
    settings.enable_ai = has_any(
        cards,
        &[
            "ai.quota",
            "ai.tokens",
            "ai.chatgpt",
            "ai.claude",
            "ai.antigravity",
            "ai.dimo",
        ],
    );
    settings.enable_devices = has_any(
        cards,
        &[
            "msg.qq",
            "msg.wechat",
            "msg.feishu",
            "msg.wecom",
            "msg.dingtalk",
            "ctrl.bluetooth",
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_covers_all_seven_categories_with_unique_ids() {
        let mut seen = std::collections::HashSet::new();
        for card in ISLAND_CATALOG {
            assert!(seen.insert(card.id), "duplicate catalog card id: {}", card.id);
        }
        assert_eq!(ISLAND_CATALOG.len(), 33);
        for cat in IslandCatalogCategory::ALL {
            let cards = filter_catalog_cards(Some(cat), "", UiLocale::ZhCn);
            assert!(!cards.is_empty(), "category {cat:?} must not be empty");
        }
        for &default_id in DEFAULT_CATALOG_CARD_IDS {
            assert!(
                find_catalog_card(default_id).is_some(),
                "default catalog card id {default_id} must exist"
            );
        }
    }

    #[test]
    fn toggle_and_reorder_cards_sync_module_switches() {
        let mut settings = GalleryIslandSettings::default();
        assert!(is_catalog_card_enabled(&settings, "ai.dimo"));
        assert!(!toggle_catalog_card(&mut settings, "ai.dimo"));
        assert!(!is_catalog_card_enabled(&settings, "ai.dimo"));
        assert!(toggle_catalog_card(&mut settings, "ai.dimo"));
        assert!(is_catalog_card_enabled(&settings, "ai.dimo"));

        // Removing all mail cards disables enable_mail automatically.
        for id in ["mail.gmail", "mail.qq", "mail.netease", "mail.outlook", "mail.otp"] {
            if is_catalog_card_enabled(&settings, id) {
                toggle_catalog_card(&mut settings, id);
            }
        }
        assert!(!settings.enable_mail);
        assert!(toggle_catalog_card(&mut settings, "mail.outlook"));
        assert!(settings.enable_mail);

        // Moving the last enabled card up swaps it cleanly.
        let last_id = settings.enabled_catalog_cards.last().unwrap().clone();
        let len = settings.enabled_catalog_cards.len();
        assert!(move_catalog_card(&mut settings, &last_id, -1));
        assert_eq!(settings.enabled_catalog_cards[len - 2], last_id);
    }
}
