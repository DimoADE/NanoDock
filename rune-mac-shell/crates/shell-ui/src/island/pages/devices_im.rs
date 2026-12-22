//! NanoIsland v2 Page: Wireless Peripherals (BT / 2.4G), IM Unread Micro-Alerts, and
//! Hardware Privacy Guard (Camera / Microphone / Screen Capture).
//!
//! Pure declarative Rune UI (zero inline RGBA, Gate 20 compliant).

use std::time::Duration;

use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, Spring, TextStyle, Tx, col, el, icon, row, spacer, text};
use shell_island_core::{
    ImAppKind, ImUnreadEntry, IslandAction, PrivacyIndicatorState, SenseAction,
    SenseDevicesSnapshot, WirelessDeviceEntry, WirelessTransport,
};

use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::state::NanoIslandState;

const MAX_VISIBLE_DEVICES: usize = 3;
const MAX_VISIBLE_IM: usize = 3;

struct PrivacyRowSpec<'a> {
    key: &'static str,
    glyph: &'static Icon,
    title: &'static str,
    active: bool,
    process: Option<&'a str>,
    active_color: Color,
    extra_action: Option<El>,
}

#[inline]
fn is_en(locale: UiLocale) -> bool {
    matches!(locale, UiLocale::EnUs)
}

fn device_icon(dev: &WirelessDeviceEntry) -> &'static Icon {
    let cat = dev.category.to_ascii_lowercase();
    if cat.contains("head") || cat.contains("audio") || cat.contains("ear") || cat.contains("bud") {
        &MacIcon::HEADPHONES_BT
    } else if dev.transport == WirelessTransport::Receiver24Ghz {
        &MacIcon::BOLT_ECO
    } else {
        &MacIcon::BLUETOOTH
    }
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

fn im_app_label(app: ImAppKind, en: bool) -> &'static str {
    if !en {
        return app.display_name();
    }
    match app {
        ImAppKind::WeChat => "WeChat",
        ImAppKind::Qq => "QQ",
        ImAppKind::Feishu => "Feishu",
        ImAppKind::DingTalk => "DingTalk",
        ImAppKind::WeCom => "WeCom",
    }
}

fn render_pill_badge(label: impl Into<String>, bg: Color, fg: Color, weight: f32) -> El {
    el().px(5.5).py(1.0).radius(6.0).fill(bg).child(
        text(label.into())
            .font(TextStyle::new(10.5, weight).features("'tnum' 1"))
            .color(fg)
            .truncate(),
    )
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
        .child(
            el().size(32.0, 32.0)
                .radius(16.0)
                .fill(accent.alpha(0.16))
                .center()
                .child(icon(glyph, 16.0).color(accent)),
        )
        .child(text(title).font(TextStyle::new(12.0, 600.0)).color(palette.text_primary));
    if let Some(sub) = subtitle {
        empty = empty.child(text(sub).font(TextStyle::new(10.5, 480.0)).color(palette.text_muted));
    }
    empty
}

fn render_battery_bar(
    key: String,
    percent: Option<u8>,
    low: bool,
    palette: &IslandPalette,
) -> (El, String, Color) {
    let (ratio, pct_text, fill) = match percent {
        Some(p) => {
            let clamped = p.min(100);
            let color = if low || clamped <= 20 {
                palette.accent_danger
            } else if clamped <= 40 {
                palette.accent_warning
            } else {
                palette.accent_privacy_cam
            };
            (f32::from(clamped) / 100.0, format!("{clamped}%"), color)
        }
        None => (0.0, "--".to_owned(), palette.text_muted),
    };

    let mut track = row()
        .key(key)
        .grow(1.0)
        .h(4.0)
        .radius(2.0)
        .clip_rounded(2.0)
        .fill(palette.progress_track);
    if ratio >= 0.999 {
        track = track.child(el().grow(1.0).h(4.0).radius(2.0).fill(fill).motion(Spring::NONE));
    } else if ratio > 0.005 {
        track = track
            .child(el().grow(ratio).h(4.0).radius(2.0).fill(fill).motion(Spring::NONE))
            .child(el().grow(1.0 - ratio).h(4.0));
    }
    (track, pct_text, fill)
}

