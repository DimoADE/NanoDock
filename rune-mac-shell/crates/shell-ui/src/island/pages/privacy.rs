//! NanoIsland v3 Page 14: Dedicated Hardware Privacy Guard Island.
//!
//! Monitors Camera, Microphone (with 1-click Mute), Screen Capture, CapsLock/IME state, and
//! anti-screen-capture (`WDA_EXCLUDEFROMCAPTURE`) quick toggle.

use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::{IslandAction, SenseAction};

use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::NanoIslandState;

use super::press_hub_action;

struct PrivacyRowSpec<'a> {
    key: &'static str,
    glyph: &'static Icon,
    title: &'static str,
    active: bool,
    process: Option<&'a str>,
    active_color: Color,
    extra_action: Option<El>,
}

fn render_top_bar(s: &NanoIslandState, palette: &IslandPalette, locale: UiLocale) -> El {
    let devices = &s.hub.devices;
    let anti_cap_on = s.v2.exclude_from_capture;
    let anti_cap_lbl = loc4(locale, "防录屏", "防錄影", "防錄屏", "Hide Capture");

    let mut bar = row()
        .key("island-privacy-header")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(icon(&MacIcon::SHIELD_CHECK, 12.0).color(palette.accent_privacy_cam))
        .child(
            text(loc4(locale, "隐私守护", "隱私守護", "私隱守護", "Privacy Guard"))
                .font(TextStyle::new(11.5, 650.0))
                .color(palette.text_primary),
        );

    if devices.caps_lock_on {
        bar = bar.child(
            el().px(5.0)
                .py(1.5)
                .radius(5.0)
                .fill(palette.accent_warning.alpha(0.18))
                .child(
                    text("CAPS")
                        .font(TextStyle::new(9.5, 660.0))
                        .color(palette.accent_warning),
                ),
        );
    }
    if !devices.ime_label.trim().is_empty() {
        bar = bar.child(
            el().px(5.0)
                .py(1.5)
                .radius(5.0)
                .fill(palette.card_subtle_bg)
                .child(
                    text(devices.ime_label.trim())
                        .font(TextStyle::new(9.5, 600.0))
                        .color(palette.text_secondary),
                ),
        );
    }

    bar.child(spacer()).child(
        row()
            .key("island-privacy-capture-exclude")
            .role("switch")
            .label(anti_cap_lbl)
            .h(22.0)
            .px(7.0)
            .gap(4.0)
            .radius(7.0)
            .fill(if anti_cap_on {
                palette.accent_privacy_cam.alpha(0.20)
            } else {
                palette.card_subtle_bg
            })
            .hover(palette.pill_button_bg)
            .center_y()
            .hit()
            .on_press(press_hub_action(IslandAction::Sense(
                SenseAction::ToggleCaptureExclude,
            )))
            .child(icon(&MacIcon::EYE_SLASH, 11.0).color(if anti_cap_on {
                palette.accent_privacy_cam
            } else {
                palette.text_muted
            }))
            .child(
                text(anti_cap_lbl)
                    .font(TextStyle::new(10.0, if anti_cap_on { 640.0 } else { 520.0 }))
                    .color(if anti_cap_on {
                        palette.accent_privacy_cam
                    } else {
                        palette.text_secondary
                    }),
            ),
    )
}

fn render_privacy_row(spec: PrivacyRowSpec<'_>, palette: &IslandPalette, locale: UiLocale) -> El {
    let lamp = if spec.active {
        spec.active_color
    } else {
        palette.text_muted
    };
    let proc_text = if spec.active {
        spec.process
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .unwrap_or(loc4(locale, "正在占用", "使用中", "使用中", "In use"))
    } else {
        loc4(locale, "未占用", "未使用", "未使用", "Idle")
    };

    let mut line = row()
        .key(spec.key)
        .w_full()
        .px(8.0)
        .py(8.0)
        .gap(8.0)
        .radius(9.0)
        .fill(if spec.active {
            spec.active_color.alpha(0.10)
        } else {
            palette.card_subtle_bg
        })
        .center_y()
        .child(
            el().size(7.0, 7.0)
                .radius(3.5)
                .fill(if spec.active { lamp } else { lamp.alpha(0.45) }),
        )
        .child(icon(spec.glyph, 14.5).color(lamp))
        .child(
            text(spec.title)
                .font(TextStyle::new(11.5, 620.0))
                .color(palette.text_primary),
        )
        .child(spacer())
        .child(
            text(proc_text)
                .font(TextStyle::new(11.0, if spec.active { 640.0 } else { 480.0 }))
                .color(if spec.active {
                    spec.active_color
                } else {
                    palette.text_muted
                })
                .max_w(120.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );

    if let Some(btn) = spec.extra_action {
        line = line.child(btn);
    }
    line
}

/// Renders the dedicated NanoIsland v3 Hardware Privacy Guard page.
pub fn render_privacy_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let locale = s.locale;
    let privacy = &s.hub.devices.privacy;
    let mic_fg = if privacy.mic_active {
        palette.accent_privacy_mic
    } else {
        palette.text_secondary
    };
    let mute_btn = row()
        .key("island-privacy-mute-mic")
        .role("button")
        .label(loc4(
            locale,
            "一键静音麦克风",
            "一鍵靜音麥克風",
            "一鍵靜音咪高峰",
            "Mute Microphone",
        ))
        .h(22.0)
        .px(7.0)
        .gap(3.5)
        .radius(6.0)
        .fill(palette.pill_button_bg)
        .hover(palette.pill_button_hover)
        .center_y()
        .hit()
        .on_press(press_hub_action(IslandAction::Sense(SenseAction::MuteMic)))
        .child(icon(&MacIcon::SPEAKER_SLASH, 11.0).color(mic_fg))
        .child(
            text(loc4(locale, "静音", "靜音", "靜音", "Mute"))
                .font(TextStyle::new(10.0, 620.0))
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
        .key("island-page-privacy")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_top_bar(s, palette, locale))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .gap(6.0)
                .center_y()
                .child(render_privacy_row(cam, palette, locale))
                .child(render_privacy_row(mic, palette, locale))
                .child(render_privacy_row(screen, palette, locale)),
        )
}
