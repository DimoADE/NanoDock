//! NanoDock-styled Safely Remove Hardware & Eject Media popover (`PopoverContent::SafelyRemove`).
//!
//! Replaces Windows' legacy `#32768` Win32 tray menu with a clean macOS Tahoe / NanoDock glass
//! panel supporting Liquid Glass, Frosted Glass, Reduce Transparency, Light & Dark modes,
//! per-device one-click safe ejection, mounted drive shortcuts, and inline status feedback.

use rune::{Anim, Color, El, Spring, TextStyle, col, el, icon, row, spacer, text};

use crate::colors::{
    accent_blue_for, destructive_red_for, fg_muted, fg_primary, fg_secondary, popover_card_border,
    popover_card_fill, popover_hover_fill, popover_separator,
};
use crate::i18n::UiLocale;

use super::icons::{
    CC_CHEVRON_RIGHT_ICON, EJECT_GLYPH_ICON, EXTERNAL_DISK_ICON, OPTICAL_DISC_ICON,
    REFRESH_ARROWS_ICON, USB_DEVICE_ICON, USB_DRIVE_ICON,
};
use super::model::PopoverState;

/// Fixed width (in DIPs) for [`super::PopoverContent::SafelyRemove`].
pub const SAFELY_REMOVE_POPOVER_WIDTH_DIP: f32 = 308.0;
/// Maximum number of removable devices rendered inside the popover without overflow.
pub const SAFELY_REMOVE_MAX_DEVICES: usize = 6;

pub const SAFELY_REMOVE_ACTION_EJECT_PREFIX: &str = "safely_remove:eject:";
pub const SAFELY_REMOVE_ACTION_OPEN_DRIVE_PREFIX: &str = "safely_remove:open_drive:";
pub const SAFELY_REMOVE_ACTION_REFRESH: &str = "safely_remove:refresh";
pub const SAFELY_REMOVE_ACTION_OPEN_DEVICES: &str = "safely_remove:open_devices";

const PAD_DIP: f32 = 12.0;
const HEADER_H_DIP: f32 = 38.0;
const SEP_H_DIP: f32 = 9.0;
const FEEDBACK_H_DIP: f32 = 34.0;
const DEVICE_MAIN_ROW_H_DIP: f32 = 46.0;
const VOLUME_SUB_ROW_H_DIP: f32 = 30.0;
const CARD_PAD_Y_DIP: f32 = 4.0;
const CARD_GAP_DIP: f32 = 8.0;
const EMPTY_H_DIP: f32 = 68.0;
const FOOTER_H_DIP: f32 = 32.0;

/// Parsed action emitted from [`super::PopoverContent::SafelyRemove`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SafelyRemoveAction {
    Eject(String),
    OpenDrive(String),
    Refresh,
    OpenDevicesAndPrinters,
}

