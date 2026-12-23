//! Shared configuration form primitives and account onboarding forms (Mail, Calendar, AI Quota)
//! for the 14-island NanoIsland workbench inside `gallery_window`.
#![forbid(unsafe_code)]

use macos_kit::{MacTheme, icons::MacIcon};
use rune::{Color, El, Icon, TextEdit, TextStyle, col, el, icon, row, text};
use shell_island_core::{AiProviderKind, CalendarProviderKind, MailProviderKind};

use crate::{
    UiLocale,
    colors::{fg_primary, fg_secondary, island_rgb_color},
};

use super::{
    gallery_island::{GalleryIslandAction, calendar_provider_name},
    gallery_window::Gallery,
};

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

pub(super) fn config_section_card(
    key: &'static str,
    title: &str,
    dark: bool,
    children: Vec<El>,
) -> El {
    let fg = fg_primary(dark);
    let sub = fg_secondary(dark);
    let mut card = col()
        .key(key)
        .w_full()
        .padding(12.0)
        .gap(9.0)
        .radius(13.0)
        .continuous_corners()
        .fill(fg.alpha(if dark { 0.055 } else { 0.045 }))
        .child(text(title.to_owned()).font(TextStyle::new(11.5, 640.0)).color(sub));
    for child in children {
        card = card.child(child);
    }
    card
}

pub(super) fn config_switch_row(
    key: String,
    title: &str,
    subtitle: Option<&str>,
    checked: bool,
    dark: bool,
    accent: Color,
    on_toggle: impl Fn(&mut Gallery) + 'static,
) -> El {
    let fg = fg_primary(dark);
    let sub = fg_secondary(dark);
    let mut label_col = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(text(title.to_owned()).font(TextStyle::new(12.0, 560.0)).color(fg).truncate());
    if let Some(hint) = subtitle {
        label_col = label_col.child(
            text(hint.to_owned())
                .font(TextStyle::new(10.5, 450.0))
                .color(sub)
                .truncate(),
        );
    }
    let pill_w = 34.0_f32;
    let pill_h = 20.0_f32;
    let knob_x = if checked { pill_w - 17.5 } else { 2.5 };
    let switch = el()
        .key(key)
        .size(pill_w, pill_h)
        .radius(pill_h * 0.5)
        .role("switch")
        .label(title.to_owned())
        .fill(if checked { accent } else { fg.alpha(if dark { 0.20 } else { 0.16 }) })
        .hover(if checked { accent.alpha(0.86) } else { fg.alpha(0.24) })
        .hit()
        .on_press(on_toggle)
        .child(
            el().absolute(knob_x, 2.5)
                .size(15.0, 15.0)
                .radius(7.5)
                .fill(Color::WHITE)
                .inert(),
        );

    row()
        .w_full()
        .center_y()
        .gap(10.0)
        .child(label_col)
        .child(switch)
}

pub(super) struct ChoiceChipsSpec<'a, T> {
    pub(super) key_prefix: &'static str,
    pub(super) title: &'a str,
    pub(super) options: &'a [(&'static str, T)],
    pub(super) current: T,
    pub(super) per_row: usize,
}

pub(super) fn config_choice_chips<T: Copy + PartialEq + 'static>(
    spec: ChoiceChipsSpec<'_, T>,
    dark: bool,
    accent: Color,
    on_select: impl Fn(&mut Gallery, T) + Copy + 'static,
) -> El {
    let ChoiceChipsSpec { key_prefix, title, options, current, per_row } = spec;
    let fg = fg_primary(dark);
    let mut wrap = col().w_full().gap(6.0).child(
        text(title.to_owned())
            .font(TextStyle::new(11.5, 560.0))
            .color(fg),
    );
    let chunk_size = per_row.max(1);
    for (row_idx, chunk) in options.chunks(chunk_size).enumerate() {
        let mut line = row().w_full().gap(6.0);
        for (col_idx, &(lbl, val)) in chunk.iter().enumerate() {
            let active = val == current;
            let idx = row_idx * chunk_size + col_idx;
            line = line.child(
                el().key(format!("{key_prefix}-{idx}"))
                    .h(25.0)
                    .px(9.0)
                    .radius(8.0)
                    .center()
                    .role("button")
                    .label(lbl)
                    .fill(if active {
                        accent
                    } else {
                        fg.alpha(if dark { 0.08 } else { 0.06 })
                    })
                    .hover(if active { accent.alpha(0.86) } else { fg.alpha(0.15) })
                    .hit()
                    .on_press(move |g: &mut Gallery| on_select(g, val))
                    .child(
                        text(lbl)
                            .font(TextStyle::new(10.5, if active { 620.0 } else { 520.0 }))
                            .color(if active { Color::WHITE } else { fg }),
                    ),
            );
        }
        wrap = wrap.child(line);
    }
    wrap
}

