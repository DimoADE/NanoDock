//! Entry-point registration (`register_gallery_island_ui`), opaque live-preview runtime access,
//! and account-onboarding form submission helpers for the NanoIsland Gallery workbench.

use std::sync::Arc;

use macos_kit::MacTheme;
use nano_i18n::UiLocale;
use nano_i18n::island::loc4;
use rune::{El, TextEdit};
use shell_island_core::{
    AiProviderKind, CalendarProviderKind, MailAccountConfig, MailProviderKind,
};
use shell_ui::popover::gallery_island::{
    AiAccountDraft, AiProviderConnectMode, CalendarAccountDraft, GalleryIslandAction,
    GalleryIslandState, MailAccountDraft, register_gallery_island_hooks,
};
use shell_ui::popover::gallery_window::Gallery;

use crate::ui::NanoIslandState;

use super::cards::render_island_catalog_workspace;
use super::demo::{apply_settings_to_live_island, init_live_island};
use super::preview::gallery_island_poll;

/// Detached floating mini-card living inside the Widget Gallery interactive preview stage.
#[derive(Clone, Debug, PartialEq)]
pub struct PreviewDetachedCard {
    pub widget_id: String,
    pub rect: [f32; 4],
    pub dragging: bool,
}

/// Live preview runtime stored inside `GalleryIslandState::preview_runtime` (type-erased in
/// `shell-ui` to preserve the strict Tier 1 -> Tier 3 DAG boundary).
pub struct GalleryIslandLivePreview {
    pub live_island: NanoIslandState,
    pub preview_detached: Option<PreviewDetachedCard>,
    pub synced_epoch: u64,
    pub applied_category_epoch: u64,
    pub applied_discard_epoch: u64,
}

/// Registers `feat-island`'s NanoIsland gallery workbench renderer and Rune poll driver into
/// `shell-ui::popover::gallery_island`. Call once at host startup (safe to call repeatedly).
pub fn register_gallery_island_ui() {
    register_gallery_island_hooks(
        Arc::new(render_gallery_island_pane),
        Arc::new(gallery_island_poll),
    );
}

/// Renders the 1:1 14-island NanoIsland configuration & live preview workbench inside Gallery.
pub fn render_gallery_island_pane(
    s: &Gallery,
    pane_w: f32,
    body_h: f32,
    theme: &MacTheme,
) -> El {
    render_island_catalog_workspace(s, pane_w, body_h, theme)
}

/// Borrows the embedded [`GalleryIslandLivePreview`] if it has already been initialized.
#[inline]
pub fn gallery_live_preview_ref(g: &Gallery) -> Option<&GalleryIslandLivePreview> {
    g.island_studio
        .preview_runtime
        .as_deref()
        .and_then(|any| any.downcast_ref::<GalleryIslandLivePreview>())
}

