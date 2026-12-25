//! Lightweight pure-data DTOs and injectable UI/poll hook registry for the NanoIsland pane
//! inside `gallery_window`. All views, cards, forms, demos, and live preview polling live in
//! Tier 3 `feat-island::ui::gallery` and register via [`register_gallery_island_hooks`].
#![forbid(unsafe_code)]

use std::any::Any;
use std::sync::{Arc, OnceLock};

use macos_kit::MacTheme;
use rune::{El, TextEdit, Tx, col};
use shell_island_core::{
    AiAccountSummary, AiProviderKind, CalendarAccountSummary, CalendarProviderKind,
    MailAccountConfig, MailAccountSummary, MailProviderKind,
};

use crate::UiLocale;

use super::gallery_island_catalog::IslandCatalogCategory;
use super::gallery_window::Gallery;

/// Default live-preview stage dimensions (DIP) for the NanoIsland gallery workbench.
pub const GALLERY_ISLAND_DEFAULT_STAGE_DIP: (f32, f32) = (408.0, 420.0);

/// Single source of truth for NanoIsland settings edited inside Widget Gallery.
pub type GalleryIslandSettings = nano_config::NanoIslandPreferences;
pub type GalleryIslandConfig = GalleryIslandSettings;

/// Injectable pane renderer supplied by `feat-island` to draw the NanoIsland workbench.
pub type GalleryIslandPaneRenderer =
    Arc<dyn Fn(&Gallery, f32, f32, &MacTheme) -> El + Send + Sync>;

/// Injectable Rune poll driver supplied by `feat-island` to step the embedded live preview.
pub type GalleryIslandPollHook = Arc<dyn Fn(&mut Gallery, f64, &mut Tx) -> bool + Send + Sync>;

static GALLERY_ISLAND_HOOKS: OnceLock<(GalleryIslandPaneRenderer, GalleryIslandPollHook)> =
    OnceLock::new();

/// Registers `feat-island`'s declarative workbench renderer and poll driver into `shell-ui`.
pub fn register_gallery_island_hooks(
    renderer: GalleryIslandPaneRenderer,
    poll: GalleryIslandPollHook,
) {
    let _ = GALLERY_ISLAND_HOOKS.set((renderer, poll));
}

/// Returns `true` once `feat-island` has registered its Gallery workbench UI & poll hooks.
#[inline]
pub fn is_gallery_island_registered() -> bool {
    OnceLock::get(&GALLERY_ISLAND_HOOKS).is_some()
}

/// Delegates `gallery_window` polling to the registered NanoIsland preview poll hook.
pub fn gallery_poll(s: &mut Gallery, now: f64, tx: &mut Tx) -> bool {
    if !s.island_studio.active {
        return false;
    }
    OnceLock::get(&GALLERY_ISLAND_HOOKS).is_some_and(|(_, poll)| poll(s, now, tx))
}

/// Delegates rendering of the NanoIsland workbench pane to the registered renderer hook.
pub(super) fn render_gallery_island_pane(
    s: &Gallery,
    pane_w: f32,
    body_h: f32,
    theme: &MacTheme,
) -> El {
    if let Some((renderer, _)) = OnceLock::get(&GALLERY_ISLAND_HOOKS) {
        return renderer(s, pane_w, body_h, theme);
    }
    col().key("gallery-island-unregistered").w(pane_w).h(body_h).min_h(0.0)
}

/// User actions emitted from the NanoIsland workbench pane to `feat-widgets` / `shell-app`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GalleryIslandAction {
    Update(GalleryIslandSettings),
    RecallAllDetached,
    OpenIslandWorkshop,
    OpenIslandSettings,
    OpenExternalUrl(String),
    UpsertMailAccount { config: MailAccountConfig, password: String },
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

fn secure_text_edit() -> TextEdit {
    let mut edit = TextEdit::default();
    edit.set_secure(true);
    edit
}

/// Pure-data form draft for connecting a Mail IMAP account.
#[derive(Clone)]
pub struct MailAccountDraft {
    pub provider: MailProviderKind,
    pub label: TextEdit,
    pub email: TextEdit,
    pub password: TextEdit,
    pub password_revealed: bool,
    pub imap_host: TextEdit,
    pub imap_port: TextEdit,
    pub use_windows_proxy: bool,
}

impl Default for MailAccountDraft {
    fn default() -> Self {
        Self {
            provider: MailProviderKind::Qq,
            label: TextEdit::default(),
            email: TextEdit::default(),
            password: secure_text_edit(),
            password_revealed: false,
            imap_host: TextEdit::new("imap.qq.com"),
            imap_port: TextEdit::new("993"),
            use_windows_proxy: false,
        }
    }
}

/// Pure-data form draft for connecting a CalDAV / Exchange calendar source.
#[derive(Clone)]
pub struct CalendarAccountDraft {
    pub provider: CalendarProviderKind,
    pub label: TextEdit,
    pub endpoint_url: TextEdit,
    pub username: TextEdit,
    pub password: TextEdit,
    pub password_revealed: bool,
}