pub(super) fn config_info_card(
    key: &'static str,
    glyph: &'static Icon,
    accent: Color,
    title: &str,
    body: &str,
    dark: bool,
) -> El {
    let fg = fg_primary(dark);
    let sub = fg_secondary(dark);
    row()
        .key(key)
        .w_full()
        .padding(11.0)
        .gap(9.0)
        .radius(12.0)
        .fill(accent.alpha(if dark { 0.12 } else { 0.08 }))
        .border(0.75, accent.alpha(0.30))
        .child(icon(glyph, 15.0).color(accent))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(3.0)
                .child(text(title.to_owned()).font(TextStyle::new(11.5, 620.0)).color(fg))
                .child(text(body.to_owned()).font(TextStyle::new(10.5, 460.0)).color(sub)),
        )
}

fn config_text_input_row(
    key: &'static str,
    label: &str,
    edit: &TextEdit,
    placeholder: &str,
    dark: bool,
    lens: impl for<'a> Fn(&'a mut Gallery) -> &'a mut TextEdit + 'static,
) -> El {
    let fg = fg_primary(dark);
    let sub = fg_secondary(dark);
    col()
        .w_full()
        .gap(4.0)
        .child(text(label.to_owned()).font(TextStyle::new(10.5, 560.0)).color(sub))
        .child(
            row()
                .w_full()
                .h(29.0)
                .px(9.0)
                .center_y()
                .radius(8.0)
                .fill(fg.alpha(if dark { 0.08 } else { 0.06 }))
                .border(0.75, fg.alpha(if dark { 0.14 } else { 0.12 }))
                .child(
                    rune::text_input(edit, TextStyle::new(12.0, 460.0))
                        .key(key)
                        .single_line()
                        .grow(1.0)
                        .label(label.to_owned())
                        .color(fg)
                        .placeholder(placeholder.to_owned(), sub.alpha(0.75))
                        .on_edit(lens),
                ),
        )
}

struct SecretInputSpec<'a> {
    key: &'static str,
    toggle_key: &'static str,
    label: &'a str,
    edit: &'a TextEdit,
    placeholder: &'a str,
    revealed: bool,
}

