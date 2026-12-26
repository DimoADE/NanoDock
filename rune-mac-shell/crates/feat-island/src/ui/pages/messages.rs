//! NanoIsland v3 Page 13: Dedicated IM Unread Messages Island.
//!
//! Aligned with Daozai's IM notification architecture:
//! - Displays WeChat (multi-instance), QQ, WeCom, Feishu & DingTalk unread cards with brand icons,
//!   red unread dot, and multi-account circular index badges (`1`, `2`, ...) only when needed.
//! - Never repeats the app name (e.g. avoids `"微信 微信 #1"`).
//! - Shows sanitized sender + message preview when WPN toast preview is enabled, and falls back
//!   to Daozai's structured `"有新消息 · 请到{应用}查看"` guidance when chat body is private or
//!   captured via taskbar flash (WeChat desktop).

use std::collections::HashMap;

use macos_kit::icons::MacIcon;
use rune::{Color, El, Pixels, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{ImAppKind, ImUnreadEntry, IslandAction, SenseAction};

use shell_ui::brand_icons::render_im_app_icon;
use shell_ui::colors::{IslandPalette, island_rgb_color};
use nano_i18n::UiLocale;
use nano_i18n::island::loc4;
use crate::ui::state::NanoIslandState;

use super::{press_hub_action, render_quick_config_cta, wheel_scroll_list};
use crate::ui::model::ISLAND_PAGE_MESSAGES;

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

/// Extracts an optional concise account/sender tag from `entry.account_label` without repeating
/// the app name (eliminates `"微信 微信 #1"` duplication and aligns with Daozai's `"账号 N"`).
fn extract_account_tag(
    entry: &ImUnreadEntry,
    app_name: &str,
    multi_instance_slot: Option<usize>,
    locale: UiLocale,
) -> Option<String> {
    let raw = entry.account_label.trim();
    if let Some((_, suffix)) = raw.split_once(" · ") {
        let s = suffix.trim();
        if !s.is_empty() && !s.eq_ignore_ascii_case(app_name) {
            return Some(s.to_owned());
        }
    }
    if let Some((_, num_str)) = raw.rsplit_once('#')
        && let Ok(slot) = num_str.trim().parse::<usize>()
        && multi_instance_slot.is_some()
    {
        return Some(match locale {
            UiLocale::EnUs => format!("Account {slot}"),
            UiLocale::ZhTw | UiLocale::ZhHk => format!("帳號 {slot}"),
            UiLocale::ZhCn => format!("账号 {slot}"),
        });
    }
    if let Some(slot) = multi_instance_slot {
        return Some(match locale {
            UiLocale::EnUs => format!("Account {slot}"),
            UiLocale::ZhTw | UiLocale::ZhHk => format!("帳號 {slot}"),
            UiLocale::ZhCn => format!("账号 {slot}"),
        });
    }
    if !raw.is_empty()
        && !raw.eq_ignore_ascii_case(app_name)
        && !raw.eq_ignore_ascii_case(entry.app.display_name())
        && !raw.contains('#')
    {
        return Some(raw.to_owned());
    }
    None
}

fn fallback_status_body(entry: &ImUnreadEntry, app_name: &str, locale: UiLocale) -> String {
    if entry.unread_count > 1 {
        let n = entry.unread_count;
        match locale {
            UiLocale::EnUs => format!("{n} new messages · Open {app_name} to view"),
            UiLocale::ZhTw | UiLocale::ZhHk => format!("有 {n} 則新訊息 · 請到{app_name}查看"),
            UiLocale::ZhCn => format!("有 {n} 条新消息 · 请到{app_name}查看"),
        }
    } else {
        match locale {
            UiLocale::EnUs => format!("New message · Open {app_name} to view"),
            UiLocale::ZhTw | UiLocale::ZhHk => format!("有新訊息 · 請到{app_name}查看"),
            UiLocale::ZhCn => format!("有新消息 · 请到{app_name}查看"),
        }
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

fn render_badged_app_icon(
    app: ImAppKind,
    pixels: Option<&Pixels>,
    multi_instance_slot: Option<usize>,
    palette: &IslandPalette,
) -> El {
    let mut stack = el()
        .size(28.0, 28.0)
        .center()
        .child(render_im_app_icon(app, pixels, 24.0, 6.5))
        .child(
            el().absolute(21.0, 1.0)
                .size(6.0, 6.0)
                .radius(3.0)
                .fill(palette.accent_danger),
        );

    if let Some(slot) = multi_instance_slot {
        stack = stack.child(
            el().absolute(16.0, 16.0)
                .size(12.0, 12.0)
                .radius(6.0)
                .fill(island_rgb_color([238, 238, 242], 1.0))
                .center()
                .child(
                    text(slot.to_string())
                        .font(TextStyle::new(8.5, 760.0).features("'tnum' 1"))
                        .color(island_rgb_color([24, 24, 28], 1.0)),
                ),
        );
    }
    stack
}

fn render_im_meta(
    entry: &ImUnreadEntry,
    multi_instance_slot: Option<usize>,
    accent: Color,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let app_name = im_app_label(entry.app, locale);
    let account_tag = extract_account_tag(entry, app_name, multi_instance_slot, locale);
    let badge_text = if entry.unread_count > 99 {
        "99+".to_owned()
    } else {
        entry.unread_count.to_string()
    };

    let mut header = row().w_full().gap(5.5).center_y().child(
        text(app_name)
            .font(TextStyle::new(12.0, 660.0))
            .color(palette.text_primary),
    );
    if let Some(tag) = account_tag {
        header = header.child(
            el().px(5.0)
                .py(1.0)
                .radius(5.0)
                .fill(accent.alpha(0.16))
                .child(
                    text(tag)
                        .font(TextStyle::new(9.5, 620.0))
                        .color(accent)
                        .truncate(),
                ),
        );
    }
    header = header.child(spacer()).child(
        el().px(5.5)
            .py(1.0)
            .radius(6.0)
            .fill(palette.accent_danger.alpha(0.18))
            .child(
                text(badge_text)
                    .font(TextStyle::new(10.0, 700.0).features("'tnum' 1"))
                    .color(palette.accent_danger),
            ),
    );

    let body_line = match entry.preview_text.as_deref().map(str::trim) {
        Some(preview) if !preview.is_empty() => preview.to_owned(),
        _ => fallback_status_body(entry, app_name, locale),
    };

    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.5)
        .child(header)
        .child(
            text(body_line)
                .w_full()
                .font(TextStyle::new(10.5, 480.0))
                .color(palette.text_secondary)
                .truncate(),
        )
}

fn render_im_row(
    entry: &ImUnreadEntry,
    idx: usize,
    multi_instance_slot: Option<usize>,
    im_icons: &HashMap<ImAppKind, Pixels>,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let accent = im_app_accent(entry.app, palette);
    let app_name = im_app_label(entry.app, locale);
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
                .px(7.0)
                .py(5.5)
                .gap(8.5)
                .radius(10.0)
                .continuous_corners()
                .fill(palette.card_subtle_bg)
                .hover(palette.pill_button_bg)
                .center_y()
                .hit()
                .on_press(press_hub_action(IslandAction::Sense(
                    SenseAction::FocusImApp {
                        app: entry.app,
                        hwnd: entry.target_hwnd,
                    },
                )))
                .child(render_badged_app_icon(
                    entry.app,
                    im_icons.get(&entry.app),
                    multi_instance_slot,
                    palette,
                ))
                .child(render_im_meta(
                    entry,
                    multi_instance_slot,
                    accent,
                    palette,
                    locale,
                ))
                .child(icon(&MacIcon::CHEVRON_RIGHT, 10.5).color(palette.text_muted)),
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
                    SenseAction::ClearImUnread(entry.id.clone()),
                )))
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
            .child(render_quick_config_cta(
                "island-messages-setup-btn",
                loc4(
                    locale,
                    "配置消息监控",
                    "設定訊息監控",
                    "設定訊息監控",
                    "Configure IM",
                ),
                ISLAND_PAGE_MESSAGES,
                palette.accent_im,
                palette,
            ))
    } else {
        let mut counts_by_app: HashMap<ImAppKind, usize> = HashMap::new();
        for entry in unreads.iter().take(MAX_VISIBLE_IM) {
            *counts_by_app.entry(entry.app).or_insert(0) += 1;
        }
        let mut seen_by_app: HashMap<ImAppKind, usize> = HashMap::new();
        let mut list = col().key("island-im-list").w_full().gap(5.0);
        for (idx, entry) in unreads.iter().take(MAX_VISIBLE_IM).enumerate() {
            let slot_idx = seen_by_app.entry(entry.app).or_insert(0);
            *slot_idx += 1;
            let multi_slot = (counts_by_app.get(&entry.app).copied().unwrap_or(0) > 1)
                .then_some(*slot_idx);
            list = list.child(render_im_row(
                entry,
                idx,
                multi_slot,
                &s.im_app_icons,
                palette,
                locale,
            ));
        }
        col()
            .key("island-im-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .hit()
            .on_wheel_handler(wheel_scroll_list("island-im-scroll"))
            .child(list)
    };

    let footer = row()
        .key("island-im-privacy-footer")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(icon(&MacIcon::SHIELD_CHECK, 10.5).color(palette.text_muted))
        .child(
            text(loc4(
                locale,
                "微信提醒不读取聊天正文 · 通知正文默认隐藏并自动遮罩验证码",
                "微信提醒不讀取聊天正文 · 通知正文預設隱藏並自動遮罩驗證碼",
                "微信提醒不讀取聊天正文 · 通知正文預設隱藏並自動遮罩驗證碼",
                "WeChat chats are never read · Toast preview hidden by default with OTP masking",
            ))
            .font(TextStyle::new(9.5, 460.0))
            .color(palette.text_muted)
            .truncate(),
        );

    col()
        .key("island-page-messages")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_top_bar(s, palette, locale))
        .child(body)
        .child(footer)
}
