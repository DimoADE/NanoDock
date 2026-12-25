//! Thumbnail badges, nested annotated derivative rows, and Liquid Glass context menu builders
//! for NanoShot's floating right-docked history rail.

use macos_kit::icons::MacIcon;
use macos_kit::overlays::{MacMenu, MacMenuItem};
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{Color, El, PointerPress, Spring, SurfaceFit, Transition, Tx, col, el, icon, row, text};
use shell_ui::colors::shot_palette;

use super::copy::{ShotCopy, shot_copy};
use super::history_view::history_row_surface_colors;
use super::state::{ShotHistoryItemView, ShotHistoryState};
use super::subwindow_state::{is_recording_history_item, split_history_media_badge};

pub(super) const HISTORY_NESTED_THUMB_W_DIP: f32 = 64.0;
pub(super) const HISTORY_NESTED_THUMB_H_DIP: f32 = 40.0;
pub(super) const HISTORY_MENU_W_DIP: f32 = 164.0;
const HISTORY_MENU_EST_H_DIP: f32 = 186.0;
const HISTORY_MENU_MARGIN_DIP: f32 = 8.0;

pub(super) fn build_more_button(item_id: &str, state: &ShotHistoryState) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let is_active = state.menu_target_id.as_deref() == Some(item_id);
    let is_row_hovered = state.hovered_id.as_deref() == Some(item_id);
    let id_press = item_id.to_owned();

    let icon_color = if is_active || is_row_hovered {
        pal.text_primary
    } else {
        pal.text_muted
    };

    el().key(format!("shot-hist-more-{item_id}"))
        .role("button")
        .label(copy.history_more)
        .size(22.0, 22.0)
        .radius(6.0)
        .continuous_corners()
        .center()
        .fill(if is_active {
            pal.toolbar_hover_bg
        } else {
            Color::TRANSPARENT
        })
        .hover(pal.toolbar_hover_bg)
        .hit()
        .on_press(move |st: &mut ShotHistoryState| {
            if st.menu_target_id.as_deref() == Some(id_press.as_str()) {
                st.close_item_menu();
            } else {
                let (px, py) = st.last_pointer_dip;
                let anchor_x = (px - HISTORY_MENU_W_DIP + 14.0).max(HISTORY_MENU_MARGIN_DIP);
                st.open_item_menu(id_press.clone(), (anchor_x, py + 12.0));
            }
        })
        .child(
            icon(&MacIcon::ELLIPSIS_VERTICAL, 13.0)
                .color(icon_color)
                .a11y_hidden(),
        )
}

pub(super) fn build_thumbnail(
    item: &ShotHistoryItemView,
    w: f32,
    h: f32,
    radius: f32,
    show_flat_badge: bool,
    state: &ShotHistoryState,
) -> El {
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let copy = shot_copy(state.locale);
    let mut thumb = el()
        .key(format!("shot-hist-thumb-{}", item.id))
        .size(w, h)
        .radius(radius)
        .continuous_corners()
        .clip_rounded(radius)
        .fill(pal.card_thumb_fallback);

    if let Some(px) = &item.thumbnail {
        thumb = thumb.child(
            el().absolute(0.0, 0.0)
                .size(w, h)
                .pixels_fit(px, SurfaceFit::Fill)
                .a11y_hidden(),
        );
    }

    if let Some(media_badge) = split_history_media_badge(&item.resolution_label).1 {
        thumb = thumb
            .child(
                el().key(format!("shot-hist-play-badge-{}", item.id))
                    .pin(Some((h - 22.0) * 0.5), None, None, Some((w - 22.0) * 0.5))
                    .size(22.0, 22.0)
                    .radius(11.0)
                    .center()
                    .fill(pal.pin_hud_bg)
                    .border(0.75, pal.selection_border)
                    .a11y_hidden()
                    .child(icon(&MacIcon::PLAY, 10.0).color(pal.pin_hud_fg)),
            )
            .child(
                row()
                    .key(format!("shot-hist-media-badge-{}", item.id))
                    .pin(None, Some(4.0), Some(4.0), None)
                    .h(16.0)
                    .px(5.0)
                    .center()
                    .radius(4.0)
                    .fill(pal.pin_hud_bg)
                    .a11y_hidden()
                    .child(
                        text(media_badge.to_owned())
                            .font(
                                MacTypography::single_line(MacTextRole::Caption2, true)
                                    .tabular_nums(),
                            )
                            .color(pal.pin_hud_fg),
                    ),
            );
    } else if show_flat_badge {
        thumb = thumb.child(
            row()
                .key(format!("shot-hist-flat-badge-{}", item.id))
                .pin(Some(4.0), None, None, Some(4.0))
                .h(16.0)
                .px(5.0)
                .center()
                .radius(4.0)
                .fill(pal.toolbar_active_bg)
                .a11y_hidden()
                .child(
                    text(copy.history_annotated_badge)
                        .font(MacTypography::single_line(MacTextRole::Caption2, true))
                        .color(pal.toolbar_active_fg),
                ),
        );
    }

    thumb
}