fn config_secret_input_row(
    spec: SecretInputSpec<'_>,
    dark: bool,
    locale: UiLocale,
    lens: impl for<'a> Fn(&'a mut Gallery) -> &'a mut TextEdit + 'static,
    on_toggle_reveal: impl Fn(&mut Gallery) + 'static,
) -> El {
    let SecretInputSpec { key, toggle_key, label, edit, placeholder, revealed } = spec;
    let fg = fg_primary(dark);
    let sub = fg_secondary(dark);
    let eye_glyph = if revealed { &MacIcon::EYE_SLASH } else { &MacIcon::EYE };
    let eye_label = if revealed {
        loc(locale, "隐藏密码", "隱藏密碼", "Hide secret")
    } else {
        loc(locale, "显示密码", "顯示密碼", "Show secret")
    };
    col()
        .w_full()
        .gap(4.0)
        .child(text(label.to_owned()).font(TextStyle::new(10.5, 560.0)).color(sub))
        .child(
            row()
                .w_full()
                .h(29.0)
                .pl(9.0)
                .pr(4.0)
                .gap(4.0)
                .center_y()
                .radius(8.0)
                .fill(fg.alpha(if dark { 0.08 } else { 0.06 }))
                .border(0.75, fg.alpha(if dark { 0.14 } else { 0.12 }))
                .child(
                    rune::text_input(edit, TextStyle::new(12.0, 460.0))
                        .key(key)
                        .single_line()
                        .secure()
                        .revealed(revealed)
                        .grow(1.0)
                        .label(label.to_owned())
                        .color(fg)
                        .placeholder(placeholder.to_owned(), sub.alpha(0.75))
                        .on_edit(lens),
                )
                .child(
                    el().key(toggle_key)
                        .size(22.0, 22.0)
                        .radius(6.0)
                        .center()
                        .role("button")
                        .label(eye_label)
                        .hover(fg.alpha(0.12))
                        .hit()
                        .on_press(on_toggle_reveal)
                        .child(icon(eye_glyph, 12.0).color(sub)),
                ),
        )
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

fn account_summary_row(
    spec: AccountRowSpec<'_>,
    dark: bool,
    locale: UiLocale,
    accent: Color,
    on_sync: impl Fn(&mut Gallery) + 'static,
    on_delete: impl Fn(&mut Gallery) + 'static,
) -> El {
    let AccountRowSpec {
        key_prefix,
        idx,
        title,
        subtitle,
        status_text,
        healthy,
        sync_label,
    } = spec;
    let fg = fg_primary(dark);
    let sub = fg_secondary(dark);
    let dot_color = if healthy {
        catalog_accent_color([48, 209, 88], dark)
    } else {
        catalog_accent_color([255, 159, 10], dark)
    };
    let del_label = loc(locale, "删除账号", "刪除帳號", "Delete account");

    row()
        .key(format!("{key_prefix}-row-{idx}"))
        .w_full()
        .px(9.0)
        .py(7.0)
        .gap(8.0)
        .radius(9.0)
        .fill(fg.alpha(if dark { 0.06 } else { 0.045 }))
        .center_y()
        .child(el().size(7.0, 7.0).radius(3.5).fill(dot_color))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.5)
                .child(text(title.to_owned()).font(TextStyle::new(11.5, 600.0)).color(fg).truncate())
                .child(
                    text(format!("{subtitle} · {status_text}"))
                        .font(TextStyle::new(10.0, 460.0))
                        .color(sub)
                        .truncate(),
                ),
        )
        .child(
            el().key(format!("{key_prefix}-sync-{idx}"))
                .h(22.0)
                .px(8.0)
                .radius(7.0)
                .center()
                .role("button")
                .label(sync_label)
                .fill(accent.alpha(0.16))
                .hover(accent.alpha(0.28))
                .hit()
                .on_press(on_sync)
                .child(text(sync_label).font(TextStyle::new(10.0, 600.0)).color(accent)),
        )
        .child(
            el().key(format!("{key_prefix}-del-{idx}"))
                .size(22.0, 22.0)
                .radius(7.0)
                .center()
                .role("button")
                .label(del_label)
                .hover(fg.alpha(0.14))
                .hit()
                .on_press(on_delete)
                .child(icon(&MacIcon::TRASH, 11.0).color(sub)),
        )
}

fn submit_primary_button(
    key: &'static str,
    label: &'static str,
    accent: Color,
    on_press: impl Fn(&mut Gallery) + 'static,
) -> El {
    el().key(key)
        .w_full()
        .h(30.0)
        .radius(9.0)
        .center()
        .role("button")
        .label(label)
        .fill(accent)
        .hover(accent.alpha(0.86))
        .hit()
        .on_press(on_press)
        .child(text(label).font(TextStyle::new(11.5, 640.0)).color(Color::WHITE))
}

fn render_feedback_banner(s: &Gallery, accent: Color) -> Option<El> {
    let msg = s.island_studio.account_feedback.as_deref()?;
    let fg = fg_primary(s.dark);
    Some(
        row()
            .key("island-account-feedback")
            .w_full()
            .px(10.0)
            .py(7.0)
            .gap(6.0)
            .radius(9.0)
            .fill(accent.alpha(if s.dark { 0.16 } else { 0.10 }))
            .center_y()
            .child(icon(&MacIcon::INFO_CIRCLE, 12.5).color(accent))
            .child(text(msg.to_owned()).font(TextStyle::new(10.5, 540.0)).color(fg)),
    )
}

