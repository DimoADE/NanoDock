//! WYSIWYG NanoIsland visual preview stage & configuration studio inside `gallery_window`.
#![forbid(unsafe_code)]

use std::sync::Arc;

use macos_kit::{MacTheme, controls::MacSlider, icons::MacIcon};
use macos_optical::smooth_k_for_gap_dip;
use rune::{Color, El, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{
    AiAgentEntry, AiAgentKind, AiAgentStatus, AiHubSnapshot, AiProviderKind, AiQuotaEntry,
    CalendarEvent, CalendarProviderKind, ClipboardItem, ClipboardKind, DailyHealthSnapshot,
    HealthState, ImAppKind, ImUnreadEntry, IslandHubSnapshot, ListeningPortEntry,
    LiveActivityEntry, LiveActivityKind, LunarInfo, MailFilterMode, MailSnapshot, MailSummary,
    NetworkProxySummary, OtpCard, PrivacyIndicatorState, SenseDevicesSnapshot, ShelfClipSnapshot,
    ShelfFileEntry, ShelfSubTab, SysPerfSnapshot, TodoItem, TodoRepeatRule, TopProcessEntry,
    WirelessDeviceEntry, WirelessTransport,
};

use crate::{
    UiLocale,
    colors::{fg_primary, fg_secondary, popover_card_border},
    island::{
        ISLAND_BRIDGE_ACTIVATE_GAP_DIP, ISLAND_PAGE_AI, ISLAND_PAGE_DAILY, ISLAND_PAGE_DEVICES,
        ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_SHELF_CLIP,
        IslandAlign, IslandColorScheme, IslandDockMode, IslandExpandTrigger, IslandMediaActivity,
        IslandNetworkActivity, IslandPhase, IslandPluginCard, IslandShapeStyle, IslandStyleMode,
        NanoIslandConfig, NanoIslandState, NanoIslandV2Config, compute_oled_shift_dip,
        nano_island_view,
    },
};

use super::gallery_island_cards::{render_island_catalog_workspace, render_island_view_switch};
use super::gallery_island_catalog::{DEFAULT_CATALOG_CARD_IDS, IslandCatalogCategory};
use super::gallery_island_controls::render_island_controls_scroll;
use super::gallery_window::Gallery;
use super::gallery_window_nav::gallery_misty_backdrop;

/// Active live preview specimen mode displayed inside the NanoIsland visual stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GalleryIslandPreviewMode {
    #[default]
    Compact,
    Expanded,
    Vertical,
    LiquidBridge,
}

impl GalleryIslandPreviewMode {
    const ALL: [Self; 4] = [Self::Compact, Self::Expanded, Self::Vertical, Self::LiquidBridge];

    const fn key_slug(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Expanded => "expanded",
            Self::Vertical => "vertical",
            Self::LiquidBridge => "bridge",
        }
    }

    const fn label(self, locale: UiLocale) -> &'static str {
        match (self, locale) {
            (Self::Compact, UiLocale::ZhCn) => "紧凑",
            (Self::Compact, UiLocale::ZhTw | UiLocale::ZhHk) => "緊湊",
            (Self::Compact, UiLocale::EnUs) => "Compact",
            (Self::Expanded, UiLocale::ZhCn) => "展开",
            (Self::Expanded, UiLocale::ZhTw | UiLocale::ZhHk) => "展開",
            (Self::Expanded, UiLocale::EnUs) => "Expanded",
            (Self::Vertical, UiLocale::ZhCn) => "竖排",
            (Self::Vertical, UiLocale::ZhTw) => "直排",
            (Self::Vertical, UiLocale::ZhHk) => "豎排",
            (Self::Vertical, UiLocale::EnUs) => "Vertical",
            (Self::LiquidBridge, UiLocale::ZhCn) => "液桥",
            (Self::LiquidBridge, UiLocale::ZhTw | UiLocale::ZhHk) => "液橋",
            (Self::LiquidBridge, UiLocale::EnUs) => "Bridge",
        }
    }
}

/// Complete declarative settings model synchronized between Widget Gallery and `shell-app`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GalleryIslandSettings {
    pub enabled: bool,
    pub shape_style: u32,
    pub style_mode: u32,
    pub color_scheme: u32,
    pub dock_mode: u32,
    pub horizontal_align: u32,
    pub scale_percent: u32,
    pub monitor_policy: u32,
    pub expand_trigger: u32,
    pub hover_expand_delay_ms: u32,
    pub auto_hide: bool,
    pub auto_hide_delay_secs: u32,
    pub hide_in_fullscreen: bool,
    pub hide_when_maximized: bool,
    pub enable_liquid_bridge: bool,
    pub show_media_lyrics: bool,
    pub show_network_speed: bool,
    pub show_system_hud: bool,
    pub mounted_plugins: Vec<String>,
    pub detached_count: usize,
    // NanoIsland v2 display protection & resident bar
    pub oled_pixel_shift: bool,
    pub exclude_from_capture: bool,
    pub show_resident_clock: bool,
    pub show_resident_lunar: bool,
    pub show_resident_weather: bool,
    // NanoIsland v2 6 modular page switches
    pub enable_shelf_clip: bool,
    pub enable_mail: bool,
    pub enable_daily: bool,
    pub enable_ai: bool,
    pub enable_performance: bool,
    pub enable_devices: bool,
    // NanoIsland v2 fine-grained module options
    pub mail_otp_auto_hide_secs: u32,
    pub mail_otp_only_notify: bool,
    pub mail_sync_to_server: bool,
    pub daily_remind_before_mins: u32,
    pub im_show_preview: bool,
    pub wireless_low_battery_threshold: u32,
    pub enabled_catalog_cards: Vec<String>,
}

/// Source-compatible alias matching v2 gallery settings terminology.
pub type GalleryIslandConfig = GalleryIslandSettings;

