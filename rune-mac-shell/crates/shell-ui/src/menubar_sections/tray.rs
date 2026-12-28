use std::collections::HashMap;
use std::sync::Arc;

use rune::{
    Anim, Color, Drag, El, Icon, Phase, Shadow, Spring, SurfaceFit, TextStyle, Transition, Tx,
    el, icon, row, text,
};

use crate::colors::{
    fallback_monogram, lerp_color,
    menubar_tray_press_border, menubar_tray_press_fill,
};
use crate::i18n::I18nStrings;
use crate::motion::GLASS_PRESS_PILL_SCALE;
use crate::state::{MenuBarState, TrayClickEvent, TrayIconViewItem};
use crate::tokens::{
    MENUBAR_HIGHLIGHT_RADIUS_DIP, MENUBAR_TRAY_CHEVRON_W_DIP, MENUBAR_TRAY_DIVIDER_ALPHA,
    MENUBAR_TRAY_DIVIDER_H_DIP, MENUBAR_TRAY_DIVIDER_W_DIP, MENUBAR_TRAY_DRAG_LIFT_SCALE,
    MENUBAR_TRAY_DRAG_SHADOW_ALPHA, MENUBAR_TRAY_DRAG_SHADOW_BLUR_DIP,
    MENUBAR_TRAY_DRAG_SHADOW_OFFSET_Y_DIP, MENUBAR_TRAY_EMPTY_DROP_ZONE_ACTIVE_ALPHA,
    MENUBAR_TRAY_EMPTY_DROP_ZONE_ALPHA, MENUBAR_TRAY_EMPTY_DROP_ZONE_BORDER_ALPHA,
    MENUBAR_TRAY_EMPTY_DROP_ZONE_RADIUS_DIP, MENUBAR_TRAY_ITEM_H_DIP,
    MENUBAR_TRAY_ITEM_W_DIP,
};
use crate::tray_strip::{TrayDragPreviewLayout, TrayDragSession, TrayStripGeometry, TrayZone};

use super::{palette, scale_color_alpha};