fn render_mail_accounts_section(s: &Gallery, accent: Color) -> El {
    let studio = &s.island_studio;
    let locale = s.locale;
    let mut acct_children = Vec::new();
    if studio.mail_accounts.is_empty() {
        acct_children.push(
            text(loc(
                locale,
                "尚未接入邮箱账号，请在下方选择厂商并填写授权码。",
                "尚未接入信箱帳號，請在下方選擇廠商並填寫授權碼。",
                "No mail accounts connected yet. Choose a provider below to connect.",
            ))
            .font(TextStyle::new(11.0, 460.0))
            .color(fg_secondary(s.dark)),
        );
    } else {
        for (idx, acct) in studio.mail_accounts.iter().enumerate() {
            let id_del = acct.account_id.clone();
            let title = if acct.label.trim().is_empty() {
                acct.provider.display_name().to_owned()
            } else {
                acct.label.clone()
            };
            acct_children.push(account_summary_row(
                AccountRowSpec {
                    key_prefix: "island-mail-acct",
                    idx,
                    title: &title,
                    subtitle: &acct.email,
                    status_text: &acct.status_text,
                    healthy: acct.healthy,
                    sync_label: loc(locale, "同步", "同步", "Sync"),
                },
                s.dark,
                locale,
                accent,
                |g| g.island_studio.emit_action(GalleryIslandAction::SyncMailNow),
                move |g| g.island_studio.emit_action(GalleryIslandAction::DeleteMailAccount(id_del.clone())),
            ));
        }
    }
    config_section_card("island-mail-accounts-card", loc(locale, "已接入邮箱", "已接入信箱", "Connected Mailboxes"), s.dark, acct_children)
}

fn render_mail_connect_section(s: &Gallery, accent: Color) -> El {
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
    let mut form_children = vec![config_choice_chips(
        ChoiceChipsSpec {
            key_prefix: "island-mail-provider",
            title: loc(locale, "邮箱服务商预设", "信箱服務商預設", "Provider Preset"),
            options: &providers,
            current: draft.provider,
            per_row: 4,
        },
        s.dark,
        accent,
        |g, p| g.island_studio.mail_draft.apply_provider_preset(p),
    )];

    if draft.provider.requires_oauth2() {
        form_children.push(config_info_card(
            "island-mail-outlook-oauth-tip",
            &MacIcon::EXCLAMATION_TRIANGLE,
            catalog_accent_color([245, 158, 11], s.dark),
            loc(locale, "Outlook / Microsoft 365 接入说明", "Outlook / Microsoft 365 接入說明", "Outlook / Microsoft 365 Note"),
            loc(
                locale,
                "微软个人与组织账号已停用基础密码登录；请在 Microsoft 账号安全中心开启应用密码或使用 OAuth2 令牌接入。",
                "微軟個人與組織帳號已停用基本密碼登入；請於 Microsoft 帳號安全中心啟用應用程式密碼或使用 OAuth2 權杖。",
                "Microsoft accounts require OAuth2 or an App Password instead of a regular sign-in password.",
            ),
            s.dark,
        ));
    }

    form_children.push(config_text_input_row("island-mail-input-email", loc(locale, "邮箱地址", "信箱地址", "Email Address"), &draft.email, "name@example.com", s.dark, |g| &mut g.island_studio.mail_draft.email));
    form_children.push(config_secret_input_row(
        SecretInputSpec {
            key: "island-mail-input-password",
            toggle_key: "island-mail-toggle-password",
            label: loc(locale, "授权码 / 应用密码", "授權碼 / 應用程式密碼", "App Password / Auth Code"),
            edit: &draft.password,
            placeholder: loc(locale, "输入 IMAP 授权码或密码", "輸入 IMAP 授權碼或密碼", "Enter IMAP app password"),
            revealed: draft.password_revealed,
        },
        s.dark,
        locale,
        |g| &mut g.island_studio.mail_draft.password,
        |g| g.island_studio.mail_draft.password_revealed = !g.island_studio.mail_draft.password_revealed,
    ));
    form_children.push(
        row().w_full().gap(8.0)
            .child(col().grow(2.0).min_w(0.0).child(config_text_input_row("island-mail-input-host", loc(locale, "IMAP 服务器", "IMAP 伺服器", "IMAP Host"), &draft.imap_host, "imap.example.com", s.dark, |g| &mut g.island_studio.mail_draft.imap_host)))
            .child(col().w(76.0).child(config_text_input_row("island-mail-input-port", loc(locale, "端口", "連接埠", "Port"), &draft.imap_port, "993", s.dark, |g| &mut g.island_studio.mail_draft.imap_port))),
    );
    form_children.push(config_switch_row(
        "island-mail-proxy-switch".into(),
        loc(locale, "使用 Windows 系统代理", "使用 Windows 系統代理", "Use Windows System Proxy"),
        Some(loc(locale, "访问 Gmail / Outlook 时建议开启", "存取 Gmail / Outlook 時建議開啟", "Recommended for Gmail / Outlook")),
        draft.use_windows_proxy,
        s.dark,
        accent,
        |g| g.island_studio.mail_draft.use_windows_proxy = !g.island_studio.mail_draft.use_windows_proxy,
    ));
    form_children.push(submit_primary_button("island-mail-submit-btn", loc(locale, "接入并同步", "接入並同步", "Connect & Sync"), accent, move |g| {
        g.island_studio.submit_mail_draft(locale);
    }));
    config_section_card("island-mail-connect-card", loc(locale, "快捷接入邮箱", "快速接入信箱", "Quick Connect Mailbox"), s.dark, form_children)
}

