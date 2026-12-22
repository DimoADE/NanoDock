//! NanoIsland v2 Page: Wireless Peripherals (BT / 2.4G), IM Unread Micro-Alerts, and
//! Hardware Privacy Guard (Camera / Microphone / Screen Capture).
//!
//! Content-first borderless minimalism — pure declarative Rune UI (zero inline RGBA, Gate 20).

use std::time::Duration;

use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, ScrollSpec, Spring, TextStyle, Tx, col, el, icon, row, spacer, text};
use shell_island_core::{
    ImAppKind, ImUnreadEntry, IslandAction, PrivacyIndicatorState, SenseAction,
    SenseDevicesSnapshot, WirelessDeviceEntry, WirelessTransport,
};

use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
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
        .h(3.5)
        .radius(1.75)
        .clip_rounded(1.75)
        .fill(palette.progress_track);
    if ratio >= 0.999 {
        track = track.child(el().grow(1.0).h(3.5).radius(1.75).fill(fill).motion(Spring::NONE));
    } else if ratio > 0.005 {
        track = track
            .child(el().grow(ratio).h(3.5).radius(1.75).fill(fill).motion(Spring::NONE))
            .child(el().grow(1.0 - ratio).h(3.5));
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
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            state.dispatch_hub_action(IslandAction::Sense(SenseAction::SetDevicesSubTab(
                target_tab,
            )));
            tx.wake_after(Duration::ZERO);
        })
        .child(label_row)
        .child(indicator)
}

fn render_header_trailing(
    devices: &SenseDevicesSnapshot,
    palette: &IslandPalette,
    locale: UiLocale,
) -> Option<El> {
    if devices.active_subtab == 0 {
        return Some(
            el().key("island-devices-refresh")
                .role("button")
                .label(loc4(locale, "刷新外设", "重新整理裝置", "重新整理裝置", "Refresh"))
                .size(22.0, 22.0)
                .radius(7.0)
                .hover(palette.pill_button_bg)
                .center()
                .hit()
                .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
                    state.dispatch_hub_action(IslandAction::Sense(SenseAction::RefreshWireless));
                    tx.wake_after(Duration::ZERO);
                })
                .child(icon(&MacIcon::REFRESH, 12.0).color(palette.text_secondary)),
        );
    }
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

    let mut bar = row()
        .key("island-devices-header")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(render_subtab_chip(
            "island-devices-tab-wireless",
            loc4(locale, "无线外设", "無線裝置", "無線裝置", "Wireless"),
            0,
            tab == 0,
            None,
            palette,
        ))
        .child(render_subtab_chip(
            "island-devices-tab-im",
            loc4(locale, "消息提醒", "訊息提醒", "訊息提醒", "Messages"),
            1,
            tab == 1,
            im_badge,
            palette,
        ))
        .child(render_subtab_chip(
            "island-devices-tab-privacy",
            loc4(locale, "隐私守护", "隱私守護", "私隱守護", "Privacy"),
            2,
            tab == 2,
            privacy_badge,
            palette,
        ))
        .child(spacer());
    if let Some(trailing) = render_header_trailing(devices, palette, locale) {
        bar = bar.child(trailing);
    }
    bar
}

fn render_wireless_pin_btn(
    dev: &WirelessDeviceEntry,
    idx: usize,
    palette: &IslandPalette,
    locale: UiLocale,
) -> El {
    let dev_id = dev.device_id.clone();
    let pinned = dev.pin_on_resident_bar;
    let label = if pinned {
        loc4(locale, "取消常驻置顶", "取消常駐釘選", "取消常駐置頂", "Unpin device")
    } else {
        loc4(locale, "常驻置顶显示", "常駐釘選顯示", "常駐置頂顯示", "Pin device")
    };
    el().key(format!("island-wireless-pin-{idx}"))
        .role("button")
        .label(label)
        .size(22.0, 22.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            state.dispatch_hub_action(IslandAction::Sense(SenseAction::ToggleWirelessPin(
                dev_id.clone(),
            )));
            tx.wake_after(Duration::ZERO);
        })
        .child(icon(&MacIcon::PIN_TACK, 12.0).color(if pinned {
            palette.accent_hud
        } else {
            palette.text_muted
        }))
}

