//! Borderless floating pinned screenshot window view for NanoShot (RustPin-enhanced).

use macos_kit::chrome::MacToolbarGroup;
use macos_kit::chrome::window::mac_toolbar_group_button;
use macos_kit::icons::MacIcon;
use macos_kit::materials::{ShadowElevation, apply_elevation_shadow_level};
use macos_kit::overlays::{MacMenu, MacMenuItem};
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{El, Spring, SurfaceFit, Tx, el, icon, row, text};

use shell_ui::colors::shot_palette;

use super::copy::shot_copy;
use super::state::{ShotPinState, build_shot_theme};

const PIN_CORNER_RADIUS_DIP: f32 = 12.0;

fn build_pin_hover_bar(state: &ShotPinState, theme: &MacTheme) -> El {
    let copy = shot_copy(state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let opacity_text = format!("{}%", state.opacity_percent.clamp(10, 100));
    let zoom_text = format!("{}%", state.zoom_percent.clamp(20, 500));

    let label_pill = |key: &str, value: String| {
        row()
            .key(key)
            .h(20.0)
            .px(6.0)
            .center()
            .radius(10.0)
            .child(
                text(value)
                    .font(MacTypography::single_line(MacTextRole::Caption2, true).tabular_nums())
                    .color(pal.text_secondary),
            )
    };

    let fold_label = if state.folded {
        copy.pin_unfold
    } else {
        copy.pin_fold
    };

    let mut bar = MacToolbarGroup::new()
        .key("shot-pin-hover-toolbar")
        .height(28.0)
        .item(mac_toolbar_group_button(
            "shot-pin-btn-edit",
            &MacIcon::PENCIL,
            copy.pin_edit,
            false,
            |st: &mut ShotPinState, _tx: &mut Tx| {
                if let Some(cb) = &st.callbacks.on_reannotate {
                    cb();
                }
            },
            theme,
        ))
        .item(mac_toolbar_group_button(
            "shot-pin-btn-ocr",
            &MacIcon::OCR_TEXT_VIEWFINDER,
            copy.pin_ocr,
            false,
            |st: &mut ShotPinState, _tx: &mut Tx| {
                if let Some(cb) = &st.callbacks.on_ocr {
                    cb();
                }
            },
            theme,
        ))
        .item(mac_toolbar_group_button(
            "shot-pin-btn-rotate",
            &MacIcon::ROTATE_CW,
            copy.pin_rotate_cw,
            false,
            |st: &mut ShotPinState, _tx: &mut Tx| {
                if let Some(cb) = &st.callbacks.on_rotate_cw {
                    cb();
                }
            },
            theme,
        ))
        .item(mac_toolbar_group_button(
            "shot-pin-btn-flip",
            &MacIcon::FLIP_HORIZONTAL,
            copy.pin_flip_h,
            false,
            |st: &mut ShotPinState, _tx: &mut Tx| {
                if let Some(cb) = &st.callbacks.on_flip_h {
                    cb();
                }
            },
            theme,
        ))
        .item(mac_toolbar_group_button(
            "shot-pin-btn-fold",
            &MacIcon::FOLD_COLLAPSE,
            fold_label,
            state.folded,
            |st: &mut ShotPinState, _tx: &mut Tx| {
                if let Some(cb) = &st.callbacks.on_toggle_fold {
                    cb();
                }
            },
            theme,
        ));

    if state.width_dip >= 260.0 {
        bar = bar
            .separator()
            .item(label_pill("shot-pin-opacity-tag", opacity_text))
            .item(label_pill("shot-pin-zoom-tag", zoom_text));
    }

    let built = bar
        .separator()
        .item(mac_toolbar_group_button(
            "shot-pin-btn-copy",
            &MacIcon::CHECKMARK,
            copy.pin_copy,
            false,
            |st: &mut ShotPinState, _tx: &mut Tx| {
                if let Some(cb) = &st.callbacks.on_copy {
                    cb();
                }
            },
            theme,
        ))
        .item(mac_toolbar_group_button(
            "shot-pin-btn-close",
            &MacIcon::XMARK,
            copy.pin_close,
            false,
            |st: &mut ShotPinState, _tx: &mut Tx| {
                if let Some(cb) = &st.callbacks.on_close {
                    cb();
                }
            },
            theme,
        ))
        .build(theme)
        .motion(Spring::NONE)
        .hover_passes_below()
        .on_hover_change(|st: &mut ShotPinState, inside: bool, _tx: &mut Tx| {
            st.bar_hovered = inside;
        });

    row()
        .key("shot-pin-hover-bar-wrap")
        .absolute(0.0, 8.0)
        .w_full()
        .justify_center()
        .motion(Spring::NONE)
        .child(built)
}

fn build_pin_hud(state: &ShotPinState, hud_label: &str) -> El {
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    row()
        .key("shot-pin-hud")
        .pin(None, None, Some(10.0), Some(10.0))
        .h(24.0)
        .px(10.0)
        .center()
        .radius(12.0)
        .continuous_corners()
        .fill(pal.pin_hud_bg)
        .border(1.0, pal.pin_border)
        .a11y_hidden()
        .child(
            text(hud_label.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption1, true).tabular_nums())
                .color(pal.pin_hud_fg),
        )
}