impl Default for GalleryIslandSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            shape_style: 0,
            style_mode: 0,
            color_scheme: 0,
            dock_mode: 0,
            horizontal_align: 0,
            scale_percent: 100,
            monitor_policy: 0,
            expand_trigger: 0,
            hover_expand_delay_ms: 220,
            auto_hide: false,
            auto_hide_delay_secs: 5,
            hide_in_fullscreen: true,
            hide_when_maximized: false,
            enable_liquid_bridge: true,
            show_media_lyrics: true,
            show_network_speed: true,
            show_system_hud: true,
            mounted_plugins: vec![
                "desk_hub".into(),
                "focus_pomodoro".into(),
                "weather_air".into(),
            ],
            detached_count: 0,
            oled_pixel_shift: false,
            exclude_from_capture: false,
            show_resident_clock: true,
            show_resident_lunar: false,
            show_resident_weather: true,
            enable_shelf_clip: true,
            enable_mail: true,
            enable_daily: true,
            enable_ai: true,
            enable_performance: true,
            enable_devices: true,
            mail_otp_auto_hide_secs: 60,
            mail_otp_only_notify: false,
            mail_sync_to_server: false,
            daily_remind_before_mins: 15,
            im_show_preview: false,
            wireless_low_battery_threshold: 20,
            enabled_catalog_cards: DEFAULT_CATALOG_CARD_IDS
                .iter()
                .map(|id| (*id).to_owned())
                .collect(),
        }
    }
}

impl GalleryIslandSettings {
    fn is_preview_page_enabled(&self, page_id: &str) -> bool {
        match page_id {
            ISLAND_PAGE_MEDIA => true,
            ISLAND_PAGE_SHELF_CLIP => self.enable_shelf_clip,
            ISLAND_PAGE_MAIL => self.enable_mail,
            ISLAND_PAGE_DAILY => self.enable_daily,
            ISLAND_PAGE_AI => self.enable_ai,
            ISLAND_PAGE_PERFORMANCE => self.enable_performance,
            ISLAND_PAGE_DEVICES => self.enable_devices,
            _ => false,
        }
    }

    fn to_v2_config(&self) -> NanoIslandV2Config {
        NanoIslandV2Config {
            enable_shelf_clip: self.enable_shelf_clip,
            enable_mail: self.enable_mail,
            enable_daily: self.enable_daily,
            enable_ai: self.enable_ai,
            enable_performance: self.enable_performance,
            enable_devices: self.enable_devices,
            oled_pixel_shift: self.oled_pixel_shift,
            exclude_from_capture: self.exclude_from_capture,
            show_resident_clock: self.show_resident_clock,
            show_resident_lunar: self.show_resident_lunar,
            show_resident_weather: self.show_resident_weather,
            ..NanoIslandV2Config::default()
        }
    }
}

/// User actions emitted from the NanoIsland studio pane to the shell host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GalleryIslandAction {
    Update(GalleryIslandSettings),
    RecallAllDetached,
    OpenIslandWorkshop,
}

pub type GalleryIslandCallback = Arc<dyn Fn(GalleryIslandAction) + Send + Sync>;

/// State slice embedded inside [`Gallery`] for the NanoIsland visual studio.
#[derive(Clone)]
pub struct GalleryIslandState {
    pub active: bool,
    pub sidebar_expanded: bool,
    pub selected_category: Option<IslandCatalogCategory>,
    pub show_settings_panel: bool,
    pub settings: GalleryIslandSettings,
    pub preview_mode: GalleryIslandPreviewMode,
    pub preview_page_id: Option<String>,
    pub bridge_gap_dip: f32,
    pub on_action: Option<GalleryIslandCallback>,
}

impl Default for GalleryIslandState {
    fn default() -> Self {
        Self {
            active: false,
            sidebar_expanded: true,
            selected_category: None,
            show_settings_panel: false,
            settings: GalleryIslandSettings::default(),
            preview_mode: GalleryIslandPreviewMode::default(),
            preview_page_id: None,
            bridge_gap_dip: 18.0,
            on_action: None,
        }
    }
}

impl Gallery {
    /// Activates the NanoIsland categorized component library pane inside the Widget Gallery.
    pub fn select_island(&mut self) {
        self.select_island_category(None);
    }

    /// Selects the NanoIsland root (`None`) or one of its 7 categorized component groups.
    pub fn select_island_category(&mut self, category: Option<IslandCatalogCategory>) {
        self.island_studio.active = true;
        self.island_studio.selected_category = category;
        self.island_studio.show_settings_panel = false;
        if let Some(cat) = category {
            self.island_studio.preview_page_id = Some(cat.default_preview_page().to_owned());
        }
        self.workshop.active = false;
        self.query = Default::default();
        self.dragging = None;
        self.error = None;
    }
}

impl GalleryIslandState {
    /// Emits the current [`GalleryIslandSettings`] snapshot to `on_action`.
    pub fn emit_update(&self) {
        self.emit_action(GalleryIslandAction::Update(self.settings.clone()));
    }

    pub(super) fn emit_action(&self, action: GalleryIslandAction) {
        if let Some(cb) = &self.on_action {
            cb(action);
        }
    }

    pub(super) fn has_plugin(&self, id: &str) -> bool {
        self.settings.mounted_plugins.iter().any(|p| p == id)
    }

    pub(super) fn toggle_plugin(&mut self, id: &str) {
        if let Some(pos) = self.settings.mounted_plugins.iter().position(|p| p == id) {
            self.settings.mounted_plugins.remove(pos);
        } else {
            self.settings.mounted_plugins.push(id.to_owned());
        }
        self.emit_update();
    }
}

const PREVIEW_V2_PAGES: [&str; 7] = [
    ISLAND_PAGE_MEDIA,
    ISLAND_PAGE_DAILY,
    ISLAND_PAGE_SHELF_CLIP,
    ISLAND_PAGE_MAIL,
    ISLAND_PAGE_AI,
    ISLAND_PAGE_PERFORMANCE,
    ISLAND_PAGE_DEVICES,
];