fn build_nested_annotated_row(
    child: &ShotHistoryItemView,
    display_index: usize,
    state: &ShotHistoryState,
) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let is_selected = state.selected_id.as_deref() == Some(child.id.as_str());
    let is_hovered = state.hovered_id.as_deref() == Some(child.id.as_str());
    let fill = if is_selected || is_hovered {
        history_row_surface_colors(state, true).0
    } else {
        Color::TRANSPARENT
    };

    let id_hover = child.id.clone();
    let id_select = child.id.clone();
    let id_ctx = child.id.clone();
    let is_recording = is_recording_history_item(child);

    let label = format!("{}{}", copy.history_annotated_item_prefix, display_index);

    row()
        .key(format!("shot-hist-nested-{}", child.id))
        .w_full()
        .px(6.0)
        .py(5.0)
        .gap(8.0)
        .center_y()
        .radius(9.0)
        .continuous_corners()
        .fill(fill)
        .hit()
        .on_hover_change(move |st: &mut ShotHistoryState, inside: bool, _tx: &mut Tx| {
            if inside {
                st.hovered_id = Some(id_hover.clone());
            } else if st.hovered_id.as_deref() == Some(id_hover.as_str()) {
                st.hovered_id = None;
            }
        })
        .on_press(move |st: &mut ShotHistoryState| {
            st.close_item_menu();
            st.selected_id = Some(id_select.clone());
            if is_recording && let Some(cb) = &st.callbacks.on_edit {
                cb(&id_select);
            }
        })
        .on_secondary_press(
            move |st: &mut ShotHistoryState, press: PointerPress, _tx: &mut Tx| {
                st.open_item_menu(id_ctx.clone(), (press.x, press.y));
            },
        )
        .child(build_thumbnail(
            child,
            HISTORY_NESTED_THUMB_W_DIP,
            HISTORY_NESTED_THUMB_H_DIP,
            6.0,
            false,
            state,
        ))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(label)
                        .font(MacTypography::single_line(MacTextRole::Caption1, true))
                        .color(pal.text_primary)
                        .truncate(),
                )
                .child(
                    text(child.timestamp_label.clone())
                        .font(
                            MacTypography::single_line(MacTextRole::Caption2, false).tabular_nums(),
                        )
                        .color(pal.text_muted),
                ),
        )
        .child(build_more_button(&child.id, state))
}

pub(super) fn build_nested_annotated_list(
    item: &ShotHistoryItemView,
    state: &ShotHistoryState,
) -> El {
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let total = item.annotated_children.len();
    let mut list = col()
        .key(format!("shot-hist-nested-list-{}", item.id))
        .w_full()
        .pl(10.0)
        .gap(3.0)
        .border_sides([0.0, 0.0, 0.0, 1.5], pal.accent.alpha(0.36));

    for (idx, child) in item.annotated_children.iter().enumerate() {
        let display_number = total.saturating_sub(idx);
        list = list.child(build_nested_annotated_row(child, display_number, state));
    }

    el().w_full().pl(14.0).pr(6.0).pb(6.0).child(list)
}

fn find_is_recording_by_id(state: &ShotHistoryState, target_id: &str) -> bool {
    state.items.iter().any(|it| {
        (it.id == target_id && is_recording_history_item(it))
            || it
                .annotated_children
                .iter()
                .any(|c| c.id == target_id && is_recording_history_item(c))
    })
}

fn append_recording_menu_items(menu: MacMenu, target_id: &str, copy: &'static ShotCopy) -> MacMenu {
    let (id_open, id_reveal, id_copy, id_del) = (
        target_id.to_owned(),
        target_id.to_owned(),
        target_id.to_owned(),
        target_id.to_owned(),
    );
    menu.item(
        MacMenuItem::new("open", copy.history_open_media)
            .icon(&MacIcon::PLAY)
            .on_select(move |st: &mut ShotHistoryState| {
                st.close_item_menu();
                if let Some(cb) = &st.callbacks.on_edit {
                    cb(&id_open);
                }
            }),
    )
    .item(
        MacMenuItem::new("reveal", copy.history_reveal_in_folder)
            .icon(&MacIcon::FOLDER)
            .on_select(move |st: &mut ShotHistoryState| {
                st.close_item_menu();
                if let Some(cb) = &st.callbacks.on_save {
                    cb(&id_reveal);
                }
            }),
    )
    .item(
        MacMenuItem::new("copy-path", copy.history_copy_path)
            .icon(&MacIcon::COPY_DOC)
            .on_select(move |st: &mut ShotHistoryState| {
                st.close_item_menu();
                if let Some(cb) = &st.callbacks.on_copy {
                    cb(&id_copy);
                }
            }),
    )
    .separator()
    .item(
        MacMenuItem::new("delete", copy.history_remove_from_history)
            .icon(&MacIcon::TRASH)
            .destructive(true)
            .on_select(move |st: &mut ShotHistoryState| {
                st.close_item_menu();
                if let Some(cb) = &st.callbacks.on_delete {
                    cb(&id_del);
                }
            }),
    )
}