fn build_pin_context_menu(state: &ShotPinState, theme: &MacTheme) -> El {
    let copy = shot_copy(state.locale);
    let (mx, my) = state.menu_pos_dip;
    let clamped_x = mx.clamp(8.0, (state.width_dip - 208.0).max(8.0));
    let clamped_y = my.clamp(8.0, (state.height_dip - 280.0).max(8.0));
    let fold_label = if state.folded {
        copy.pin_unfold
    } else {
        copy.pin_fold
    };

    let menu = MacMenu::new()
        .key("shot-pin-context-menu")
        .item_key_prefix("shot-pin-menu")
        .no_shadow_margin()
        .min_width(200.0)
        .item(
            MacMenuItem::new("copy", copy.pin_copy)
                .icon(&MacIcon::CHECKMARK)
                .on_select(|st: &mut ShotPinState| {
                    st.menu_open = false;
                    if let Some(cb) = &st.callbacks.on_copy {
                        cb();
                    }
                }),
        )
        .item(
            MacMenuItem::new("save", copy.pin_save_as)
                .icon(&MacIcon::FLOPPY_SAVE)
                .on_select(|st: &mut ShotPinState| {
                    st.menu_open = false;
                    if let Some(cb) = &st.callbacks.on_save {
                        cb();
                    }
                }),
        )
        .separator()
        .item(
            MacMenuItem::new("ocr", copy.pin_ocr)
                .icon(&MacIcon::OCR_TEXT_VIEWFINDER)
                .on_select(|st: &mut ShotPinState| {
                    st.menu_open = false;
                    if let Some(cb) = &st.callbacks.on_ocr {
                        cb();
                    }
                }),
        )
        .item(
            MacMenuItem::new("reannotate", copy.pin_edit)
                .icon(&MacIcon::PENCIL)
                .on_select(|st: &mut ShotPinState| {
                    st.menu_open = false;
                    if let Some(cb) = &st.callbacks.on_reannotate {
                        cb();
                    }
                }),
        )
        .separator()
        .item(
            MacMenuItem::new("rotate-cw", copy.pin_rotate_cw)
                .icon(&MacIcon::ROTATE_CW)
                .on_select(|st: &mut ShotPinState| {
                    st.menu_open = false;
                    if let Some(cb) = &st.callbacks.on_rotate_cw {
                        cb();
                    }
                }),
        )
        .item(
            MacMenuItem::new("flip-h", copy.pin_flip_h)
                .icon(&MacIcon::FLIP_HORIZONTAL)
                .on_select(|st: &mut ShotPinState| {
                    st.menu_open = false;
                    if let Some(cb) = &st.callbacks.on_flip_h {
                        cb();
                    }
                }),
        )
        .item(
            MacMenuItem::new("fold", fold_label)
                .icon(&MacIcon::FOLD_COLLAPSE)
                .on_select(|st: &mut ShotPinState| {
                    st.menu_open = false;
                    if let Some(cb) = &st.callbacks.on_toggle_fold {
                        cb();
                    }
                }),
        )
        .item(
            MacMenuItem::new("click-through", copy.pin_click_through)
                .icon(&MacIcon::EYE_SLASH)
                .on_select(|st: &mut ShotPinState| {
                    st.menu_open = false;
                    if let Some(cb) = &st.callbacks.on_toggle_click_through {
                        cb();
                    }
                }),
        )
        .item(
            MacMenuItem::new("reset-zoom", copy.pin_reset_zoom)
                .icon(&MacIcon::REFRESH)
                .on_select(|st: &mut ShotPinState| {
                    st.menu_open = false;
                    st.zoom_percent = 100;
                    if let Some(cb) = &st.callbacks.on_reset_zoom {
                        cb();
                    }
                }),
        )
        .separator()
        .item(
            MacMenuItem::new("close", copy.pin_close)
                .icon(&MacIcon::XMARK)
                .destructive(true)
                .on_select(|st: &mut ShotPinState| {
                    st.menu_open = false;
                    if let Some(cb) = &st.callbacks.on_close {
                        cb();
                    }
                }),
        )
        .build(theme);

    el().key("shot-pin-menu-anchor")
        .absolute(clamped_x, clamped_y)
        .child(menu)
}