fn preview_page_label(page_id: &str, locale: UiLocale) -> &'static str {
    let zh_hant = matches!(locale, UiLocale::ZhTw | UiLocale::ZhHk);
    let en = locale == UiLocale::EnUs;
    match page_id {
        ISLAND_PAGE_MEDIA => if en { "Media" } else if zh_hant { "媒體" } else { "媒体" },
        ISLAND_PAGE_DAILY => if en { "Daily" } else { "日程" },
        ISLAND_PAGE_SHELF_CLIP => if en { "Shelf" } else { "置物" },
        ISLAND_PAGE_MAIL => if en { "Mail" } else if zh_hant { "郵箱" } else { "邮箱" },
        ISLAND_PAGE_AI => "AI",
        ISLAND_PAGE_PERFORMANCE => if en { "Perf" } else if zh_hant { "效能" } else { "性能" },
        ISLAND_PAGE_DEVICES => if en { "Devices" } else if zh_hant { "裝置" } else { "外设" },
        _ => "NanoIsland",
    }
}

fn loc<'a>(locale: UiLocale, zh_cn: &'a str, zh_hant: &'a str, en: &'a str) -> &'a str {
    match locale {
        UiLocale::EnUs => en,
        UiLocale::ZhTw | UiLocale::ZhHk => zh_hant,
        UiLocale::ZhCn => zh_cn,
    }
}

fn demo_shelf_snapshot(locale: UiLocale) -> ShelfClipSnapshot {
    let mk_file = |id: &str, path: &str, name: &str, ext: &str, is_image: bool, size_bytes: u64| ShelfFileEntry {
        id: id.into(), path: path.into(), display_name: name.into(), extension: ext.into(),
        is_dir: false, is_image, size_bytes, added_unix_secs: 1_766_381_200,
    };
    ShelfClipSnapshot {
        active_tab: ShelfSubTab::Shelf,
        files: vec![
            mk_file("f1", "D:\\Work\\NanoDock-v2-Spec.pdf", "NanoDock-v2-Spec.pdf", "pdf", false, 2_480_000),
            mk_file("f2", "D:\\Design\\LiquidGlass-Preview.png", "LiquidGlass-Preview.png", "png", true, 1_120_000),
            mk_file("f3", "D:\\Release\\notes-v2.md", "notes-v2.md", "md", false, 18_432),
        ],
        clipboard_items: vec![
            ClipboardItem {
                id: "c1".into(), kind: ClipboardKind::Text,
                preview: "cargo gc test -p shell-ui".into(), payload: "cargo gc test -p shell-ui".into(),
                source_app: "Windows Terminal".into(), pinned: true, captured_unix_secs: 1_766_382_000,
            },
            ClipboardItem {
                id: "c2".into(), kind: ClipboardKind::ImageThumb,
                preview: loc(locale, "1920x1080 PNG 截图", "1920x1080 PNG 截圖", "1920x1080 PNG Screenshot").into(),
                payload: "screenshot.png".into(), source_app: "NanoShot".into(),
                pinned: false, captured_unix_secs: 1_766_382_300,
            },
        ],
        clipboard_enabled: true,
        last_feedback: None,
    }
}

fn demo_mail_snapshot(locale: UiLocale) -> MailSnapshot {
    MailSnapshot {
        connected_accounts: 2,
        unread_count: 3,
        filter: MailFilterMode::All,
        active_otp: Some(OtpCard {
            mail_id: "m1".into(), account_id: "acc_qq".into(), code: "482910".into(),
            sender: "GitHub".into(),
            subject: loc(locale, "设备登录验证码", "裝置登入驗證碼", "Device verification code").into(),
            received_unix_secs: 1_766_383_000, auto_hide_remaining_secs: 60, masked: false,
        }),
        messages: vec![
            MailSummary {
                mail_id: "m1".into(), account_id: "acc_qq".into(),
                account_label: loc(locale, "QQ 邮箱", "QQ 郵箱", "Work Mail").into(),
                uid: 1081, sender: "GitHub".into(),
                subject: loc(locale, "您的登录验证码为 482910", "您的登入驗證碼為 482910", "Your sign-in code is 482910").into(),
                snippet: loc(locale, "请在 10 分钟内输入 482910 完成验证。", "請在 10 分鐘內輸入 482910 完成驗證。", "Enter 482910 within 10 minutes.").into(),
                received_unix_secs: 1_766_383_000, unread: true, in_trash: false,
                otp_code: Some("482910".into()), has_calendar_invite: false, invite_ignored: false,
            },
            MailSummary {
                mail_id: "m2".into(), account_id: "acc_icloud".into(), account_label: "iCloud".into(),
                uid: 1082, sender: loc(locale, "设计团队", "設計團隊", "Design Team").into(),
                subject: loc(locale, "会议邀请：NanoIsland v2 视觉评审", "會議邀請：NanoIsland v2 視覺評審", "Invite: NanoIsland v2 Visual Review").into(),
                snippet: loc(locale, "今日 15:30 · Tahoe 会议室", "今日 15:30 · Tahoe 會議室", "Today 15:30 · Room Tahoe").into(),
                received_unix_secs: 1_766_381_800, unread: true, in_trash: false,
                otp_code: None, has_calendar_invite: true, invite_ignored: false,
            },
        ],
        selected_detail: None,
        sync_actions_to_server: false,
        otp_only_notify: false,
        last_sync_status: loc(locale, "刚刚已同步", "剛剛已同步", "Synced just now").into(),
    }
}