fn render_subtab_chip(
    key: &'static str,
    label: &'static str,
    target_tab: u8,
    active: bool,
    badge: Option<(Option<String>, Color)>,
    palette: &IslandPalette,
) -> El {
    let bg = if active { palette.chip_active_bg } else { palette.card_subtle_bg };
    let fg = if active { palette.text_primary } else { palette.text_secondary };
    let mut chip = row()
        .key(key)
        .role("tab")
        .label(label)
        .h(22.0)
        .px(7.5)
        .gap(4.0)
        .radius(11.0)
        .fill(bg)
        .hover(palette.pill_button_hover)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            state.dispatch_hub_action(IslandAction::Sense(SenseAction::SetDevicesSubTab(
                target_tab,
            )));
            tx.wake_after(Duration::ZERO);
        })
        .child(text(label).font(TextStyle::new(11.0, if active { 640.0 } else { 520.0 })).color(fg));

    if let Some((badge_text, color)) = badge {
        chip = chip.child(el().size(5.5, 5.5).radius(2.75).fill(color));
        if let Some(txt) = badge_text {
            chip = chip.child(
                text(txt).font(TextStyle::new(10.5, 640.0).features("'tnum' 1")).color(color),
            );
        }
    }
    chip
}

fn render_header_trailing(
    devices: &SenseDevicesSnapshot,
    palette: &IslandPalette,
    en: bool,
) -> Option<El> {
    if devices.active_subtab == 0 {
        return Some(
            el().key("island-devices-refresh")
                .role("button")
                .label(if en { "Refresh" } else { "刷新外设" })
                .size(22.0, 22.0)
                .radius(11.0)
                .fill(palette.pill_button_bg)
                .hover(palette.pill_button_hover)
                .center()
                .hit()
                .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
                    state.dispatch_hub_action(IslandAction::Sense(SenseAction::RefreshWireless));
                    tx.wake_after(Duration::ZERO);
                })
                .child(icon(&MacIcon::REFRESH, 11.5).color(palette.text_secondary)),
        );
    }
    if devices.caps_lock_on || !devices.ime_label.trim().is_empty() {
        let hint = if devices.caps_lock_on { "CAPS" } else { devices.ime_label.trim() };
        return Some(render_pill_badge(hint, palette.card_subtle_bg, palette.text_muted, 600.0));
    }
    None
}

fn render_header(s: &NanoIslandState, palette: &IslandPalette, en: bool) -> El {
    let devices = &s.hub.devices;
    let tab = devices.active_subtab;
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

    let mut bar = row().key("island-devices-header").w_full().gap(5.0).center_y()
        .child(render_subtab_chip("island-devices-tab-wireless", if en { "Wireless" } else { "无线外设" }, 0, tab == 0, None, palette))
        .child(render_subtab_chip("island-devices-tab-im", if en { "Messages" } else { "消息提醒" }, 1, tab == 1, im_badge, palette))
        .child(render_subtab_chip("island-devices-tab-privacy", if en { "Privacy" } else { "隐私守护" }, 2, tab == 2, privacy_badge, palette))
        .child(spacer());
    if let Some(trailing) = render_header_trailing(devices, palette, en) {
        bar = bar.child(trailing);
    }
    bar
}

fn render_wireless_pin_btn(
    dev: &WirelessDeviceEntry,
    idx: usize,
    palette: &IslandPalette,
    en: bool,
) -> El {
    let dev_id = dev.device_id.clone();
    let pinned = dev.pin_on_resident_bar;
    let label = match (pinned, en) {
        (true, true) => "Unpin device",
        (true, false) => "取消常驻置顶",
        (false, true) => "Pin device",
        (false, false) => "常驻置顶显示",
    };
    el().key(format!("island-wireless-pin-{idx}"))
        .role("button")
        .label(label)
        .size(22.0, 22.0)
        .radius(7.0)
        .fill(if pinned { palette.accent_hud.alpha(0.22) } else { palette.pill_button_bg })
        .hover(palette.pill_button_hover)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            state.dispatch_hub_action(IslandAction::Sense(SenseAction::ToggleWirelessPin(
                dev_id.clone(),
            )));
            tx.wake_after(Duration::ZERO);
        })
        .child(icon(&MacIcon::PIN_TACK, 11.5).color(if pinned {
            palette.accent_hud
        } else {
            palette.text_muted
        }))
}