/// Renders a borderless floating pinned screenshot window with hover Liquid Glass controls,
/// RustPin blue-glow or soft-gray shadow, fold/click-through indicators, zoom/opacity HUD
/// capsule, and right-click context menu.
pub fn shot_pin_view(state: &ShotPinState) -> El {
    let theme = build_shot_theme(state.theme_dark, state.reduce_transparency, state.locale);
    let pal = shot_palette(state.theme_dark, state.reduce_transparency);
    let w = state.width_dip.max(72.0);
    let h = state.height_dip.max(64.0);
    let alpha = (state.opacity_percent.clamp(10, 100) as f32) / 100.0;
    let border_color = if state.glow_shadow && state.keep_shadow {
        pal.pin_glow_border
    } else {
        pal.pin_border
    };

    let mut image_layer = el()
        .key("shot-pin-image-clip")
        .absolute(0.0, 0.0)
        .size(w, h)
        .radius(PIN_CORNER_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(PIN_CORNER_RADIUS_DIP)
        .fill(pal.card_thumb_fallback)
        .border(if state.glow_shadow && state.keep_shadow { 1.5 } else { 1.0 }, border_color);

    if let Some(px) = &state.image_pixels {
        image_layer = image_layer.child(
            el().key("shot-pin-image-pixels")
                .absolute(0.0, 0.0)
                .size(w, h)
                .pixels_fit(px, SurfaceFit::Fill)
                .a11y_hidden(),
        );
    }

    let mut surface = el()
        .key("shot-pin-surface")
        .size(w, h)
        .radius(PIN_CORNER_RADIUS_DIP)
        .continuous_corners()
        .motion(Spring::NONE)
        .hit()
        .hover_passes_below()
        .on_secondary_press_local(|st: &mut ShotPinState, pt, _tx: &mut Tx| {
            st.menu_pos_dip = (pt.x, pt.y);
            st.menu_open = !st.menu_open;
        })
        .child(image_layer);

    if state.keep_shadow {
        surface = apply_elevation_shadow_level(surface, &theme, ShadowElevation::WindowActive);
    }
    if alpha < 0.999 {
        surface = surface.layer_opacity(alpha);
    }

    let mut root = el()
        .key("shot-pin-root")
        .size(w, h)
        .motion(Spring::NONE)
        .hit()
        .on_hover_change(|st: &mut ShotPinState, inside: bool, _tx: &mut Tx| {
            st.hovered = inside;
            if !inside {
                st.bar_hovered = false;
            }
        })
        .child(surface);

    if state.click_through {
        let copy = shot_copy(state.locale);
        root = root.child(
            row()
                .key("shot-pin-click-through-badge")
                .pin(Some(8.0), None, None, Some(8.0))
                .h(20.0)
                .px(7.0)
                .gap(4.0)
                .center_y()
                .radius(10.0)
                .fill(pal.pin_hud_bg)
                .border(1.0, pal.pin_glow_border)
                .a11y_hidden()
                .child(icon(&MacIcon::EYE_SLASH, 10.0).color(pal.accent))
                .child(
                    text(copy.pin_click_through)
                        .font(MacTypography::single_line(MacTextRole::Caption2, true))
                        .color(pal.pin_hud_fg),
                ),
        );
    }

    if state.hovered && !state.folded {
        root = root.child(build_pin_hover_bar(state, &theme));
    }
    if let Some(hud) = state.hud_text.as_deref().filter(|s| !s.is_empty()) {
        root = root.child(build_pin_hud(state, hud));
    }
    if state.menu_open {
        root = root.child(build_pin_context_menu(state, &theme));
    }

    root
}