impl Default for CalendarAccountDraft {
    fn default() -> Self {
        Self {
            provider: CalendarProviderKind::Feishu,
            label: TextEdit::default(),
            endpoint_url: TextEdit::new("https://caldav.feishu.cn/"),
            username: TextEdit::default(),
            password: secure_text_edit(),
            password_revealed: false,
        }
    }
}

/// Connection strategy for an AI Quota provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProviderConnectMode {
    LocalSubscription,
    OfficialApiKey,
    CustomRelay,
}

/// Pure-data form draft for connecting an AI quota provider or custom relay endpoint.
#[derive(Clone)]
pub struct AiAccountDraft {
    pub provider: AiProviderKind,
    pub label: TextEdit,
    pub endpoint_url: TextEdit,
    pub api_key: TextEdit,
    pub api_key_revealed: bool,
    pub pin_on_resident_bar: bool,
}

impl Default for AiAccountDraft {
    fn default() -> Self {
        Self {
            provider: AiProviderKind::Claude,
            label: TextEdit::default(),
            endpoint_url: TextEdit::default(),
            api_key: secure_text_edit(),
            api_key_revealed: false,
            pin_on_resident_bar: true,
        }
    }
}

/// Pure-data state slice embedded inside [`Gallery`] for the NanoIsland workbench.
pub struct GalleryIslandState {
    pub active: bool,
    pub sidebar_expanded: bool,
    pub selected_category: Option<IslandCatalogCategory>,
    pub committed_settings: GalleryIslandSettings,
    pub settings: GalleryIslandSettings,
    pub preview_stage_size: (f32, f32),
    pub preview_appearance: (UiLocale, bool, bool, u32),
    pub preview_sync_epoch: u64,
    pub preview_category_epoch: u64,
    pub preview_discard_epoch: u64,
    /// Opaque live-preview runtime owned by `feat-island` so `shell-ui` stays Tier 1 pure.
    pub preview_runtime: Option<Box<dyn Any + Send>>,
    pub on_action: Option<GalleryIslandCallback>,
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
        let settings = GalleryIslandSettings::default();
        Self {
            active: false, sidebar_expanded: true, selected_category: None,
            committed_settings: settings.clone(), settings,
            preview_stage_size: GALLERY_ISLAND_DEFAULT_STAGE_DIP,
            preview_appearance: (UiLocale::default(), true, false, 80),
            preview_sync_epoch: 0, preview_category_epoch: 0, preview_discard_epoch: 0,
            preview_runtime: None, on_action: None,
            mail_accounts: Vec::new(), calendar_accounts: Vec::new(), ai_accounts: Vec::new(),
            account_feedback: None,
            mail_draft: MailAccountDraft::default(),
            calendar_draft: CalendarAccountDraft::default(),
            ai_draft: AiAccountDraft::default(),
        }
    }
}

impl Gallery {
    pub fn select_island(&mut self) { self.select_island_category(None); }

    pub fn select_island_category(&mut self, category: Option<IslandCatalogCategory>) {
        self.island_studio.active = true;
        self.island_studio.sidebar_expanded = true;
        self.island_studio.selected_category = category;
        self.island_studio.account_feedback = None;
        self.island_studio.preview_category_epoch =
            self.island_studio.preview_category_epoch.wrapping_add(1);
        self.island_studio.sync_live_island_appearance(
            self.locale, self.dark, self.reduced, self.blur_percent,
        );
        self.workshop.active = false;
        self.query = Default::default();
        self.dragging = None;
        self.error = None;
    }
}

impl GalleryIslandState {
    pub fn is_dirty(&self) -> bool { self.settings != self.committed_settings }

    pub fn sync_committed_settings(&mut self, settings: GalleryIslandSettings) {
        self.committed_settings = settings.clone();
        self.settings = settings;
        self.mark_draft_changed();
    }

    pub fn mark_draft_changed(&mut self) {
        self.settings.sync_derived_switches();
        self.preview_sync_epoch = self.preview_sync_epoch.wrapping_add(1);
    }

    pub fn sync_live_island_appearance(
        &mut self, locale: UiLocale, dark: bool, reduced: bool, blur_percent: u32,
    ) {
        self.preview_appearance = (locale, dark, reduced, blur_percent);
        self.preview_sync_epoch = self.preview_sync_epoch.wrapping_add(1);
    }

    pub fn commit_draft(&mut self) {
        self.settings.sync_derived_switches();
        self.committed_settings = self.settings.clone();
        self.emit_update();
    }

    pub fn discard_draft(&mut self) {
        self.settings = self.committed_settings.clone();
        self.preview_discard_epoch = self.preview_discard_epoch.wrapping_add(1);
        self.mark_draft_changed();
    }

    pub fn emit_update(&self) {
        self.emit_action(GalleryIslandAction::Update(self.settings.clone()));
    }

    pub fn emit_action(&self, action: GalleryIslandAction) {
        if let Some(cb) = &self.on_action { cb(action); }
    }
}
