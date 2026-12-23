//! WYSIWYG NanoIsland visual preview stage & configuration studio inside `gallery_window`.
#![forbid(unsafe_code)]

use std::sync::Arc;

use macos_kit::{MacTheme, Spring1D};
use rune::El;
use shell_island_core::{
    AiAgentEntry, AiAgentKind, AiAgentStatus, AiHubSnapshot, AiProviderKind, AiQuotaBar,
    AiQuotaEntry,
    CalendarEvent, CalendarProviderKind, ClipboardItem, ClipboardKind, DEFAULT_PAGE_ORDER,
    DailyHealthSnapshot, HealthState, ImAppKind, ImUnreadEntry, IslandHubSnapshot,
    ListeningPortEntry, LiveActivityEntry, LiveActivityKind, LunarInfo, MailFilterMode,
    MailSnapshot, MailSummary, NetworkProxySummary, OtpCard, PrivacyIndicatorState,
    SenseDevicesSnapshot, ShelfClipSnapshot, ShelfFileEntry, ShelfSubTab, SysPerfSnapshot,
    TodoItem, TodoRepeatRule, TopProcessEntry, WirelessDeviceEntry, WirelessTransport,
};

use crate::{
    UiLocale,
    island::{
        ISLAND_BRIDGE_ACTIVATE_GAP_DIP, ISLAND_PAGE_AI, ISLAND_PAGE_DAILY, ISLAND_PAGE_DEVICES,
        ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA, ISLAND_PAGE_MESSAGES, ISLAND_PAGE_PERFORMANCE,
        ISLAND_PAGE_SHELF_CLIP, IslandAlign, IslandColorScheme, IslandDockMode,
        IslandExpandTrigger, IslandMediaActivity, IslandNetworkActivity, IslandPhase,
        IslandPluginCard, IslandShapeStyle, IslandStyleMode, NanoIslandConfig, NanoIslandState,
        NanoIslandV2Config, compute_oled_shift_dip,
    },
};

use super::gallery_island_cards::render_island_catalog_workspace;
use super::gallery_island_catalog::{
    DEFAULT_CATALOG_CARD_IDS, IslandCatalogCategory, is_builtin_page_enabled,
    normalized_builtin_page_order,
};
use super::gallery_window::Gallery;

const PREVIEW_EXPAND_RESPONSE_S: f32 = 0.24;
const PREVIEW_EXPAND_DAMPING: f32 = 0.90;
const PREVIEW_COLLAPSE_RESPONSE_S: f32 = 0.18;
const PREVIEW_BRIDGE_RESPONSE_S: f32 = 0.20;

/// Active live preview specimen mode displayed inside the NanoIsland visual stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GalleryIslandPreviewMode {
    #[default]
    Compact,
    Expanded,
    Vertical,
    LiquidBridge,
}

/// Active organizer tab shown below the interactive live preview stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GalleryIslandOrganizerTab {
    #[default]
    Pages,
    Cards,
}

/// Interactive subtab selection state for each NanoIsland v2 page inside Gallery preview.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewSubtabs {
    pub shelf_tab: u8,
    pub mail_filter: u8,
    pub daily_tab: u8,
    pub ai_tab: u8,
    pub perf_tab: u8,
    pub devices_tab: u8,
    pub messages_tab: u8,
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
    pub show_resident_music_wave: bool,
    pub resident_lyric_takeover: bool,
    pub show_resident_ai: bool,
    pub show_resident_focus: bool,
    pub show_resident_performance: bool,
    pub show_resident_bluetooth: bool,
    pub show_resident_live_activity: bool,
    pub resident_overflow_rotate: bool,
    pub show_im_side_wing: bool,
    // NanoIsland v2 6 modular page switches
    pub enable_shelf_clip: bool,
    pub enable_mail: bool,
    pub enable_daily: bool,
    pub enable_ai: bool,
    pub enable_performance: bool,
    pub enable_devices: bool,
    pub enable_messages: bool,
    // NanoIsland v2 fine-grained module options
    pub mail_otp_auto_hide_secs: u32,
    pub mail_otp_only_notify: bool,
    pub mail_sync_to_server: bool,
    pub daily_remind_before_mins: u32,
    pub im_show_preview: bool,
    pub wireless_low_battery_threshold: u32,
    pub enabled_catalog_cards: Vec<String>,
    /// Ordered built-in NanoIsland page IDs matching `NanoIslandV2Config::page_order`.
    pub page_order: Vec<String>,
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
            show_resident_music_wave: true,
            resident_lyric_takeover: false,
            show_resident_ai: true,
            show_resident_focus: true,
            show_resident_performance: true,
            show_resident_bluetooth: true,
            show_resident_live_activity: true,
            resident_overflow_rotate: true,
            show_im_side_wing: true,
            enable_shelf_clip: true,
            enable_mail: true,
            enable_daily: true,
            enable_ai: true,
            enable_performance: true,
            enable_devices: true,
            enable_messages: true,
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
            page_order: DEFAULT_PAGE_ORDER
                .iter()
                .map(|id| (*id).to_owned())
                .collect(),
        }
    }
}