fn render_mail_policy_section(s: &Gallery, accent: Color) -> El {
    let cfg = &s.island_studio.settings;
    let locale = s.locale;
    let hide_opts: [(&'static str, u32); 3] = [
        (loc(locale, "30 秒", "30 秒", "30s"), 30),
        (loc(locale, "60 秒", "60 秒", "60s"), 60),
        (loc(locale, "300 秒", "300 秒", "300s"), 300),
    ];
    config_section_card(
        "island-mail-otp-policy-card",
        loc(locale, "快捷验证码与同步策略", "快速驗證碼與同步原則", "Quick OTP & Sync Policies"),
        s.dark,
        vec![
            config_switch_row(
                "island-mail-otp-enabled".into(),
                loc(locale, "启用快捷验证码", "啟用快速驗證碼", "Enable Quick OTP Card"),
                Some(loc(locale, "在邮箱岛左侧自动提取并高亮展示最新验证码", "在信箱島左側自動擷取並高亮展示最新驗證碼", "Extract & highlight latest OTP codes on the left side")),
                cfg.mail_otp_enabled,
                s.dark,
                accent,
                |g| { g.island_studio.settings.mail_otp_enabled = !g.island_studio.settings.mail_otp_enabled; g.island_studio.emit_update(); },
            ),
            config_switch_row(
                "island-mail-otp-only-notify".into(),
                loc(locale, "仅提醒验证码邮件", "僅提醒驗證碼郵件", "Notify Only for OTP Emails"),
                None,
                cfg.mail_otp_only_notify,
                s.dark,
                accent,
                |g| { g.island_studio.settings.mail_otp_only_notify = !g.island_studio.settings.mail_otp_only_notify; g.island_studio.emit_update(); },
            ),
            config_choice_chips(
                ChoiceChipsSpec { key_prefix: "island-mail-otp-hide", title: loc(locale, "验证码自动隐藏时长", "驗證碼自動隱藏時長", "OTP Auto-Hide Delay"), options: &hide_opts, current: cfg.mail_otp_auto_hide_secs, per_row: 3 },
                s.dark,
                accent,
                |g, secs| { g.island_studio.settings.mail_otp_auto_hide_secs = secs; g.island_studio.emit_update(); },
            ),
            config_switch_row(
                "island-mail-sync-server".into(),
                loc(locale, "操作同步回邮箱服务器", "操作同步回信箱伺服器", "Sync Actions Back to Server"),
                None,
                cfg.mail_sync_to_server,
                s.dark,
                accent,
                |g| { g.island_studio.settings.mail_sync_to_server = !g.island_studio.settings.mail_sync_to_server; g.island_studio.emit_update(); },
            ),
        ],
    )
}

/// Renders all left-pane sections for the **Mail & OTP** (`__mail__`) island.
pub(super) fn render_mail_config_sections(s: &Gallery, theme: &MacTheme) -> Vec<El> {
    let accent = theme.accent_color();
    let mut sections = Vec::new();
    if let Some(banner) = render_feedback_banner(s, accent) {
        sections.push(banner);
    }
    sections.push(render_mail_accounts_section(s, accent));
    sections.push(render_mail_connect_section(s, accent));
    sections.push(render_mail_policy_section(s, accent));
    sections
}

fn render_calendar_accounts_section(s: &Gallery, accent: Color) -> El {
    let studio = &s.island_studio;
    let locale = s.locale;
    let mut acct_children = Vec::new();
    if studio.calendar_accounts.is_empty() {
        acct_children.push(
            text(loc(locale, "尚未接入远程日历源，当前展示本地日程与邮件邀请。", "尚未接入遠端行事曆來源，目前展示本機行程與郵件邀請。", "No remote calendar accounts yet. Local events and mail invites remain active."))
                .font(TextStyle::new(11.0, 460.0))
                .color(fg_secondary(s.dark)),
        );
    } else {
        for (idx, acct) in studio.calendar_accounts.iter().enumerate() {
            let id_del = acct.account_id.clone();
            let title = if acct.label.trim().is_empty() { calendar_provider_name(acct.provider, locale).to_owned() } else { acct.label.clone() };
            acct_children.push(account_summary_row(
                AccountRowSpec { key_prefix: "island-cal-acct", idx, title: &title, subtitle: &acct.username, status_text: &acct.status_text, healthy: acct.healthy, sync_label: loc(locale, "同步", "同步", "Sync") },
                s.dark,
                locale,
                accent,
                |g| g.island_studio.emit_action(GalleryIslandAction::SyncCalendarNow),
                move |g| g.island_studio.emit_action(GalleryIslandAction::DeleteCalendarAccount(id_del.clone())),
            ));
        }
    }
    config_section_card("island-cal-accounts-card", loc(locale, "已接入日历源", "已接入行事曆來源", "Connected Calendars"), s.dark, acct_children)
}

fn render_calendar_connect_section(s: &Gallery, accent: Color) -> El {
    let draft = &s.island_studio.calendar_draft;
    let locale = s.locale;
    let providers: [(&'static str, CalendarProviderKind); 5] = [
        (loc(locale, "飞书 CalDAV", "飛書 CalDAV", "Feishu"), CalendarProviderKind::Feishu),
        (loc(locale, "企微 Exchange", "企微 Exchange", "WeCom"), CalendarProviderKind::WeCom),
        (loc(locale, "钉钉 CalDAV", "釘釘 CalDAV", "DingTalk"), CalendarProviderKind::DingTalk),
        ("iCloud", CalendarProviderKind::ICloud),
        (loc(locale, "自定义 CalDAV", "自訂 CalDAV", "Custom"), CalendarProviderKind::CalDav),
    ];
    config_section_card(
        "island-cal-connect-card",
        loc(locale, "快捷接入日历源", "快速接入行事曆來源", "Quick Connect Calendar"),
        s.dark,
        vec![
            config_choice_chips(
                ChoiceChipsSpec { key_prefix: "island-cal-provider", title: loc(locale, "日历服务商预设", "行事曆服務商預設", "Calendar Provider"), options: &providers, current: draft.provider, per_row: 3 },
                s.dark, accent, |g, p| g.island_studio.calendar_draft.apply_provider_preset(p),
            ),
            config_text_input_row("island-cal-input-label", loc(locale, "显示名称（可选）", "顯示名稱（選填）", "Display Name (Optional)"), &draft.label, loc(locale, "例如：工作日历", "例如：工作行事曆", "e.g. Work Calendar"), s.dark, |g| &mut g.island_studio.calendar_draft.label),
            config_text_input_row("island-cal-input-endpoint", loc(locale, "服务端点 URL", "服務端點 URL", "Endpoint URL"), &draft.endpoint_url, "https://caldav.example.com/", s.dark, |g| &mut g.island_studio.calendar_draft.endpoint_url),
            config_text_input_row("island-cal-input-username", loc(locale, "账号 / 邮箱", "帳號 / 信箱", "Username / Email"), &draft.username, "user@company.com", s.dark, |g| &mut g.island_studio.calendar_draft.username),
            config_secret_input_row(
                SecretInputSpec { key: "island-cal-input-password", toggle_key: "island-cal-toggle-password", label: loc(locale, "密码 / 专用令牌", "密碼 / 專用權杖", "Password / Token"), edit: &draft.password, placeholder: loc(locale, "输入 CalDAV 或 Exchange 令牌", "輸入 CalDAV 或 Exchange 權杖", "Enter CalDAV or Exchange token"), revealed: draft.password_revealed },
                s.dark, locale, |g| &mut g.island_studio.calendar_draft.password,
                |g| g.island_studio.calendar_draft.password_revealed = !g.island_studio.calendar_draft.password_revealed,
            ),
            submit_primary_button("island-cal-submit-btn", loc(locale, "接入并同步", "接入並同步", "Connect & Sync"), accent, move |g| { g.island_studio.submit_calendar_draft(locale); }),
        ],
    )
}

/// Renders all left-pane sections for the **Calendar** (`__calendar__`) island.
pub(super) fn render_calendar_config_sections(s: &Gallery, theme: &MacTheme) -> Vec<El> {
    let cfg = &s.island_studio.settings;
    let accent = theme.accent_color();
    let locale = s.locale;
    let mut sections = Vec::new();
    if let Some(banner) = render_feedback_banner(s, accent) {
        sections.push(banner);
    }
    sections.push(render_calendar_accounts_section(s, accent));
    sections.push(render_calendar_connect_section(s, accent));
    let remind_opts: [(&'static str, u32); 3] = [
        (loc(locale, "5 分钟", "5 分鐘", "5 min"), 5),
        (loc(locale, "15 分钟", "15 分鐘", "15 min"), 15),
        (loc(locale, "30 分钟", "30 分鐘", "30 min"), 30),
    ];
    sections.push(config_section_card(
        "island-cal-policy-card",
        loc(locale, "提醒与常驻栏显示", "提醒與常駐列顯示", "Reminders & Resident Bar"),
        s.dark,
        vec![
            config_choice_chips(
                ChoiceChipsSpec { key_prefix: "island-cal-remind", title: loc(locale, "会议提前提醒时间", "會議提前提醒時間", "Meeting Lead Reminder"), options: &remind_opts, current: cfg.daily_remind_before_mins, per_row: 3 },
                s.dark, accent, |g, mins| { g.island_studio.settings.daily_remind_before_mins = mins; g.island_studio.emit_update(); },
            ),
            config_switch_row(
                "island-cal-resident-lunar".into(),
                loc(locale, "常驻栏显示农历", "常駐列顯示農曆", "Show Lunar Date on Resident Bar"),
                None, cfg.show_resident_lunar, s.dark, accent,
                |g| { g.island_studio.settings.show_resident_lunar = !g.island_studio.settings.show_resident_lunar; g.island_studio.emit_update(); },
            ),
        ],
    ));
    sections
}

/// Renders all left-pane sections for the **AI Quota** (`__ai_quota__`) island.
pub(super) fn render_ai_quota_config_sections(s: &Gallery, theme: &MacTheme) -> Vec<El> {
    let studio = &s.island_studio;
    let cfg = &studio.settings;
    let draft = &studio.ai_draft;
    let accent = theme.accent_color();
    let locale = s.locale;
    let mut sections = Vec::new();

    if let Some(banner) = render_feedback_banner(s, accent) {
        sections.push(banner);
    }

    // 1. Resident slot switch & connected AI accounts
    let mut acct_children = vec![config_switch_row(
        "island-ai-resident-switch".into(),
        loc(locale, "常驻栏显示 AI 额度槽", "常駐列顯示 AI 額度槽", "Show AI Quota on Resident Bar"),
        None,
        cfg.show_resident_ai,
        s.dark,
        accent,
        |g| {
            g.island_studio.settings.show_resident_ai = !g.island_studio.settings.show_resident_ai;
            g.island_studio.emit_update();
        },
    )];
    if studio.ai_accounts.is_empty() {
        acct_children.push(
            text(loc(
                locale,
                "已自动探测本地 Claude / Codex / Antigravity 缓存；也可在下方手动接入 API Key 或中转站。",
                "已自動偵測本機 Claude / Codex / Antigravity 快取；也可在下方手動接入 API Key 或中轉站。",
                "Local Claude/Codex/Antigravity caches are auto-detected; add manual API keys or relays below.",
            ))
            .font(TextStyle::new(11.0, 460.0))
            .color(fg_secondary(s.dark)),
        );
    } else {
        for (idx, acct) in studio.ai_accounts.iter().enumerate() {
            let id_del = acct.account_id.clone();
            let title = if acct.label.trim().is_empty() {
                acct.provider.display_name().to_owned()
            } else {
                acct.label.clone()
            };
            let sub = if acct.auto_discovered {
                loc(locale, "本地自动发现", "本機自動發現", "Auto-discovered")
            } else {
                acct.provider.display_name()
            };
            acct_children.push(account_summary_row(
                AccountRowSpec {
                    key_prefix: "island-ai-acct",
                    idx,
                    title: &title,
                    subtitle: sub,
                    status_text: &acct.status_text,
                    healthy: acct.healthy,
                    sync_label: loc(locale, "刷新", "重新整理", "Refresh"),
                },
                s.dark,
                locale,
                accent,
                |g| g.island_studio.emit_action(GalleryIslandAction::SyncAiNow),
                move |g| {
                    g.island_studio
                        .emit_action(GalleryIslandAction::DeleteAiAccount(id_del.clone()))
                },
            ));
        }
    }
    sections.push(config_section_card(
        "island-ai-accounts-card",
        loc(locale, "已接入 AI 账号", "已接入 AI 帳號", "Connected AI Accounts"),
        s.dark,
        acct_children,
    ));

    // 2. Quick connect AI provider form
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
    sections.push(config_section_card(
        "island-ai-connect-card",
        loc(locale, "快捷接入 AI 账号", "快速接入 AI 帳號", "Quick Connect AI Account"),
        s.dark,
        vec![
            config_choice_chips(
                ChoiceChipsSpec {
                    key_prefix: "island-ai-provider",
                    title: loc(locale, "AI 服务商", "AI 服務商", "AI Provider"),
                    options: &providers,
                    current: draft.provider,
                    per_row: 3,
                },
                s.dark,
                accent,
                |g, p| g.island_studio.ai_draft.apply_provider_preset(p),
            ),
            config_text_input_row(
                "island-ai-input-label",
                loc(locale, "账号备注名", "帳號備註名", "Account Label"),
                &draft.label,
                loc(locale, "例如：Claude Max 主号", "例如：Claude Max 主帳號", "e.g. Claude Max"),
                s.dark,
                |g| &mut g.island_studio.ai_draft.label,
            ),
            config_text_input_row(
                "island-ai-input-endpoint",
                loc(locale, "端点 URL（中转站 / 自托管可选）", "端點 URL（中轉站 / 自託管選填）", "Endpoint URL (Optional Relay)"),
                &draft.endpoint_url,
                "https://relay.example.com/v1/usage",
                s.dark,
                |g| &mut g.island_studio.ai_draft.endpoint_url,
            ),
            config_secret_input_row(
                SecretInputSpec {
                    key: "island-ai-input-key",
                    toggle_key: "island-ai-toggle-key",
                    label: loc(locale, "API Key / 访问令牌", "API Key / 存取權杖", "API Key / Access Token"),
                    edit: &draft.api_key,
                    placeholder: "sk-...",
                    revealed: draft.api_key_revealed,
                },
                s.dark,
                locale,
                |g| &mut g.island_studio.ai_draft.api_key,
                |g| g.island_studio.ai_draft.api_key_revealed = !g.island_studio.ai_draft.api_key_revealed,
            ),
            config_switch_row(
                "island-ai-pin-switch".into(),
                loc(locale, "置顶到常驻胶囊栏", "釘選至常駐膠囊列", "Pin to Resident Bar"),
                None,
                draft.pin_on_resident_bar,
                s.dark,
                accent,
                |g| g.island_studio.ai_draft.pin_on_resident_bar = !g.island_studio.ai_draft.pin_on_resident_bar,
            ),
            submit_primary_button(
                "island-ai-submit-btn",
                loc(locale, "接入并刷新", "接入並重新整理", "Connect & Refresh"),
                accent,
                move |g| {
                    g.island_studio.submit_ai_draft(locale);
                },
            ),
        ],
    ));

    sections
}
