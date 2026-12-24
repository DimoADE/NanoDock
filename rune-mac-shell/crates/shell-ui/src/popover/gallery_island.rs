//! Pure declarative state, account drafts, settings mirror, and WYSIWYG preview builders for
//! the 14-island NanoIsland configuration workbench inside `gallery_window`.
#![forbid(unsafe_code)]

use std::sync::Arc;

use macos_kit::{MacTheme, Spring1D};
use rune::El;
use shell_island_core::{
    AiAccountSummary, AiProviderKind, CalendarAccountSummary, CalendarProviderKind,
    DEFAULT_PAGE_ORDER, HealthKind, MailAccountConfig, MailAccountSummary, MailProviderKind,
};

use crate::{
    UiLocale,
    island::{
        ISLAND_PAGE_CALENDAR, ISLAND_PAGE_HEALTH, ISLAND_PAGE_MAIL, ISLAND_PAGE_MEDIA,
        ISLAND_PAGE_MESSAGES, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_TODOS, NanoIslandV2Config,
    },
};

use super::gallery_island_cards::render_island_catalog_workspace;
use super::gallery_island_catalog::{
    IslandCatalogCategory, is_builtin_page_enabled, normalized_builtin_page_order,
};
pub use super::gallery_island_demo::{demo_island_hub_snapshot, populate_demo_island_hub};
pub(super) use super::gallery_island_demo::{
    build_full_card_island_state, build_preview_island_state,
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

/// Interactive preview sub-view controls inside the right-hand NanoIsland preview pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreviewSubtabs {
    pub mail_filter: u8,
    pub calendar_view_mode: u8,
    pub todo_sort_mode: u8,
    pub health_kind: HealthKind,
    pub perf_tab: u8,
}

/// Complete declarative settings model synchronized 1:1 between Widget Gallery and `NanoIslandPreferences`.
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
    pub wheel_switch_enabled: bool,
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
    // Display protection & resident bar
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
    // 14 dedicated island switches (Media uses `show_media_lyrics`)
    pub enable_calendar: bool,
    pub enable_todos: bool,
    pub enable_health: bool,
    pub enable_shelf: bool,
    pub enable_clipboard: bool,
    pub enable_mail: bool,
    pub enable_ai_quota: bool,
    pub enable_ai_agents: bool,
    pub enable_performance: bool,
    pub enable_devices: bool,
    pub enable_network: bool,
    pub enable_messages: bool,
    pub enable_privacy: bool,
    // Derived legacy compatibility switches (kept synced with the 14 split toggles)
    pub enable_shelf_clip: bool,
    pub enable_daily: bool,
    pub enable_ai: bool,
    // Media & lyrics options
    pub media_source_mode: u32,
    pub media_lyric_font_size: u32,
    pub media_lyric_offset_ms: i32,
    pub media_online_lyrics: bool,
    // Mail & quick OTP options
    pub mail_otp_enabled: bool,
    pub mail_otp_auto_hide_secs: u32,
    pub mail_otp_only_notify: bool,
    pub mail_sync_to_server: bool,
    // Calendar & health options
    pub daily_remind_before_mins: u32,
    pub health_water_goal_ml: u32,
    pub health_water_cup_ml: u32,
    pub health_sedentary_mins: u32,
    pub health_eye_care_mins: u32,
    // IM per-client options
    pub im_show_preview: bool,
    pub im_enable_wechat: bool,
    pub im_enable_qq: bool,
    pub im_enable_wecom: bool,
    pub im_enable_feishu: bool,
    pub im_enable_dingtalk: bool,
    // Wireless options
    pub wireless_low_battery_threshold: u32,
    // Legacy catalog cards field kept empty for compatibility
    pub enabled_catalog_cards: Vec<String>,
    /// Ordered 14 built-in NanoIsland page IDs matching `NanoIslandV2Config::page_order`.
    pub page_order: Vec<String>,
}

/// Source-compatible alias matching gallery settings terminology.
pub type GalleryIslandConfig = GalleryIslandSettings;

