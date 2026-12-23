//! NanoIsland v2 Page: IM Unread Micro-Alerts (WeChat / QQ / Feishu / DingTalk / WeCom)
//! and Hardware Privacy Guard (Camera / Microphone / Screen Capture).
//!
//! Content-first borderless minimalism — pure declarative Rune UI (zero inline RGBA, Gate 20).

use std::collections::HashMap;

use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, Pixels, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{
    ImAppKind, ImUnreadEntry, IslandAction, PrivacyIndicatorState, SenseAction,
    SenseDevicesSnapshot,
};

use crate::brand_icons::render_im_app_icon;
use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::NanoIslandState;

use super::press_hub_action;

const MAX_VISIBLE_IM: usize = 10;

struct PrivacyRowSpec<'a> {
    key: &'static str,
    glyph: &'static Icon,
    title: &'static str,
    active: bool,
    process: Option<&'a str>,
    active_color: Color,
    extra_action: Option<El>,
}

fn im_app_accent(app: ImAppKind, palette: &IslandPalette) -> Color {
    match app {
        ImAppKind::WeChat => palette.accent_im,
        ImAppKind::Qq => palette.accent_hud,
        ImAppKind::Feishu => palette.accent_health,
        ImAppKind::DingTalk => palette.accent_mail,
        ImAppKind::WeCom => palette.accent_daily,
    }
}

fn im_app_label(app: ImAppKind, locale: UiLocale) -> &'static str {
    match app {
        ImAppKind::WeChat => loc4(locale, "微信", "微信", "微信", "WeChat"),
        ImAppKind::Qq => "QQ",
        ImAppKind::Feishu => loc4(locale, "飞书", "飛書", "飛書", "Feishu"),
        ImAppKind::DingTalk => loc4(locale, "钉钉", "釘釘", "釘釘", "DingTalk"),
        ImAppKind::WeCom => loc4(locale, "企业微信", "企業微信", "企業微信", "WeCom"),
    }
}

fn render_divider(palette: &IslandPalette) -> El {
    el().w_full().h(0.75).fill(palette.divider)
}

fn render_empty_state(
    key: &'static str,
    glyph: &'static Icon,
    accent: Color,
    title: &'static str,
    subtitle: Option<&'static str>,
    palette: &IslandPalette,
) -> El {
    let mut empty = col()
        .key(key)
        .w_full()
        .grow(1.0)
        .gap(6.0)
        .center()
        .child(icon(glyph, 20.0).color(accent))
        .child(text(title).font(TextStyle::new(12.0, 600.0)).color(palette.text_primary));
    if let Some(sub) = subtitle {
        empty = empty.child(text(sub).font(TextStyle::new(10.5, 480.0)).color(palette.text_muted));
    }
    empty
}