impl GalleryIslandSettings {
    pub(super) fn to_v2_config(&self) -> NanoIslandV2Config {
        NanoIslandV2Config {
            enable_shelf_clip: self.enable_shelf_clip,
            enable_mail: self.enable_mail,
            enable_daily: self.enable_daily,
            enable_ai: self.enable_ai,
            enable_performance: self.enable_performance,
            enable_devices: self.enable_devices,
            enable_messages: self.enable_messages,
            oled_pixel_shift: self.oled_pixel_shift,
            exclude_from_capture: self.exclude_from_capture,
            show_resident_clock: self.show_resident_clock,
            show_resident_lunar: self.show_resident_lunar,
            show_resident_weather: self.show_resident_weather,
            show_resident_music_wave: self.show_resident_music_wave,
            resident_lyric_takeover: self.resident_lyric_takeover,
            show_resident_ai: self.show_resident_ai,
            show_resident_focus: self.show_resident_focus,
            show_resident_performance: self.show_resident_performance,
            show_resident_bluetooth: self.show_resident_bluetooth,
            show_resident_live_activity: self.show_resident_live_activity,
            resident_overflow_rotate: self.resident_overflow_rotate,
            show_im_side_wing: self.show_im_side_wing,
            page_order: normalized_builtin_page_order(self),
            ..NanoIslandV2Config::default()
        }
    }
}

/// User actions emitted from the NanoIsland component library pane to the shell host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GalleryIslandAction {
    Update(GalleryIslandSettings),
    RecallAllDetached,
    OpenIslandWorkshop,
    OpenIslandSettings,
}

pub type GalleryIslandCallback = Arc<dyn Fn(GalleryIslandAction) + Send + Sync>;

/// State slice embedded inside [`Gallery`] for the NanoIsland component library.
#[derive(Clone)]
pub struct GalleryIslandState {
    pub active: bool,
    pub sidebar_expanded: bool,
    pub selected_category: Option<IslandCatalogCategory>,
    pub settings: GalleryIslandSettings,
    pub preview_mode: GalleryIslandPreviewMode,
    pub preview_expanded: bool,
    pub preview_active_page: Option<String>,
    pub preview_bridge_demo: bool,
    pub preview_page_id: Option<String>,
    pub bridge_gap_dip: f32,
    pub on_action: Option<GalleryIslandCallback>,
    pub preview_subtabs: PreviewSubtabs,
    pub organizer_tab: GalleryIslandOrganizerTab,
    pub preview_expand_spring: Spring1D,
    pub preview_bridge_spring: Spring1D,
    pub preview_waveform_phase: f32,
    pub preview_media_playing: bool,
    pub preview_poll_seen: bool,
    pub preview_last_poll_now: Option<f64>,
}