fn render_wireless_row(
    dev: &WirelessDeviceEntry,
    idx: usize,
    palette: &IslandPalette,
    locale: UiLocale,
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
        .gap(6.0)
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
        .child(text(tag).font(TextStyle::new(10.0, 560.0)).color(palette.text_muted));
    if dev.low_battery {
        title_row = title_row.child(
            text(loc4(locale, "低电量", "低電量", "低電量", "Low"))
                .font(TextStyle::new(10.5, 640.0))
                .color(palette.accent_danger),
        );
    }

    row()
        .key(format!("island-wireless-card-{idx}"))
        .w_full()
        .px(4.0)
        .py(4.5)
        .gap(9.0)
        .radius(8.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .child(icon(device_icon(dev), 16.0).color(accent))
        .child(
            col().grow(1.0).shrink().min_w(0.0).gap(4.0).child(title_row).child(
                row().w_full().gap(7.0).center_y().child(bar).child(
                    text(pct_text)
                        .font(TextStyle::new(11.0, 640.0).features("'tnum' 1"))
                        .color(bar_color),
                ),
            ),
        )
        .child(render_wireless_pin_btn(dev, idx, palette, locale))
}

fn render_wireless_tab(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let list_data = &s.hub.devices.wireless_devices;
    if list_data.is_empty() {
        return render_empty_state(
            "island-wireless-empty",
            &MacIcon::HEADPHONES_BT,
            palette.accent_hud,
            loc4(
                locale,
                "暂未发现蓝牙或 2.4G 外设",
                "尚未偵測到藍牙或 2.4G 裝置",
                "暫未發現藍牙或 2.4G 裝置",
                "No wireless peripherals detected",
            ),
            None,
            palette,
        );
    }
    let mut list = col().key("island-wireless-list").w_full().grow(1.0).gap(4.0);
    for (idx, dev) in list_data.iter().take(MAX_VISIBLE_DEVICES).enumerate() {
        if idx > 0 {
            list = list.child(render_divider(palette));
        }
        list = list.child(render_wireless_row(dev, idx, palette, locale));
    }
    list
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
            .child(el().size(6.0, 6.0).radius(3.0).fill(accent))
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
                .radius(8.0)
                .hover(palette.card_subtle_bg)
                .center_y()
                .hit()
                .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                    state.dispatch_hub_action(IslandAction::Sense(SenseAction::FocusImWindow(
                        hwnd,
                    )));
                    tx.wake_after(Duration::ZERO);
                })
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
                .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
                    state.dispatch_hub_action(IslandAction::Sense(SenseAction::ClearImUnread(
                        clear_id.clone(),
                    )));
                    tx.wake_after(Duration::ZERO);
                })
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
    let mut list = col().key("island-im-list").w_full().grow(1.0).gap(4.0);
    for (idx, entry) in unreads.iter().take(MAX_VISIBLE_IM).enumerate() {
        if idx > 0 {
            list = list.child(render_divider(palette));
        }
        list = list.child(render_im_row(entry, idx, palette, locale));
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
        .on_press(|state: &mut NanoIslandState, tx: &mut Tx| {
            state.dispatch_hub_action(IslandAction::Sense(SenseAction::MuteMic));
            tx.wake_after(Duration::ZERO);
        })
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

/// Renders the NanoIsland v2 Wireless Peripherals, IM Unread & Hardware Privacy Guard page.
pub fn render_devices_im_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let locale = s.locale;
    let body = match s.hub.devices.active_subtab {
        1 => render_im_tab(s, palette, locale),
        2 => render_privacy_tab(&s.hub.devices.privacy, palette, locale),
        _ => render_wireless_tab(s, palette, locale),
    };
    let scroll_body = col()
        .key(format!("island-devices-scroll-{}", s.hub.devices.active_subtab))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body);
    col()
        .key("island-page-devices-im")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_header(s, palette, locale))
        .child(scroll_body)
}