fn render_subtab_chip(
    key: &'static str,
    label: &'static str,
    target_tab: u8,
    active: bool,
    badge: Option<(Option<String>, Color)>,
    palette: &IslandPalette,
) -> El {
    let fg = if active { palette.text_primary } else { palette.text_secondary };
    let mut label_row = row()
        .gap(4.0)
        .center_y()
        .child(text(label).font(TextStyle::new(11.0, if active { 650.0 } else { 500.0 })).color(fg));

    if let Some((badge_text, color)) = badge {
        label_row = label_row.child(el().size(5.0, 5.0).radius(2.5).fill(color));
        if let Some(txt) = badge_text {
            label_row = label_row.child(
                text(txt).font(TextStyle::new(10.5, 640.0).features("'tnum' 1")).color(color),
            );
        }
    }

    let indicator = if active {
        el().w(14.0).h(2.0).radius(1.0).fill(palette.accent_im)
    } else {
        el().w(14.0).h(2.0)
    };

    col()
        .key(key)
        .role("tab")
        .label(label)
        .h(24.0)
        .px(6.0)
        .gap(2.0)
        .radius(7.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(press_hub_action(IslandAction::Sense(
            SenseAction::SetMessagesSubTab(target_tab),
        )))
        .child(label_row)
        .child(indicator)
}

fn render_header_trailing(devices: &SenseDevicesSnapshot, palette: &IslandPalette) -> Option<El> {
    if devices.caps_lock_on || !devices.ime_label.trim().is_empty() {
        let hint = if devices.caps_lock_on { "CAPS" } else { devices.ime_label.trim() };
        return Some(
            text(hint).font(TextStyle::new(10.5, 600.0)).color(palette.text_muted),
        );
    }
    None
}

fn render_header(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let devices = &s.hub.devices;
    let tab = devices.messages_subtab;
    let total_unread: u32 = devices.im_unreads.iter().map(|e| e.unread_count).sum();
    let im_badge = (total_unread > 0).then(|| {
        let txt = if total_unread > 99 { "99+".to_owned() } else { total_unread.to_string() };
        (Some(txt), palette.accent_im)
    });
    let privacy_badge = devices.privacy.any_active().then(|| {
        let color = if devices.privacy.screen_share_active {
            palette.accent_danger
        } else if devices.privacy.mic_active {
            palette.accent_privacy_mic
        } else {
            palette.accent_privacy_cam
        };
        (None, color)
    });

    let mut bar = row()
        .key("island-messages-header")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(render_subtab_chip(
            "island-messages-tab-im",
            loc4(locale, "消息提醒", "訊息提醒", "訊息提醒", "Messages"),
            0,
            tab == 0,
            im_badge,
            palette,
        ))
        .child(render_subtab_chip(
            "island-messages-tab-privacy",
            loc4(locale, "隐私守护", "隱私守護", "私隱守護", "Privacy"),
            1,
            tab == 1,
            privacy_badge,
            palette,
        ))
        .child(spacer());
    if let Some(trailing) = render_header_trailing(devices, palette) {
        bar = bar.child(trailing);
    }
    bar
}

fn render_im_meta(
    entry: &ImUnreadEntry,
    accent: Color,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let app_name = im_app_label(entry.app, locale);
    let account = if entry.account_label.trim().is_empty() {
        app_name.to_owned()
    } else {
        entry.account_label.clone()
    };
    let badge_text =
        if entry.unread_count > 99 { "99+".to_owned() } else { entry.unread_count.to_string() };

    let mut meta = col().grow(1.0).shrink().min_w(0.0).gap(2.0).child(
        row()
            .w_full()
            .gap(6.0)
            .center_y()
            .child(text(app_name).font(TextStyle::new(11.0, 640.0)).color(accent))
            .child(
                text(account)
                    .font(TextStyle::new(11.5, 600.0))
                    .color(palette.text_primary)
                    .truncate()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
            .child(
                text(badge_text)
                    .font(TextStyle::new(11.0, 680.0).features("'tnum' 1"))
                    .color(palette.accent_danger),
            ),
    );
    if let Some(preview) = entry.preview_text.as_deref().filter(|p| !p.trim().is_empty()) {
        meta = meta.child(
            text(preview.to_owned())
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_secondary)
                .truncate(),
        );
    }
    meta
}

fn render_im_row(
    entry: &ImUnreadEntry,
    idx: usize,
    im_icons: &HashMap<ImAppKind, Pixels>,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let accent = im_app_accent(entry.app, palette);
    let app_name = im_app_label(entry.app, locale);
    let hwnd = entry.target_hwnd;
    let clear_id = entry.id.clone();

    row()
        .key(format!("island-im-row-{idx}"))
        .w_full()
        .gap(4.0)
        .center_y()
        .child(
            row()
                .key(format!("island-im-focus-{idx}"))
                .role("button")
                .label(format!(
                    "{} {app_name}",
                    loc4(locale, "切回窗口", "切回視窗", "切回視窗", "Switch to")
                ))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .px(4.0)
                .py(4.5)
                .gap(8.0)
                .radius(8.0)
                .hover(palette.card_subtle_bg)
                .center_y()
                .hit()
                .on_press(press_hub_action(IslandAction::Sense(SenseAction::FocusImWindow(
                    hwnd,
                ))))
                .child(render_im_app_icon(
                    entry.app,
                    im_icons.get(&entry.app),
                    22.0,
                    6.0,
                ))
                .child(render_im_meta(entry, accent, palette, locale)),
        )
        .child(
            el().key(format!("island-im-clear-{idx}"))
                .role("button")
                .label(loc4(locale, "清除提醒", "清除提醒", "清除提醒", "Clear unread"))
                .size(22.0, 22.0)
                .radius(6.0)
                .hover(palette.pill_button_bg)
                .center()
                .hit()
                .on_press(press_hub_action(IslandAction::Sense(
                    SenseAction::ClearImUnread(clear_id),
                )))
                .child(icon(&MacIcon::XMARK, 11.5).color(palette.text_muted)),
        )
}

fn render_im_tab(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let unreads = &s.hub.devices.im_unreads;
    if unreads.is_empty() {
        return render_empty_state(
            "island-im-empty",
            &MacIcon::MESSAGE_DOT,
            palette.accent_im,
            loc4(
                locale,
                "暂无未读消息提醒",
                "尚無未讀訊息提醒",
                "暫無未讀訊息提醒",
                "No unread IM alerts",
            ),
            Some(loc4(
                locale,
                "支持微信多开 / QQ / 飞书 / 钉钉 / 企业微信一键切窗",
                "支援微信多開 / QQ / 飛書 / 釘釘 / 企業微信一鍵切窗",
                "支援微信多開 / QQ / 飛書 / 釘釘 / 企業微信一鍵切窗",
                "Monitors WeChat, QQ, Feishu, DingTalk & WeCom",
            )),
            palette,
        );
    }
    let mut list = col().key("island-im-list").w_full().gap(4.0);
    for (idx, entry) in unreads.iter().take(MAX_VISIBLE_IM).enumerate() {
        if idx > 0 {
            list = list.child(render_divider(palette));
        }
        list = list.child(render_im_row(entry, idx, &s.im_app_icons, palette, locale));
    }
    list
}

fn render_privacy_row(
    spec: PrivacyRowSpec<'_>,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let lamp = if spec.active { spec.active_color } else { palette.text_muted };
    let proc_text = if spec.active {
        spec.process
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(loc4(locale, "正在占用", "使用中", "使用中", "In use"))
    } else {
        loc4(locale, "未占用", "未使用", "未使用", "Idle")
    };

    let mut line = row()
        .key(spec.key)
        .w_full()
        .px(4.0)
        .py(5.5)
        .gap(8.0)
        .radius(8.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .child(
            el().size(6.5, 6.5)
                .radius(3.25)
                .fill(if spec.active { lamp } else { lamp.alpha(0.45) }),
        )
        .child(icon(spec.glyph, 14.0).color(lamp))
        .child(text(spec.title).font(TextStyle::new(11.5, 600.0)).color(palette.text_primary))
        .child(spacer())
        .child(
            text(proc_text)
                .font(TextStyle::new(11.0, if spec.active { 640.0 } else { 480.0 }))
                .color(if spec.active { spec.active_color } else { palette.text_muted })
                .max_w(110.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    if let Some(btn) = spec.extra_action {
        line = line.child(btn);
    }
    line
}

fn render_privacy_tab(
    privacy: &PrivacyIndicatorState,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let mic_fg =
        if privacy.mic_active { palette.accent_privacy_mic } else { palette.text_secondary };
    let mute_btn = row()
        .key("island-privacy-mute-mic")
        .role("button")
        .label(loc4(locale, "一键静音麦克风", "一鍵靜音麥克風", "一鍵靜音咪高峰", "Mute Microphone"))
        .h(22.0)
        .px(6.0)
        .gap(3.5)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(press_hub_action(IslandAction::Sense(SenseAction::MuteMic)))
        .child(icon(&MacIcon::SPEAKER_SLASH, 11.5).color(mic_fg))
        .child(
            text(loc4(locale, "静音", "靜音", "靜音", "Mute"))
                .font(TextStyle::new(10.5, 600.0))
                .color(mic_fg),
        );

    let cam = PrivacyRowSpec {
        key: "island-privacy-camera",
        glyph: &MacIcon::CAMERA_LENS,
        title: loc4(locale, "摄像头", "攝影機", "鏡頭", "Camera"),
        active: privacy.camera_active,
        process: privacy.camera_process.as_deref(),
        active_color: palette.accent_privacy_cam,
        extra_action: None,
    };
    let mic = PrivacyRowSpec {
        key: "island-privacy-mic",
        glyph: &MacIcon::MIC_CAPSULE,
        title: loc4(locale, "麦克风", "麥克風", "咪高峰", "Microphone"),
        active: privacy.mic_active,
        process: privacy.mic_process.as_deref(),
        active_color: palette.accent_privacy_mic,
        extra_action: Some(mute_btn),
    };
    let screen = PrivacyRowSpec {
        key: "island-privacy-screen",
        glyph: &MacIcon::DESKTOP,
        title: loc4(locale, "屏幕共享", "螢幕分享", "螢幕共享", "Screen Share"),
        active: privacy.screen_share_active,
        process: privacy.screen_share_process.as_deref(),
        active_color: palette.accent_danger,
        extra_action: None,
    };

    col()
        .key("island-privacy-tab")
        .w_full()
        .grow(1.0)
        .gap(4.0)
        .child(render_privacy_row(cam, palette, locale))
        .child(render_divider(palette))
        .child(render_privacy_row(mic, palette, locale))
        .child(render_divider(palette))
        .child(render_privacy_row(screen, palette, locale))
}

/// Renders the NanoIsland v2 IM Unread Micro-Alerts & Hardware Privacy Guard page.
pub fn render_messages_privacy_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let locale = s.locale;
    let body = match s.hub.devices.messages_subtab {
        1 => render_privacy_tab(&s.hub.devices.privacy, palette, locale),
        _ => render_im_tab(s, palette, locale),
    };
    let scroll_body = col()
        .key(format!("island-messages-scroll-{}", s.hub.devices.messages_subtab))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body);
    col()
        .key("island-page-messages-privacy")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_header(s, palette, locale))
        .child(scroll_body)
}