/// Lazily initializes and reconciles the embedded [`GalleryIslandLivePreview`] inside `g`.
pub fn ensure_gallery_live_preview_mut(g: &mut Gallery) -> &mut GalleryIslandLivePreview {
    let locale = g.locale;
    let dark = g.dark;
    let reduced = g.reduced;
    let blur = g.blur_percent;
    let studio = &mut g.island_studio;
    let stage = studio.preview_stage_size;

    let needs_init = studio
        .preview_runtime
        .as_deref()
        .is_none_or(|any| !any.is::<GalleryIslandLivePreview>());
    if needs_init {
        let mut live_island =
            init_live_island(&studio.settings, locale, dark, reduced, blur, stage);
        if let Some(cat) = studio.selected_category {
            let _ = live_island.open_page_and_expand(cat.page_id());
            live_island.expand_progress.snap(1.0);
            live_island.keep_expanded = true;
        }
        studio.preview_runtime = Some(Box::new(GalleryIslandLivePreview {
            live_island,
            preview_detached: None,
            synced_epoch: studio.preview_sync_epoch,
            applied_category_epoch: studio.preview_category_epoch,
            applied_discard_epoch: studio.preview_discard_epoch,
        }));
    }

    let forced = studio.selected_category.map(|c| c.page_id());
    let sync_epoch = studio.preview_sync_epoch;
    let cat_epoch = studio.preview_category_epoch;
    let discard_epoch = studio.preview_discard_epoch;
    let settings = &studio.settings;

    let live = studio
        .preview_runtime
        .as_deref_mut()
        .and_then(|any| any.downcast_mut::<GalleryIslandLivePreview>())
        .expect("GalleryIslandLivePreview initialized above");

    if live.applied_discard_epoch != discard_epoch {
        live.preview_detached = None;
        live.applied_discard_epoch = discard_epoch;
    }

    let appearance_changed = live.live_island.locale != locale
        || live.live_island.dark_mode != dark
        || live.live_island.reduce_transparency != reduced
        || live.live_island.blur_percent != blur
        || (live.live_island.canvas_size_dip.0 - stage.0).abs() > 0.5
        || (live.live_island.canvas_size_dip.1 - stage.1).abs() > 0.5;

    if live.synced_epoch != sync_epoch || appearance_changed {
        apply_settings_to_live_island(
            &mut live.live_island,
            settings,
            forced,
            locale,
            dark,
            reduced,
            blur,
            stage,
        );
        live.synced_epoch = sync_epoch;
    }

    if live.applied_category_epoch != cat_epoch {
        if let Some(page_id) = forced {
            let _ = live.live_island.open_page_and_expand(page_id);
            live.live_island.expand_progress.snap(1.0);
            live.live_island.keep_expanded = true;
        }
        live.applied_category_epoch = cat_epoch;
    }

    live
}

/// Runs `f` against the lazily initialized [`GalleryIslandLivePreview`] of `g`.
#[inline]
pub fn with_gallery_live_preview_mut<R>(
    g: &mut Gallery,
    f: impl FnOnce(&mut GalleryIslandLivePreview) -> R,
) -> R {
    f(ensure_gallery_live_preview_mut(g))
}

/// Returns a mutable reference to the embedded live [`NanoIslandState`] inside `g`.
#[inline]
pub fn gallery_live_island_mut(g: &mut Gallery) -> &mut NanoIslandState {
    &mut ensure_gallery_live_preview_mut(g).live_island
}

/// Applies provider defaults (`imap_host`, `imap_port`, proxy suggestion) onto `draft`.
pub fn apply_mail_provider_preset(draft: &mut MailAccountDraft, provider: MailProviderKind) {
    draft.provider = provider;
    let (host, port) = provider.default_host_port();
    draft.imap_host = TextEdit::new(host);
    draft.imap_port = TextEdit::new(port.to_string());
    draft.use_windows_proxy =
        matches!(provider, MailProviderKind::Gmail | MailProviderKind::Outlook);
}

pub fn toggle_mail_password_revealed(draft: &mut MailAccountDraft) {
    draft.password_revealed = !draft.password_revealed;
    draft.password.set_revealed(draft.password_revealed);
}

/// Returns the recommended endpoint URL for a calendar provider preset.
pub const fn calendar_preset_endpoint(provider: CalendarProviderKind) -> &'static str {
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

pub fn apply_calendar_provider_preset(
    draft: &mut CalendarAccountDraft,
    provider: CalendarProviderKind,
) {
    draft.provider = provider;
    draft.endpoint_url = TextEdit::new(calendar_preset_endpoint(provider));
}

pub fn toggle_calendar_password_revealed(draft: &mut CalendarAccountDraft) {
    draft.password_revealed = !draft.password_revealed;
    draft.password.set_revealed(draft.password_revealed);
}

/// Classifies `provider` into Local Subscription, Official API Key / Coding Plan, or Relay.
pub const fn ai_connect_mode(provider: AiProviderKind) -> AiProviderConnectMode {
    match provider {
        AiProviderKind::RelayCustom => AiProviderConnectMode::CustomRelay,
        AiProviderKind::DeepSeek
        | AiProviderKind::GlmCodingPlan
        | AiProviderKind::MiniMaxCodingPlan
        | AiProviderKind::OpenCodeGo => AiProviderConnectMode::OfficialApiKey,
        _ => AiProviderConnectMode::LocalSubscription,
    }
}

