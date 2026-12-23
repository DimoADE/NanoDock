//! Shared `macos_kit` grouped-form primitives and account onboarding forms (Mail, Calendar,
//! AI Quota) for the 14-island NanoIsland workbench inside `gallery_window`.
#![forbid(unsafe_code)]

use std::time::Duration;

use macos_kit::{
    MacTheme,
    containers::{FORM_HORIZONTAL_INSET_DIP, MacFormRow, MacGroupedForm},
    controls::{
        ButtonRole, MacButton, MacIconButton, MacSecureField, MacSegmentedControl, MacSwitch,
        MacTextField,
    },
    icons::MacIcon,
    tokens::{
        sizes::ControlSize,
        typography::{FONT_WEIGHT_MEDIUM, MacTextRole, MacTypography},
    },
};
use rune::{Color, El, Icon, TextEdit, TextStyle, Tx, col, el, icon, row, text};
use shell_island_core::{AiProviderKind, CalendarProviderKind, MailProviderKind};

use crate::{UiLocale, colors::island_rgb_color};

use super::{
    gallery_island::{GalleryIslandAction, calendar_provider_name},
    gallery_window::Gallery,
};

const FIELD_WIDTH_DIP: f32 = 196.0;
const PORT_FIELD_WIDTH_DIP: f32 = 88.0;

pub(super) fn loc<'a>(locale: UiLocale, zh_cn: &'a str, zh_hant: &'a str, en: &'a str) -> &'a str {
    match locale {
        UiLocale::EnUs => en,
        UiLocale::ZhTw | UiLocale::ZhHk => zh_hant,
        UiLocale::ZhCn => zh_cn,
    }
}

pub(super) fn catalog_accent_color(rgb: [u8; 3], dark: bool) -> Color {
    if dark {
        return island_rgb_color(rgb, 1.0);
    }
    let [r, g, b] = rgb;
    if r >= 220 && g >= 170 && b <= 40 {
        return island_rgb_color([154, 96, 0], 1.0);
    }
    let lin = |c: u8| (f32::from(c) / 255.0).powf(2.2);
    let luma = 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
    if luma > 0.22 {
        let scale = (0.16 / luma).powf(1.0 / 2.2);
        let adj = [
            (f32::from(r) * scale).round().clamp(0.0, 255.0) as u8,
            (f32::from(g) * scale).round().clamp(0.0, 255.0) as u8,
            (f32::from(b) * scale).round().clamp(0.0, 255.0) as u8,
        ];
        return island_rgb_color(adj, 1.0);
    }
    island_rgb_color(rgb, 1.0)
}

/// Standard macOS 27 `MacFormRow` paired with a trailing `MacSwitch` matching `settings_window`.
pub(super) fn mac_switch_row(
    key: impl Into<String>,
    title: &str,
    subtitle: Option<&str>,
    checked: bool,
    theme: &MacTheme,
    on_toggle: impl Fn(&mut Gallery) + 'static,
) -> MacFormRow {
    let switch = MacSwitch::new(checked)
        .key(key)
        .label(title)
        .hide_label()
        .on_toggle_tx(move |g: &mut Gallery, tx: &mut Tx| {
            on_toggle(g);
            tx.wake_after(Duration::ZERO);
        })
        .build(theme);
    let mut r = MacFormRow::new(title).trailing(switch);
    if let Some(sub) = subtitle {
        r = r.subtitle(sub);
    }
    r
}

pub(super) struct SegmentedRowSpec<'a, T> {
    pub(super) key: &'static str,
    pub(super) title: &'a str,
    pub(super) subtitle: Option<&'a str>,
    pub(super) options: &'a [(&'static str, T)],
    pub(super) current: T,
}

/// Standard `MacFormRow` with a trailing `MacSegmentedControl` for 2–4 compact choices.
pub(super) fn mac_segmented_row<T: Copy + PartialEq + 'static>(
    spec: SegmentedRowSpec<'_, T>,
    theme: &MacTheme,
    on_select: impl Fn(&mut Gallery, T) + Clone + 'static,
) -> MacFormRow {
    let SegmentedRowSpec { key, title, subtitle, options, current } = spec;
    let labels: Vec<&'static str> = options.iter().map(|&(lbl, _)| lbl).collect();
    let values: Vec<T> = options.iter().map(|&(_, v)| v).collect();
    let selected = values.iter().position(|&v| v == current);
    let seg = MacSegmentedControl::new(&labels, selected)
        .key(key)
        .label(title)
        .size(ControlSize::Small)
        .on_select_tx(move |g: &mut Gallery, idx, tx: &mut Tx| {
            if let Some(&val) = values.get(idx) {
                on_select(g, val);
                tx.wake_after(Duration::ZERO);
            }
        })
        .build(theme);
    let mut r = MacFormRow::new(title).trailing(seg);
    if let Some(sub) = subtitle {
        r = r.subtitle(sub);
    }
    r
}