/// Parses a canonical Safely Remove popover action string.
pub fn parse_safely_remove_action(action_id: &str) -> Option<SafelyRemoveAction> {
    if action_id == SAFELY_REMOVE_ACTION_REFRESH {
        Some(SafelyRemoveAction::Refresh)
    } else if action_id == SAFELY_REMOVE_ACTION_OPEN_DEVICES {
        Some(SafelyRemoveAction::OpenDevicesAndPrinters)
    } else if let Some(id) = action_id.strip_prefix(SAFELY_REMOVE_ACTION_EJECT_PREFIX) {
        Some(SafelyRemoveAction::Eject(id.to_string()))
    } else {
        action_id
            .strip_prefix(SAFELY_REMOVE_ACTION_OPEN_DRIVE_PREFIX)
            .map(|root| SafelyRemoveAction::OpenDrive(root.to_string()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SafelyRemoveDeviceKind {
    #[default]
    UsbDrive,
    OpticalDrive,
    ExternalDisk,
    UsbDevice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafelyRemoveVolumeItem {
    pub drive_letter: String,
    pub root_path: String,
    pub label: String,
    pub is_optical: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafelyRemoveDeviceItem {
    pub device_instance_id: String,
    pub name: String,
    pub kind: SafelyRemoveDeviceKind,
    pub volumes: Vec<SafelyRemoveVolumeItem>,
    pub ejecting: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafelyRemoveFeedback {
    pub is_error: bool,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SafelyRemoveState {
    pub locale: UiLocale,
    pub loading: bool,
    pub devices: Vec<SafelyRemoveDeviceItem>,
    pub feedback: Option<SafelyRemoveFeedback>,
}

impl Default for SafelyRemoveState {
    fn default() -> Self {
        Self {
            locale: UiLocale::ZhCn,
            loading: false,
            devices: Vec::new(),
            feedback: None,
        }
    }
}

#[inline]
fn loc<'a>(locale: UiLocale, zh_cn: &'a str, zh_tw: &'a str, en: &'a str) -> &'a str {
    match locale {
        UiLocale::ZhCn => zh_cn,
        UiLocale::ZhTw | UiLocale::ZhHk => zh_tw,
        UiLocale::EnUs => en,
    }
}

fn device_kind_label(locale: UiLocale, kind: SafelyRemoveDeviceKind) -> &'static str {
    match kind {
        SafelyRemoveDeviceKind::UsbDrive => loc(locale, "可移动存储", "卸除式儲存裝置", "Removable Storage"),
        SafelyRemoveDeviceKind::OpticalDrive => loc(locale, "光盘驱动器", "光碟機", "Optical Drive"),
        SafelyRemoveDeviceKind::ExternalDisk => loc(locale, "外置磁盘", "外接磁碟", "External Disk"),
        SafelyRemoveDeviceKind::UsbDevice => loc(locale, "USB 外接设备", "USB 外接裝置", "USB Device"),
    }
}

fn device_card_height_dip(dev: &SafelyRemoveDeviceItem) -> f32 {
    let vols = dev.volumes.len().min(4) as f32;
    let sep_extra = if vols > 0.0 { 1.0 } else { 0.0 };
    CARD_PAD_Y_DIP * 2.0 + DEVICE_MAIN_ROW_H_DIP + sep_extra + vols * VOLUME_SUB_ROW_H_DIP
}

/// Computes exact popover height in DIPs so `PopoverWindow` and `HostBackdrop` size with zero slack.
pub fn compute_safely_remove_popover_height_dip(sr: &SafelyRemoveState) -> f32 {
    let mut h = PAD_DIP * 2.0 + HEADER_H_DIP + SEP_H_DIP * 2.0 + FOOTER_H_DIP;
    if sr.feedback.is_some() {
        h += FEEDBACK_H_DIP + 6.0;
    }
    let visible = &sr.devices[..sr.devices.len().min(SAFELY_REMOVE_MAX_DEVICES)];
    if visible.is_empty() {
        h += EMPTY_H_DIP;
    } else {
        let cards_h: f32 = visible.iter().map(device_card_height_dip).sum();
        let gaps_h = visible.len().saturating_sub(1) as f32 * CARD_GAP_DIP;
        h += cards_h + gaps_h;
    }
    h.ceil()
}

fn emit_action(state: &mut PopoverState, action_id: &str) {
    state
        .callbacks
        .emit_action(crate::popover::PopoverAction::MenuAction(
            action_id.to_string(),
        ));
}

struct Palette {
    primary: Color,
    secondary: Color,
    muted: Color,
    accent: Color,
    danger: Color,
    hover_bg: Color,
    card_bg: Color,
    card_border: Color,
    sep: Color,
    badge_bg: Color,
    eject_pill_bg: Color,
    eject_pill_hover: Color,
}

fn build_palette(dark: bool, reduce_transparency: bool) -> Palette {
    let accent = accent_blue_for(dark);
    let card_bg = if reduce_transparency {
        popover_card_fill(dark)
    } else if dark {
        Color::WHITE.alpha(0.07)
    } else {
        Color::WHITE.alpha(0.46)
    };
    let badge_bg = if dark {
        Color::WHITE.alpha(0.10)
    } else {
        Color::BLACK.alpha(0.06)
    };
    let eject_pill_bg = if dark {
        Color::WHITE.alpha(0.11)
    } else {
        Color::BLACK.alpha(0.06)
    };
    let eject_pill_hover = accent.alpha(if dark { 0.88 } else { 0.92 });
    Palette {
        primary: fg_primary(dark),
        secondary: fg_secondary(dark),
        muted: fg_muted(dark),
        accent,
        danger: destructive_red_for(dark),
        hover_bg: popover_hover_fill(dark),
        card_bg,
        card_border: popover_card_border(dark),
        sep: popover_separator(dark),
        badge_bg,
        eject_pill_bg,
        eject_pill_hover,
    }
}

fn render_header(sr: &SafelyRemoveState, p: &Palette) -> El {
    let title = loc(sr.locale, "安全移除硬件", "安全移除硬體", "Safely Remove Hardware");
    let count = sr.devices.len();
    let subtitle = if sr.loading {
        loc(sr.locale, "正在扫描外接设备…", "正在掃描外接裝置…", "Scanning devices…").to_string()
    } else if count == 0 {
        loc(sr.locale, "没有可移除的设备", "沒有可移除的裝置", "No removable devices").to_string()
    } else {
        match sr.locale {
            UiLocale::ZhCn => format!("{count} 台外接设备已连接"),
            UiLocale::ZhTw | UiLocale::ZhHk => format!("{count} 台外接裝置已連線"),
            UiLocale::EnUs => {
                if count == 1 {
                    "1 external device connected".to_string()
                } else {
                    format!("{count} external devices connected")
                }
            }
        }
    };
    let refresh_label = loc(sr.locale, "刷新设备列表", "重新整理裝置清單", "Refresh Devices");

    row()
        .key("safely-remove-header")
        .w_full()
        .h(HEADER_H_DIP)
        .px(2.0)
        .gap(10.0)
        .center_y()
        .child(
            el().key("safely-remove-hero-badge")
                .size(30.0, 30.0)
                .radius(9.0)
                .continuous_corners()
                .fill(p.accent)
                .center()
                .child(icon(&EJECT_GLYPH_ICON, 14.0).color(Color::WHITE)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(title)
                        .truncate()
                        .font(TextStyle::new(13.5, 650.0))
                        .color(p.primary),
                )
                .child(
                    text(subtitle)
                        .truncate()
                        .font(TextStyle::new(11.0, 500.0).features("'tnum' 1"))
                        .color(p.muted),
                ),
        )
        .child(
            el().key("safely-remove-refresh-btn")
                .role("button")
                .label(refresh_label)
                .size(26.0, 26.0)
                .radius(8.0)
                .continuous_corners()
                .center()
                .motion(Spring::NONE)
                .hover(p.hover_bg)
                .hit()
                .on_press(|state: &mut PopoverState| {
                    emit_action(state, SAFELY_REMOVE_ACTION_REFRESH);
                })
                .child(icon(&REFRESH_ARROWS_ICON, 13.5).color(p.secondary)),
        )
}

fn render_separator(key: &'static str, color: Color) -> El {
    row()
        .key(key)
        .w_full()
        .h(SEP_H_DIP)
        .px(2.0)
        .center_y()
        .child(el().w_full().h(1.0).fill(color))
}

fn render_feedback_banner(fb: &SafelyRemoveFeedback, p: &Palette) -> El {
    let tint = if fb.is_error { p.danger } else { p.accent };
    row()
        .key("safely-remove-feedback")
        .w_full()
        .h(FEEDBACK_H_DIP)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(10.0)
        .continuous_corners()
        .fill(tint.alpha(0.14))
        .border(1.0, tint.alpha(0.32))
        .child(
            el().size(6.0, 6.0)
                .radius(3.0)
                .fill(tint),
        )
        .child(
            text(fb.message.as_str())
                .truncate()
                .grow(1.0)
                .min_w(0.0)
                .font(TextStyle::new(11.5, 560.0))
                .color(p.primary),
        )
}

fn device_icon_ref(kind: SafelyRemoveDeviceKind) -> &'static rune::Icon {
    match kind {
        SafelyRemoveDeviceKind::UsbDrive => &USB_DRIVE_ICON,
        SafelyRemoveDeviceKind::OpticalDrive => &OPTICAL_DISC_ICON,
        SafelyRemoveDeviceKind::ExternalDisk => &EXTERNAL_DISK_ICON,
        SafelyRemoveDeviceKind::UsbDevice => &USB_DEVICE_ICON,
    }
}

fn render_eject_pill(
    idx: usize,
    dev: &SafelyRemoveDeviceItem,
    locale: UiLocale,
    p: &Palette,
) -> El {
    let eject_action = format!("{SAFELY_REMOVE_ACTION_EJECT_PREFIX}{}", dev.device_instance_id);
    let eject_text = if dev.ejecting {
        loc(locale, "弹出中…", "退出中…", "Ejecting…")
    } else {
        loc(locale, "弹出", "退出", "Eject")
    };
    let eject_a11y = format!("{eject_text} {}", dev.name);

    if !dev.ejecting {
        row()
            .key(format!("safely-remove-eject-{idx}"))
            .role("button")
            .label(eject_a11y)
            .h(26.0)
            .px(10.0)
            .gap(5.0)
            .center_y()
            .radius(13.0)
            .continuous_corners()
            .fill(p.eject_pill_bg)
            .motion(Spring::NONE)
            .hover(p.eject_pill_hover)
            .hit()
            .on_press(move |state: &mut PopoverState| {
                emit_action(state, &eject_action);
            })
            .child(icon(&EJECT_GLYPH_ICON, 10.5).color(p.primary))
            .child(
                text(eject_text)
                    .font(TextStyle::new(11.5, 600.0))
                    .color(p.primary)
                    .motion(Spring::NONE),
            )
    } else {
        row()
            .key(format!("safely-remove-eject-{idx}"))
            .role("button")
            .label(eject_a11y)
            .h(26.0)
            .px(10.0)
            .gap(5.0)
            .center_y()
            .radius(13.0)
            .continuous_corners()
            .fill(p.eject_pill_bg)
            .opacity(0.60)
            .motion(Spring::NONE)
            .child(icon(&EJECT_GLYPH_ICON, 10.5).color(p.primary))
            .child(
                text(eject_text)
                    .font(TextStyle::new(11.5, 600.0))
                    .color(p.primary)
                    .motion(Spring::NONE),
            )
    }
}

fn render_device_card(
    idx: usize,
    dev: &SafelyRemoveDeviceItem,
    locale: UiLocale,
    p: &Palette,
) -> El {
    let subtitle = if dev.volumes.is_empty() {
        device_kind_label(locale, dev.kind).to_string()
    } else {
        let letters: Vec<&str> = dev.volumes.iter().map(|v| v.drive_letter.as_str()).collect();
        format!("{} · {}", device_kind_label(locale, dev.kind), letters.join(", "))
    };
    let eject_btn = render_eject_pill(idx, dev, locale, p);

    let main_row = row()
        .key(format!("safely-remove-dev-main-{idx}"))
        .w_full()
        .h(DEVICE_MAIN_ROW_H_DIP)
        .px(10.0)
        .gap(9.0)
        .center_y()
        .child(
            el().size(30.0, 30.0)
                .radius(8.0)
                .continuous_corners()
                .fill(p.badge_bg)
                .center()
                .child(icon(device_icon_ref(dev.kind), 17.0).color(p.primary)),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.5)
                .child(
                    text(dev.name.as_str())
                        .truncate()
                        .font(TextStyle::new(12.5, 620.0))
                        .color(p.primary),
                )
                .child(
                    text(subtitle)
                        .truncate()
                        .font(TextStyle::new(11.0, 480.0))
                        .color(p.muted),
                ),
        )
        .child(eject_btn);

    let mut card = col()
        .key(format!("safely-remove-dev-card-{idx}"))
        .w_full()
        .py(CARD_PAD_Y_DIP)
        .radius(12.0)
        .continuous_corners()
        .fill(p.card_bg)
        .border(1.0, p.card_border)
        .child(main_row);

    let visible_vols = &dev.volumes[..dev.volumes.len().min(4)];
    if !visible_vols.is_empty() {
        card = card.child(el().w_full().px(10.0).child(el().w_full().h(1.0).fill(p.sep)));
        for (v_idx, vol) in visible_vols.iter().enumerate() {
            let open_action = format!("{SAFELY_REMOVE_ACTION_OPEN_DRIVE_PREFIX}{}", vol.root_path);
            let vol_title = if vol.label.trim().is_empty() {
                if vol.is_optical {
                    loc(locale, "CD 驱动器", "CD 光碟機", "CD Drive").to_string()
                } else {
                    loc(locale, "可移动磁盘", "卸除式磁碟", "Removable Disk").to_string()
                }
            } else {
                vol.label.clone()
            };
            let a11y_label = format!("{} {}", vol.drive_letter, vol_title);
            let vol_row = row()
                .key(format!("safely-remove-vol-{idx}-{v_idx}"))
                .role("menuitem")
                .label(a11y_label)
                .w_full()
                .h(VOLUME_SUB_ROW_H_DIP)
                .px(10.0)
                .gap(8.0)
                .center_y()
                .radius(8.0)
                .continuous_corners()
                .motion(Spring::NONE)
                .hover(p.hover_bg)
                .hit()
                .on_press(move |state: &mut PopoverState| {
                    emit_action(state, &open_action);
                })
                .child(
                    el().h(19.0)
                        .px(6.0)
                        .radius(5.0)
                        .continuous_corners()
                        .fill(p.badge_bg)
                        .center()
                        .child(
                            text(vol.drive_letter.as_str())
                                .font(TextStyle::new(10.5, 650.0).features("'tnum' 1"))
                                .color(p.secondary)
                                .motion(Spring::NONE),
                        ),
                )
                .child(
                    text(vol_title)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0)
                        .font(TextStyle::new(12.0, 500.0))
                        .color(p.secondary)
                        .motion(Spring::NONE),
                )
                .child(icon(&CC_CHEVRON_RIGHT_ICON, 11.0).color(p.muted));
            card = card.child(vol_row);
        }
    }

    card
}

fn render_empty_state(locale: UiLocale, loading: bool, p: &Palette) -> El {
    let msg = if loading {
        loc(locale, "正在检测已连接的外接设备…", "正在偵測已連線的外接裝置…", "Checking connected removable devices…")
    } else {
        loc(locale, "当前没有可安全移除的设备", "目前沒有可安全移除的裝置", "No removable devices to eject")
    };
    col()
        .key("safely-remove-empty")
        .w_full()
        .h(EMPTY_H_DIP)
        .center()
        .gap(6.0)
        .inert()
        .child(icon(&USB_DEVICE_ICON, 22.0).color(p.muted))
        .child(
            text(msg)
                .font(TextStyle::new(12.0, 500.0))
                .color(p.muted),
        )
}

fn render_footer(locale: UiLocale, p: &Palette) -> El {
    let label = loc(
        locale,
        "打开设备和打印机…",
        "開啟裝置和印表機…",
        "Open Devices and Printers…",
    );
    row()
        .key("safely-remove-open-devices")
        .role("button")
        .label(label)
        .w_full()
        .h(FOOTER_H_DIP)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .continuous_corners()
        .motion(Spring::NONE)
        .hover(p.hover_bg)
        .hit()
        .on_press(|state: &mut PopoverState| {
            emit_action(state, SAFELY_REMOVE_ACTION_OPEN_DEVICES);
            state
                .callbacks
                .emit_action(crate::popover::PopoverAction::Dismiss);
        })
        .child(
            text(label)
                .font(TextStyle::new(12.0, 540.0))
                .color(p.secondary)
                .truncate()
                .motion(Spring::NONE),
        )
        .child(spacer())
        .child(icon(&CC_CHEVRON_RIGHT_ICON, 12.0).color(p.muted))
}

/// Builds the full declarative Rune view for [`super::PopoverContent::SafelyRemove`].
pub(super) fn safely_remove_body(
    sr: &SafelyRemoveState,
    dark: bool,
    reduce_transparency: bool,
) -> El {
    let p = build_palette(dark, reduce_transparency);
    let visible = &sr.devices[..sr.devices.len().min(SAFELY_REMOVE_MAX_DEVICES)];

    let mut root = col()
        .key("popover-safely-remove")
        .w_full()
        .h_full()
        .padding(PAD_DIP)
        .gap(0.0)
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .child(render_header(sr, &p))
        .child(render_separator("safely-remove-sep-top", p.sep));

    if let Some(fb) = &sr.feedback {
        root = root
            .child(render_feedback_banner(fb, &p))
            .child(el().h(6.0));
    }

    if visible.is_empty() {
        root = root.child(render_empty_state(sr.locale, sr.loading, &p));
    } else {
        let mut cards = col().key("safely-remove-list").w_full().gap(CARD_GAP_DIP);
        for (idx, dev) in visible.iter().enumerate() {
            cards = cards.child(render_device_card(idx, dev, sr.locale, &p));
        }
        root = root.child(cards);
    }

    root.child(render_separator("safely-remove-sep-bottom", p.sep))
        .child(render_footer(sr.locale, &p))
}
