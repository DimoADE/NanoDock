//! Per-provider IMAP authorization steps and one-click external setup links for the
//! **Mail & OTP** (`__mail__`) island onboarding form inside Widget Gallery.
#![forbid(unsafe_code)]

use std::time::Duration;

use macos_kit::{
    MacTheme,
    containers::FORM_HORIZONTAL_INSET_DIP,
    controls::{ButtonRole, MacButton},
    icons::MacIcon,
    tokens::sizes::ControlSize,
};
use rune::{El, TextStyle, Tx, col, icon, row, text};
use shell_island_core::MailProviderKind;

use nano_i18n::UiLocale;
use shell_ui::popover::gallery_island::GalleryIslandAction;
use shell_ui::popover::gallery_window::Gallery;

use super::forms::{catalog_accent_color, loc3 as loc};

struct MailSetupGuide {
    title: &'static str,
    steps: &'static str,
    link_label: Option<&'static str>,
    is_warning: bool,
}

fn mail_setup_guide(provider: MailProviderKind, locale: UiLocale) -> MailSetupGuide {
    match provider {
        MailProviderKind::Qq => MailSetupGuide {
            title: loc(locale, "QQ 邮箱授权码获取步骤", "QQ 信箱授權碼取得步驟", "QQ Mail App Password"),
            steps: loc(
                locale,
                "1. 打开 QQ 邮箱网页版，右上角「设置」→「账号与安全」→「安全设置」。\n2. 开启「POP3/IMAP/SMTP 服务」并点击「生成授权码」。\n3. 将生成的 16 位授权码填入下方（不是 QQ 登录密码）。",
                "1. 開啟 QQ 信箱網頁版，右上角「設定」→「帳號與安全」→「安全設定」。\n2. 啟用「POP3/IMAP/SMTP 服務」並點擊「產生授權碼」。\n3. 將產生的 16 位授權碼填入下方（非 QQ 登入密碼）。",
                "1. Open QQ Mail Web → Settings → Account & Security → Security Settings.\n2. Enable POP3/IMAP/SMTP and generate a 16-char Authorization Code.\n3. Paste that code below (not your QQ password).",
            ),
            link_label: Some(loc(locale, "前往 QQ 邮箱获取授权码", "前往 QQ 信箱取得授權碼", "Open QQ Mail Settings")),
            is_warning: false,
        },
        MailProviderKind::NetEase163 => MailSetupGuide {
            title: loc(locale, "163 邮箱授权密码获取步骤", "163 信箱授權密碼取得步驟", "163 Mail Auth Password"),
            steps: loc(
                locale,
                "1. 登录 163 邮箱网页版，点击顶部「设置」→「POP3/SMTP/IMAP」。\n2. 开启「IMAP/SMTP 服务」并在「授权密码管理」中新增授权密码。\n3. 复制授权密码填入下方（不是邮箱登录密码）。",
                "1. 登入 163 信箱網頁版，點擊頂部「設定」→「POP3/SMTP/IMAP」。\n2. 開啟「IMAP/SMTP 服務」並於「授權密碼管理」新增授權密碼。\n3. 複製授權密碼填入下方（非信箱登入密碼）。",
                "1. Open 163 Webmail → Settings → POP3/SMTP/IMAP.\n2. Enable IMAP/SMTP and create a new Authorization Password.\n3. Paste the client authorization password below.",
            ),
            link_label: Some(loc(locale, "前往 163 邮箱获取授权码", "前往 163 信箱取得授權碼", "Open 163 Mail Settings")),
            is_warning: false,
        },
        MailProviderKind::NetEase126 => MailSetupGuide {
            title: loc(locale, "126 邮箱授权密码获取步骤", "126 信箱授權密碼取得步驟", "126 Mail Auth Password"),
            steps: loc(
                locale,
                "1. 登录 126 邮箱网页版，点击顶部「设置」→「POP3/SMTP/IMAP」。\n2. 开启「IMAP/SMTP 服务」并在「授权密码管理」中新增授权密码。\n3. 复制授权密码填入下方（不是邮箱登录密码）。",
                "1. 登入 126 信箱網頁版，點擊頂部「設定」→「POP3/SMTP/IMAP」。\n2. 開啟「IMAP/SMTP 服務」並於「授權密碼管理」新增授權密碼。\n3. 複製授權密碼填入下方（非信箱登入密碼）。",
                "1. Open 126 Webmail → Settings → POP3/SMTP/IMAP.\n2. Enable IMAP/SMTP and create a new Authorization Password.\n3. Paste the client authorization password below.",
            ),
            link_label: Some(loc(locale, "前往 126 邮箱获取授权码", "前往 126 信箱取得授權碼", "Open 126 Mail Settings")),
            is_warning: false,
        },
        MailProviderKind::Gmail => MailSetupGuide {
            title: loc(locale, "Gmail 应用专用密码步骤", "Gmail 應用程式密碼步驟", "Gmail App Password"),
            steps: loc(
                locale,
                "1. 确保 Google 账号已开启「两步验证」，并在 Gmail 设置中启用 IMAP。\n2. 点击下方按钮直达「应用专用密码」页面，创建名称（如 NanoDock）。\n3. 复制生成的 16 位专用密码填入下方，建议开启下方系统代理开关。",
                "1. 確認 Google 帳號已啟用「兩步驟驗證」，並於 Gmail 設定啟用 IMAP。\n2. 點擊下方按鈕直達「應用程式密碼」頁面建立專用密碼。\n3. 複製 16 位密碼填入下方，建議開啟下方系統代理開關。",
                "1. Turn on 2-Step Verification on your Google Account.\n2. Click below to open App Passwords and create a 16-char password.\n3. Paste it below (enable System Proxy if needed).",
            ),
            link_label: Some(loc(locale, "直达 Google 应用专用密码", "直達 Google 應用程式密碼", "Open Google App Passwords")),
            is_warning: false,
        },
        MailProviderKind::Outlook => MailSetupGuide {
            title: loc(locale, "Outlook / Microsoft 365 接入说明", "Outlook / Microsoft 365 接入說明", "Outlook / Microsoft 365 Note"),
            steps: loc(
                locale,
                "微软个人与组织账号已停用普通密码登录；请点击下方按钮前往 Microsoft 安全设置开启双重验证并生成应用密码，或使用 OAuth2 方式接入。",
                "微軟個人與組織帳號已停用基本密碼登入；請點擊下方按鈕前往 Microsoft 安全設定啟用雙重驗證並產生應用程式密碼。",
                "Microsoft disabled basic password IMAP sign-in. Open Microsoft Security below to configure an App Password or OAuth2.",
            ),
            link_label: Some(loc(locale, "前往 Microsoft 安全设置", "前往 Microsoft 安全設定", "Open Microsoft Security")),
            is_warning: true,
        },
        MailProviderKind::ICloud => MailSetupGuide {
            title: loc(locale, "iCloud App 专用密码步骤", "iCloud App 專用密碼步驟", "iCloud App-Specific Password"),
            steps: loc(
                locale,
                "1. 点击下方按钮登录 Apple 账户，进入「登录和安全」→「App 专用密码」。\n2. 生成专用密码（需已开启双重认证），填写完整 iCloud 邮箱与该专用密码。",
                "1. 點擊下方按鈕登入 Apple 帳號，進入「登入與安全」→「App 專用密碼」。\n2. 產生專用密碼（需啟用雙重認證），填入完整 iCloud 信箱與該密碼。",
                "1. Sign in to Apple Account → Sign-In and Security → App-Specific Passwords.\n2. Generate a password (2FA required) and enter your full iCloud email + code below.",
            ),
            link_label: Some(loc(locale, "前往 Apple 账户生成专用密码", "前往 Apple 帳號產生專用密碼", "Open Apple Account")),
            is_warning: false,
        },
        MailProviderKind::TencentExmail => MailSetupGuide {
            title: loc(locale, "腾讯企业邮客户端专用密码", "騰訊企業郵用戶端專用密碼", "Tencent Exmail Client Password"),
            steps: loc(
                locale,
                "1. 登录腾讯企业邮网页版，在「设置」→「收发信设置」确认已开启 IMAP。\n2. 在「设置」→「邮箱绑定」→「客户端专用密码」中生成新密码填入下方。",
                "1. 登入騰訊企業郵網頁版，在「設定」→「收發信設定」確認已開啟 IMAP。\n2. 在「設定」→「信箱綁定」→「用戶端專用密碼」中產生新密碼填入下方。",
                "1. Open Tencent Exmail Web → Settings → Send & Receive to enable IMAP.\n2. Generate a Client Password under Mailbox Binding and paste it below.",
            ),
            link_label: Some(loc(locale, "前往腾讯企业邮获取密码", "前往騰訊企業郵取得密碼", "Open Tencent Exmail")),
            is_warning: false,
        },
        MailProviderKind::CustomImap => MailSetupGuide {
            title: loc(locale, "自定义 IMAP 接入说明", "自訂 IMAP 接入說明", "Custom IMAP Settings"),
            steps: loc(
                locale,
                "请向邮箱管理员确认 IMAP 服务器域名与 TLS 端口（通常为 993），仅支持直连加密 IMAP over TLS 与客户端授权密码。",
                "請向信箱管理員確認 IMAP 伺服器網域與 TLS 連接埠（通常為 993），僅支援直連加密 IMAP over TLS 與授權密碼。",
                "Confirm the IMAP TLS hostname and port (usually 993) with your mail admin. Requires IMAP over TLS and an app password.",
            ),
            link_label: None,
            is_warning: false,
        },
    }
}