pub fn apply_ai_connect_mode(draft: &mut AiAccountDraft, mode: AiProviderConnectMode) {
    if ai_connect_mode(draft.provider) == mode {
        return;
    }
    let default_provider = match mode {
        AiProviderConnectMode::LocalSubscription => AiProviderKind::Claude,
        AiProviderConnectMode::OfficialApiKey => AiProviderKind::GlmCodingPlan,
        AiProviderConnectMode::CustomRelay => AiProviderKind::RelayCustom,
    };
    apply_ai_provider_preset(draft, default_provider);
}

pub fn apply_ai_provider_preset(draft: &mut AiAccountDraft, provider: AiProviderKind) {
    draft.provider = provider;
    let mode = ai_connect_mode(provider);
    if mode != AiProviderConnectMode::CustomRelay {
        draft.endpoint_url = TextEdit::default();
    }
    if mode == AiProviderConnectMode::LocalSubscription {
        draft.api_key = TextEdit::default();
        draft.api_key.set_secure(true);
        draft.api_key_revealed = false;
    }
}

pub fn toggle_ai_key_revealed(draft: &mut AiAccountDraft) {
    draft.api_key_revealed = !draft.api_key_revealed;
    draft.api_key.set_revealed(draft.api_key_revealed);
}

/// Validates `studio.mail_draft` and dispatches [`GalleryIslandAction::UpsertMailAccount`].
pub fn submit_mail_draft(studio: &mut GalleryIslandState, locale: UiLocale) -> bool {
    let email = studio.mail_draft.email.text.trim().to_owned();
    let password = studio.mail_draft.password.text.trim().to_owned();
    if email.is_empty() || password.is_empty() {
        studio.account_feedback = Some(
            loc4(
                locale,
                "请填写邮箱地址和授权码 / 密码",
                "請填寫信箱地址與授權碼 / 密碼",
                "請填寫電郵地址與授權碼 / 密碼",
                "Please enter both email address and password / app code",
            )
            .to_owned(),
        );
        return false;
    }
    let (def_host, def_port) = studio.mail_draft.provider.default_host_port();
    let host = studio.mail_draft.imap_host.text.trim();
    let imap_host = if host.is_empty() {
        def_host.to_owned()
    } else {
        host.to_owned()
    };
    if imap_host.is_empty() {
        studio.account_feedback = Some(
            loc4(
                locale,
                "请填写自定义 IMAP 服务器地址",
                "請填寫自訂 IMAP 伺服器位址",
                "請填寫自訂 IMAP 伺服器位址",
                "Please enter an IMAP server host",
            )
            .to_owned(),
        );
        return false;
    }
    let imap_port = studio
        .mail_draft
        .imap_port
        .text
        .trim()
        .parse::<u16>()
        .unwrap_or(def_port);
    let label = studio.mail_draft.label.text.trim();
    let label = if label.is_empty() {
        format!("{} ({email})", studio.mail_draft.provider.display_name())
    } else {
        label.to_owned()
    };
    let account_id = format!("mail:{}", email.to_ascii_lowercase());
    let config = MailAccountConfig {
        account_id,
        label,
        provider: studio.mail_draft.provider,
        email: email.clone(),
        imap_host,
        imap_port,
        username: email,
        use_windows_proxy: studio.mail_draft.use_windows_proxy,
        enabled: true,
    };
    studio.emit_action(GalleryIslandAction::UpsertMailAccount { config, password });
    studio.mail_draft.password = TextEdit::default();
    studio.mail_draft.password.set_secure(true);
    studio.mail_draft.password_revealed = false;
    studio.account_feedback = Some(
        loc4(
            locale,
            "已提交邮箱账号，正在同步收件箱…",
            "已提交信箱帳號，正在同步收件匣…",
            "已提交電郵帳戶，正在同步收件匣…",
            "Mail account submitted — syncing inbox…",
        )
        .to_owned(),
    );
    true
}

