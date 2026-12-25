use super::{CcThemeContext, ControlCenterState, PopoverState};
use crate::popover::ControlTile;
use crate::settings_window::Label::*;
use crate::tokens::{CC_BENTO_COL_W_DIP, CC_GAP_DIP};
use macos_kit::icons::MacIcon;
use rune::{El, icon, row, text};

pub(in crate::popover) fn show_standard(tile: ControlTile, styles: &[u8; 14]) -> bool {
    match tile {
        ControlTile::Connectivity => styles[..3] == [2, 2, 2],
        ControlTile::Toggles => styles[3..6] == [2, 2, 2],
        ControlTile::Display => styles[6] == 2,
        ControlTile::Sound => styles[7] == 2,
        ControlTile::Media => styles[8] == 2,
        ControlTile::NightLight => true,
    }
}

fn activate(state: &mut PopoverState, index: usize) {
    use crate::popover::PopoverAction;
    let action = match index {
        0 => PopoverAction::OpenEthernetSettings,
        1 => PopoverAction::OpenWifiSettings,
        2 => PopoverAction::OpenBluetoothSettings,
        3 => PopoverAction::ToggleDoNotDisturb,
        4 => PopoverAction::ToggleEnergySaver,
        5 => PopoverAction::ToggleStageManager,
        6 => PopoverAction::MenuAction("cc:display".to_string()),
        7 => PopoverAction::OpenSoundSettings,
        8 => PopoverAction::MenuAction("cc:media".to_string()),
        9 => PopoverAction::MenuAction("cc:monitor".to_string()),
        10 => PopoverAction::MenuAction("cc:panel".to_string()),
        11 => PopoverAction::MenuAction("cc:security".to_string()),
        12 => PopoverAction::MenuAction("apps:open".to_string()),
        _ => PopoverAction::MenuAction("ws:spotlight".to_string()),
    };
    state.callbacks.emit_action(action);
}

const CELL: f32 = (CC_BENTO_COL_W_DIP - 2.0 * CC_GAP_DIP) / 3.0;

// Both window sizing and rendering use this packing order, including partial rows.
fn custom_items(styles: &[u8; 14]) -> impl Iterator<Item = (usize, bool)> + '_ {
    let mut used = 0;
    styles
        .iter()
        .copied()
        .enumerate()
        .filter_map(move |(index, style)| {
            let standard = match index {
                0..=2 => show_standard(ControlTile::Connectivity, styles),
                3..=5 => show_standard(ControlTile::Toggles, styles),
                6..=8 => style == 2,
                _ => false,
            };
            if style == 0 || standard {
                return None;
            }
            let slots = if style == 1 { 1 } else { 3 };
            let new_row = used == 0 || used + slots > 6;
            used = if new_row { slots } else { used + slots };
            Some((index, new_row))
        })
}

pub(in crate::popover) fn custom_height(styles: &[u8; 14]) -> f32 {
    custom_items(styles).filter(|(_, new_row)| *new_row).count() as f32 * (CELL + CC_GAP_DIP)
}

pub(super) fn custom_controls(
    cc: &ControlCenterState,
    ctx: &CcThemeContext,
    styles: &[u8; 14],
) -> Vec<El> {
    let mut rows = Vec::new();
    let mut line = row().w_full().h(CELL).gap(CC_GAP_DIP);
    let items = [
        (Wired, &MacIcon::SHARE),
        (Wifi, &MacIcon::WIFI),
        (Bluetooth, &super::super::icons::BLUETOOTH_ICON),
        (Focus, &MacIcon::MOON),
        (Energy, &MacIcon::SUN),
        (Stage, &MacIcon::SIDEBAR_LEFT),
        (Brightness, &MacIcon::SUN),
        (Volume, &MacIcon::SPEAKER_WAVE),
        (Player, &MacIcon::PLAY),
        (MonitorIcon, &MacIcon::SLIDERS_HORIZONTAL),
        (Panel, &MacIcon::GEAR),
        (Security, &MacIcon::LOCK),
        (Apps, &MacIcon::SPARKLES),
        (Spotlight, &MacIcon::SEARCH),
    ];
    let mut entries = custom_items(styles).peekable();
    while let Some((index, _)) = entries.next() {
        let (label, glyph) = items[index];
        let style = styles[index];
        let title = label.text(cc.locale);
        let mut button = row()
            .key(format!("cc-item-{index}"))
            .role("button")
            .label(title)
            .help(title)
            .size(if style == 1 { CELL } else { CC_BENTO_COL_W_DIP }, CELL)
            .radius(16.)
            .center()
            .gap(7.)
            .fill(ctx.card_bg)
            .hover(ctx.medallion_off)
            .on_press(move |s: &mut PopoverState| activate(s, index))
            .child(icon(glyph, 18.).color(ctx.primary));
        if style == 2 {
            button = button.child(text(title).color(ctx.primary));
        }
        line = line.child(super::bento_card_frame(
            button, ctx.dark, false, ctx.reduce_transparency, ctx.surface_style,
        ));
        if entries.peek().is_none_or(|(_, new_row)| *new_row) {
            rows.push(line);
            line = row().w_full().h(CELL).gap(CC_GAP_DIP);
        }
    }
    rows
}