fn demo_daily_snapshot(locale: UiLocale) -> DailyHealthSnapshot {
    DailyHealthSnapshot {
        selected_year: 2026, selected_month: 12, selected_day: 22, active_subtab: 0,
        lunar: LunarInfo {
            month_day_text: loc(locale, "冬月十三", "冬月十三", "Lunar Nov 13").into(),
            solar_term: Some(loc(locale, "冬至", "冬至", "Solstice").into()),
            festival: None,
        },
        days_with_events: vec![18, 22, 24, 28],
        day_events: vec![
            CalendarEvent {
                id: "ev1".into(), dedup_key: "ev1".into(), source: CalendarProviderKind::Feishu,
                source_label: loc(locale, "飞书", "飛書", "Feishu").into(),
                title: loc(locale, "NanoIsland v2 视觉评审", "NanoIsland v2 視覺評審", "NanoIsland v2 Design Review").into(),
                location: "15:30 · Tahoe".into(), start_unix_secs: 1_766_388_600, end_unix_secs: 1_766_392_200,
                all_day: false, accent_rgb: [59, 130, 246],
                meeting_url: Some("https://vc.feishu.cn/j/nanodock".into()), ignored: false,
            },
            CalendarEvent {
                id: "ev2".into(), dedup_key: "ev2".into(), source: CalendarProviderKind::Local,
                source_label: loc(locale, "本地", "本地", "Local").into(),
                title: loc(locale, "发布 0.2.7 验收清单", "發布 0.2.7 驗收清單", "Release 0.2.7 Checklist").into(),
                location: "17:00".into(), start_unix_secs: 1_766_394_000, end_unix_secs: 1_766_395_800,
                all_day: false, accent_rgb: [175, 82, 222], meeting_url: None, ignored: false,
            },
        ],
        selected_event_id: Some("ev1".into()),
        todos: vec![
            TodoItem {
                id: "t1".into(),
                title: loc(locale, "三态检查 5 款皮肤对比度", "三態檢查 5 款皮膚對比度", "Verify 5 skins in Light/Dark/RT").into(),
                completed: false, repeat: TodoRepeatRule::Once, remind_at_unix_secs: None, source_tag: "NanoDock".into(),
            },
            TodoItem {
                id: "t2".into(),
                title: loc(locale, "补充 250ml 温水", "補充 250ml 溫水", "Drink 250ml warm water").into(),
                completed: true, repeat: TodoRepeatRule::Daily, remind_at_unix_secs: None,
                source_tag: loc(locale, "健康", "健康", "Health").into(),
            },
        ],
        health: HealthState {
            water_drank_ml: 1250, water_goal_ml: 2000, water_cup_ml: 250,
            water_records_today: vec![250, 250, 250, 250, 250],
            next_water_mins: 24, next_sedentary_mins: 18, next_eye_care_mins: 11, focus_dnd_active: false,
        },
        sync_status: loc(locale, "飞书 · iCloud 已同步", "飛書 · iCloud 已同步", "Feishu · iCloud synced").into(),
        remind_before_mins: 15,
    }
}

fn demo_ai_snapshot(locale: UiLocale) -> AiHubSnapshot {
    let mk_quota = |id: &str, provider: AiProviderKind, label: &str, pin: bool, rem: Option<f32>, p: &str, s: &str, rst: &str| AiQuotaEntry {
        account_id: id.into(), provider, label: label.into(), accent_rgb: provider.default_accent_rgb(),
        pin_on_resident_bar: pin, primary_remaining_01: rem, primary_text: p.into(),
        secondary_text: s.into(), reset_countdown_text: rst.into(),
        healthy: true, error_hint: None, updated_unix_secs: 1_766_383_000,
    };
    AiHubSnapshot {
        active_subtab: 0,
        quotas: vec![
            mk_quota("ai_claude", AiProviderKind::Claude, "Claude Max", true, Some(0.78),
                loc(locale, "5h 剩余 78%", "5h 剩餘 78%", "5h 78% left"),
                loc(locale, "周额度 64%", "週額度 64%", "Weekly 64%"), "2h15m"),
            mk_quota("ai_codex", AiProviderKind::Codex, "Codex Pro", true, Some(0.64),
                loc(locale, "5h 剩余 64%", "5h 剩餘 64%", "5h 64% left"),
                loc(locale, "周额度 82%", "週額度 82%", "Weekly 82%"), "3h40m"),
            mk_quota("ai_ds", AiProviderKind::DeepSeek, "DeepSeek", false, None,
                loc(locale, "余额 ¥42.50", "餘額 ¥42.50", "Bal ¥42.50"), "API", ""),
        ],
        agents: vec![
            AiAgentEntry {
                session_id: "ag1".into(), kind: AiAgentKind::ClaudeCode, title: "Claude Code".into(),
                workspace_name: "NanoDock".into(), status: AiAgentStatus::Thinking,
                status_detail: loc(locale, "正在编辑 gallery_island.rs", "正在編輯 gallery_island.rs", "Editing gallery_island.rs").into(),
                target_hwnd: 0, updated_unix_secs: 1_766_383_000,
            },
            AiAgentEntry {
                session_id: "ag2".into(), kind: AiAgentKind::CodexCli, title: "Codex CLI".into(),
                workspace_name: "shell-ui".into(), status: AiAgentStatus::Completed,
                status_detail: loc(locale, "单元测试全部通过", "單元測試全部通過", "All unit tests passed").into(),
                target_hwnd: 0, updated_unix_secs: 1_766_382_900,
            },
        ],
        refreshing: false,
    }
}