/// Validates `studio.calendar_draft` and dispatches [`GalleryIslandAction::UpsertCalendarAccount`].
pub fn submit_calendar_draft(studio: &mut GalleryIslandState, locale: UiLocale) -> bool {
    let endpoint_url = studio.calendar_draft.endpoint_url.text.trim().to_owned();
    let username = studio.calendar_draft.username.text.trim().to_owned();
    let password = studio.calendar_draft.password.text.trim().to_owned();
    if endpoint_url.is_empty() || username.is_empty() || password.is_empty() {
        studio.account_feedback = Some(
            loc4(
                locale,
                "请填写日历端点 URL、账号和密码 / 令牌",
                "請填寫行事曆端點 URL、帳號與密碼 / 權杖",
                "請填寫日曆端點 URL、帳戶與密碼 / 權杖",
                "Please fill endpoint URL, username, and password / token",
            )
            .to_owned(),
        );
        return false;
    }
    let label = studio.calendar_draft.label.text.trim();
    let label = if label.is_empty() {
        format!(
            "{} ({username})",
            calendar_provider_name(studio.calendar_draft.provider, locale)
        )
    } else {
        label.to_owned()
    };
    let account_id = format!(
        "cal:{:?}:{}",
        studio.calendar_draft.provider,
        username.to_ascii_lowercase()
    );
    studio.emit_action(GalleryIslandAction::UpsertCalendarAccount {
        account_id,
        label,
        provider: studio.calendar_draft.provider,
        endpoint_url,
        username,
        password,
    });
    studio.calendar_draft.password = TextEdit::default();
    studio.calendar_draft.password.set_secure(true);
    studio.calendar_draft.password_revealed = false;
    studio.account_feedback = Some(
        loc4(
            locale,
            "已提交日历源，正在拉取日程…",
            "已提交行事曆來源，正在拉取行程…",
            "已提交日曆來源，正在拉取日程…",
            "Calendar source saved — syncing events…",
        )
        .to_owned(),
    );
    true
}

/// Validates `studio.ai_draft` according to its [`AiProviderConnectMode`] and dispatches
/// [`GalleryIslandAction::UpsertAiAccount`].
pub fn submit_ai_draft(studio: &mut GalleryIslandState, locale: UiLocale) -> bool {
    let mode = ai_connect_mode(studio.ai_draft.provider);
    let raw_key = studio.ai_draft.api_key.text.trim().to_owned();
    let raw_url = studio.ai_draft.endpoint_url.text.trim().to_owned();
    let (endpoint_url, api_key, ok_feedback) = match mode {
        AiProviderConnectMode::LocalSubscription => (
            String::new(),
            String::new(),
            loc4(
                locale,
                "已添加本地订阅监控，正在探测额度…",
                "已新增本機訂閱監控，正在偵測額度…",
                "已新增本機訂閱監控，正在偵測額度…",
                "Subscription added — detecting local quota…",
            ),
        ),
        AiProviderConnectMode::OfficialApiKey => {
            if raw_key.is_empty() {
                studio.account_feedback = Some(
                    loc4(
                        locale,
                        "请填写官方 API Key / 套餐密钥",
                        "請填寫官方 API Key / 方案金鑰",
                        "請填寫官方 API Key / 方案金鑰",
                        "Please enter the official API Key",
                    )
                    .to_owned(),
                );
                return false;
            }
            (
                String::new(),
                raw_key,
                loc4(
                    locale,
                    "已接入官方套餐，正在刷新额度…",
                    "已接入官方方案，正在重新整理額度…",
                    "已接入官方方案，正在重新整理額度…",
                    "Official plan connected — refreshing quota…",
                ),
            )
        }
        AiProviderConnectMode::CustomRelay => {
            if raw_url.is_empty() {
                studio.account_feedback = Some(
                    loc4(
                        locale,
                        "请填写中转站 BaseURL",
                        "請填寫中轉站 BaseURL",
                        "請填寫中轉站 BaseURL",
                        "Please enter the relay BaseURL",
                    )
                    .to_owned(),
                );
                return false;
            }
            if raw_key.is_empty() {
                studio.account_feedback = Some(
                    loc4(
                        locale,
                        "请填写中转站 API Key 或访问令牌",
                        "請填寫中轉站 API Key 或存取權杖",
                        "請填寫中轉站 API Key 或存取權杖",
                        "Please enter the relay API Key or token",
                    )
                    .to_owned(),
                );
                return false;
            }
            (
                raw_url,
                raw_key,
                loc4(
                    locale,
                    "已接入中转站，正在刷新额度…",
                    "已接入中轉站，正在重新整理額度…",
                    "已接入中轉站，正在重新整理額度…",
                    "Custom relay connected — refreshing quota…",
                ),
            )
        }
    };
    let trimmed = studio.ai_draft.label.text.trim();
    let label = if trimmed.is_empty() {
        studio.ai_draft.provider.display_name().to_owned()
    } else {
        trimmed.to_owned()
    };
    let account_id = format!(
        "ai:{:?}:{}",
        studio.ai_draft.provider,
        label.to_ascii_lowercase().replace(' ', "_")
    );
    studio.emit_action(GalleryIslandAction::UpsertAiAccount {
        account_id,
        label,
        provider: studio.ai_draft.provider,
        endpoint_url,
        api_key,
        pin_on_resident_bar: studio.ai_draft.pin_on_resident_bar,
    });
    studio.ai_draft.api_key = TextEdit::default();
    studio.ai_draft.api_key.set_secure(true);
    studio.ai_draft.api_key_revealed = false;
    studio.account_feedback = Some(ok_feedback.to_owned());
    true
}