/// Renders the per-provider configuration guide card and one-click authorization link button
/// inside `render_mail_connect_section`.
pub(super) fn render_mail_provider_guide_row(
    provider: MailProviderKind,
    locale: UiLocale,
    theme: &MacTheme,
) -> El {
    let guide = mail_setup_guide(provider, locale);
    let pal = theme.palette();
    let accent = if guide.is_warning {
        catalog_accent_color([245, 158, 11], theme.dark)
    } else {
        theme.accent_color()
    };
    let glyph = if guide.is_warning {
        &MacIcon::EXCLAMATION_TRIANGLE
    } else {
        &MacIcon::KEY_OTP
    };
    let bg = if theme.reduce_transparency {
        theme.surface_fill()
    } else {
        accent.alpha(if theme.dark { 0.13 } else { 0.08 })
    };

    let mut content = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(5.0)
        .child(
            text(guide.title)
                .w_full()
                .font(TextStyle::new(12.0, 600.0))
                .color(pal.label_primary)
                .wrap(),
        )
        .child(
            text(guide.steps)
                .w_full()
                .font(TextStyle::new(11.0, 450.0))
                .color(pal.label_secondary)
                .wrap(),
        );

    if let (Some(url), Some(btn_label)) = (provider.setup_url(), guide.link_label) {
        let link_btn = MacButton::new(btn_label)
            .key("island-mail-auth-link-btn")
            .icon(&MacIcon::ARROW_UP_RIGHT)
            .role(ButtonRole::Tinted)
            .size(ControlSize::Small)
            .on_press_tx(move |g: &mut Gallery, tx: &mut Tx| {
                g.island_studio
                    .emit_action(GalleryIslandAction::OpenExternalUrl(url.to_owned()));
                tx.wake_after(Duration::ZERO);
            })
            .build(theme);
        content = content.child(row().w_full().pt(2.0).child(link_btn));
    }

    let card_key = if provider.requires_oauth2() {
        "island-mail-outlook-oauth-tip"
    } else {
        "island-mail-provider-guide"
    };

    row()
        .w_full()
        .px(FORM_HORIZONTAL_INSET_DIP)
        .py(8.0)
        .child(
            row()
                .key(card_key)
                .w_full()
                .px(11.0)
                .py(10.0)
                .gap(9.0)
                .radius(12.0)
                .continuous_corners()
                .fill(bg)
                .border(
                    theme.hairline_dip(),
                    accent.alpha(if theme.reduce_transparency { 0.45 } else { 0.28 }),
                )
                .child(icon(glyph, 15.0).color(accent))
                .child(content),
        )
}