/// Chevron left icon to expand hidden tray icons.
static CHEVRON_LEFT_ICON: Icon = Icon {
    name: "menubar-chevron-left",
    view: 12.0,
    body: r#"<path d="M7.8 2.4L4.2 6l3.6 3.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Chevron right icon to collapse expanded tray icons.
static CHEVRON_RIGHT_ICON: Icon = Icon {
    name: "menubar-chevron-right",
    view: 12.0,
    body: r#"<path d="M4.2 2.4L7.8 6l-3.6 3.6" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

/// Rounded tray Icon Collection glyph (4 crisp circular icons inside a subtle rounded frame).
static TRAY_COLLECTION_ICON: Icon = Icon {
    name: "menubar-tray-collection",
    view: 16.0,
    body: r#"<rect x="1.6" y="1.6" width="12.8" height="12.8" rx="3.4" fill="none" stroke="currentColor" stroke-width="1.25" opacity="0.72"/><circle cx="5.6" cy="5.6" r="1.45" fill="currentColor"/><circle cx="10.4" cy="5.6" r="1.45" fill="currentColor"/><circle cx="5.6" cy="10.4" r="1.45" fill="currentColor"/><circle cx="10.4" cy="10.4" r="1.45" fill="currentColor"/>"#,
};

struct TrayThemeColors {
    light_blend: f32,
    fg_alpha: f32,
    reduce_motion: bool,
    press_motion: (Anim, Anim),
    primary: Color,
    secondary: Color,
    monogram_bg: Color,
    hover_bg: Color,
    press_bg: Color,
    press_border: Color,
    active_bg: Color,
    active_border: Color,
}

impl TrayThemeColors {
    #[allow(clippy::too_many_arguments)]
    fn new(
        light_blend: f32,
        primary: Color,
        secondary: Color,
        hover_bg: Color,
        active_bg: Color,
        active_border: Color,
        fg_alpha: f32,
        reduce_motion: bool,
        press_motion: (Anim, Anim),
    ) -> Self {
        Self {
            light_blend,
            fg_alpha,
            reduce_motion,
            press_motion,
            primary,
            secondary,
            monogram_bg: scale_color_alpha(
                lerp_color(
                    Color::WHITE.alpha(0.14),
                    palette::tray_monogram_light_bg(),
                    light_blend,
                ),
                fg_alpha,
            ),
            hover_bg,
            press_bg: lerp_color(
                menubar_tray_press_fill(true),
                menubar_tray_press_fill(false),
                light_blend,
            ),
            press_border: lerp_color(
                menubar_tray_press_border(true),
                menubar_tray_press_border(false),
                light_blend,
            ),
            active_bg,
            active_border,
        }
    }
}

fn tray_icon_glyph(
    item: &TrayIconViewItem,
    monogram_bg: Color,
    secondary: Color,
    fg_alpha: f32,
) -> Option<El> {
    if item.is_effectively_blank() {
        // Intentional transparent blink-off frame or 1200ms Ghost-Hold frame:
        // skip submitting BOTH the icon image primitive AND any monogram fallback badge.
        // The parent fixed-width `row()` preserves exact slot width (0.0 px horizontal jitter).
        return None;
    }
    if item.has_icon {
        // Render native real-time `TRAYDATA.hIcon` bitmap 1:1 with subtle continuous squircle clip.
        let base = el()
            .key("glyph-img")
            .size(16.0, 16.0)
            .radius(3.5)
            .continuous_corners()
            .clip_rounded(3.5)
            .pixels_fit(&item.icon, SurfaceFit::Fit);
        Some(if (fg_alpha - 1.0).abs() > 1e-3 {
            base.opacity(fg_alpha)
        } else {
            base
        })
    } else {
        Some(
            el().key("glyph-monogram")
                .size(16.0, 16.0)
                .center()
                .radius(4.0)
                .motion(Spring::NONE)
                .transition(Transition::none())
                .fill(monogram_bg)
                .child(
                    text(fallback_monogram(&item.tooltip, &item.id))
                        .motion(Spring::NONE)
                        .transition(Transition::none())
                        .font(TextStyle::new(9.5, 650.0))
                        .color(secondary),
                ),
        )
    }
}

fn tray_empty_drop_zone(
    key: &'static str,
    width: f32,
    height: f32,
    light_blend: f32,
    highlighted: bool,
    opacity: f32,
) -> El {
    let fill_alpha = if highlighted {
        MENUBAR_TRAY_EMPTY_DROP_ZONE_ACTIVE_ALPHA
    } else {
        MENUBAR_TRAY_EMPTY_DROP_ZONE_ALPHA
    };
    let fill_color = lerp_color(
        Color::WHITE.alpha(fill_alpha),
        Color::BLACK.alpha(fill_alpha),
        light_blend,
    );
    let border_color = lerp_color(
        Color::WHITE.alpha(MENUBAR_TRAY_EMPTY_DROP_ZONE_BORDER_ALPHA),
        Color::BLACK.alpha(MENUBAR_TRAY_EMPTY_DROP_ZONE_BORDER_ALPHA),
        light_blend,
    );
    let mut zone = el()
        .key(key)
        .size(width, height)
        .radius(MENUBAR_TRAY_EMPTY_DROP_ZONE_RADIUS_DIP)
        .continuous_corners()
        .motion(Spring::NONE)
        .transition(Transition::none())
        .fill(fill_color)
        .border(1.0, border_color)
        .inert();
    if opacity < 1.0 {
        zone = zone.opacity(opacity);
    }
    zone
}

fn build_tray_chevron(
    chev_rect: [f32; 4],
    expanded: bool,
    strings: &'static I18nStrings,
    geom: &TrayStripGeometry,
    colors: &TrayThemeColors,
) -> El {
    row()
        .key("menubar-tray-chevron")
        .role("button")
        .label(if expanded {
            strings.menubar_tray_collapse
        } else {
            strings.menubar_tray_expand
        })
        .size(MENUBAR_TRAY_CHEVRON_W_DIP, MENUBAR_TRAY_ITEM_H_DIP)
        .absolute(chev_rect[0] - geom.left_edge, chev_rect[1])
        .center()
        .radius(MENUBAR_HIGHLIGHT_RADIUS_DIP)
        .continuous_corners()
        .fill(Color::TRANSPARENT)
        .hover_scale(if colors.reduce_motion { 1.0 } else { 1.05 })
        .press_fill(colors.press_bg)
        .border(1.0, Color::TRANSPARENT)
        .press_border(colors.press_border)
        .press_scale(if colors.reduce_motion {
            1.0
        } else {
            GLASS_PRESS_PILL_SCALE
        })
        .press_motion(colors.press_motion.0, colors.press_motion.1)
        .no_focus_ring()
        .on_layout_tx(|state: &mut MenuBarState, rect: [f32; 4], tx: &mut Tx| {
            if rect[2] > 0.0 {
                state.tray_chevron_rect = Some(rect);
                if let Some(cb) = &state.callbacks.on_tray_rect {
                    cb(None, rect);
                }
            }
            tx.live_only();
        })
        .on_press(|state: &mut MenuBarState, tx: &mut Tx| {
            if state.is_tray_dragging() {
                return;
            }
            if let Some(cmd) = state.toggle_tray_expanded(tx.clock()) {
                state.emit_tray_tooltip_hide_command(cmd);
            }
            tx.instant();
            tx.wake_after(std::time::Duration::ZERO);
        })
        .on_hover_change(|state: &mut MenuBarState, hovered: bool, tx: &mut Tx| {
            tx.live_only();
            if hovered && !state.is_tray_dragging() {
                if let Some(move_cb) = &state.callbacks.on_tray_pointer_move {
                    move_cb(None);
                }
                if let Some(cmd) = state.tray_tooltip.leave_zone() {
                    state.emit_tray_tooltip_hide_command(cmd);
                }
            }
        })
        .child(
            icon(
                if expanded {
                    &CHEVRON_RIGHT_ICON
                } else {
                    &CHEVRON_LEFT_ICON
                },
                10.5,
            )
            .motion(Spring::NONE)
            .transition(Transition::none())
            .color(colors.secondary),
        )
}

fn build_tray_collection_button(
    coll_rect: [f32; 4],
    open: bool,
    overflow_ids: Arc<[String]>,
    strings: &'static I18nStrings,
    geom: &TrayStripGeometry,
    colors: &TrayThemeColors,
) -> El {
    let ids_layout = Arc::clone(&overflow_ids);
    let ids_press = overflow_ids;
    row()
        .key("menubar-tray-collection")
        .role("button")
        .label(strings.menubar_tray_collection)
        .size(coll_rect[2], coll_rect[3])
        .absolute(coll_rect[0] - geom.left_edge, coll_rect[1])
        .center()
        .radius(MENUBAR_HIGHLIGHT_RADIUS_DIP)
        .continuous_corners()
        .fill(if open {
            colors.active_bg
        } else {
            Color::TRANSPARENT
        })
        .hover(if open {
            colors.active_bg
        } else {
            colors.hover_bg
        })
        .hover_scale(if colors.reduce_motion { 1.0 } else { 1.05 })
        .press_fill(colors.press_bg)
        .border(
            1.0,
            if open {
                colors.active_border
            } else {
                Color::TRANSPARENT
            },
        )
        .press_border(colors.press_border)
        .press_scale(if colors.reduce_motion {
            1.0
        } else {
            GLASS_PRESS_PILL_SCALE
        })
        .press_motion(colors.press_motion.0, colors.press_motion.1)
        .no_focus_ring()
        .on_layout_tx(move |state: &mut MenuBarState, rect: [f32; 4], tx: &mut Tx| {
            if rect[2] > 0.0 {
                state.tray_collection_rect = Some(rect);
                if let Some(cb) = &state.callbacks.on_tray_collection_rect {
                    cb(Some(rect), ids_layout.as_ref());
                }
            }
            tx.live_only();
        })
        .on_press(move |state: &mut MenuBarState, tx: &mut Tx| {
            tx.live_only();
            if state.is_tray_dragging() {
                return;
            }
            let _ = state.on_tray_mouse_button_down();
            if let Some(rect) = state.tray_collection_rect
                && let Some(cb) = &state.callbacks.on_tray_collection_click
            {
                cb(rect, ids_press.as_ref());
            }
        })
        .on_hover_change(|state: &mut MenuBarState, hovered: bool, tx: &mut Tx| {
            tx.live_only();
            if hovered && !state.is_tray_dragging() {
                if let Some(move_cb) = &state.callbacks.on_tray_pointer_move {
                    move_cb(None);
                }
                if let Some(cmd) = state.tray_tooltip.leave_zone() {
                    state.emit_tray_tooltip_hide_command(cmd);
                }
            }
        })
        .child(
            icon(&TRAY_COLLECTION_ICON, 14.0)
                .motion(Spring::NONE)
                .transition(Transition::none())
                .color(if open {
                    colors.primary
                } else {
                    colors.secondary
                }),
        )
}

struct TrayStripRenderCtx<'a> {
    s: &'a MenuBarState,
    progress: f32,
    geom: &'a TrayStripGeometry,
    active_drag: Option<&'a TrayDragSession>,
    drag_preview: Option<&'a TrayDragPreviewLayout>,
    items_by_id: Option<&'a HashMap<&'a str, &'a TrayIconViewItem>>,
    colors: &'a TrayThemeColors,
}

fn build_collapsible_tray_viewport(
    ctx: &TrayStripRenderCtx<'_>,
    collapsible_items: &[&TrayIconViewItem],
) -> El {
    let TrayStripRenderCtx {
        s,
        progress,
        geom,
        active_drag,
        drag_preview,
        items_by_id,
        colors,
    } = *ctx;
    let pitch = MENUBAR_TRAY_ITEM_W_DIP + crate::tokens::tray_gap();
    let clip_w = if active_drag.is_some() && progress >= 0.99 {
        geom.viewport_w
    } else {
        (geom.collapsible_clip_right - geom.viewport_x).max(0.0)
    };

    let effective_clip_w = clip_w.min(geom.viewport_w);
    let mut coll_clip = el()
        .key("menubar-tray-overflow-viewport")
        .absolute(geom.viewport_x - geom.left_edge, 0.0)
        .w(effective_clip_w)
        .h(MENUBAR_TRAY_ITEM_H_DIP)
        .clip_rounded(0.0)
        .transition(Transition::none());

    if let Some(empty_c) = geom.empty_collapsible_zone {
        let highlighted =
            active_drag.is_some_and(|sess| sess.target_zone == TrayZone::Collapsible);
        coll_clip = coll_clip.child(
            tray_empty_drop_zone(
                "menubar-tray-empty-collapsible",
                empty_c[2],
                empty_c[3],
                colors.light_blend,
                highlighted,
                progress,
            )
            .absolute(empty_c[0] - geom.viewport_x, empty_c[1]),
        );
    }

    if let (Some(sess), Some(preview), Some(items_by_id)) = (active_drag, drag_preview, items_by_id) {
        for id in &sess.rest_collapsible_ids {
            let Some(&item) = items_by_id.get(id.as_str()) else {
                continue;
            };
            let rel_x = s
                .tray_slot_springs
                .get(id)
                .map(|sp| sp.pos)
                .or_else(|| preview.item_target_x.get(id).copied())
                .unwrap_or(geom.viewport_x);
            let local_x = rel_x - geom.viewport_x;
            let mut btn = tray_item_button(item, colors)
                .absolute(local_x, 0.0)
                .transition(Transition::none());
            if progress < 1.0 {
                btn = btn.opacity(progress);
            }
            coll_clip = coll_clip.child(btn);
        }
        // Keep the dragged collapsible item mounted at its exact tree path (hidden) so
        // Rune's active `on_drag` handler never drops mid-gesture when crossing `│`.
        if sess.origin_zone == TrayZone::Collapsible
            && let Some(&drag_item) = items_by_id.get(sess.id.as_str())
        {
            coll_clip = coll_clip.child(
                tray_item_button(drag_item, colors)
                    .absolute(0.0, 0.0)
                    .opacity(0.0)
                    .transition(Transition::none()),
            );
        }
    } else if geom.island_skip_rel.is_some() {
        for (item, r) in collapsible_items.iter().zip(geom.overflow.iter()) {
            let local_x = r[0] - geom.viewport_x;
            if local_x < -0.5 || local_x >= clip_w {
                continue;
            }
            let mut btn = tray_item_button(item, colors)
                .absolute(local_x, r[1])
                .transition(Transition::none());
            if progress < 1.0 {
                btn = btn.opacity(progress);
            }
            coll_clip = coll_clip.child(btn);
        }
    } else {
        for (j, item) in collapsible_items.iter().enumerate() {
            let local_x = (j as f32) * pitch;
            if local_x >= clip_w {
                break;
            }
            let mut btn = tray_item_button(item, colors)
                .absolute(local_x, 0.0)
                .transition(Transition::none());
            if progress < 1.0 {
                btn = btn.opacity(progress);
            }
            coll_clip = coll_clip.child(btn);
        }
    }

    coll_clip
}

fn build_tray_divider(
    s: &MenuBarState,
    progress: f32,
    geom: &TrayStripGeometry,
    active_drag: Option<&TrayDragSession>,
    drag_preview: Option<&TrayDragPreviewLayout>,
    colors: &TrayThemeColors,
) -> Option<El> {
    let divider_rect = if let (Some(_sess), Some(preview)) = (active_drag, drag_preview) {
        let div_x = s
            .tray_divider_spring
            .map(|sp| sp.pos)
            .or(preview.divider_target_x);
        div_x.map(|x| {
            [
                x,
                (MENUBAR_TRAY_ITEM_H_DIP - MENUBAR_TRAY_DIVIDER_H_DIP) * 0.5,
                MENUBAR_TRAY_DIVIDER_W_DIP,
                MENUBAR_TRAY_DIVIDER_H_DIP,
            ]
        })
    } else {
        geom.divider
    };
    let div = divider_rect?;
    let div_alpha =
        (MENUBAR_TRAY_DIVIDER_ALPHA * progress.clamp(0.0, 1.0) * colors.fg_alpha).clamp(0.0, 1.0);
    if div_alpha <= 1e-4 {
        return None;
    }
    let div_color = lerp_color(
        Color::WHITE.alpha(div_alpha),
        Color::BLACK.alpha(div_alpha),
        colors.light_blend,
    );
    Some(
        el().key("menubar-tray-divider")
            .absolute(div[0] - geom.left_edge, div[1])
            .size(div[2], div[3])
            .motion(Spring::NONE)
            .transition(Transition::none())
            .fill(div_color)
            .inert(),
    )
}

fn build_tray_drag_ghost(
    drag_item: &TrayIconViewItem,
    geom: &TrayStripGeometry,
    preview: &TrayDragPreviewLayout,
    colors: &TrayThemeColors,
) -> El {
    let lift_scale = if colors.reduce_motion {
        1.0
    } else {
        MENUBAR_TRAY_DRAG_LIFT_SCALE
    };
    let ghost_x = preview.drag_center_x - MENUBAR_TRAY_ITEM_W_DIP * 0.5 - geom.left_edge;
    let mut ghost = row()
        .key("menubar-tray-drag-ghost")
        .size(MENUBAR_TRAY_ITEM_W_DIP, MENUBAR_TRAY_ITEM_H_DIP)
        .absolute(ghost_x, 0.0)
        .center()
        .origin(0.5, 0.5)
        .scale(lift_scale)
        .radius(MENUBAR_HIGHLIGHT_RADIUS_DIP)
        .continuous_corners()
        .fill(colors.press_bg)
        .border(1.0, colors.press_border)
        .box_shadow(Shadow::core_animation(
            0.0,
            MENUBAR_TRAY_DRAG_SHADOW_OFFSET_Y_DIP,
            MENUBAR_TRAY_DRAG_SHADOW_BLUR_DIP,
            Color::BLACK.alpha(MENUBAR_TRAY_DRAG_SHADOW_ALPHA),
        ))
        .motion(Spring::NONE)
        .transition(Transition::none())
        .inert();
    if let Some(glyph) = tray_icon_glyph(
        drag_item,
        colors.monogram_bg,
        colors.secondary,
        colors.fg_alpha,
    ) {
        ghost = ghost.child(glyph);
    }
    ghost
}

fn append_pinned_tray_items(
    mut strip: El,
    ctx: &TrayStripRenderCtx<'_>,
    pinned_items: &[&TrayIconViewItem],
) -> El {
    let TrayStripRenderCtx {
        s,
        geom,
        active_drag,
        drag_preview,
        items_by_id,
        colors,
        ..
    } = *ctx;
    if let (Some(sess), Some(preview), Some(items_by_id)) = (active_drag, drag_preview, items_by_id) {
        for id in &sess.rest_pinned_ids {
            let Some(&item) = items_by_id.get(id.as_str()) else {
                continue;
            };
            let rel_x = s
                .tray_slot_springs
                .get(id)
                .map(|sp| sp.pos)
                .or_else(|| preview.item_target_x.get(id).copied())
                .unwrap_or(geom.pinned_left_edge);
            strip = strip.child(
                tray_item_button(item, colors)
                    .absolute(rel_x - geom.left_edge, 0.0)
                    .transition(Transition::none()),
            );
        }
        // Keep dragged pinned item mounted at its exact tree path (hidden) so Rune's active
        // `on_drag` handler continues receiving Move/Up across the entire MenuBar.
        if sess.origin_zone == TrayZone::Pinned
            && let Some(&drag_item) = items_by_id.get(sess.id.as_str())
        {
            strip = strip.child(
                tray_item_button(drag_item, colors)
                    .absolute(0.0, 0.0)
                    .opacity(0.0)
                    .transition(Transition::none()),
            );
        }

        // Lifted cursor-following drag ghost rendered top-most (`1.12x` scale + soft drop shadow).
        if let Some(&drag_item) = items_by_id.get(sess.id.as_str()) {
            strip = strip.child(build_tray_drag_ghost(drag_item, geom, preview, colors));
        }
    } else {
        for (item, r) in pinned_items.iter().zip(geom.pinned.iter()) {
            strip = strip.child(
                tray_item_button(item, colors).absolute(r[0] - geom.left_edge, r[1]),
            );
        }
    }
    strip
}

#[allow(clippy::too_many_arguments)]
pub(super) fn system_tray_strip(
    s: &MenuBarState,
    collapsible_items: &[&TrayIconViewItem],
    pinned_items: &[&TrayIconViewItem],
    collection_overflow_ids: &[String],
    progress: f32,
    geom: &TrayStripGeometry,
    active_drag: Option<&TrayDragSession>,
    drag_preview: Option<&TrayDragPreviewLayout>,
    strings: &'static I18nStrings,
    light_blend: f32,
    primary: Color,
    secondary: Color,
    hover_bg: Color,
    active_bg: Color,
    active_border: Color,
    fg_alpha: f32,
    reduce_motion: bool,
    press_motion: (Anim, Anim),
) -> El {
    let expanded = s.tray_expanded || active_drag.is_some();
    let colors = TrayThemeColors::new(
        light_blend,
        primary,
        secondary,
        hover_bg,
        active_bg,
        active_border,
        fg_alpha,
        reduce_motion,
        press_motion,
    );
    let has_chevron = geom.chevron.is_some();
    let has_collection_btn = geom.collection_btn.is_some();
    let total_w = geom.total_w();
    let mut strip = el()
        .key("menubar-tray-strip")
        .w(total_w)
        .min_w(total_w)
        .h(MENUBAR_TRAY_ITEM_H_DIP)
        .instant_changes()
        .on_layout_tx(move |state: &mut MenuBarState, rect: [f32; 4], tx: &mut Tx| {
            let mut needs_relayout = false;
            if rect[2] > 0.0 {
                state.tray_strip_rect = Some(rect);
                if state.window_width_dip > 0.0 {
                    let right_w = (state.window_width_dip - (rect[0] + rect[2])).max(0.0);
                    if state
                        .right_of_tray_width_dip
                        .is_none_or(|prev| (prev - right_w).abs() > 0.5)
                    {
                        state.right_of_tray_width_dip = Some(right_w);
                        if state.island_avoidance_span_dip.is_some() {
                            needs_relayout = true;
                        }
                    }
                }
            }
            if !has_chevron
                && state.tray_chevron_rect.take().is_some()
                && let Some(cb) = &state.callbacks.on_tray_rect
            {
                cb(None, [0.0; 4]);
            }
            if !has_collection_btn
                && state.tray_collection_rect.take().is_some()
                && let Some(cb) = &state.callbacks.on_tray_collection_rect
            {
                cb(None, &[]);
            }
            if !needs_relayout {
                tx.live_only();
            }
        })
        .on_hover_change(|state: &mut MenuBarState, hovered: bool, tx: &mut Tx| {
            tx.live_only();
            if !hovered && !state.is_tray_dragging() {
                if let Some(move_cb) = &state.callbacks.on_tray_pointer_move {
                    move_cb(None);
                }
                if let Some(cmd) = state.tray_tooltip.leave_zone() {
                    state.emit_tray_tooltip_hide_command(cmd);
                }
            }
        })
        .on_any_press(|state: &mut MenuBarState, _btn, _ev, tx: &mut Tx| {
            tx.live_only();
            if state.tray_tooltip.hovered().is_some() || state.tray_tooltip.tooltip_visible() {
                let _ = state.on_tray_mouse_button_down();
            }
        });

    if let Some(chev_rect) = geom.chevron {
        strip = strip.child(build_tray_chevron(chev_rect, expanded, strings, geom, &colors));
    }

    if let Some(coll_rect) = geom.collection_btn {
        let overflow_arc: Arc<[String]> = Arc::from(collection_overflow_ids.to_vec());
        strip = strip.child(build_tray_collection_button(
            coll_rect,
            s.tray_collection_open,
            overflow_arc,
            strings,
            geom,
            &colors,
        ));
    }

    let items_by_id_map: Option<HashMap<&str, &TrayIconViewItem>> = active_drag.map(|_| {
        s.tray_items
            .iter()
            .map(|it| (it.id.as_str(), it))
            .collect()
    });

    let ctx = TrayStripRenderCtx {
        s,
        progress,
        geom,
        active_drag,
        drag_preview,
        items_by_id: items_by_id_map.as_ref(),
        colors: &colors,
    };

    if geom.viewport_w > 0.0 {
        strip = strip.child(build_collapsible_tray_viewport(&ctx, collapsible_items));
    }

    // Vertical translucent divider `│` (1px wide, 14 DIP tall, alpha = 0.22), rendered strictly
    // left of `pinned_left_edge` at rest and smoothly spring-displaced during active drag.
    if let Some(div) = build_tray_divider(s, progress, geom, active_drag, drag_preview, &colors) {
        strip = strip.child(div);
    }

    if let Some(empty_p) = geom.empty_pinned_zone {
        let highlighted = active_drag.is_some_and(|sess| sess.target_zone == TrayZone::Pinned);
        strip = strip.child(
            tray_empty_drop_zone(
                "menubar-tray-empty-pinned",
                empty_p[2],
                empty_p[3],
                light_blend,
                highlighted,
                progress,
            )
            .absolute(empty_p[0] - geom.left_edge, empty_p[1]),
        );
    }

    append_pinned_tray_items(strip, &ctx, pinned_items)
}

fn handle_tray_item_drag(id: &str, state: &mut MenuBarState, d: &mut Drag, tx: &mut Tx) {
    let [wx, wy] = d.window_point();
    match d.phase {
        Phase::Down => {
            // Never forward click on pointer-down! Record pending press for 4.0 DIP
            // click-vs-drag disambiguation.
            let _ = state.begin_tray_press(id, wx, wy, d.clicks);
        }
        Phase::Move => {
            if state.update_tray_drag(wx, wy, tx.clock()) {
                tx.wake_after(std::time::Duration::ZERO);
            }
        }
        Phase::Up => {
            if d.cancelled() {
                if state.cancel_tray_drag(tx.clock()) {
                    tx.wake_after(std::time::Duration::ZERO);
                }
            } else {
                let _ = state.finish_tray_press_or_drag(wx, wy, tx.clock());
                if state.tray_animating()
                    || state.tray_peek_animating()
                    || state.tray_reorder_animating()
                {
                    tx.wake_after(std::time::Duration::ZERO);
                }
            }
        }
    }
}

fn tray_item_button(item: &TrayIconViewItem, colors: &TrayThemeColors) -> El {
    let id_shared: Arc<str> = Arc::from(item.id.as_str());
    let id_layout = Arc::clone(&id_shared);
    let id_hover = Arc::clone(&id_shared);
    let id_move = Arc::clone(&id_shared);
    let id_click = Arc::clone(&id_shared);
    let id_right = id_shared;

    let glyph = tray_icon_glyph(item, colors.monogram_bg, colors.secondary, colors.fg_alpha);

    let mut btn = row()
        .key(format!("menubar-tray-item-{}", item.id))
        .role("button")
        .label(if item.tooltip.is_empty() {
            item.id.clone()
        } else {
            item.tooltip.clone()
        })
        .size(MENUBAR_TRAY_ITEM_W_DIP, MENUBAR_TRAY_ITEM_H_DIP)
        .center()
        .radius(MENUBAR_HIGHLIGHT_RADIUS_DIP)
        .continuous_corners()
        .fill(Color::TRANSPARENT)
        .hover_scale(if colors.reduce_motion { 1.0 } else { 1.05 })
        .press_fill(colors.press_bg)
        .border(1.0, Color::TRANSPARENT)
        .press_border(colors.press_border)
        .press_scale(if colors.reduce_motion {
            1.0
        } else {
            GLASS_PRESS_PILL_SCALE
        })
        .press_motion(colors.press_motion.0, colors.press_motion.1)
        .no_focus_ring()
        .on_layout_tx(move |state: &mut MenuBarState, rect: [f32; 4], tx: &mut Tx| {
            if rect[2] > 0.0 && !state.is_tray_item_dragged(id_layout.as_ref()) {
                let anchor_x = rect[0] + rect[2] * 0.5;
                if let Some(slot) = state.tray_anchors.get_mut(id_layout.as_ref()) {
                    *slot = anchor_x;
                } else {
                    state.tray_anchors.insert(id_layout.to_string(), anchor_x);
                }
                let rect_changed = match state.tray_rects.get_mut(id_layout.as_ref()) {
                    Some(slot) => {
                        let changed = (slot[0] - rect[0]).abs() > 0.1
                            || (slot[1] - rect[1]).abs() > 0.1
                            || (slot[2] - rect[2]).abs() > 0.1
                            || (slot[3] - rect[3]).abs() > 0.1;
                        if changed {
                            *slot = rect;
                        }
                        changed
                    }
                    None => {
                        state.tray_rects.insert(id_layout.to_string(), rect);
                        true
                    }
                };
                if rect_changed
                    && let Some(cb) = &state.callbacks.on_tray_rect
                {
                    cb(Some(id_layout.as_ref()), rect);
                }
            }
            tx.live_only();
        })
        .on_hover_change(move |state: &mut MenuBarState, hovered: bool, tx: &mut Tx| {
            tx.live_only();
            if state.is_tray_dragging() {
                return;
            }
            if hovered {
                let now = tx.clock();
                let is_known_flyout = state.is_known_custom_flyout_id(id_hover.as_ref());
                if let Some(cmd) = state
                    .tray_tooltip
                    .enter_with_profile(id_hover.as_ref(), now, is_known_flyout)
                {
                    state.emit_tray_tooltip_hide_command(cmd);
                }
                if let Some(move_cb) = &state.callbacks.on_tray_pointer_move {
                    let anchor = state
                        .tray_anchors
                        .get(id_hover.as_ref())
                        .copied()
                        .unwrap_or(0.0);
                    move_cb(Some((id_hover.as_ref(), anchor)));
                }
                if let Some(deadline) = state.tray_tooltip.next_deadline() {
                    tx.wake_after(std::time::Duration::from_secs_f64((deadline - now).max(0.0)));
                }
            } else {
                state.tray_tooltip.leave_icon(id_hover.as_ref());
            }
        })
        .on_pointer_move_local(move |state: &mut MenuBarState, _pt, tx: &mut Tx| {
            tx.live_only();
            if state.is_tray_dragging() {
                return;
            }
            if let Some(move_cb) = &state.callbacks.on_tray_pointer_move {
                let anchor = state
                    .tray_anchors
                    .get(id_move.as_ref())
                    .copied()
                    .unwrap_or(0.0);
                move_cb(Some((id_move.as_ref(), anchor)));
            }
        })
        .on_drag(move |state: &mut MenuBarState, d: &mut Drag, tx: &mut Tx| {
            handle_tray_item_drag(id_click.as_ref(), state, d, tx);
        })
        .on_secondary_press(move |state: &mut MenuBarState, _pt, tx: &mut Tx| {
            if state.is_tray_dragging() {
                return;
            }
            let _ = state.on_tray_mouse_button_down();
            if let Some(cb) = &state.callbacks.on_tray_click {
                cb(id_right.as_ref(), TrayClickEvent::RightClick);
            }
            if state.clear_tray_item_blinking(id_right.as_ref()) && state.tray_peek_animating() {
                tx.wake_after(std::time::Duration::ZERO);
            }
        });
    if let Some(glyph) = glyph {
        btn = btn.child(glyph);
    }
    btn
}
