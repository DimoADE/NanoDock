use std::collections::HashMap;

use rune::{Anim, Color, El, Pixels, Spring, TextStyle, col, el, icon, row, spacer, text};
use crate::colors::{accent_blue_for, fg_disabled, fg_muted, fg_primary, fg_secondary, popover_hover_fill, popover_separator};
use crate::i18n::UiLocale;
use crate::tokens::{
    DOWNLOADS_STACK_FOOTER_HEIGHT_DIP, DOWNLOADS_STACK_HEADER_HEIGHT_DIP,
    DOWNLOADS_STACK_MAX_ITEMS, DOWNLOADS_STACK_ROW_HEIGHT_DIP, POPOVER_MENU_FONT_SIZE_DIP,
    POPOVER_MENU_PADDING_DIP, POPOVER_MENU_ROW_RADIUS_DIP, POPOVER_MENU_SEPARATOR_SLOT_HEIGHT_DIP,
};
use super::icons::{STACK_EXPLORER_ICON, STACK_FILE_ICON, STACK_FOLDER_ICON};
use super::model::{DOWNLOADS_STACK_OPEN_FOLDER_PREFIX, DOWNLOADS_STACK_OPEN_ITEM_PREFIX, DownloadsStackItem, PopoverState};

struct DownloadsStackPalette {
    primary: Color,
    secondary: Color,
    muted: Color,
    disabled_fg: Color,
    hover_bg: Color,
    sep_color: Color,
    folder_tint: Color,
}

fn render_downloads_stack_header(
    title_label: &str,
    visible_count: usize,
    p: &DownloadsStackPalette,
) -> El {
    let mut header = row()
        .key("downloads-stack-header")
        .w_full()
        .h(DOWNLOADS_STACK_HEADER_HEIGHT_DIP)
        .px(8.0)
        .gap(7.0)
        .center_y()
        .child(icon(&STACK_FOLDER_ICON, 14.0).color(p.folder_tint))
        .child(
            text(title_label)
                .key("downloads-stack-title")
                .truncate()
                .grow(1.0)
                .min_w(0.0)
                .font(TextStyle::new(12.5, 650.0))
                .color(p.primary),
        );
    if visible_count > 0 {
        header = header.child(
            text(visible_count.to_string())
                .key("downloads-stack-count")
                .font(TextStyle::new(11.0, 600.0).features("'tnum' 1"))
                .color(p.muted),
        );
    }
    header
}

fn render_downloads_stack_separator(key: &'static str, sep_color: Color) -> El {
    row()
        .key(key)
        .w_full()
        .h(POPOVER_MENU_SEPARATOR_SLOT_HEIGHT_DIP)
        .px(6.0)
        .center_y()
        .child(el().w_full().h(1.0).fill(sep_color))
}

fn stack_icon(
    item: &DownloadsStackItem,
    stack_icons: &HashMap<String, Pixels>,
    size: f32,
    p: &DownloadsStackPalette,
) -> El {
    if let Some(pixels) = stack_icons.get(&item.full_path) {
        return el()
            .size(size, size)
            .pixels_fit(pixels, rune::SurfaceFit::Fit);
    }
    if item.is_dir {
        icon(&STACK_FOLDER_ICON, size).color(p.folder_tint)
    } else {
        icon(&STACK_FILE_ICON, size).color(p.secondary)
    }
}

fn render_downloads_stack_item(
    idx: usize,
    item: &DownloadsStackItem,
    stack_icons: &HashMap<String, Pixels>,
    p: &DownloadsStackPalette,
) -> El {
    let action_id = format!("{DOWNLOADS_STACK_OPEN_ITEM_PREFIX}{}", item.full_path);
    let mut item_row = row()
        .key(format!("downloads-stack-item-{idx}"))
        .role("menuitem")
        .label(item.name.clone())
        .w_full()
        .h(DOWNLOADS_STACK_ROW_HEIGHT_DIP)
        .px(8.0)
        .gap(7.0)
        .center_y()
        .radius(POPOVER_MENU_ROW_RADIUS_DIP)
        .continuous_corners()
        .motion(Spring::NONE)
        .hover(p.hover_bg)
        .hit()
        .on_press(move |state: &mut PopoverState| {
            state.emit_downloads_stack_action(&action_id);
        })
        .child(stack_icon(item, stack_icons, 14.0, p))
        .child(
            text(item.name.as_str())
                .truncate()
                .grow(1.0)
                .min_w(0.0)
                .font(TextStyle::new(POPOVER_MENU_FONT_SIZE_DIP, 500.0))
                .color(p.primary)
                .motion(Spring::NONE),
        );
    if !item.relative_time.is_empty() {
        item_row = item_row.child(
            text(item.relative_time.as_str())
                .font(TextStyle::new(11.0, 500.0).features("'tnum' 1"))
                .color(p.muted)
                .motion(Spring::NONE),
        );
    }
    item_row
}

