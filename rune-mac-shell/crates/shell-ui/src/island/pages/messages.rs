//! NanoIsland v3 Page 13: Dedicated IM Unread Messages Island.
//!
//! Displays WeChat (multi-instance), QQ, WeCom, Feishu & DingTalk unread entries with optional
//! message preview, safe window focus switching, single-item clear & clear-all.

use std::collections::HashMap;

use macos_kit::icons::MacIcon;
use rune::{Color, El, Pixels, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{ImAppKind, ImUnreadEntry, IslandAction, SenseAction};

use crate::brand_icons::render_im_app_icon;
use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::NanoIslandState;

use super::press_hub_action;

const MAX_VISIBLE_IM: usize = 12;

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

fn render_top_bar(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let total_unread: u32 = s.hub.devices.im_unreads.iter().map(|e| e.unread_count).sum();
    let clear_all_lbl = loc4(locale, "全部清除", "全部清除", "全部清除", "Clear All");

    let mut bar = row()
        .key("island-messages-header")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(icon(&MacIcon::MESSAGE_DOT, 11.5).color(palette.accent_im));

    if total_unread > 0 {
        let count_str = if total_unread > 99 {
            "99+".to_owned()
        } else {
            total_unread.to_string()
        };
        let suffix = loc4(locale, "条未读", "則未讀", "條未讀", "unread");
        bar = bar
            .child(
                el().px(5.5)
                    .py(1.0)
                    .radius(6.0)
                    .fill(palette.accent_danger.alpha(0.18))
                    .child(
                        text(count_str)
                            .font(TextStyle::new(10.0, 680.0).features("'tnum' 1"))
                            .color(palette.accent_danger),
                    ),
            )
            .child(
                text(suffix)
                    .font(TextStyle::new(10.5, 560.0))
                    .color(palette.text_secondary),
            );
    } else {
        bar = bar.child(
            text(loc4(locale, "暂无未读", "尚無未讀", "暫無未讀", "No unread"))
                .font(TextStyle::new(10.5, 540.0))
                .color(palette.text_muted),
        );
    }

    bar = bar.child(spacer());
    if !s.hub.devices.im_unreads.is_empty() {
        bar = bar.child(
            row()
                .key("island-im-clear-all")
                .role("button")
                .label(clear_all_lbl)
                .h(22.0)
                .px(6.0)
                .gap(3.5)
                .radius(7.0)
                .hover(palette.pill_button_bg)
                .center_y()
                .hit()
                .on_press(press_hub_action(IslandAction::Sense(
                    SenseAction::ClearAllImUnreads,
                )))
                .child(icon(&MacIcon::BROOM_CLEAN, 11.0).color(palette.text_secondary))
                .child(
                    text(clear_all_lbl)
                        .font(TextStyle::new(10.5, 560.0))
                        .color(palette.text_secondary),
                ),
        );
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
    let badge_text = if entry.unread_count > 99 { "99+".to_owned() } else { entry.unread_count.to_string() };
    let mut meta = col().grow(1.0).shrink().min_w(0.0).gap(2.0).child(
        row().w_full().gap(6.0).center_y()
            .child(text(app_name).font(TextStyle::new(11.0, 640.0)).color(accent))
            .child(text(account).font(TextStyle::new(11.5, 600.0)).color(palette.text_primary).truncate().grow(1.0).shrink().min_w(0.0))
            .child(text(badge_text).font(TextStyle::new(11.0, 680.0).features("'tnum' 1")).color(palette.accent_danger)),
    );
    if let Some(preview) = entry.preview_text.as_deref().filter(|p| !p.trim().is_empty()) {
        meta = meta.child(text(preview.to_owned()).font(TextStyle::new(10.5, 480.0)).color(palette.text_secondary).truncate());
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
    row()
        .key(format!("island-im-row-{idx}"))
        .w_full().gap(4.0).center_y()
        .child(
            row()
                .key(format!("island-im-focus-{idx}")).role("button")
                .label(format!("{} {app_name}", loc4(locale, "切回窗口", "切回視窗", "切回視窗", "Switch to")))
                .grow(1.0).shrink().min_w(0.0).px(5.0).py(4.5).gap(8.0).radius(8.0)
                .hover(palette.card_subtle_bg).center_y().hit()
                .on_press(press_hub_action(IslandAction::Sense(SenseAction::FocusImApp {
                    app: entry.app,
                    hwnd: entry.target_hwnd,
                })))
                .child(render_im_app_icon(entry.app, im_icons.get(&entry.app), 22.0, 6.0))
                .child(render_im_meta(entry, accent, palette, locale)),
        )
        .child(
            el().key(format!("island-im-clear-{idx}")).role("button")
                .label(loc4(locale, "清除提醒", "清除提醒", "清除提醒", "Clear unread"))
                .size(22.0, 22.0).radius(6.0).hover(palette.pill_button_bg).center().hit()
                .on_press(press_hub_action(IslandAction::Sense(SenseAction::ClearImUnread(entry.id.clone()))))
                .child(icon(&MacIcon::XMARK, 11.5).color(palette.text_muted)),
        )
}

/// Renders the dedicated NanoIsland v3 IM Unread Messages page.
pub fn render_messages_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let locale = s.locale;
    let unreads = &s.hub.devices.im_unreads;
    let body = if unreads.is_empty() {
        col()
            .key("island-im-empty")
            .w_full()
            .grow(1.0)
            .gap(6.0)
            .center()
            .child(icon(&MacIcon::MESSAGE_DOT, 20.0).color(palette.accent_im))
            .child(
                text(loc4(
                    locale,
                    "暂无未读消息提醒",
                    "尚無未讀訊息提醒",
                    "暫無未讀訊息提醒",
                    "No unread IM alerts",
                ))
                .font(TextStyle::new(12.0, 600.0))
                .color(palette.text_primary),
            )
            .child(
                text(loc4(
                    locale,
                    "支持微信多开 / QQ / 企业微信 / 飞书 / 钉钉安全切窗",
                    "支援微信多開 / QQ / 企業微信 / 飛書 / 釘釘安全切窗",
                    "支援微信多開 / QQ / 企業微信 / 飛書 / 釘釘安全切窗",
                    "Watches WeChat, QQ, WeCom, Feishu & DingTalk",
                ))
                .font(TextStyle::new(10.0, 480.0))
                .color(palette.text_muted),
            )
    } else {
        let mut list = col().key("island-im-list").w_full().gap(4.0);
        for (idx, entry) in unreads.iter().take(MAX_VISIBLE_IM).enumerate() {
            if idx > 0 {
                list = list.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.6)));
            }
            list = list.child(render_im_row(entry, idx, &s.im_app_icons, palette, locale));
        }
        col()
            .key("island-im-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(list)
    };

    col()
        .key("island-page-messages")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_top_bar(s, palette, locale))
        .child(body)
}