pub(super) fn calendar_provider_name(
    provider: CalendarProviderKind,
    locale: UiLocale,
) -> &'static str {
    match provider {
        CalendarProviderKind::Feishu => {
            loc4(locale, "飞书 CalDAV", "飛書 CalDAV", "飛書 CalDAV", "Feishu CalDAV")
        }
        CalendarProviderKind::WeCom | CalendarProviderKind::ExchangeActiveSync => loc4(
            locale,
            "企业微信 Exchange",
            "企業微信 Exchange",
            "企業微信 Exchange",
            "WeCom Exchange",
        ),
        CalendarProviderKind::DingTalk => loc4(
            locale,
            "钉钉 CalDAV",
            "釘釘 CalDAV",
            "釘釘 CalDAV",
            "DingTalk CalDAV",
        ),
        CalendarProviderKind::ICloud => "iCloud",
        CalendarProviderKind::CalDav => loc4(
            locale,
            "自定义 CalDAV",
            "自訂 CalDAV",
            "自訂 CalDAV",
            "Custom CalDAV",
        ),
        CalendarProviderKind::Local => loc4(locale, "本地日历", "本機行事曆", "本機日曆", "Local"),
        CalendarProviderKind::MailInvite => {
            loc4(locale, "邮件邀请", "郵件邀請", "電郵邀請", "Mail Invite")
        }
        CalendarProviderKind::IcsImport => "ICS",
    }
}

pub(super) fn media_source_label(mode: u32, locale: UiLocale) -> &'static str {
    match mode {
        1 => loc4(locale, "仅音乐软件", "僅音樂軟體", "僅音樂軟件", "Music Apps"),
        2 => loc4(locale, "网易云音乐", "網易雲音樂", "網易雲音樂", "NetEase Music"),
        3 => loc4(locale, "QQ 音乐", "QQ 音樂", "QQ 音樂", "QQ Music"),
        4 => loc4(locale, "酷狗音乐", "酷狗音樂", "酷狗音樂", "Kugou Music"),
        5 => loc4(locale, "汽水音乐", "汽水音樂", "汽水音樂", "Soda Music"),
        6 => "Spotify / Apple",
        _ => loc4(locale, "全部媒体源", "全部媒體來源", "全部媒體來源", "All Media"),
    }
}
