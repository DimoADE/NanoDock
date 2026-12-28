//! Declarative Rune UI view for the 4-sector radial quick menu.

use macos_kit::icons::MacIcon;
use rune::{Cx, El, Shadow, SurfaceFit, TextStyle, col, el, icon, text};

use crate::UiLocale;
use crate::colors::radial_menu_palette;

use super::icons::{RADIAL_DIVIDERS_ICON, RADIAL_SECTOR_ICONS, radial_builtin_icon};
use super::state::{
    RADIAL_DIAMETER_DIP, RADIAL_OUTER_RADIUS_DIP, RADIAL_SHADOW_MARGIN_DIP, RadialMenuState,
    RadialSectorSlot,
};

const HUB_DIAMETER_DIP: f32 = 72.0;

fn cancel_label(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => "取消",
        UiLocale::ZhTw | UiLocale::ZhHk => "取消",
        UiLocale::EnUs => "Cancel",
    }
}

fn empty_label(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => "未配置",
        UiLocale::ZhTw | UiLocale::ZhHk => "未設定",
        UiLocale::EnUs => "Empty",
    }
}

/// Content anchor `(left, top, width, height)` for each of the 4 sectors inside the `256×256` disk.
const SECTOR_BOXES: [(f32, f32, f32, f32); 4] = [
    (76.0, 20.0, 104.0, 54.0),  // 0: Top
    (168.0, 99.0, 78.0, 58.0),  // 1: Right
    (76.0, 182.0, 104.0, 54.0), // 2: Bottom
    (10.0, 99.0, 78.0, 58.0),   // 3: Left
];

fn direction_chevron(sector: usize) -> &'static rune::Icon {
    match sector {
        0 => &MacIcon::CHEVRON_UP,
        1 => &MacIcon::CHEVRON_RIGHT,
        2 => &MacIcon::CHEVRON_DOWN,
        _ => &MacIcon::CHEVRON_LEFT,
    }
}

fn build_sector_content(
    index: usize,
    slot: Option<&RadialSectorSlot>,
    active: bool,
    locale: UiLocale,
    palette: &crate::colors::RadialMenuPalette,
) -> El {
    let (left, top, width, height) = SECTOR_BOXES[index];
    let Some(item) = slot else {
        return col()
            .key(format!("radial-slot-empty-{index}"))
            .absolute(left, top)
            .size(width, height)
            .center()
            .child(
                text(empty_label(locale))
                    .font(TextStyle::new(11.0, 450.0))
                    .color(palette.text_secondary.alpha(0.55)),
            );
    };

    let fg = if active {
        palette.text_on_active
    } else {
        palette.text_primary
    };
    let glyph = if let Some(pixels) = &item.icon_pixels {
        el()
            .key(format!("radial-slot-img-{index}"))
            .size(24.0, 24.0)
            .radius(5.0)
            .pixels_fit(pixels, SurfaceFit::Fit)
    } else {
        icon(radial_builtin_icon(item.builtin), 22.0)
            .key(format!("radial-slot-vec-{index}"))
            .color(fg)
    };

    col()
        .key(format!("radial-slot-content-{index}"))
        .absolute(left, top)
        .size(width, height)
        .center()
        .gap(5.0)
        .child(glyph)
        .child(
            text(item.title.clone())
                .font(TextStyle::new(11.5, if active { 590.0 } else { 510.0 }))
                .color(fg)
                .truncate()
                .max_w(width - 4.0),
        )
}

pub fn radial_menu_view(s: &RadialMenuState, _cx: &mut Cx<RadialMenuState>) -> El {
    if !s.visible {
        return el().key("radial-menu-hidden").w_full().h_full();
    }

    let palette = radial_menu_palette(s.dark, s.reduce_transparency);
    let mut disk = el()
        .key("radial-menu-disk")
        .absolute(RADIAL_SHADOW_MARGIN_DIP, RADIAL_SHADOW_MARGIN_DIP)
        .size(RADIAL_DIAMETER_DIP, RADIAL_DIAMETER_DIP)
        .radius(RADIAL_OUTER_RADIUS_DIP)
        .fill(palette.disk_fill)
        .border(1.0, palette.disk_border)
        .box_shadow(Shadow::core_animation(0.0, 10.0, 26.0, palette.disk_shadow));

    for (index, sector_icon) in RADIAL_SECTOR_ICONS.iter().enumerate() {
        let has_item = s.slots[index].is_some();
        let active = has_item && s.active_sector == Some(index);
        let fill = if active {
            palette.sector_active
        } else if has_item {
            palette.sector_idle
        } else {
            palette.sector_empty
        };
        disk = disk.child(
            el()
                .key(format!("radial-sector-bg-{index}"))
                .absolute(0.0, 0.0)
                .size(RADIAL_DIAMETER_DIP, RADIAL_DIAMETER_DIP)
                .child(icon(sector_icon, RADIAL_DIAMETER_DIP).color(fill)),
        );
    }

    disk = disk.child(
        el()
            .key("radial-dividers")
            .absolute(0.0, 0.0)
            .size(RADIAL_DIAMETER_DIP, RADIAL_DIAMETER_DIP)
            .child(icon(&RADIAL_DIVIDERS_ICON, RADIAL_DIAMETER_DIP).color(palette.divider)),
    );

    for index in 0..4 {
        let has_item = s.slots[index].is_some();
        let active = has_item && s.active_sector == Some(index);
        disk = disk.child(build_sector_content(
            index,
            s.slots[index].as_ref(),
            active,
            s.locale,
            &palette,
        ));
    }

    let active_valid = s
        .active_sector
        .filter(|&idx| idx < 4 && s.slots[idx].is_some());
    let hub_offset = (RADIAL_DIAMETER_DIP - HUB_DIAMETER_DIP) * 0.5;
    let hub_border = if active_valid.is_some() {
        palette.hub_active_border
    } else {
        palette.hub_border
    };
    let hub_child = if let Some(idx) = active_valid {
        icon(direction_chevron(idx), 16.0)
            .key("radial-hub-dir")
            .color(palette.hub_active_border)
    } else {
        text(cancel_label(s.locale))
            .key("radial-hub-cancel")
            .font(TextStyle::new(11.0, 510.0))
            .color(palette.text_secondary)
    };
    let hub = col()
        .key("radial-menu-hub")
        .absolute(hub_offset, hub_offset)
        .size(HUB_DIAMETER_DIP, HUB_DIAMETER_DIP)
        .radius(HUB_DIAMETER_DIP * 0.5)
        .center()
        .fill(palette.hub_fill)
        .border(if active_valid.is_some() { 1.5 } else { 1.0 }, hub_border)
        .child(hub_child);

    el()
        .key("radial-menu-root")
        .w_full()
        .h_full()
        .child(disk.child(hub))
}