fn render_downloads_stack_footer(
    folder_path: &str,
    label: &'static str,
    p: &DownloadsStackPalette,
) -> El {
    let open_folder_action = format!("{DOWNLOADS_STACK_OPEN_FOLDER_PREFIX}{folder_path}");
    row()
        .key("downloads-stack-open-explorer")
        .role("menuitem")
        .label(label)
        .w_full()
        .h(DOWNLOADS_STACK_FOOTER_HEIGHT_DIP)
        .px(8.0)
        .gap(7.0)
        .center_y()
        .radius(POPOVER_MENU_ROW_RADIUS_DIP)
        .continuous_corners()
        .motion(Spring::NONE)
        .hover(p.hover_bg)
        .hit()
        .on_press(move |state: &mut PopoverState| {
            state.emit_downloads_stack_action(&open_folder_action);
        })
        .child(icon(&STACK_EXPLORER_ICON, 13.5).color(p.secondary))
        .child(
            text(label)
                .font(TextStyle::new(POPOVER_MENU_FONT_SIZE_DIP, 560.0))
                .color(p.primary)
                .motion(Spring::NONE),
        )
        .child(spacer())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn downloads_stack_body(
    presentation: super::FolderPresentation,
    folder_title: &str,
    folder_path: &str,
    items: &[DownloadsStackItem],
    stack_icons: &HashMap<String, Pixels>,
    error_or_empty_hint: Option<&str>,
    locale: UiLocale,
    dark: bool,
) -> El {
    let strings = locale.strings();
    let p = DownloadsStackPalette {
        primary: fg_primary(dark),
        secondary: fg_secondary(dark),
        muted: fg_muted(dark),
        disabled_fg: fg_disabled(dark),
        hover_bg: popover_hover_fill(dark),
        sep_color: popover_separator(dark),
        folder_tint: accent_blue_for(dark),
    };

    let title_label = if folder_title.trim().is_empty() {
        strings.dock_downloads_label
    } else {
        folder_title
    };
    let visible_items = &items[..items.len().min(DOWNLOADS_STACK_MAX_ITEMS)];

    let mut list = col()
        .key("popover-downloads-stack")
        .w_full()
        .h_full()
        .padding(POPOVER_MENU_PADDING_DIP)
        .gap(0.0)
        .hover_motion_within(Anim::INSTANT, Anim::INSTANT)
        .child(render_downloads_stack_header(
            title_label,
            visible_items.len(),
            &p,
        ))
        .child(render_downloads_stack_separator(
            "downloads-stack-sep-top",
            p.sep_color,
        ));

    // 2. Up to 15 recent visible entries, or a dimmed disabled empty/unreachable state row.
    if visible_items.is_empty() {
        let hint = error_or_empty_hint
            .filter(|h| !h.trim().is_empty())
            .unwrap_or(strings.downloads_empty);
        list = list.child(
            row()
                .key("downloads-stack-empty")
                .w_full()
                .h(DOWNLOADS_STACK_ROW_HEIGHT_DIP)
                .px(8.0)
                .center_y()
                .inert()
                .child(
                    text(hint)
                        .truncate()
                        .font(TextStyle::new(12.0, 480.0))
                        .color(p.disabled_fg),
                ),
        );
    } else if presentation == super::FolderPresentation::Grid {
        for (row_idx, chunk) in visible_items.chunks(3).enumerate() {
            let mut line = row().w_full().h(72.0);
            for (col_idx, item) in chunk.iter().enumerate() {
                let action = format!("{DOWNLOADS_STACK_OPEN_ITEM_PREFIX}{}", item.full_path);
                let icon_el = stack_icon(item, stack_icons, 32.0, &p);
                let width = (crate::tokens::DOWNLOADS_STACK_POPOVER_WIDTH_DIP - 2.0 * POPOVER_MENU_PADDING_DIP) / 3.0;
                line = line.child(col()
                    .key(format!("stack-grid-{row_idx}-{col_idx}"))
                    .role("menuitem").label(item.name.clone())
                    .size(width, 72.0).center().gap(5.0).radius(10.0).hover(p.hover_bg).hit()
                    .on_press(move |state: &mut PopoverState| state.emit_downloads_stack_action(&action))
                    .child(icon_el)
                    .child(text(item.name.as_str()).max_w(width - 8.0).truncate()
                        .font(TextStyle::new(11.5, 500.0)).color(p.primary)));
            }
            list = list.child(line);
        }
    } else if presentation == super::FolderPresentation::Fan {
        for (idx, item) in visible_items.iter().enumerate() {
            let t = (visible_items.len() - idx - 1) as f32 / visible_items.len().saturating_sub(1).max(1) as f32;
            let action = format!("{DOWNLOADS_STACK_OPEN_ITEM_PREFIX}{}", item.full_path);
            let angle = (0.5 - t) * 0.36;
            let inset = 12.0 + 60.0 * t * t;
            list = list.child(row().w_full().h(38.0).center_y()
                .child(el().w(inset))
                .child(row().key(format!("stack-fan-{idx}")).role("menuitem")
                    .label(item.name.clone()).center_y().gap(8.0).px(6.0)
                    .radius(12.0).h(36.0).hover(p.hover_bg).hit()
                    .on_press(move |state: &mut PopoverState| state.emit_downloads_stack_action(&action))
                    .child(stack_icon(item, stack_icons, 28.0, &p).rotate(angle))
                    .child(text(item.name.as_str()).max_w(136.0).truncate()
                        .font(TextStyle::new(12.0, 540.0)).color(p.primary))));
        }
    } else {
        for (idx, item) in visible_items.iter().enumerate() {
            list = list.child(render_downloads_stack_item(idx, item, stack_icons, &p));
        }
    }

    // 3. Trailing separator + "Open in Explorer" footer button.
    list.child(render_downloads_stack_separator(
        "downloads-stack-sep-bottom",
        p.sep_color,
    ))
    .child(render_downloads_stack_footer(
        folder_path,
        strings.menu_open_in_explorer,
        &p,
    ))
}