fn demo_perf_snapshot() -> SysPerfSnapshot {
    SysPerfSnapshot {
        active_subtab: 0, cpu_percent: 22.4, gpu_percent: 31.0, gpu_vram_text: "3.4 / 12 GB".into(),
        memory_percent: 48.0, memory_text: "15.4 / 32 GB".into(), disk_percent: 14.0,
        disk_io_text: "84 MB/s".into(), down_kbps: 14_848.0, up_kbps: 2_355.0,
        top_processes: vec![
            TopProcessEntry { pid: 4120, name: "shell-app.exe".into(), cpu_percent: 4.2, memory_mb: 186 },
            TopProcessEntry { pid: 8824, name: "rust-analyzer.exe".into(), cpu_percent: 11.6, memory_mb: 1420 },
            TopProcessEntry { pid: 5312, name: "Code.exe".into(), cpu_percent: 3.1, memory_mb: 640 },
        ],
        dev_ports: vec![
            ListeningPortEntry { protocol: "TCP".into(), port: 3000, pid: 9120, process_name: "node.exe".into() },
            ListeningPortEntry { protocol: "TCP".into(), port: 5173, pid: 9410, process_name: "vite".into() },
            ListeningPortEntry { protocol: "TCP".into(), port: 8080, pid: 7742, process_name: "api-server".into() },
        ],
        proxy: NetworkProxySummary { tun_active: true, proxy_label: "Clash TUN".into(), exit_region: "Tokyo".into(), latency_ms: Some(38) },
    }
}

fn demo_devices_snapshot(locale: UiLocale, show_preview: bool, low_bat_threshold: u32) -> SenseDevicesSnapshot {
    let threshold = low_bat_threshold.clamp(5, 50) as u8;
    let mk_dev = |id: &str, name: &str, cat: &str, transport: WirelessTransport, pct: u8, pin: bool| WirelessDeviceEntry {
        device_id: id.into(), name: name.into(), category: cat.into(), transport, connected: true,
        battery_percent: Some(pct), low_battery: pct <= threshold, pin_on_resident_bar: pin,
    };
    SenseDevicesSnapshot {
        active_subtab: 0,
        wireless_devices: vec![
            mk_dev("bt_airpods", "AirPods Pro 2", loc(locale, "耳机", "耳機", "Audio"), WirelessTransport::Bluetooth, 86, true),
            mk_dev("bt_mouse", "MX Master 3S", loc(locale, "鼠标", "滑鼠", "Mouse"), WirelessTransport::Receiver24Ghz, 18, true),
            mk_dev("bt_kb", "Keychron Q1 Pro", loc(locale, "键盘", "鍵盤", "Keyboard"), WirelessTransport::Bluetooth, 62, false),
        ],
        im_unreads: vec![
            ImUnreadEntry {
                id: "im_wx".into(), app: ImAppKind::WeChat, account_label: loc(locale, "微信", "微信", "WeChat").into(),
                unread_count: 3, target_hwnd: 0,
                preview_text: show_preview.then(|| loc(locale, "林默：已更新玻璃规范…", "林默：已更新玻璃規範…", "Alex: Updated the glass spec...").into()),
            },
            ImUnreadEntry {
                id: "im_fs".into(), app: ImAppKind::Feishu, account_label: loc(locale, "飞书", "飛書", "Feishu").into(),
                unread_count: 2, target_hwnd: 0,
                preview_text: show_preview.then(|| loc(locale, "视觉评审 15 分钟后开始", "視覺評審 15 分鐘後開始", "Design Sync starts in 15m").into()),
            },
        ],
        privacy: PrivacyIndicatorState {
            camera_active: false, camera_process: None,
            mic_active: true, mic_process: Some("Feishu.exe".into()),
            screen_share_active: false, screen_share_process: None,
        },
        caps_lock_on: false,
        ime_label: loc(locale, "中", "中", "EN").into(),
    }
}

/// Builds a realistic localized [`IslandHubSnapshot`] populated with all 6 v2 module domains
/// for WYSIWYG previews inside Widget Gallery and `macos-kit-studio`.
pub fn demo_island_hub_snapshot(locale: UiLocale) -> IslandHubSnapshot {
    IslandHubSnapshot {
        shelf: demo_shelf_snapshot(locale),
        mail: demo_mail_snapshot(locale),
        daily: demo_daily_snapshot(locale),
        ai: demo_ai_snapshot(locale),
        perf: demo_perf_snapshot(),
        devices: demo_devices_snapshot(locale, false, 20),
        live_activities: vec![LiveActivityEntry {
            task_id: "la1".into(), kind: LiveActivityKind::Archive,
            title: "NanoArchive".into(), detail: "release-v2.7z".into(),
            progress_01: 0.72, cancellable: true,
        }],
        active_alert: None,
        clock_text: "14:28".into(),
        lunar_short: loc(locale, "冬月十三", "冬月十三", "Nov 13").into(),
        weather_text: loc(locale, "23° 晴", "23° 晴", "23° Clear").into(),
        focus_remaining_text: "24:59".into(),
        album_accent_rgb: Some([104, 146, 255]),
    }
}

/// Populates `island.hub` with realistic localized NanoIsland v2 demo data (usable from crates
/// like `macos-kit-studio` without requiring a direct dependency on `shell-island-core`).
pub fn populate_demo_island_hub(island: &mut NanoIslandState, locale: UiLocale) {
    island.set_hub_snapshot(demo_island_hub_snapshot(locale));
}

fn sample_media(locale: UiLocale) -> IslandMediaActivity {
    IslandMediaActivity {
        playing: true,
        title: loc(locale, "午夜霓虹 · Midnight City", "午夜霓虹 · Midnight City", "Midnight City").into(),
        artist: "M83".into(),
        album: loc(locale, "液态玻璃原声", "液態玻璃原聲", "Hurry Up, We're Dreaming").into(),
        lyric_line: loc(
            locale,
            "霓虹沿着海岸线缓缓流淌，光影交错",
            "霓虹沿著海岸線緩緩流淌，光影交錯",
            "Waiting in a car, waiting for a ride in the dark",
        ).into(),
        progress_01: 0.44, elapsed_secs: 106, duration_secs: 243,
        thumbnail: None, audio_levels: [0.48, 0.88, 0.64, 0.76],
    }
}