fn append_image_menu_items(menu: MacMenu, target_id: &str, copy: &'static ShotCopy) -> MacMenu {
    let (id_edit, id_save, id_copy, id_pin, id_del) = (
        target_id.to_owned(),
        target_id.to_owned(),
        target_id.to_owned(),
        target_id.to_owned(),
        target_id.to_owned(),
    );
    menu.item(
        MacMenuItem::new("edit", copy.history_edit)
            .icon(&MacIcon::PENCIL)
            .on_select(move |st: &mut ShotHistoryState| {
                st.close_item_menu();
                if let Some(cb) = &st.callbacks.on_edit {
                    cb(&id_edit);
                }
            }),
    )
    .item(
        MacMenuItem::new("save", copy.history_save)
            .icon(&MacIcon::FLOPPY_SAVE)
            .on_select(move |st: &mut ShotHistoryState| {
                st.close_item_menu();
                if let Some(cb) = &st.callbacks.on_save {
                    cb(&id_save);
                }
            }),
    )
    .item(
        MacMenuItem::new("copy", copy.history_copy)
            .icon(&MacIcon::CHECKMARK)
            .on_select(move |st: &mut ShotHistoryState| {
                st.close_item_menu();
                if let Some(cb) = &st.callbacks.on_copy {
                    cb(&id_copy);
                }
            }),
    )
    .item(
        MacMenuItem::new("pin", copy.history_pin)
            .icon(&MacIcon::PIN)
            .on_select(move |st: &mut ShotHistoryState| {
                st.close_item_menu();
                if let Some(cb) = &st.callbacks.on_pin {
                    cb(&id_pin);
                }
            }),
    )
    .separator()
    .item(
        MacMenuItem::new("delete", copy.history_delete)
            .icon(&MacIcon::TRASH)
            .destructive(true)
            .on_select(move |st: &mut ShotHistoryState| {
                st.close_item_menu();
                if let Some(cb) = &st.callbacks.on_delete {
                    cb(&id_del);
                }
            }),
    )
}

pub(super) fn build_history_context_menu(
    state: &ShotHistoryState,
    target_id: &str,
    theme: &MacTheme,
) -> El {
    let copy = shot_copy(state.locale);
    let (raw_x, raw_y) = state.menu_pos_dip;
    let max_x = (state.panel_width_dip - HISTORY_MENU_W_DIP - HISTORY_MENU_MARGIN_DIP)
        .max(HISTORY_MENU_MARGIN_DIP);
    let max_y = (state.panel_height_dip - HISTORY_MENU_EST_H_DIP - HISTORY_MENU_MARGIN_DIP)
        .max(HISTORY_MENU_MARGIN_DIP);
    let mx = raw_x.clamp(HISTORY_MENU_MARGIN_DIP, max_x);
    let my = raw_y.clamp(HISTORY_MENU_MARGIN_DIP, max_y);

    let base_menu = MacMenu::new()
        .key("shot-history-context-menu")
        .item_key_prefix("shot-hist-ctx")
        .width(HISTORY_MENU_W_DIP)
        .min_width(HISTORY_MENU_W_DIP)
        .max_width(HISTORY_MENU_W_DIP)
        .no_shadow_margin()
        .liquid_glass(!state.reduce_transparency && state.surface_style.is_liquid_glass())
        .animated(false);
    let menu = if find_is_recording_by_id(state, target_id) {
        append_recording_menu_items(base_menu, target_id, copy)
    } else {
        append_image_menu_items(base_menu, target_id, copy)
    }
    .build(theme);

    let dismiss_backdrop = el()
        .key("shot-history-menu-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .hit()
        .on_press(|st: &mut ShotHistoryState| {
            st.close_item_menu();
        })
        .on_secondary_press(|st: &mut ShotHistoryState, _press: PointerPress, _tx: &mut Tx| {
            st.close_item_menu();
        });

    el().key("shot-history-menu-layer")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(dismiss_backdrop)
        .child(
            el().absolute(mx, my)
                .transition(Transition::none())
                .motion(Spring::NONE)
                .child(menu),
        )
}