impl Default for GalleryIslandState {
    fn default() -> Self {
        let mode = GalleryIslandPreviewMode::default();
        let initial_expand = if mode == GalleryIslandPreviewMode::Expanded {
            1.0
        } else {
            0.0
        };
        Self {
            active: false,
            sidebar_expanded: true,
            selected_category: None,
            settings: GalleryIslandSettings::default(),
            preview_mode: mode,
            preview_expanded: mode == GalleryIslandPreviewMode::Expanded,
            preview_active_page: Some(ISLAND_PAGE_MEDIA.to_owned()),
            preview_bridge_demo: mode == GalleryIslandPreviewMode::LiquidBridge,
            preview_page_id: Some(ISLAND_PAGE_MEDIA.to_owned()),
            bridge_gap_dip: 22.0,
            on_action: None,
            preview_subtabs: PreviewSubtabs::default(),
            organizer_tab: GalleryIslandOrganizerTab::default(),
            preview_expand_spring: Spring1D::from_apple(
                initial_expand,
                PREVIEW_EXPAND_RESPONSE_S,
                PREVIEW_EXPAND_DAMPING,
            ),
            preview_bridge_spring: Spring1D::critically_damped(22.0, PREVIEW_BRIDGE_RESPONSE_S),
            preview_waveform_phase: 1.15,
            preview_media_playing: true,
            preview_poll_seen: false,
            preview_last_poll_now: None,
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
        if let Some(cat) = category {
            self.island_studio
                .select_preview_page(cat.default_preview_page(), None);
        } else if self.island_studio.preview_page_id.is_none() {
            let first = self.island_studio.active_preview_page_id();
            self.island_studio.preview_page_id = Some(first.clone());
            self.island_studio.preview_active_page = Some(first);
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

    /// Returns the currently enabled built-in NanoIsland pages ordered by `settings.page_order`
    /// without injecting a fallback when the user has disabled every component.
    pub fn active_enabled_pages(&self) -> Vec<String> {
        normalized_builtin_page_order(&self.settings)
            .into_iter()
            .filter(|id| is_builtin_page_enabled(&self.settings, id))
            .collect()
    }

    /// Returns the currently enabled built-in NanoIsland pages ordered by `settings.page_order`
    /// (falling back to Media for the top preview carousel if all pages are toggled off).
    pub fn enabled_preview_pages(&self) -> Vec<String> {
        let mut pages = self.active_enabled_pages();
        if pages.is_empty() {
            pages.push(ISLAND_PAGE_MEDIA.to_owned());
        }
        pages
    }

    /// Resolves the currently previewed NanoIsland page ID.
    pub fn active_preview_page_id(&self) -> String {
        let candidate = self
            .preview_active_page
            .as_deref()
            .or(self.preview_page_id.as_deref());
        if let Some(id) = candidate
            && (IslandCatalogCategory::from_page_id(id).is_some()
                || self.settings.mounted_plugins.iter().any(|p| p == id))
        {
            return id.to_owned();
        }
        self.enabled_preview_pages()
            .into_iter()
            .next()
            .unwrap_or_else(|| ISLAND_PAGE_MEDIA.to_owned())
    }

    /// Switches the interactive live preview mode, driving smooth springs when `gallery_poll` is
    /// active and snapping immediately when running without a poll loop.
    pub fn set_preview_mode(&mut self, next: GalleryIslandPreviewMode) {
        self.preview_mode = next;
        self.preview_expanded = next == GalleryIslandPreviewMode::Expanded;
        self.preview_bridge_demo = next == GalleryIslandPreviewMode::LiquidBridge;
        let target_expand = if self.preview_expanded { 1.0 } else { 0.0 };
        if target_expand > 0.5 {
            self.preview_expand_spring
                .set_apple_params(PREVIEW_EXPAND_RESPONSE_S, PREVIEW_EXPAND_DAMPING);
        } else {
            self.preview_expand_spring
                .set_apple_params(PREVIEW_COLLAPSE_RESPONSE_S, 1.0);
        }
        if self.preview_poll_seen {
            self.preview_expand_spring.set_target(target_expand);
            if next == GalleryIslandPreviewMode::LiquidBridge {
                self.preview_bridge_spring.snap(0.0);
                self.preview_bridge_spring
                    .set_target(self.bridge_gap_dip.clamp(0.0, 96.0));
            }
        } else {
            self.preview_expand_spring.snap(target_expand);
            self.preview_bridge_spring
                .snap(self.bridge_gap_dip.clamp(0.0, 96.0));
        }
    }

    /// Toggles the interactive live preview capsule between `Compact` and `Expanded`.
    pub fn toggle_preview_expand(&mut self) {
        let next = if self.preview_mode == GalleryIslandPreviewMode::Expanded {
            GalleryIslandPreviewMode::Compact
        } else {
            GalleryIslandPreviewMode::Expanded
        };
        self.set_preview_mode(next);
    }

    /// Toggles the Liquid Bridge full-card detach demonstration inside the live preview stage.
    pub fn toggle_preview_bridge_demo(&mut self) {
        let next = if self.preview_mode == GalleryIslandPreviewMode::LiquidBridge {
            GalleryIslandPreviewMode::Compact
        } else {
            GalleryIslandPreviewMode::LiquidBridge
        };
        self.set_preview_mode(next);
    }

    /// Expands the interactive preview directly onto the Messages (`__messages__`) page when the
    /// user clicks the compact IM side-wing capsule.
    pub fn open_messages_from_side_wing(&mut self) {
        self.select_preview_page(ISLAND_PAGE_MESSAGES, Some(0));
    }

    /// Updates the Liquid Bridge separation gap (DIP) with smooth spring animation when polled.
    pub fn set_preview_bridge_gap(&mut self, gap_dip: f32) {
        let clamped = gap_dip.clamp(0.0, 96.0);
        self.bridge_gap_dip = clamped;
        if self.preview_poll_seen {
            self.preview_bridge_spring.set_target(clamped);
        } else {
            self.preview_bridge_spring.snap(clamped);
        }
    }

    /// Jumps the live interactive preview to `page_id` and optionally selects a subtab.
    pub fn select_preview_page(&mut self, page_id: &str, subtab: Option<u8>) {
        self.preview_page_id = Some(page_id.to_owned());
        self.preview_active_page = Some(page_id.to_owned());
        if let Some(tab) = subtab {
            self.set_active_preview_subtab(page_id, tab);
        }
        if self.preview_mode != GalleryIslandPreviewMode::Expanded {
            self.set_preview_mode(GalleryIslandPreviewMode::Expanded);
        }
    }

    /// Steps the live preview across currently enabled pages in `settings.page_order`.
    pub fn step_preview_page(&mut self, delta: isize) -> bool {
        let pages = self.enabled_preview_pages();
        if pages.len() <= 1 || delta == 0 {
            return false;
        }
        let active = self.active_preview_page_id();
        let cur = pages.iter().position(|id| id == &active).unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(pages.len() as isize) as usize;
        let target = pages[next].clone();
        self.preview_page_id = Some(target.clone());
        self.preview_active_page = Some(target);
        true
    }

    /// Switches the interactive subtab of `page_id` inside the live preview card.
    pub fn set_active_preview_subtab(&mut self, page_id: &str, subtab: u8) {
        match page_id {
            ISLAND_PAGE_SHELF_CLIP => self.preview_subtabs.shelf_tab = subtab.min(1),
            ISLAND_PAGE_MAIL => self.preview_subtabs.mail_filter = subtab.min(2),
            ISLAND_PAGE_DAILY => self.preview_subtabs.daily_tab = subtab.min(2),
            ISLAND_PAGE_AI => self.preview_subtabs.ai_tab = subtab.min(1),
            ISLAND_PAGE_PERFORMANCE => self.preview_subtabs.perf_tab = subtab.min(1),
            ISLAND_PAGE_DEVICES => self.preview_subtabs.devices_tab = subtab.min(1),
            ISLAND_PAGE_MESSAGES => self.preview_subtabs.messages_tab = subtab.min(1),
            _ => {}
        }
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
            ClipboardItem {
                id: "c3".into(), kind: ClipboardKind::Text,
                preview: "https://nanodock.app/island-v2".into(), payload: "https://nanodock.app/island-v2".into(),
                source_app: "Edge".into(), pinned: false, captured_unix_secs: 1_766_382_500,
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
        tz_offset_secs: Some(28_800),
    }
}

fn demo_ai_snapshot(locale: UiLocale) -> AiHubSnapshot {
    let mk_quota = |id: &str, provider: AiProviderKind, label: &str, pin: bool, rem: Option<f32>, p: &str, s: &str, rst: &str| AiQuotaEntry {
        account_id: id.into(), provider, label: label.into(), accent_rgb: provider.default_accent_rgb(),
        pin_on_resident_bar: pin, primary_remaining_01: rem, primary_text: p.into(),
        secondary_text: s.into(), reset_countdown_text: rst.into(),
        quota_bars: Vec::new(),
        healthy: true, error_hint: None, updated_unix_secs: 1_766_383_000,
    };
    let mk_bar = |label: &str, rem: f32, pct: &str, rst: &str, p: AiProviderKind| AiQuotaBar {
        label: label.into(), remaining_01: rem, percent_text: pct.into(),
        reset_countdown_text: rst.into(), accent_rgb: Some(p.default_accent_rgb()),
    };
    AiHubSnapshot {
        active_subtab: 0,
        quotas: vec![
            AiQuotaEntry {
                account_id: "auto:antigravity".into(), provider: AiProviderKind::Antigravity,
                label: "Antigravity".into(), accent_rgb: AiProviderKind::Antigravity.default_accent_rgb(),
                pin_on_resident_bar: true, primary_remaining_01: Some(0.92),
                primary_text: loc(locale, "5h 剩余 92%", "5h 剩餘 92%", "5h 92% left").into(),
                secondary_text: String::new(), reset_countdown_text: "4h20m".into(),
                quota_bars: vec![
                    mk_bar("Gemini 5h", 0.98, "98%", "4h50m", AiProviderKind::Gemini),
                    mk_bar("Gemini 1 week", 0.61, "61%", "4d9h", AiProviderKind::Gemini),
                    mk_bar("Claude & GPT 5h", 0.92, "92%", "3h15m", AiProviderKind::Claude),
                    mk_bar("Claude & GPT 1 week", 0.54, "54%", "5d14h", AiProviderKind::Claude),
                ],
                healthy: true, error_hint: None, updated_unix_secs: 1_766_383_000,
            },
            mk_quota("ai_claude", AiProviderKind::Claude, "Claude Max", true, Some(0.78),
                loc(locale, "5h 剩余 78%", "5h 剩餘 78%", "5h 78% left"),
                loc(locale, "周额度 64%", "週額度 64%", "Weekly 64%"), "2h15m"),
            mk_quota("ai_codex", AiProviderKind::Codex, "Codex Pro", false, Some(0.64),
                loc(locale, "5h 剩余 64%", "5h 剩餘 64%", "5h 64% left"),
                loc(locale, "周额度 82%", "週額度 82%", "Weekly 82%"), "3h40m"),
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
        messages_subtab: 0,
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

fn sample_media(locale: UiLocale, playing: bool) -> IslandMediaActivity {
    IslandMediaActivity {
        playing,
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
    let studio = &s.island_studio;
    let cfg = &studio.settings;
    let dock_mode = if studio.preview_mode == GalleryIslandPreviewMode::Vertical {
        IslandDockMode::LeftVertical
    } else {
        IslandDockMode::TopFloating
    };
    let preview_scale = ((canvas_size.0 / 460.0) * 100.0).round().clamp(80.0, 100.0) as u32;
    let mut island = NanoIslandState::new(NanoIslandConfig {
        shape_style: IslandShapeStyle::from_pref(cfg.shape_style),
        style_mode: IslandStyleMode::from_pref(cfg.style_mode),
        color_scheme: IslandColorScheme::from_pref(cfg.color_scheme),
        dock_mode,
        horizontal_align: IslandAlign::Center,
        scale_percent: preview_scale,
        expand_trigger: IslandExpandTrigger::from_pref(cfg.expand_trigger),
        hover_expand_delay_ms: cfg.hover_expand_delay_ms.clamp(100, 800),
        auto_hide: false,
        auto_hide_delay_secs: cfg.auto_hide_delay_secs.clamp(2, 30),
        hide_in_fullscreen: cfg.hide_in_fullscreen,
        hide_when_maximized: cfg.hide_when_maximized,
        enable_liquid_bridge: cfg.enable_liquid_bridge,
        show_media_lyrics: cfg.show_media_lyrics,
        show_network_speed: cfg.show_network_speed,
        show_system_hud: cfg.show_system_hud,
    });
    island.v2 = cfg.to_v2_config();
    island.enabled_catalog_cards = cfg.enabled_catalog_cards.clone();
    island.actually_flush = true;
    island.blur_percent = s.blur_percent;
    island.oled_shift_dip = if cfg.oled_pixel_shift {
        compute_oled_shift_dip(2, !dock_mode.is_vertical())
    } else {
        (0.0, 0.0)
    };
    island.locale = s.locale;
    island.dark_mode = s.dark;
    island.reduce_transparency = s.reduced;
    island.canvas_size_dip = canvas_size;
    island.media = Some(sample_media(s.locale, studio.preview_media_playing));
    island.network = Some(IslandNetworkActivity { down_kbps: 14_848.0, up_kbps: 2_355.0 });
    island.mounted_cards = sample_mounted_cards(s.locale, &cfg.mounted_plugins);
    island.waveform_phase = studio.preview_waveform_phase;

    let mut hub = demo_island_hub_snapshot(s.locale);
    hub.shelf.active_tab = if studio.preview_subtabs.shelf_tab == 1 {
        ShelfSubTab::Clipboard
    } else {
        ShelfSubTab::Shelf
    };
    hub.mail.filter = match studio.preview_subtabs.mail_filter {
        1 => MailFilterMode::Unread,
        2 => MailFilterMode::Trash,
        _ => MailFilterMode::All,
    };
    hub.mail.otp_only_notify = cfg.mail_otp_only_notify;
    hub.mail.sync_actions_to_server = cfg.mail_sync_to_server;
    if let Some(otp) = &mut hub.mail.active_otp {
        otp.auto_hide_remaining_secs = cfg.mail_otp_auto_hide_secs;
    }
    hub.daily.active_subtab = studio.preview_subtabs.daily_tab.min(2);
    hub.daily.remind_before_mins = cfg.daily_remind_before_mins;
    hub.ai.active_subtab = studio.preview_subtabs.ai_tab.min(1);
    hub.perf.active_subtab = studio.preview_subtabs.perf_tab.min(1);
    hub.devices = demo_devices_snapshot(
        s.locale,
        cfg.im_show_preview,
        cfg.wireless_low_battery_threshold,
    );
    hub.devices.active_subtab = studio.preview_subtabs.devices_tab.min(1);
    hub.devices.messages_subtab = studio.preview_subtabs.messages_tab.min(1);
    island.set_hub_snapshot(hub);

    let active_page = studio.active_preview_page_id();
    // Ensure the explicitly previewed page renders even when temporarily toggled off in settings.
    match active_page.as_str() {
        ISLAND_PAGE_SHELF_CLIP => island.v2.enable_shelf_clip = true,
        ISLAND_PAGE_MAIL => island.v2.enable_mail = true,
        ISLAND_PAGE_DAILY => island.v2.enable_daily = true,
        ISLAND_PAGE_AI => island.v2.enable_ai = true,
        ISLAND_PAGE_PERFORMANCE => island.v2.enable_performance = true,
        ISLAND_PAGE_DEVICES => island.v2.enable_devices = true,
        ISLAND_PAGE_MESSAGES => island.v2.enable_messages = true,
        _ => {}
    }
    island.active_tab_widget_id = Some(active_page.clone());

    match studio.preview_mode {
        GalleryIslandPreviewMode::LiquidBridge => {
            island.phase = IslandPhase::Compact;
            island.expand_progress.snap(0.0);
            let main_rect = island.current_capsule_rect_dip(canvas_size.0, canvas_size.1);
            let gap = studio.preview_bridge_spring.value().clamp(0.0, 96.0);
            let det_rect = compute_detached_preview_rect(dock_mode, main_rect, canvas_size, gap);
            island.begin_detach_drag(active_page, det_rect);
            if gap > ISLAND_BRIDGE_ACTIVATE_GAP_DIP {
                island.phase = IslandPhase::DraggingDetach;
            }
            island.update_bridge_proximity(det_rect, gap);
            island.bridge_opacity.snap(1.0);
        }
        GalleryIslandPreviewMode::Expanded
        | GalleryIslandPreviewMode::Compact
        | GalleryIslandPreviewMode::Vertical => {
            let expand_t = studio.preview_expand_spring.value().clamp(0.0, 1.0);
            island.expand_progress.snap(expand_t);
            island.phase = if expand_t > 0.35
                || studio.preview_mode == GalleryIslandPreviewMode::Expanded
            {
                IslandPhase::Expanded
            } else {
                IslandPhase::Compact
            };
            island.show_lyrics_panel = cfg.show_media_lyrics;
        }
    }
    island
}

/// Builds a settled expanded [`NanoIslandState`] populated with live/sample data for rendering
/// standalone full component cards via [`crate::island::render_island_full_card`].
pub(super) fn build_full_card_island_state(s: &Gallery, card_w: f32) -> NanoIslandState {
    let mut island = build_preview_island_state(s, (card_w.max(320.0), 232.0));
    island.config.shape_style = IslandShapeStyle::Capsule;
    island.config.dock_mode = IslandDockMode::TopFloating;
    island.phase = IslandPhase::Expanded;
    island.expand_progress.snap(1.0);
    island.show_lyrics_panel = s.island_studio.settings.show_media_lyrics;
    island
}

/// Renders the categorized NanoIsland visual component library workspace inside Gallery.
/// Appearance and behavior settings live in the main Settings window (`PAGE_ISLAND_GENERAL`).
pub(super) fn render_gallery_island_pane(s: &Gallery, pane_w: f32, body_h: f32, theme: &MacTheme) -> El {
    render_island_catalog_workspace(s, pane_w, body_h, theme)
}