impl Default for GalleryIslandSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            shape_style: 1,
            style_mode: 1,
            color_scheme: 2,
            dock_mode: 0,
            horizontal_align: 0,
            scale_percent: 100,
            monitor_policy: 0,
            expand_trigger: 0,
            hover_expand_delay_ms: 220,
            wheel_switch_enabled: false,
            auto_hide: false,
            auto_hide_delay_secs: 5,
            hide_in_fullscreen: true,
            hide_when_maximized: false,
            enable_liquid_bridge: true,
            show_media_lyrics: true,
            show_network_speed: true,
            show_system_hud: true,
            mounted_plugins: Vec::new(),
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
            enable_calendar: true,
            enable_todos: true,
            enable_health: true,
            enable_shelf: true,
            enable_clipboard: true,
            enable_mail: true,
            enable_ai_quota: true,
            enable_ai_agents: true,
            enable_performance: true,
            enable_devices: true,
            enable_network: true,
            enable_messages: true,
            enable_privacy: true,
            enable_shelf_clip: true,
            enable_daily: true,
            enable_ai: true,
            media_source_mode: 0,
            media_lyric_font_size: 12,
            media_lyric_offset_ms: 0,
            media_online_lyrics: true,
            mail_otp_enabled: true,
            mail_otp_auto_hide_secs: 60,
            mail_otp_only_notify: false,
            mail_sync_to_server: false,
            daily_remind_before_mins: 15,
            health_water_goal_ml: 2000,
            health_water_cup_ml: 250,
            health_sedentary_mins: 45,
            health_eye_care_mins: 20,
            im_show_preview: false,
            im_enable_wechat: true,
            im_enable_qq: true,
            im_enable_wecom: true,
            im_enable_feishu: true,
            im_enable_dingtalk: true,
            wireless_low_battery_threshold: 20,
            enabled_catalog_cards: Vec::new(),
            page_order: DEFAULT_PAGE_ORDER
                .iter()
                .map(|id| (*id).to_owned())
                .collect(),
        }
    }
}

impl GalleryIslandSettings {
    /// Synchronizes legacy derived switches (`enable_shelf_clip`, `enable_daily`, `enable_ai`)
    /// from the 14 independent island switches.
    pub fn sync_derived_switches(&mut self) {
        self.enable_shelf_clip = self.enable_shelf || self.enable_clipboard;
        self.enable_daily = self.enable_calendar || self.enable_todos || self.enable_health;
        self.enable_ai = self.enable_ai_quota || self.enable_ai_agents;
    }