fn plugin_card(id: &str, title: &str, summary: &str, accent_rgb: [u8; 3]) -> IslandPluginCard {
    IslandPluginCard {
        widget_id: id.into(), title: title.into(), summary: summary.into(), accent_rgb,
        tree_compact: None, tree_expanded: None, tree_vertical: None, tree_detached: None,
    }
}

fn sample_mounted_cards(locale: UiLocale, mounted: &[String]) -> Vec<IslandPluginCard> {
    mounted.iter().filter_map(|id| match id.as_str() {
        "focus_pomodoro" => Some(plugin_card(
            id, loc(locale, "番茄钟", "番茄鐘", "Pomodoro"),
            loc(locale, "专注计时 · 剩余 24:59", "專注計時 · 剩餘 24:59", "Focus · 24:59 remaining"), [255, 159, 10],
        )),
        "weather_air" => Some(plugin_card(
            id, loc(locale, "天气", "天氣", "Weather"),
            loc(locale, "晴朗 23° · 空气优", "晴朗 23° · 空氣優", "Clear 23° · AQI 24"), [56, 189, 248],
        )),
        "system_pulse" => Some(plugin_card(
            id, loc(locale, "性能", "效能", "Pulse"),
            loc(locale, "处理器 18% · 内存 46%", "處理器 18% · 記憶體 46%", "CPU 18% · Memory 46%"), [48, 209, 88],
        )),
        "desk_hub" => Some(plugin_card(
            id, loc(locale, "音频", "音訊", "Audio"),
            loc(locale, "系统混音 · 立体声输出", "系統混音 · 立體聲輸出", "Audio Hub · Stereo"), [255, 55, 95],
        )),
        _ => None,
    }).collect()
}

fn compute_detached_preview_rect(
    dock: IslandDockMode,
    main_rect: [f32; 4],
    canvas: (f32, f32),
    gap_dip: f32,
) -> [f32; 4] {
    let (det_w, det_h, gap) = (160.0_f32, 44.0_f32, gap_dip.clamp(0.0, 96.0));
    let [mx, my, mw, mh] = main_rect;
    let cx = (mx + (mw - det_w) * 0.5).clamp(8.0, (canvas.0 - det_w - 8.0).max(8.0));
    let cy = (my + (mh - det_h) * 0.5).clamp(4.0, (canvas.1 - det_h - 4.0).max(4.0));
    let (x, y) = match dock {
        IslandDockMode::TopMenubarFusion | IslandDockMode::TopFloating => {
            (cx, (my + mh + gap).min((canvas.1 - det_h - 4.0).max(4.0)))
        }
        IslandDockMode::BottomEdge => (cx, (my - gap - det_h).max(4.0)),
        IslandDockMode::LeftVertical => ((mx + mw + gap).min((canvas.0 - det_w - 8.0).max(8.0)), cy),
        IslandDockMode::RightVertical => ((mx - gap - det_w).max(8.0), cy),
    };
    [x, y, det_w, det_h]
}

pub(super) fn build_preview_island_state(s: &Gallery, canvas_size: (f32, f32)) -> NanoIslandState {
    let cfg = &s.island_studio.settings;
    let selected_dock = IslandDockMode::from_pref(cfg.dock_mode);
    let dock_mode = if s.island_studio.preview_mode == GalleryIslandPreviewMode::Vertical
        && !selected_dock.is_vertical()
    {
        IslandDockMode::LeftVertical
    } else {
        selected_dock
    };
    let mut island = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::from_pref(cfg.shape_style),
        style_mode: IslandStyleMode::from_pref(cfg.style_mode),
        color_scheme: IslandColorScheme::from_pref(cfg.color_scheme),
        dock_mode,
        horizontal_align: IslandAlign::from_pref(cfg.horizontal_align),
        scale_percent: cfg.scale_percent.clamp(80, 140),
        expand_trigger: IslandExpandTrigger::from_pref(cfg.expand_trigger),
        hover_expand_delay_ms: cfg.hover_expand_delay_ms.clamp(100, 800),
        auto_hide: cfg.auto_hide,
        auto_hide_delay_secs: cfg.auto_hide_delay_secs.clamp(2, 30),
        hide_in_fullscreen: cfg.hide_in_fullscreen,
        hide_when_maximized: cfg.hide_when_maximized,
        enable_liquid_bridge: cfg.enable_liquid_bridge,
        show_media_lyrics: cfg.show_media_lyrics,
        show_network_speed: cfg.show_network_speed,
        show_system_hud: cfg.show_system_hud,
    });
    island.v2 = cfg.to_v2_config();
    island.oled_shift_dip = if cfg.oled_pixel_shift {
        compute_oled_shift_dip(2, !dock_mode.is_vertical())
    } else {
        (0.0, 0.0)
    };
    island.locale = s.locale;
    island.dark_mode = s.dark;
    island.reduce_transparency = s.reduced;
    island.canvas_size_dip = canvas_size;
    island.media = Some(sample_media(s.locale));
    island.network = Some(IslandNetworkActivity { down_kbps: 14_848.0, up_kbps: 2_355.0 });
    island.mounted_cards = sample_mounted_cards(s.locale, &cfg.mounted_plugins);
    island.waveform_phase = 1.15;

    let mut hub = demo_island_hub_snapshot(s.locale);
    hub.mail.otp_only_notify = cfg.mail_otp_only_notify;
    hub.mail.sync_actions_to_server = cfg.mail_sync_to_server;
    if let Some(otp) = &mut hub.mail.active_otp {
        otp.auto_hide_remaining_secs = cfg.mail_otp_auto_hide_secs;
    }
    hub.daily.remind_before_mins = cfg.daily_remind_before_mins;
    hub.devices = demo_devices_snapshot(
        s.locale,
        cfg.im_show_preview,
        cfg.wireless_low_battery_threshold,
    );
    island.set_hub_snapshot(hub);

    if let Some(page_id) = &s.island_studio.preview_page_id
        && cfg.is_preview_page_enabled(page_id)
    {
        island.active_tab_widget_id = Some(page_id.clone());
    }

    match s.island_studio.preview_mode {
        GalleryIslandPreviewMode::Expanded => {
            island.phase = IslandPhase::Expanded;
            island.expand_progress.snap(1.0);
            island.show_lyrics_panel = cfg.show_media_lyrics;
        }
        GalleryIslandPreviewMode::LiquidBridge => {
            let main_rect = island.current_capsule_rect_dip(canvas_size.0, canvas_size.1);
            let gap = s.island_studio.bridge_gap_dip.clamp(0.0, 96.0);
            let det_rect = compute_detached_preview_rect(dock_mode, main_rect, canvas_size, gap);
            let target_id = island
                .mounted_cards
                .first()
                .map_or_else(|| "focus_pomodoro".to_owned(), |c| c.widget_id.clone());
            island.begin_detach_drag(target_id, det_rect);
            if gap > ISLAND_BRIDGE_ACTIVATE_GAP_DIP {
                island.phase = IslandPhase::DraggingDetach;
            }
            island.update_bridge_proximity(det_rect, gap);
            island.bridge_opacity.snap(1.0);
        }
        GalleryIslandPreviewMode::Compact | GalleryIslandPreviewMode::Vertical => {
            island.phase = IslandPhase::Compact;
            island.expand_progress.snap(0.0);
        }
    }
    island
}