pub(super) struct PresetGridSpec<'a, T> {
    pub(super) key_prefix: &'static str,
    pub(super) title: &'a str,
    pub(super) options: &'a [(&'static str, T)],
    pub(super) current: T,
    pub(super) per_row: usize,
}

/// Equal-width multi-option preset selector row designed for `MacGroupedForm::custom_row`.
/// Uses uniform flex cells so longer option lists (5–9 presets) never overflow or clip.
pub(super) fn mac_preset_grid_row<T: Copy + PartialEq + 'static>(
    spec: PresetGridSpec<'_, T>,
    theme: &MacTheme,
    on_select: impl Fn(&mut Gallery, T) + Copy + 'static,
) -> El {
    let PresetGridSpec { key_prefix, title, options, current, per_row } = spec;
    let pal = theme.palette();
    let accent = theme.accent_color();
    let title_style = TextStyle {
        weight: FONT_WEIGHT_MEDIUM,
        ..MacTypography::style(MacTextRole::Body, false)
    };
    let idle_fill = if theme.reduce_transparency { theme.surface_fill() } else { pal.fill_tertiary };
    let mut wrap = col()
        .w_full()
        .px(FORM_HORIZONTAL_INSET_DIP)
        .py(9.0)
        .gap(7.0)
        .child(text(title.to_owned()).font(title_style).color(pal.label_primary));

    let cols = per_row.max(1);
    for (row_idx, chunk) in options.chunks(cols).enumerate() {
        let mut line = row().w_full().gap(6.0);
        for (col_idx, &(lbl, val)) in chunk.iter().enumerate() {
            let active = val == current;
            let idx = row_idx * cols + col_idx;
            let mut chip = el()
                .key(format!("{key_prefix}-{idx}"))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h(26.0)
                .px(6.0)
                .radius(7.0)
                .continuous_corners()
                .center()
                .role("radio")
                .checked(active)
                .label(lbl)
                .fill(if active { accent } else { idle_fill })
                .hover(if active { accent.alpha(0.88) } else { pal.fill_secondary })
                .hit()
                .on_press(move |g: &mut Gallery, tx: &mut Tx| {
                    on_select(g, val);
                    tx.wake_after(Duration::ZERO);
                })
                .child(
                    text(lbl)
                        .font(TextStyle::new(11.5, if active { 590.0 } else { 510.0 }))
                        .color(if active { Color::WHITE } else { pal.label_primary })
                        .truncate(),
                );
            if theme.high_contrast && !active {
                chip = chip.border(theme.hairline_dip(), pal.label_quaternary);
            }
            line = line.child(chip);
        }
        for _ in chunk.len()..cols {
            line = line.child(el().grow(1.0).shrink().min_w(0.0).h(26.0).a11y_hidden());
        }
        wrap = wrap.child(line);
    }
    wrap
}

/// Clean macOS callout banner using `MacTheme` palette tokens (light / dark / RT safe).
pub(super) fn config_info_card(
    key: &'static str,
    glyph: &'static Icon,
    accent: Color,
    title: &str,
    body: &str,
    theme: &MacTheme,
) -> El {
    let pal = theme.palette();
    let bg = if theme.reduce_transparency {
        theme.surface_fill()
    } else {
        accent.alpha(if theme.dark { 0.13 } else { 0.08 })
    };
    row()
        .key(key)
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(9.0)
        .radius(12.0)
        .continuous_corners()
        .fill(bg)
        .border(theme.hairline_dip(), accent.alpha(if theme.reduce_transparency { 0.45 } else { 0.28 }))
        .child(icon(glyph, 15.0).color(accent))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.5)
                .child(text(title.to_owned()).font(TextStyle::new(12.0, 590.0)).color(pal.label_primary))
                .child(text(body.to_owned()).font(TextStyle::new(11.0, 450.0)).color(pal.label_secondary).wrap()),
        )
}

struct TextFieldRowSpec<'a> {
    key: &'static str,
    label: &'a str,
    subtitle: Option<&'a str>,
    edit: &'a TextEdit,
    placeholder: &'a str,
    width: f32,
}

fn mac_text_field_row(
    spec: TextFieldRowSpec<'_>,
    theme: &MacTheme,
    lens: impl for<'a> Fn(&'a mut Gallery) -> &'a mut TextEdit + 'static,
) -> MacFormRow {
    let field = MacTextField::new(spec.edit)
        .key(spec.key)
        .width(Some(spec.width))
        .size(ControlSize::Medium)
        .label(spec.label)
        .placeholder(spec.placeholder)
        .on_edit(lens)
        .build(theme);
    let mut r = MacFormRow::new(spec.label).trailing(field);
    if let Some(sub) = spec.subtitle {
        r = r.subtitle(sub);
    }
    r
}