fn render_wireless_card(
    dev: &WirelessDeviceEntry,
    idx: usize,
    palette: &IslandPalette,
    en: bool,
) -> El {
    let tag = match dev.transport {
        WirelessTransport::Bluetooth => "BT",
        WirelessTransport::Receiver24Ghz => "2.4G",
    };
    let (bar, pct_text, bar_color) = render_battery_bar(
        format!("island-wireless-bar-{idx}"),
        dev.battery_percent,
        dev.low_battery,
        palette,
    );
    let accent = if dev.low_battery {
        palette.accent_danger
    } else if dev.connected {
        palette.accent_hud
    } else {
        palette.text_muted
    };

    let mut title_row = row()
        .w_full()
        .gap(5.0)
        .center_y()
        .child(
            text(dev.name.clone())
                .font(TextStyle::new(11.5, 620.0))
                .color(if dev.connected { palette.text_primary } else { palette.text_muted })
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .child(render_pill_badge(tag, palette.pill_button_bg, palette.text_secondary, 600.0));
    if dev.low_battery {
        title_row = title_row.child(render_pill_badge(
            if en { "Low" } else { "低电量" },
            palette.accent_danger.alpha(0.20),
            palette.accent_danger,
            640.0,
        ));
    }

    row()
        .key(format!("island-wireless-card-{idx}"))
        .w_full()
        .px(8.0)
        .py(6.0)
        .gap(8.0)
        .radius(11.0)
        .continuous_corners()
        .fill(palette.card_subtle_bg)
        .border(0.75, if dev.low_battery { palette.accent_danger.alpha(0.42) } else { palette.divider })
        .center_y()
        .child(
            el().size(28.0, 28.0).radius(9.0).continuous_corners().fill(accent.alpha(0.16)).center()
                .child(icon(device_icon(dev), 14.0).color(accent)),
        )
        .child(
            col().grow(1.0).shrink().min_w(0.0).gap(4.0).child(title_row).child(
                row().w_full().gap(6.0).center_y().child(bar).child(
                    text(pct_text)
                        .font(TextStyle::new(10.5, 640.0).features("'tnum' 1"))
                        .color(bar_color),
                ),
            ),
        )
        .child(render_wireless_pin_btn(dev, idx, palette, en))
}

fn render_wireless_tab(s: &NanoIslandState, palette: &IslandPalette, en: bool) -> El {
    let list_data = &s.hub.devices.wireless_devices;
    if list_data.is_empty() {
        return render_empty_state(
            "island-wireless-empty",
            &MacIcon::HEADPHONES_BT,
            palette.accent_hud,
            if en { "No wireless peripherals detected" } else { "暂未发现蓝牙或 2.4G 外设" },
            None,
            palette,
        );
    }
    let mut list = col().key("island-wireless-list").w_full().grow(1.0).gap(5.0);
    for (idx, dev) in list_data.iter().take(MAX_VISIBLE_DEVICES).enumerate() {
        list = list.child(render_wireless_card(dev, idx, palette, en));
    }
    list
}

fn render_im_meta(entry: &ImUnreadEntry, accent: Color, palette: &IslandPalette, en: bool) -> El {
    let app_name = im_app_label(entry.app, en);
    let account = if entry.account_label.trim().is_empty() {
        app_name.to_owned()
    } else {
        entry.account_label.clone()
    };
    let badge_text = if entry.unread_count > 99 { "99+".to_owned() } else { entry.unread_count.to_string() };

    let mut meta = col().grow(1.0).shrink().min_w(0.0).gap(2.0).child(
        row()
            .w_full()
            .gap(5.0)
            .center_y()
            .child(render_pill_badge(app_name, accent.alpha(0.20), accent, 640.0))
            .child(
                text(account)
                    .font(TextStyle::new(11.5, 620.0))
                    .color(palette.text_primary)
                    .truncate()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
            .child(render_pill_badge(badge_text, palette.accent_danger.alpha(0.22), palette.accent_danger, 660.0)),
    );
    if let Some(preview) = entry.preview_text.as_deref().filter(|p| !p.trim().is_empty()) {
        meta = meta.child(
            text(preview.to_owned()).font(TextStyle::new(10.5, 480.0)).color(palette.text_secondary).truncate(),
        );
    }
    meta
}

fn render_im_row(entry: &ImUnreadEntry, idx: usize, palette: &IslandPalette, en: bool) -> El {
    let accent = im_app_accent(entry.app, palette);
    let app_name = im_app_label(entry.app, en);
    let hwnd = entry.target_hwnd;
    let clear_id = entry.id.clone();

    row()
        .key(format!("island-im-row-{idx}"))
        .w_full()
        .gap(5.0)
        .center_y()
        .child(
            row()
                .key(format!("island-im-focus-{idx}"))
                .role("button")
                .label(format!("{} {app_name}", if en { "Switch to" } else { "切回窗口" }))
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .px(8.0)
                .py(5.5)
                .radius(10.0)
                .continuous_corners()
                .fill(palette.card_subtle_bg)
                .hover(palette.pill_button_hover)
                .border(0.75, accent.alpha(0.28))
                .center_y()
                .hit()
                .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                    state.dispatch_hub_action(IslandAction::Sense(SenseAction::FocusImWindow(hwnd)));
                    tx.wake_after(Duration::ZERO);
                })
                .child(render_im_meta(entry, accent, palette, en)),
        )
        .child(
            el().key(format!("island-im-clear-{idx}"))
                .role("button")
                .label(if en { "Clear unread" } else { "清除提醒" })
                .size(24.0, 24.0)
                .radius(8.0)
                .fill(palette.pill_button_bg)
                .hover(palette.pill_button_hover)
                .center()
                .hit()
                .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                    state.dispatch_hub_action(IslandAction::Sense(SenseAction::ClearImUnread(
                        clear_id.clone(),
                    )));
                    tx.wake_after(Duration::ZERO);
                })
                .child(icon(&MacIcon::XMARK, 11.5).color(palette.text_muted)),
        )
}