fn render_stage_header(s: &Gallery, stage_dark: bool, theme: &MacTheme) -> El {
    let fg = fg_primary(stage_dark);
    let accent = theme.accent_color();
    let cfg = &s.island_studio.settings;
    let status_text = match (cfg.enabled, s.locale) {
        (true, UiLocale::ZhCn) => format!("已启用 · {}%", cfg.scale_percent),
        (true, UiLocale::ZhTw | UiLocale::ZhHk) => format!("已啟用 · {}%", cfg.scale_percent),
        (true, UiLocale::EnUs) => format!("Enabled · {}%", cfg.scale_percent),
        (false, UiLocale::ZhCn) => format!("未启用 · {}%", cfg.scale_percent),
        (false, UiLocale::ZhTw | UiLocale::ZhHk) => format!("未啟用 · {}%", cfg.scale_percent),
        (false, UiLocale::EnUs) => format!("Off · {}%", cfg.scale_percent),
    };
    let (status_bg, status_ink) = if cfg.enabled {
        (accent.alpha(0.18), accent)
    } else {
        (fg.alpha(0.08), fg_secondary(stage_dark))
    };

    let mut mode_bar = row().key("gallery-island-preview-modes").gap(4.0).center_y();
    for mode in GalleryIslandPreviewMode::ALL {
        let active = s.island_studio.preview_mode == mode;
        let lbl = mode.label(s.locale);
        let (bg, hover, ink) = if active {
            (accent, accent.alpha(0.88), Color::WHITE)
        } else {
            (fg.alpha(0.08), fg.alpha(0.16), fg)
        };
        mode_bar = mode_bar.child(
            row()
                .key(format!("gallery-island-mode-{}", mode.key_slug())).role("tab").label(lbl)
                .h(24.0).px(9.0).radius(12.0).center().fill(bg).hover(hover).hit()
                .on_press(move |g: &mut Gallery| g.island_studio.preview_mode = mode)
                .child(text(lbl).font(TextStyle::new(11.0, if active { 620.0 } else { 520.0 })).color(ink)),
        );
    }

    row()
        .key("gallery-island-stage-header").w_full().h(28.0).center_y().gap(8.0)
        .child(icon(&MacIcon::ISLAND_PILL, 14.0).color(accent))
        .child(text("NanoIsland").font(TextStyle::new(14.0, 660.0)).color(fg))
        .child(
            el().key("gallery-island-status-pill").h(20.0).px(8.0).radius(10.0).center().fill(status_bg)
                .child(text(status_text).font(TextStyle::new(10.5, 600.0).features("'tnum' 1")).color(status_ink)),
        )
        .child(spacer())
        .child(mode_bar)
}

fn render_expanded_page_bar(s: &Gallery, active_page: &str, stage_dark: bool, theme: &MacTheme) -> El {
    let (fg, accent, cfg) = (fg_primary(stage_dark), theme.accent_color(), &s.island_studio.settings);
    let title = loc(s.locale, "模块预览", "模組預覽", "Page");
    let mut pills = row().key("gallery-island-v2-page-pills").gap(4.0).center_y();
    for page_id in PREVIEW_V2_PAGES {
        if !cfg.is_preview_page_enabled(page_id) {
            continue;
        }
        let active = active_page == page_id;
        let lbl = preview_page_label(page_id, s.locale);
        let (bg, hover, ink) = if active { (accent, accent.alpha(0.88), Color::WHITE) } else { (fg.alpha(0.08), fg.alpha(0.16), fg) };
        pills = pills.child(
            row()
                .key(format!("gallery-island-v2-page-{page_id}")).role("tab").label(lbl)
                .h(22.0).px(8.0).radius(11.0).center().fill(bg).hover(hover).hit()
                .on_press(move |g: &mut Gallery| g.island_studio.preview_page_id = Some(page_id.to_owned()))
                .child(text(lbl).font(TextStyle::new(10.5, if active { 620.0 } else { 520.0 })).color(ink)),
        );
    }
    row()
        .key("gallery-island-v2-page-bar").w_full().h(26.0).center_y().gap(8.0)
        .child(text(title).font(TextStyle::new(11.0, 560.0)).color(fg_secondary(stage_dark)))
        .child(pills)
}