struct SecureFieldRowSpec<'a> {
    key: &'static str,
    label: &'a str,
    edit: &'a TextEdit,
    placeholder: &'a str,
    revealed: bool,
}

fn mac_secure_field_row(
    spec: SecureFieldRowSpec<'_>,
    theme: &MacTheme,
    lens: impl for<'a> Fn(&'a mut Gallery) -> &'a mut TextEdit + 'static,
    on_toggle_reveal: impl Fn(&mut Gallery) + 'static,
) -> MacFormRow {
    let field = MacSecureField::new(spec.edit)
        .key(spec.key)
        .width(Some(FIELD_WIDTH_DIP))
        .size(ControlSize::Medium)
        .label(spec.label)
        .placeholder(spec.placeholder)
        .revealed(spec.revealed)
        .on_edit(lens)
        .on_toggle_reveal(on_toggle_reveal)
        .build(theme);
    MacFormRow::new(spec.label).trailing(field)
}

fn mac_submit_row(
    key: &'static str,
    label: &'static str,
    theme: &MacTheme,
    on_press: impl Fn(&mut Gallery) + 'static,
) -> El {
    let btn = MacButton::new(label)
        .key(key)
        .role(ButtonRole::Prominent)
        .size(ControlSize::Medium)
        .fill_width(true)
        .on_press_tx(move |g: &mut Gallery, tx: &mut Tx| {
            on_press(g);
            tx.wake_after(Duration::ZERO);
        })
        .build(theme);
    row().w_full().px(FORM_HORIZONTAL_INSET_DIP).py(8.0).child(btn)
}

struct AccountRowSpec<'a> {
    key_prefix: &'a str,
    idx: usize,
    title: &'a str,
    subtitle: &'a str,
    status_text: &'a str,
    healthy: bool,
    sync_label: &'static str,
}

fn account_summary_form_row(
    spec: AccountRowSpec<'_>,
    locale: UiLocale,
    theme: &MacTheme,
    on_sync: impl Fn(&mut Gallery) + 'static,
    on_delete: impl Fn(&mut Gallery) + 'static,
) -> MacFormRow {
    let dot_color = catalog_accent_color(if spec.healthy { [48, 209, 88] } else { [255, 159, 10] }, theme.dark);
    let sync_btn = MacButton::new(spec.sync_label)
        .key(format!("{}-sync-{}", spec.key_prefix, spec.idx))
        .role(ButtonRole::Tinted)
        .size(ControlSize::Small)
        .on_press_tx(move |g: &mut Gallery, tx: &mut Tx| {
            on_sync(g);
            tx.wake_after(Duration::ZERO);
        })
        .build(theme);
    let del_btn = MacIconButton::new(&MacIcon::TRASH)
        .key(format!("{}-del-{}", spec.key_prefix, spec.idx))
        .role(ButtonRole::Borderless)
        .size(ControlSize::Small)
        .label(loc(locale, "删除账号", "刪除帳號", "Delete account"))
        .on_press_tx(move |g: &mut Gallery, tx: &mut Tx| {
            on_delete(g);
            tx.wake_after(Duration::ZERO);
        })
        .build(theme);

    MacFormRow::new(spec.title)
        .key(format!("{}-row-{}", spec.key_prefix, spec.idx))
        .subtitle(format!("{} · {}", spec.subtitle, spec.status_text))
        .leading(el().size(7.0, 7.0).radius(3.5).fill(dot_color).a11y_hidden())
        .trailing(row().gap(6.0).center_y().child(sync_btn).child(del_btn))
}

fn empty_accounts_custom_row(message: &str, theme: &MacTheme) -> El {
    row()
        .w_full()
        .px(FORM_HORIZONTAL_INSET_DIP)
        .py(10.0)
        .child(
            text(message.to_owned())
                .font(MacTypography::style(MacTextRole::Subheadline, false))
                .color(theme.palette().label_secondary)
                .wrap(),
        )
}

fn render_feedback_banner(s: &Gallery, theme: &MacTheme) -> Option<El> {
    let msg = s.island_studio.account_feedback.as_deref()?;
    let accent = theme.accent_color();
    let bg = if theme.reduce_transparency { theme.surface_fill() } else { accent.alpha(if theme.dark { 0.16 } else { 0.10 }) };
    Some(
        row()
            .key("island-account-feedback")
            .w_full()
            .px(10.0)
            .py(8.0)
            .gap(7.0)
            .radius(10.0)
            .continuous_corners()
            .fill(bg)
            .border(theme.hairline_dip(), accent.alpha(0.32))
            .center_y()
            .child(icon(&MacIcon::INFO_CIRCLE, 13.0).color(accent))
            .child(text(msg.to_owned()).font(TextStyle::new(11.5, 520.0)).color(theme.palette().label_primary).wrap()),
    )
}