fn render_im_tab(s: &NanoIslandState, palette: &IslandPalette, en: bool) -> El {
    let unreads = &s.hub.devices.im_unreads;
    if unreads.is_empty() {
        return render_empty_state(
            "island-im-empty",
            &MacIcon::MESSAGE_DOT,
            palette.accent_im,
            if en { "No unread IM alerts" } else { "暂无未读消息提醒" },
            Some(if en {
                "Monitors WeChat, QQ, Feishu, DingTalk & WeCom"
            } else {
                "支持微信多开 / QQ / 飞书 / 钉钉 / 企业微信一键切窗"
            }),
            palette,
        );
    }
    let mut list = col().key("island-im-list").w_full().grow(1.0).gap(5.0);
    for (idx, entry) in unreads.iter().take(MAX_VISIBLE_IM).enumerate() {
        list = list.child(render_im_row(entry, idx, palette, en));
    }
    list
}

fn render_privacy_row(spec: PrivacyRowSpec<'_>, palette: &IslandPalette, en: bool) -> El {
    let lamp = if spec.active { spec.active_color } else { palette.text_muted };
    let proc_text = if spec.active {
        spec.process.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(if en { "In use" } else { "正在占用" })
    } else if en {
        "Idle"
    } else {
        "未占用"
    };

    let mut card = row()
        .key(spec.key)
        .w_full()
        .px(9.0)
        .py(6.5)
        .gap(8.0)
        .radius(11.0)
        .continuous_corners()
        .fill(if spec.active { spec.active_color.alpha(0.13) } else { palette.card_subtle_bg })
        .border(0.75, if spec.active { spec.active_color.alpha(0.42) } else { palette.divider })
        .center_y()
        .child(
            el().size(12.0, 12.0).radius(6.0).fill(lamp.alpha(if spec.active { 0.28 } else { 0.14 })).center()
                .child(el().size(6.0, 6.0).radius(3.0).fill(lamp)),
        )
        .child(icon(spec.glyph, 14.0).color(lamp))
        .child(text(spec.title).font(TextStyle::new(11.5, 620.0)).color(palette.text_primary))
        .child(spacer())
        .child(render_pill_badge(
            proc_text,
            if spec.active { spec.active_color.alpha(0.20) } else { palette.pill_button_bg },
            if spec.active { spec.active_color } else { palette.text_muted },
            if spec.active { 640.0 } else { 500.0 },
        ));
    if let Some(btn) = spec.extra_action {
        card = card.child(btn);
    }
    card
}