fn render_bridge_gap_controls(s: &Gallery, stage_dark: bool, theme: &MacTheme) -> El {
    let fg = fg_primary(stage_dark);
    let accent = theme.accent_color();
    let gap = s.island_studio.bridge_gap_dip.clamp(0.0, 96.0);
    let bridged = s.island_studio.settings.enable_liquid_bridge && smooth_k_for_gap_dip(gap, false) > 0.0;
    let (title, state_lbl) = match s.locale {
        UiLocale::ZhCn => ("液桥间距", if bridged { "液态融合" } else { "已分离" }),
        UiLocale::ZhTw | UiLocale::ZhHk => ("液橋間距", if bridged { "液態融合" } else { "已分離" }),
        UiLocale::EnUs => ("Bridge Gap", if bridged { "Bridged" } else { "Detached" }),
    };

    let mut presets = row().gap(4.0).center_y();
    for val in [8u32, 24, 48, 84] {
        let active = (gap - val as f32).abs() <= 2.0;
        let (bg, hover, ink) = if active {
            (accent, accent.alpha(0.88), Color::WHITE)
        } else {
            (fg.alpha(0.08), fg.alpha(0.16), fg)
        };
        presets = presets.child(
            row()
                .key(format!("gallery-island-gap-{val}")).role("button").label(format!("{title} {val}"))
                .h(22.0).px(8.0).radius(11.0).center().fill(bg).hover(hover).hit()
                .on_press(move |g: &mut Gallery| g.island_studio.bridge_gap_dip = val as f32)
                .child(text(val.to_string()).font(TextStyle::new(10.5, 600.0).features("'tnum' 1")).color(ink)),
        );
    }

    row()
        .key("gallery-island-bridge-controls").w_full().h(28.0).center_y().gap(8.0)
        .child(text(title).font(TextStyle::new(11.5, 560.0)).color(fg_secondary(stage_dark)))
        .child(
            MacSlider::new("gallery-island-bridge-slider", gap).range(0.0..=96.0).step(2.0).width(150.0)
                .label(title).hide_label().value_text(format!("{gap:.0}"))
                .on_change(|g: &mut Gallery, v, _| g.island_studio.bridge_gap_dip = v.clamp(0.0, 96.0))
                .build(theme),
        )
        .child(presets)
        .child(spacer())
        .child(
            text(format!("{gap:.0} · {state_lbl}"))
                .font(TextStyle::new(11.0, 600.0).features("'tnum' 1"))
                .color(if bridged { accent } else { fg_secondary(stage_dark) }),
        )
}

fn render_preview_stage(s: &Gallery, pane_w: f32, theme: &MacTheme) -> El {
    let is_bridge = s.island_studio.preview_mode == GalleryIslandPreviewMode::LiquidBridge;
    let is_expanded = s.island_studio.preview_mode == GalleryIslandPreviewMode::Expanded;
    let is_notch = IslandShapeStyle::from_pref(s.island_studio.settings.shape_style).is_edge_notch();
    let stage_h = if is_expanded { 306.0 } else { 254.0 };
    let canvas_h = if is_expanded { 232.0 } else if is_bridge { 164.0 } else { 198.0 };
    let canvas_size = ((pane_w - 64.0).max(300.0), canvas_h);
    let preview_state = build_preview_island_state(s, canvas_size);
    let active_page = preview_state.active_page_id();
    let stage_dark = preview_state.effective_dark();
    let stage_w = (pane_w - 36.0).max(320.0);
    let island_el = nano_island_view(&preview_state);

    let live_host = if is_notch {
        let screen_tint = if stage_dark { Color::BLACK.alpha(0.18) } else { Color::WHITE.alpha(0.22) };
        let mini_screen = el()
            .key("gallery-island-notch-frame").size(canvas_size.0, canvas_size.1)
            .radius(12.0).continuous_corners().clip_rounded(12.0)
            .fill(screen_tint).border(1.0, popover_card_border(stage_dark))
            .child(island_el);
        col().key("gallery-island-live-host").w_full().grow(1.0).min_h(0.0).items_center().inert().child(mini_screen)
    } else {
        el().key("gallery-island-live-host").w_full().grow(1.0).min_h(0.0).center().inert().child(island_el)
    };

    let mut stage = col()
        .key("gallery-island-stage").w_full().h(stage_h).px(14.0).py(10.0).gap(6.0)
        .radius(16.0).continuous_corners().clip_rounded(16.0)
        .border(1.0, popover_card_border(stage_dark))
        .child(gallery_misty_backdrop(stage_w, stage_h, stage_dark, s.reduced, 1))
        .child(render_stage_header(s, stage_dark, theme))
        .child(live_host);
    if is_expanded {
        stage = stage.child(render_expanded_page_bar(s, &active_page, stage_dark, theme));
    } else if is_bridge {
        stage = stage.child(render_bridge_gap_controls(s, stage_dark, theme));
    }
    stage
}

/// Renders either the categorized NanoIsland visual card library or the full-width WYSIWYG
/// preview stage + appearance settings controls inside Gallery.
pub(super) fn render_gallery_island_pane(s: &Gallery, pane_w: f32, body_h: f32, theme: &MacTheme) -> El {
    if !s.island_studio.show_settings_panel {
        return render_island_catalog_workspace(s, pane_w, body_h, theme);
    }
    let header_bar = row()
        .key("gallery-island-settings-topbar")
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            text(loc(
                s.locale,
                "灵动岛外观与行为设置",
                "靈動島外觀與行為設定",
                "NanoIsland Appearance & Behavior",
            ))
            .font(TextStyle::new(14.0, 640.0))
            .color(fg_primary(s.dark)),
        )
        .child(spacer())
        .child(render_island_view_switch(s, theme));

    col()
        .key("gallery-island-pane")
        .w(pane_w)
        .h(body_h)
        .min_h(0.0)
        .px(18.0)
        .py(14.0)
        .gap(12.0)
        .child(header_bar)
        .child(render_preview_stage(s, pane_w, theme))
        .child(render_island_controls_scroll(s, theme))
}