fn render_mail_accounts_section(s: &Gallery, theme: &MacTheme) -> El {
    let locale = s.locale;
    let mut form = MacGroupedForm::new()
        .key("island-mail-accounts-card")
        .header(loc(locale, "已接入邮箱", "已接入信箱", "Connected Mailboxes"));
    if s.island_studio.mail_accounts.is_empty() {
        form = form.custom_row(empty_accounts_custom_row(
            loc(locale, "尚未接入邮箱账号，请在下方选择服务商并填写授权码。", "尚未接入信箱帳號，請在下方選擇服務商並填寫授權碼。", "No mail accounts connected yet. Choose a provider below to connect."),
            theme,
        ));
    } else {
        for (idx, acct) in s.island_studio.mail_accounts.iter().enumerate() {
            let id_del = acct.account_id.clone();
            let title = if acct.label.trim().is_empty() { acct.provider.display_name().to_owned() } else { acct.label.clone() };
            form = form.row(account_summary_form_row(
                AccountRowSpec {
                    key_prefix: "island-mail-acct",
                    idx,
                    title: &title,
                    subtitle: &acct.email,
                    status_text: &acct.status_text,
                    healthy: acct.healthy,
                    sync_label: loc(locale, "同步", "同步", "Sync"),
                },
                locale,
                theme,
                |g| g.island_studio.emit_action(GalleryIslandAction::SyncMailNow),
                move |g| g.island_studio.emit_action(GalleryIslandAction::DeleteMailAccount(id_del.clone())),
            ));
        }
    }
    form.build(theme)
}