    /// Projects all 14 island switches, resident slots, and ordering into [`NanoIslandV2Config`].
    pub(super) fn to_v2_config(&self) -> NanoIslandV2Config {
        NanoIslandV2Config {
            enable_calendar: self.enable_calendar,
            enable_todos: self.enable_todos,
            enable_health: self.enable_health,
            enable_shelf: self.enable_shelf,
            enable_clipboard: self.enable_clipboard,
            enable_mail: self.enable_mail,
            enable_ai_quota: self.enable_ai_quota,
            enable_ai_agents: self.enable_ai_agents,
            enable_performance: self.enable_performance,
            enable_devices: self.enable_devices,
            enable_network: self.enable_network,
            enable_messages: self.enable_messages,
            enable_privacy: self.enable_privacy,
            enable_shelf_clip: self.enable_shelf || self.enable_clipboard,
            enable_daily: self.enable_calendar || self.enable_todos || self.enable_health,
            enable_ai: self.enable_ai_quota || self.enable_ai_agents,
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

/// User actions emitted from the NanoIsland workbench pane to `shell-app`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GalleryIslandAction {
    Update(GalleryIslandSettings),
    RecallAllDetached,
    OpenIslandWorkshop,
    OpenIslandSettings,
    /// Opens an HTTPS onboarding/authorization URL in the user's default browser.
    OpenExternalUrl(String),
    UpsertMailAccount {
        config: MailAccountConfig,
        password: String,
    },
    DeleteMailAccount(String),
    SyncMailNow,
    UpsertCalendarAccount {
        account_id: String,
        label: String,
        provider: CalendarProviderKind,
        endpoint_url: String,
        username: String,
        password: String,
    },
    DeleteCalendarAccount(String),
    SyncCalendarNow,
    UpsertAiAccount {
        account_id: String,
        label: String,
        provider: AiProviderKind,
        endpoint_url: String,
        api_key: String,
        pin_on_resident_bar: bool,
    },
    DeleteAiAccount(String),
    SyncAiNow,
}

pub type GalleryIslandCallback = Arc<dyn Fn(GalleryIslandAction) + Send + Sync>;

/// Interactive form draft for connecting a Mail IMAP account in the Mail island config panel.
#[derive(Clone)]
pub struct MailAccountDraft {
    pub provider: MailProviderKind,
    pub label: rune::TextEdit,
    pub email: rune::TextEdit,
    pub password: rune::TextEdit,
    pub password_revealed: bool,
    pub imap_host: rune::TextEdit,
    pub imap_port: rune::TextEdit,
    pub use_windows_proxy: bool,
}

impl Default for MailAccountDraft {
    fn default() -> Self {
        let mut draft = Self {
            provider: MailProviderKind::Qq,
            label: rune::TextEdit::default(),
            email: rune::TextEdit::default(),
            password: rune::TextEdit::default(),
            password_revealed: false,
            imap_host: rune::TextEdit::new("imap.qq.com"),
            imap_port: rune::TextEdit::new("993"),
            use_windows_proxy: false,
        };
        draft.password.set_secure(true);
        draft
    }
}

impl MailAccountDraft {
    /// Applies provider defaults (`imap_host`, `imap_port`, proxy suggestion) when switching presets.
    pub fn apply_provider_preset(&mut self, provider: MailProviderKind) {
        self.provider = provider;
        let (host, port) = provider.default_host_port();
        self.imap_host = rune::TextEdit::new(host);
        self.imap_port = rune::TextEdit::new(port.to_string());
        self.use_windows_proxy = matches!(provider, MailProviderKind::Gmail | MailProviderKind::Outlook);
    }

    pub fn toggle_password_revealed(&mut self) {
        self.password_revealed = !self.password_revealed;
        self.password.set_revealed(self.password_revealed);
    }
}

/// Interactive form draft for connecting a CalDAV / Exchange calendar source.
#[derive(Clone)]
pub struct CalendarAccountDraft {
    pub provider: CalendarProviderKind,
    pub label: rune::TextEdit,
    pub endpoint_url: rune::TextEdit,
    pub username: rune::TextEdit,
    pub password: rune::TextEdit,
    pub password_revealed: bool,
}

impl Default for CalendarAccountDraft {
    fn default() -> Self {
        let mut draft = Self {
            provider: CalendarProviderKind::Feishu,
            label: rune::TextEdit::default(),
            endpoint_url: rune::TextEdit::new("https://caldav.feishu.cn/"),
            username: rune::TextEdit::default(),
            password: rune::TextEdit::default(),
            password_revealed: false,
        };
        draft.password.set_secure(true);
        draft
    }
}

impl CalendarAccountDraft {
    /// Returns the recommended endpoint URL for a calendar provider preset.
    pub const fn preset_endpoint(provider: CalendarProviderKind) -> &'static str {
        match provider {
            CalendarProviderKind::Feishu => "https://caldav.feishu.cn/",
            CalendarProviderKind::WeCom | CalendarProviderKind::ExchangeActiveSync => {
                "https://ex.qq.com/Microsoft-Server-ActiveSync"
            }
            CalendarProviderKind::DingTalk => "https://calendar.dingtalk.com/dav/",
            CalendarProviderKind::ICloud => "https://caldav.icloud.com/",
            _ => "",
        }
    }

    pub fn apply_provider_preset(&mut self, provider: CalendarProviderKind) {
        self.provider = provider;
        self.endpoint_url = rune::TextEdit::new(Self::preset_endpoint(provider));
    }

    pub fn toggle_password_revealed(&mut self) {
        self.password_revealed = !self.password_revealed;
        self.password.set_revealed(self.password_revealed);
    }
}

/// Connection strategy for an AI Quota provider, aligned with Daozai's 3-category setup flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProviderConnectMode {
    /// Local subscription / CLI cache (zero API Key, zero BaseURL).
    LocalSubscription,
    /// Official Coding Plan / API balance (official API Key only, built-in endpoint).
    OfficialApiKey,
    /// Custom Relay (One API / New API / Sub2API: requires BaseURL + API Key).
    CustomRelay,
}