fn render_privacy_tab(privacy: &PrivacyIndicatorState, palette: &IslandPalette, en: bool) -> El {
    let mic_fg = if privacy.mic_active { palette.accent_privacy_mic } else { palette.text_secondary };
    let mute_btn = row()
        .key("island-privacy-mute-mic")
        .role("button")
        .label(if en { "Mute Microphone" } else { "一键静音麦克风" })
        .h(22.0)
        .px(7.0)
        .gap(3.5)
        .radius(8.0)
        .fill(if privacy.mic_active { palette.accent_privacy_mic.alpha(0.24) } else { palette.pill_button_bg })
        .hover(palette.pill_button_hover)
        .center_y()
        .hit()
        .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
            state.dispatch_hub_action(IslandAction::Sense(SenseAction::MuteMic));
            tx.wake_after(Duration::ZERO);
        })
        .child(icon(&MacIcon::SPEAKER_SLASH, 11.5).color(mic_fg))
        .child(text(if en { "Mute" } else { "静音" }).font(TextStyle::new(10.5, 600.0)).color(mic_fg));

    let cam = PrivacyRowSpec { key: "island-privacy-camera", glyph: &MacIcon::CAMERA_LENS, title: if en { "Camera" } else { "摄像头" }, active: privacy.camera_active, process: privacy.camera_process.as_deref(), active_color: palette.accent_privacy_cam, extra_action: None };
    let mic = PrivacyRowSpec { key: "island-privacy-mic", glyph: &MacIcon::MIC_CAPSULE, title: if en { "Microphone" } else { "麦克风" }, active: privacy.mic_active, process: privacy.mic_process.as_deref(), active_color: palette.accent_privacy_mic, extra_action: Some(mute_btn) };
    let screen = PrivacyRowSpec { key: "island-privacy-screen", glyph: &MacIcon::DESKTOP, title: if en { "Screen Share" } else { "屏幕共享" }, active: privacy.screen_share_active, process: privacy.screen_share_process.as_deref(), active_color: palette.accent_danger, extra_action: None };

    col().key("island-privacy-tab").w_full().grow(1.0).gap(6.0)
        .child(render_privacy_row(cam, palette, en))
        .child(render_privacy_row(mic, palette, en))
        .child(render_privacy_row(screen, palette, en))
}

/// Renders the NanoIsland v2 Wireless Peripherals, IM Unread & Hardware Privacy Guard page.
pub fn render_devices_im_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let en = is_en(s.locale);
    let body = match s.hub.devices.active_subtab {
        1 => render_im_tab(s, palette, en),
        2 => render_privacy_tab(&s.hub.devices.privacy, palette, en),
        _ => render_wireless_tab(s, palette, en),
    };
    col()
        .key("island-page-devices-im")
        .w_full()
        .h_full()
        .grow(1.0)
        .gap(7.0)
        .child(render_header(s, palette, en))
        .child(body)
}