fn render_mail_connect_section(s: &Gallery, theme: &MacTheme) -> El {
    let draft = &s.island_studio.mail_draft;
    let locale = s.locale;
    let providers: [(&'static str, MailProviderKind); 8] = [
        ("QQ 邮箱", MailProviderKind::Qq),
        ("163", MailProviderKind::NetEase163),
        ("126", MailProviderKind::NetEase126),
        ("Gmail", MailProviderKind::Gmail),
        ("Outlook", MailProviderKind::Outlook),
        ("iCloud", MailProviderKind::ICloud),
        (loc(locale, "腾讯企业邮", "騰訊企業郵", "Exmail"), MailProviderKind::TencentExmail),
        (loc(locale, "自定义 IMAP", "自訂 IMAP", "Custom"), MailProviderKind::CustomImap),
    ];
    let mut form = MacGroupedForm::new()
        .key("island-mail-connect-card")
        .header(loc(locale, "快捷接入邮箱", "快速接入信箱", "Quick Connect Mailbox"))
        .custom_row(mac_preset_grid_row(
            PresetGridSpec {
                key_prefix: "island-mail-provider",
                title: loc(locale, "邮箱服务商预设", "信箱服務商預設", "Provider Preset"),
                options: &providers,
                current: draft.provider,
                per_row: 3,
            },
            theme,
            |g, p| g.island_studio.mail_draft.apply_provider_preset(p),
        ));

    if draft.provider.requires_oauth2() {
        form = form.custom_row(
            row().w_full().px(FORM_HORIZONTAL_INSET_DIP).py(8.0).child(config_info_card(
                "island-mail-outlook-oauth-tip",
                &MacIcon::EXCLAMATION_TRIANGLE,
                catalog_accent_color([245, 158, 11], theme.dark),
                loc(locale, "Outlook / Microsoft 365 接入说明", "Outlook / Microsoft 365 接入說明", "Outlook / Microsoft 365 Note"),
                loc(locale, "微软个人与组织账号已停用基础密码登录；请在 Microsoft 账号安全中心开启应用密码或使用 OAuth2 令牌接入。", "微軟個人與組織帳號已停用基本密碼登入；請於 Microsoft 帳號安全中心啟用應用程式密碼或使用 OAuth2 權杖。", "Microsoft accounts require OAuth2 or an App Password instead of a regular sign-in password."),
                theme,
            )),
        );
    }

    form.row(mac_text_field_row(
        TextFieldRowSpec { key: "island-mail-input-email", label: loc(locale, "邮箱地址", "信箱地址", "Email"), subtitle: None, edit: &draft.email, placeholder: "name@example.com", width: FIELD_WIDTH_DIP },
        theme,
        |g| &mut g.island_studio.mail_draft.email,
    ))
        .row(mac_secure_field_row(
            SecureFieldRowSpec {
                key: "island-mail-input-password",
                label: loc(locale, "授权码 / 密码", "授權碼 / 密碼", "App Password"),
                edit: &draft.password,
                placeholder: loc(locale, "输入 IMAP 授权码", "輸入 IMAP 授權碼", "IMAP app password"),
                revealed: draft.password_revealed,
            },
            theme,
            |g| &mut g.island_studio.mail_draft.password,
            |g| g.island_studio.mail_draft.toggle_password_revealed(),
        ))
        .row(mac_text_field_row(
            TextFieldRowSpec { key: "island-mail-input-host", label: loc(locale, "IMAP 服务器", "IMAP 伺服器", "IMAP Host"), subtitle: None, edit: &draft.imap_host, placeholder: "imap.example.com", width: FIELD_WIDTH_DIP },
            theme,
            |g| &mut g.island_studio.mail_draft.imap_host,
        ))
        .row(mac_text_field_row(
            TextFieldRowSpec { key: "island-mail-input-port", label: loc(locale, "IMAP 端口", "IMAP 連接埠", "IMAP Port"), subtitle: None, edit: &draft.imap_port, placeholder: "993", width: PORT_FIELD_WIDTH_DIP },
            theme,
            |g| &mut g.island_studio.mail_draft.imap_port,
        ))
        .row(mac_switch_row(
            "island-mail-proxy-switch",
            loc(locale, "使用 Windows 系统代理", "使用 Windows 系統代理", "Use System Proxy"),
            Some(loc(locale, "访问 Gmail / Outlook 时建议开启", "存取 Gmail / Outlook 時建議開啟", "Recommended for Gmail / Outlook")),
            draft.use_windows_proxy,
            theme,
            |g| g.island_studio.mail_draft.use_windows_proxy = !g.island_studio.mail_draft.use_windows_proxy,
        ))
        .custom_row(mac_submit_row("island-mail-submit-btn", loc(locale, "接入并同步", "接入並同步", "Connect & Sync"), theme, move |g| {
            g.island_studio.submit_mail_draft(locale);
        }))
        .build(theme)
}

fn render_mail_policy_section(s: &Gallery, theme: &MacTheme) -> El {
    let cfg = &s.island_studio.settings;
    let locale = s.locale;
    let hide_opts: [(&'static str, u32); 3] = [
        (loc(locale, "30秒", "30秒", "30s"), 30),
        (loc(locale, "60秒", "60秒", "60s"), 60),
        (loc(locale, "5分", "5分", "5m"), 300),
    ];
    MacGroupedForm::new()
        .key("island-mail-otp-policy-card")
        .header(loc(locale, "快捷验证码与同步策略", "快速驗證碼與同步原則", "Quick OTP & Sync Policies"))
        .row(mac_switch_row(
            "island-mail-otp-enabled",
            loc(locale, "启用快捷验证码", "啟用快速驗證碼", "Enable Quick OTP Card"),
            Some(loc(locale, "在邮箱岛左侧自动提取并高亮展示最新验证码", "在信箱島左側自動擷取並高亮展示最新驗證碼", "Extract & highlight latest OTP codes on the left side")),
            cfg.mail_otp_enabled,
            theme,
            |g| { g.island_studio.settings.mail_otp_enabled = !g.island_studio.settings.mail_otp_enabled; g.island_studio.emit_update(); },
        ))
        .row(mac_switch_row(
            "island-mail-otp-only-notify",
            loc(locale, "仅提醒验证码邮件", "僅提醒驗證碼郵件", "Notify Only for OTP Emails"),
            None,
            cfg.mail_otp_only_notify,
            theme,
            |g| { g.island_studio.settings.mail_otp_only_notify = !g.island_studio.settings.mail_otp_only_notify; g.island_studio.emit_update(); },
        ))
        .row(mac_segmented_row(
            SegmentedRowSpec {
                key: "island-mail-otp-hide",
                title: loc(locale, "验证码自动隐藏", "驗證碼自動隱藏", "OTP Auto-Hide"),
                subtitle: None,
                options: &hide_opts,
                current: cfg.mail_otp_auto_hide_secs,
            },
            theme,
            |g, secs| { g.island_studio.settings.mail_otp_auto_hide_secs = secs; g.island_studio.emit_update(); },
        ))
        .row(mac_switch_row(
            "island-mail-sync-server",
            loc(locale, "操作同步回邮箱服务器", "操作同步回信箱伺服器", "Sync Actions Back to Server"),
            None,
            cfg.mail_sync_to_server,
            theme,
            |g| { g.island_studio.settings.mail_sync_to_server = !g.island_studio.settings.mail_sync_to_server; g.island_studio.emit_update(); },
        ))
        .build(theme)
}

/// Renders all left-pane sections for the **Mail & OTP** (`__mail__`) island.
pub(super) fn render_mail_config_sections(s: &Gallery, theme: &MacTheme) -> Vec<El> {
    let mut sections = Vec::new();
    if let Some(banner) = render_feedback_banner(s, theme) {
        sections.push(banner);
    }
    sections.push(render_mail_accounts_section(s, theme));
    sections.push(render_mail_connect_section(s, theme));
    sections.push(render_mail_policy_section(s, theme));
    sections
}

fn render_calendar_accounts_section(s: &Gallery, theme: &MacTheme) -> El {
    let locale = s.locale;
    let mut form = MacGroupedForm::new()
        .key("island-cal-accounts-card")
        .header(loc(locale, "已接入日历源", "已接入行事曆來源", "Connected Calendars"));
    if s.island_studio.calendar_accounts.is_empty() {
        form = form.custom_row(empty_accounts_custom_row(
            loc(locale, "尚未接入远程日历源，当前展示本地日程与邮件邀请。", "尚未接入遠端行事曆來源，目前展示本機行程與郵件邀請。", "No remote calendar accounts yet. Local events and mail invites remain active."),
            theme,
        ));
    } else {
        for (idx, acct) in s.island_studio.calendar_accounts.iter().enumerate() {
            let id_del = acct.account_id.clone();
            let title = if acct.label.trim().is_empty() { calendar_provider_name(acct.provider, locale).to_owned() } else { acct.label.clone() };
            form = form.row(account_summary_form_row(
                AccountRowSpec {
                    key_prefix: "island-cal-acct",
                    idx,
                    title: &title,
                    subtitle: &acct.username,
                    status_text: &acct.status_text,
                    healthy: acct.healthy,
                    sync_label: loc(locale, "同步", "同步", "Sync"),
                },
                locale,
                theme,
                |g| g.island_studio.emit_action(GalleryIslandAction::SyncCalendarNow),
                move |g| g.island_studio.emit_action(GalleryIslandAction::DeleteCalendarAccount(id_del.clone())),
            ));
        }
    }
    form.build(theme)
}

fn render_calendar_connect_section(s: &Gallery, theme: &MacTheme) -> El {
    let draft = &s.island_studio.calendar_draft;
    let locale = s.locale;
    let providers: [(&'static str, CalendarProviderKind); 5] = [
        (loc(locale, "飞书 CalDAV", "飛書 CalDAV", "Feishu"), CalendarProviderKind::Feishu),
        (loc(locale, "企微 Exchange", "企微 Exchange", "WeCom"), CalendarProviderKind::WeCom),
        (loc(locale, "钉钉 CalDAV", "釘釘 CalDAV", "DingTalk"), CalendarProviderKind::DingTalk),
        ("iCloud", CalendarProviderKind::ICloud),
        (loc(locale, "自定义 CalDAV", "自訂 CalDAV", "Custom"), CalendarProviderKind::CalDav),
    ];
    MacGroupedForm::new()
        .key("island-cal-connect-card")
        .header(loc(locale, "快捷接入日历源", "快速接入行事曆來源", "Quick Connect Calendar"))
        .custom_row(mac_preset_grid_row(
            PresetGridSpec {
                key_prefix: "island-cal-provider",
                title: loc(locale, "日历服务商预设", "行事曆服務商預設", "Calendar Provider"),
                options: &providers,
                current: draft.provider,
                per_row: 3,
            },
            theme,
            |g, p| g.island_studio.calendar_draft.apply_provider_preset(p),
        ))
        .row(mac_text_field_row(
            TextFieldRowSpec { key: "island-cal-input-label", label: loc(locale, "显示名称", "顯示名稱", "Display Name"), subtitle: Some(loc(locale, "可选", "選填", "Optional")), edit: &draft.label, placeholder: loc(locale, "例如：工作日历", "例如：工作行事曆", "e.g. Work Calendar"), width: FIELD_WIDTH_DIP },
            theme,
            |g| &mut g.island_studio.calendar_draft.label,
        ))
        .row(mac_text_field_row(
            TextFieldRowSpec { key: "island-cal-input-endpoint", label: loc(locale, "服务端点 URL", "服務端點 URL", "Endpoint URL"), subtitle: None, edit: &draft.endpoint_url, placeholder: "https://caldav.example.com/", width: FIELD_WIDTH_DIP },
            theme,
            |g| &mut g.island_studio.calendar_draft.endpoint_url,
        ))
        .row(mac_text_field_row(
            TextFieldRowSpec { key: "island-cal-input-username", label: loc(locale, "账号 / 邮箱", "帳號 / 信箱", "Username"), subtitle: None, edit: &draft.username, placeholder: "user@company.com", width: FIELD_WIDTH_DIP },
            theme,
            |g| &mut g.island_studio.calendar_draft.username,
        ))
        .row(mac_secure_field_row(
            SecureFieldRowSpec {
                key: "island-cal-input-password",
                label: loc(locale, "密码 / 令牌", "密碼 / 權杖", "Password / Token"),
                edit: &draft.password,
                placeholder: loc(locale, "CalDAV 或 Exchange 令牌", "CalDAV 或 Exchange 權杖", "CalDAV or Exchange token"),
                revealed: draft.password_revealed,
            },
            theme,
            |g| &mut g.island_studio.calendar_draft.password,
            |g| g.island_studio.calendar_draft.toggle_password_revealed(),
        ))
        .custom_row(mac_submit_row("island-cal-submit-btn", loc(locale, "接入并同步", "接入並同步", "Connect & Sync"), theme, move |g| {
            g.island_studio.submit_calendar_draft(locale);
        }))
        .build(theme)
}

/// Renders all left-pane sections for the **Calendar** (`__calendar__`) island.
pub(super) fn render_calendar_config_sections(s: &Gallery, theme: &MacTheme) -> Vec<El> {
    let cfg = &s.island_studio.settings;
    let locale = s.locale;
    let mut sections = Vec::new();
    if let Some(banner) = render_feedback_banner(s, theme) {
        sections.push(banner);
    }
    sections.push(render_calendar_accounts_section(s, theme));
    sections.push(render_calendar_connect_section(s, theme));
    let remind_opts: [(&'static str, u32); 3] = [
        (loc(locale, "5分", "5分", "5m"), 5),
        (loc(locale, "15分", "15分", "15m"), 15),
        (loc(locale, "30分", "30分", "30m"), 30),
    ];
    sections.push(
        MacGroupedForm::new()
            .key("island-cal-policy-card")
            .header(loc(locale, "提醒与常驻栏显示", "提醒與常駐列顯示", "Reminders & Resident Bar"))
            .row(mac_segmented_row(
                SegmentedRowSpec {
                    key: "island-cal-remind",
                    title: loc(locale, "会议提前提醒", "會議提前提醒", "Meeting Reminder"),
                    subtitle: None,
                    options: &remind_opts,
                    current: cfg.daily_remind_before_mins,
                },
                theme,
                |g, mins| { g.island_studio.settings.daily_remind_before_mins = mins; g.island_studio.emit_update(); },
            ))
            .row(mac_switch_row(
                "island-cal-resident-lunar",
                loc(locale, "常驻栏显示农历", "常駐列顯示農曆", "Show Lunar Date on Resident Bar"),
                None,
                cfg.show_resident_lunar,
                theme,
                |g| { g.island_studio.settings.show_resident_lunar = !g.island_studio.settings.show_resident_lunar; g.island_studio.emit_update(); },
            ))
            .build(theme),
    );
    sections
}

fn render_ai_accounts_section(s: &Gallery, theme: &MacTheme) -> El {
    let locale = s.locale;
    let mut form = MacGroupedForm::new()
        .key("island-ai-accounts-card")
        .header(loc(locale, "已接入 AI 账号", "已接入 AI 帳號", "Connected AI Accounts"))
        .row(mac_switch_row(
            "island-ai-resident-switch",
            loc(locale, "常驻栏显示 AI 额度槽", "常駐列顯示 AI 額度槽", "Show AI Quota on Resident Bar"),
            None,
            s.island_studio.settings.show_resident_ai,
            theme,
            |g| { g.island_studio.settings.show_resident_ai = !g.island_studio.settings.show_resident_ai; g.island_studio.emit_update(); },
        ));
    if s.island_studio.ai_accounts.is_empty() {
        form = form.custom_row(empty_accounts_custom_row(
            loc(locale, "已自动探测本地 Claude / Codex / Antigravity 缓存；也可在下方手动接入 API Key 或中转站。", "已自動偵測本機 Claude / Codex / Antigravity 快取；也可在下方手動接入 API Key 或中轉站。", "Local Claude/Codex/Antigravity caches are auto-detected; add manual API keys or relays below."),
            theme,
        ));
    } else {
        for (idx, acct) in s.island_studio.ai_accounts.iter().enumerate() {
            let id_del = acct.account_id.clone();
            let title = if acct.label.trim().is_empty() { acct.provider.display_name().to_owned() } else { acct.label.clone() };
            let sub = if acct.auto_discovered { loc(locale, "本地自动发现", "本機自動發現", "Auto-discovered") } else { acct.provider.display_name() };
            form = form.row(account_summary_form_row(
                AccountRowSpec {
                    key_prefix: "island-ai-acct",
                    idx,
                    title: &title,
                    subtitle: sub,
                    status_text: &acct.status_text,
                    healthy: acct.healthy,
                    sync_label: loc(locale, "刷新", "重新整理", "Refresh"),
                },
                locale,
                theme,
                |g| g.island_studio.emit_action(GalleryIslandAction::SyncAiNow),
                move |g| g.island_studio.emit_action(GalleryIslandAction::DeleteAiAccount(id_del.clone())),
            ));
        }
    }
    form.build(theme)
}

fn render_ai_connect_section(s: &Gallery, theme: &MacTheme) -> El {
    let draft = &s.island_studio.ai_draft;
    let locale = s.locale;
    let providers: [(&'static str, AiProviderKind); 9] = [
        ("Claude", AiProviderKind::Claude),
        ("Codex", AiProviderKind::Codex),
        ("Gemini", AiProviderKind::Gemini),
        ("DeepSeek", AiProviderKind::DeepSeek),
        ("Kimi", AiProviderKind::Kimi),
        ("GLM", AiProviderKind::GlmCodingPlan),
        ("MiniMax", AiProviderKind::MiniMaxCodingPlan),
        ("Antigravity", AiProviderKind::Antigravity),
        (loc(locale, "自定义中转站", "自訂中轉站", "Custom Relay"), AiProviderKind::RelayCustom),
    ];
    MacGroupedForm::new()
        .key("island-ai-connect-card")
        .header(loc(locale, "快捷接入 AI 账号", "快速接入 AI 帳號", "Quick Connect AI Account"))
        .custom_row(mac_preset_grid_row(
            PresetGridSpec {
                key_prefix: "island-ai-provider",
                title: loc(locale, "AI 服务商", "AI 服務商", "AI Provider"),
                options: &providers,
                current: draft.provider,
                per_row: 3,
            },
            theme,
            |g, p| g.island_studio.ai_draft.apply_provider_preset(p),
        ))
        .row(mac_text_field_row(
            TextFieldRowSpec { key: "island-ai-input-label", label: loc(locale, "账号备注名", "帳號備註名", "Account Label"), subtitle: None, edit: &draft.label, placeholder: loc(locale, "例如：Claude Max 主号", "例如：Claude Max 主帳號", "e.g. Claude Max"), width: FIELD_WIDTH_DIP },
            theme,
            |g| &mut g.island_studio.ai_draft.label,
        ))
        .row(mac_text_field_row(
            TextFieldRowSpec { key: "island-ai-input-endpoint", label: loc(locale, "端点 URL", "端點 URL", "Endpoint URL"), subtitle: Some(loc(locale, "中转站 / 自托管可选", "中轉站 / 自託管選填", "Optional relay")), edit: &draft.endpoint_url, placeholder: "https://relay.example.com/v1/usage", width: FIELD_WIDTH_DIP },
            theme,
            |g| &mut g.island_studio.ai_draft.endpoint_url,
        ))
        .row(mac_secure_field_row(
            SecureFieldRowSpec {
                key: "island-ai-input-key",
                label: loc(locale, "API Key / 令牌", "API Key / 權杖", "API Key / Token"),
                edit: &draft.api_key,
                placeholder: "sk-...",
                revealed: draft.api_key_revealed,
            },
            theme,
            |g| &mut g.island_studio.ai_draft.api_key,
            |g| g.island_studio.ai_draft.toggle_api_key_revealed(),
        ))
        .row(mac_switch_row(
            "island-ai-pin-switch",
            loc(locale, "置顶到常驻胶囊栏", "釘選至常駐膠囊列", "Pin to Resident Bar"),
            None,
            draft.pin_on_resident_bar,
            theme,
            |g| g.island_studio.ai_draft.pin_on_resident_bar = !g.island_studio.ai_draft.pin_on_resident_bar,
        ))
        .custom_row(mac_submit_row("island-ai-submit-btn", loc(locale, "接入并刷新", "接入並重新整理", "Connect & Refresh"), theme, move |g| {
            g.island_studio.submit_ai_draft(locale);
        }))
        .build(theme)
}

/// Renders all left-pane sections for the **AI Quota** (`__ai_quota__`) island.
pub(super) fn render_ai_quota_config_sections(s: &Gallery, theme: &MacTheme) -> Vec<El> {
    let mut sections = Vec::new();
    if let Some(banner) = render_feedback_banner(s, theme) {
        sections.push(banner);
    }
    sections.push(render_ai_accounts_section(s, theme));
    sections.push(render_ai_connect_section(s, theme));
    sections
}