/// Interactive form draft for connecting an AI quota provider or custom relay endpoint.
#[derive(Clone)]
pub struct AiAccountDraft {
    pub provider: AiProviderKind,
    pub label: rune::TextEdit,
    pub endpoint_url: rune::TextEdit,
    pub api_key: rune::TextEdit,
    pub api_key_revealed: bool,
    pub pin_on_resident_bar: bool,
}

impl Default for AiAccountDraft {
    fn default() -> Self {
        let mut draft = Self {
            provider: AiProviderKind::Claude,
            label: rune::TextEdit::default(),
            endpoint_url: rune::TextEdit::default(),
            api_key: rune::TextEdit::default(),
            api_key_revealed: false,
            pin_on_resident_bar: true,
        };
        draft.api_key.set_secure(true);
        draft
    }
}

impl AiAccountDraft {
    /// Classifies `provider` into Local Subscription, Official API Key / Coding Plan, or Relay.
    pub const fn connect_mode(provider: AiProviderKind) -> AiProviderConnectMode {
        match provider {
            AiProviderKind::RelayCustom => AiProviderConnectMode::CustomRelay,
            AiProviderKind::DeepSeek
            | AiProviderKind::GlmCodingPlan
            | AiProviderKind::MiniMaxCodingPlan
            | AiProviderKind::OpenCodeGo => AiProviderConnectMode::OfficialApiKey,
            _ => AiProviderConnectMode::LocalSubscription,
        }
    }

    pub fn current_connect_mode(&self) -> AiProviderConnectMode {
        Self::connect_mode(self.provider)
    }

    pub fn apply_connect_mode(&mut self, mode: AiProviderConnectMode) {
        if self.current_connect_mode() == mode {
            return;
        }
        let default_provider = match mode {
            AiProviderConnectMode::LocalSubscription => AiProviderKind::Claude,
            AiProviderConnectMode::OfficialApiKey => AiProviderKind::GlmCodingPlan,
            AiProviderConnectMode::CustomRelay => AiProviderKind::RelayCustom,
        };
        self.apply_provider_preset(default_provider);
    }

    pub fn apply_provider_preset(&mut self, provider: AiProviderKind) {
        self.provider = provider;
        let mode = Self::connect_mode(provider);
        if mode != AiProviderConnectMode::CustomRelay {
            self.endpoint_url = rune::TextEdit::default();
        }
        if mode == AiProviderConnectMode::LocalSubscription {
            self.api_key = rune::TextEdit::default();
            self.api_key.set_secure(true);
            self.api_key_revealed = false;
        }
    }

    pub fn toggle_api_key_revealed(&mut self) {
        self.api_key_revealed = !self.api_key_revealed;
        self.api_key.set_revealed(self.api_key_revealed);
    }
}

/// State slice embedded inside [`Gallery`] for the 14-island NanoIsland workbench.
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
    pub preview_expand_spring: Spring1D,
    pub preview_bridge_spring: Spring1D,
    pub preview_waveform_phase: f32,
    pub preview_media_playing: bool,
    pub preview_poll_seen: bool,
    pub preview_last_poll_now: Option<f64>,
    // Connected account summaries & interactive onboarding drafts
    pub mail_accounts: Vec<MailAccountSummary>,
    pub calendar_accounts: Vec<CalendarAccountSummary>,
    pub ai_accounts: Vec<AiAccountSummary>,
    pub account_feedback: Option<String>,
    pub mail_draft: MailAccountDraft,
    pub calendar_draft: CalendarAccountDraft,
    pub ai_draft: AiAccountDraft,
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
            mail_accounts: Vec::new(),
            calendar_accounts: Vec::new(),
            ai_accounts: Vec::new(),
            account_feedback: None,
            mail_draft: MailAccountDraft::default(),
            calendar_draft: CalendarAccountDraft::default(),
            ai_draft: AiAccountDraft::default(),
        }
    }
}

impl Gallery {
    /// Activates the NanoIsland root overview & ordering workbench inside Widget Gallery.
    pub fn select_island(&mut self) {
        self.select_island_category(None);
    }

    /// Selects the NanoIsland root overview (`None`) or one of the 14 dedicated real islands.
    pub fn select_island_category(&mut self, category: Option<IslandCatalogCategory>) {
        self.island_studio.active = true;
        self.island_studio.sidebar_expanded = true;
        self.island_studio.selected_category = category;
        self.island_studio.account_feedback = None;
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

    /// Returns currently enabled built-in NanoIsland pages ordered by `settings.page_order`.
    pub fn active_enabled_pages(&self) -> Vec<String> {
        normalized_builtin_page_order(&self.settings)
            .into_iter()
            .filter(|id| is_builtin_page_enabled(&self.settings, id))
            .collect()
    }

    /// Returns enabled built-in pages for preview carousel (falls back to Media if all are off).
    pub fn enabled_preview_pages(&self) -> Vec<String> {
        let mut pages = self.active_enabled_pages();
        if pages.is_empty() {
            pages.push(ISLAND_PAGE_MEDIA.to_owned());
        }
        pages
    }

    /// Resolves the currently previewed NanoIsland page ID.
    pub fn active_preview_page_id(&self) -> String {
        if let Some(cat) = self.selected_category {
            return cat.page_id().to_owned();
        }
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

    /// Switches the interactive live preview mode, animating smoothly when `gallery_poll` runs.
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

    pub fn toggle_preview_expand(&mut self) {
        let next = if self.preview_mode == GalleryIslandPreviewMode::Expanded {
            GalleryIslandPreviewMode::Compact
        } else {
            GalleryIslandPreviewMode::Expanded
        };
        self.set_preview_mode(next);
    }

    pub fn toggle_preview_bridge_demo(&mut self) {
        let next = if self.preview_mode == GalleryIslandPreviewMode::LiquidBridge {
            GalleryIslandPreviewMode::Compact
        } else {
            GalleryIslandPreviewMode::LiquidBridge
        };
        self.set_preview_mode(next);
    }

    /// Expands preview directly onto IM Messages when clicking the compact IM side-wing capsule.
    pub fn open_messages_from_side_wing(&mut self) {
        self.select_preview_page(ISLAND_PAGE_MESSAGES, None);
    }

    pub fn set_preview_bridge_gap(&mut self, gap_dip: f32) {
        let clamped = gap_dip.clamp(0.0, 96.0);
        self.bridge_gap_dip = clamped;
        if self.preview_poll_seen {
            self.preview_bridge_spring.set_target(clamped);
        } else {
            self.preview_bridge_spring.snap(clamped);
        }
    }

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

    pub fn step_preview_page(&mut self, delta: isize) -> bool {
        if self.selected_category.is_some() {
            return false;
        }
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

    pub fn set_active_preview_subtab(&mut self, page_id: &str, subtab: u8) {
        match page_id {
            ISLAND_PAGE_MAIL => self.preview_subtabs.mail_filter = subtab.min(2),
            ISLAND_PAGE_CALENDAR => self.preview_subtabs.calendar_view_mode = subtab.min(1),
            ISLAND_PAGE_TODOS => self.preview_subtabs.todo_sort_mode = subtab.min(1),
            ISLAND_PAGE_HEALTH => {
                self.preview_subtabs.health_kind = match subtab {
                    1 => HealthKind::Sedentary,
                    2 => HealthKind::EyeCare,
                    _ => HealthKind::Water,
                };
            }
            ISLAND_PAGE_PERFORMANCE => self.preview_subtabs.perf_tab = subtab.min(1),
            _ => {}
        }
    }

    /// Validates `mail_draft` and dispatches [`GalleryIslandAction::UpsertMailAccount`].
    pub fn submit_mail_draft(&mut self, locale: UiLocale) -> bool {
        let email = self.mail_draft.email.text.trim().to_owned();
        let password = self.mail_draft.password.text.trim().to_owned();
        if email.is_empty() || password.is_empty() {
            self.account_feedback = Some(
                loc(
                    locale,
                    "请填写邮箱地址和授权码 / 密码",
                    "請填寫信箱地址與授權碼 / 密碼",
                    "Please enter both email address and password / app code",
                )
                .to_owned(),
            );
            return false;
        }
        let (def_host, def_port) = self.mail_draft.provider.default_host_port();
        let host = self.mail_draft.imap_host.text.trim();
        let imap_host = if host.is_empty() {
            def_host.to_owned()
        } else {
            host.to_owned()
        };
        if imap_host.is_empty() {
            self.account_feedback = Some(
                loc(
                    locale,
                    "请填写自定义 IMAP 服务器地址",
                    "請填寫自訂 IMAP 伺服器位址",
                    "Please enter an IMAP server host",
                )
                .to_owned(),
            );
            return false;
        }
        let imap_port = self
            .mail_draft
            .imap_port
            .text
            .trim()
            .parse::<u16>()
            .unwrap_or(def_port);
        let label = self.mail_draft.label.text.trim();
        let label = if label.is_empty() {
            format!("{} ({email})", self.mail_draft.provider.display_name())
        } else {
            label.to_owned()
        };
        let account_id = format!("mail:{}", email.to_ascii_lowercase());
        let config = MailAccountConfig {
            account_id,
            label,
            provider: self.mail_draft.provider,
            email: email.clone(),
            imap_host,
            imap_port,
            username: email,
            use_windows_proxy: self.mail_draft.use_windows_proxy,
            enabled: true,
        };
        self.emit_action(GalleryIslandAction::UpsertMailAccount { config, password });
        self.mail_draft.password = rune::TextEdit::default();
        self.mail_draft.password.set_secure(true);
        self.mail_draft.password_revealed = false;
        self.account_feedback = Some(
            loc(
                locale,
                "已提交邮箱账号，正在同步收件箱…",
                "已提交信箱帳號，正在同步收件匣…",
                "Mail account submitted — syncing inbox…",
            )
            .to_owned(),
        );
        true
    }

    /// Validates `calendar_draft` and dispatches [`GalleryIslandAction::UpsertCalendarAccount`].
    pub fn submit_calendar_draft(&mut self, locale: UiLocale) -> bool {
        let endpoint_url = self.calendar_draft.endpoint_url.text.trim().to_owned();
        let username = self.calendar_draft.username.text.trim().to_owned();
        let password = self.calendar_draft.password.text.trim().to_owned();
        if endpoint_url.is_empty() || username.is_empty() || password.is_empty() {
            self.account_feedback = Some(
                loc(
                    locale,
                    "请填写日历端点 URL、账号和密码 / 令牌",
                    "請填寫行事曆端點 URL、帳號與密碼 / 權杖",
                    "Please fill endpoint URL, username, and password / token",
                )
                .to_owned(),
            );
            return false;
        }
        let label = self.calendar_draft.label.text.trim();
        let label = if label.is_empty() {
            format!("{} ({username})", calendar_provider_name(self.calendar_draft.provider, locale))
        } else {
            label.to_owned()
        };
        let account_id = format!(
            "cal:{:?}:{}",
            self.calendar_draft.provider,
            username.to_ascii_lowercase()
        );
        self.emit_action(GalleryIslandAction::UpsertCalendarAccount {
            account_id,
            label,
            provider: self.calendar_draft.provider,
            endpoint_url,
            username,
            password,
        });
        self.calendar_draft.password = rune::TextEdit::default();
        self.calendar_draft.password.set_secure(true);
        self.calendar_draft.password_revealed = false;
        self.account_feedback = Some(
            loc(
                locale,
                "已提交日历源，正在拉取日程…",
                "已提交行事曆來源，正在拉取行程…",
                "Calendar source saved — syncing events…",
            )
            .to_owned(),
        );
        true
    }

    /// Validates `ai_draft` according to its [`AiProviderConnectMode`] and dispatches
    /// [`GalleryIslandAction::UpsertAiAccount`].
    pub fn submit_ai_draft(&mut self, locale: UiLocale) -> bool {
        let mode = self.ai_draft.current_connect_mode();
        let raw_key = self.ai_draft.api_key.text.trim().to_owned();
        let raw_url = self.ai_draft.endpoint_url.text.trim().to_owned();
        let (endpoint_url, api_key, ok_feedback) = match mode {
            AiProviderConnectMode::LocalSubscription => (
                String::new(),
                String::new(),
                loc(locale, "已添加本地订阅监控，正在探测额度…", "已新增本機訂閱監控，正在偵測額度…", "Subscription added — detecting local quota…"),
            ),
            AiProviderConnectMode::OfficialApiKey => {
                if raw_key.is_empty() {
                    self.account_feedback = Some(loc(locale, "请填写官方 API Key / 套餐密钥", "請填寫官方 API Key / 方案金鑰", "Please enter the official API Key").to_owned());
                    return false;
                }
                (String::new(), raw_key, loc(locale, "已接入官方套餐，正在刷新额度…", "已接入官方方案，正在重新整理額度…", "Official plan connected — refreshing quota…"))
            }
            AiProviderConnectMode::CustomRelay => {
                if raw_url.is_empty() {
                    self.account_feedback = Some(loc(locale, "请填写中转站 BaseURL", "請填寫中轉站 BaseURL", "Please enter the relay BaseURL").to_owned());
                    return false;
                }
                if raw_key.is_empty() {
                    self.account_feedback = Some(loc(locale, "请填写中转站 API Key 或访问令牌", "請填寫中轉站 API Key 或存取權杖", "Please enter the relay API Key or token").to_owned());
                    return false;
                }
                (raw_url, raw_key, loc(locale, "已接入中转站，正在刷新额度…", "已接入中轉站，正在重新整理額度…", "Custom relay connected — refreshing quota…"))
            }
        };
        let trimmed = self.ai_draft.label.text.trim();
        let label = if trimmed.is_empty() { self.ai_draft.provider.display_name().to_owned() } else { trimmed.to_owned() };
        let account_id = format!("ai:{:?}:{}", self.ai_draft.provider, label.to_ascii_lowercase().replace(' ', "_"));
        self.emit_action(GalleryIslandAction::UpsertAiAccount {
            account_id,
            label,
            provider: self.ai_draft.provider,
            endpoint_url,
            api_key,
            pin_on_resident_bar: self.ai_draft.pin_on_resident_bar,
        });
        self.ai_draft.api_key = rune::TextEdit::default();
        self.ai_draft.api_key.set_secure(true);
        self.ai_draft.api_key_revealed = false;
        self.account_feedback = Some(ok_feedback.to_owned());
        true
    }
}

pub(super) fn calendar_provider_name(provider: CalendarProviderKind, locale: UiLocale) -> &'static str {
    match provider {
        CalendarProviderKind::Feishu => loc(locale, "飞书 CalDAV", "飛書 CalDAV", "Feishu CalDAV"),
        CalendarProviderKind::WeCom | CalendarProviderKind::ExchangeActiveSync => {
            loc(locale, "企业微信 Exchange", "企業微信 Exchange", "WeCom Exchange")
        }
        CalendarProviderKind::DingTalk => loc(locale, "钉钉 CalDAV", "釘釘 CalDAV", "DingTalk CalDAV"),
        CalendarProviderKind::ICloud => "iCloud",
        CalendarProviderKind::CalDav => loc(locale, "自定义 CalDAV", "自訂 CalDAV", "Custom CalDAV"),
        CalendarProviderKind::Local => loc(locale, "本地日历", "本機行事曆", "Local"),
        CalendarProviderKind::MailInvite => loc(locale, "邮件邀请", "郵件邀請", "Mail Invite"),
        CalendarProviderKind::IcsImport => "ICS",
    }
}

pub(super) fn media_source_label(mode: u32, locale: UiLocale) -> &'static str {
    match mode {
        1 => loc(locale, "仅音乐软件", "僅音樂軟體", "Music Apps"),
        2 => loc(locale, "网易云音乐", "網易雲音樂", "NetEase Music"),
        3 => loc(locale, "QQ 音乐", "QQ 音樂", "QQ Music"),
        4 => loc(locale, "酷狗音乐", "酷狗音樂", "Kugou Music"),
        5 => loc(locale, "汽水音乐", "汽水音樂", "Soda Music"),
        6 => "Spotify / Apple",
        _ => loc(locale, "全部媒体源", "全部媒體來源", "All Media"),
    }
}

fn loc<'a>(locale: UiLocale, zh_cn: &'a str, zh_hant: &'a str, en: &'a str) -> &'a str {
    match locale {
        UiLocale::EnUs => en,
        UiLocale::ZhTw | UiLocale::ZhHk => zh_hant,
        UiLocale::ZhCn => zh_cn,
    }
}

/// Renders the 1:1 14-island NanoIsland configuration & live preview workbench inside Gallery.
pub(super) fn render_gallery_island_pane(
    s: &Gallery,
    pane_w: f32,
    body_h: f32,
    theme: &MacTheme,
) -> El {
    render_island_catalog_workspace(s, pane_w, body_h, theme)
}
