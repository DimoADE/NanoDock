//! Smart Stack dual-layer vertical relay animation and external drag-out preview rendering.

use rune::{El, SurfaceFit, TextStyle, col, el, text};
use shell_ui::colors::{
    widget_card_shadow_color, widget_drop_slot_colors, widget_photo_scrim_gradient,
    widget_semantic_color, widget_stack_relay_shell_colors,
};
use shell_ui::surface_material::{SurfaceMaterial, SurfaceShadow};
use shell_ui::widget_renderer::mode_color::{
    ResolvedWidgetPalette, resolve_widget_palette_for_style,
};
use shell_ui::widget_renderer::tokens::STACK_MERGE_DRAG_SCALE;
use shell_ui::widget_renderer::DesktopWidgetItemView;
use shell_widget_ir::{WidgetBackground, WidgetRenderMode};

use super::card::render_entry_or_fault;
use super::{
    DesktopWidgetCardView, DesktopWidgetsState, ExternalWidgetDragPreview, StackRelayTransition,
};

/// Resolves the canonical Dock background material (`SurfaceMaterial::dock`) for a desktop widget
/// card so its Liquid Glass refraction optics (`bezel_width_pt`, `glass_thickness_pt`, `ior`,
/// `frost_radius`, `specular_opacity`, `base_fills`), Frosted fill/rim, and Reduce Transparency
/// matte match the Dock pill 1:1.
pub fn desktop_widget_surface_material(
    state: &DesktopWidgetsState,
    mode: WidgetRenderMode,
) -> SurfaceMaterial {
    let mut card_surface_style = state.surface_style();
    match mode {
        WidgetRenderMode::Clear => card_surface_style.glass_tinted = false,
        WidgetRenderMode::Tinted => card_surface_style.glass_tinted = true,
        WidgetRenderMode::FullColor | WidgetRenderMode::Vibrant => {}
    }
    SurfaceMaterial::dock(card_surface_style, state.dark, state.reduce_transparency)
        .with_dpi_scale(state.dpi_scale)
        .with_shadow(SurfaceShadow::None)
}

/// Resolves palette for `entry` and renders one rounded card face (`w x h`) ready for resting
/// display or stacked dual-layer relay sliding.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_card_face_for_entry(
    state: &DesktopWidgetsState,
    card: &DesktopWidgetCardView,
    entry: &DesktopWidgetItemView,
    mode: WidgetRenderMode,
    hovered: bool,
    w: f32,
    h: f32,
    outer_r: f32,
) -> (ResolvedWidgetPalette, El) {
    let bg = entry
        .tree
        .as_ref()
        .map(|t| &t.background)
        .unwrap_or(&WidgetBackground::SystemGlass);
    let local_photo = match bg {
        WidgetBackground::LocalPhoto {
            path, scrim_alpha, ..
        } if mode == WidgetRenderMode::FullColor => {
            state.photo_cache.get(path).map(|px| (px, *scrim_alpha))
        }
        _ => None,
    };
    let use_dock_material = state.card_style.is_liquid_glass() && local_photo.is_none();
    let palette_bg = if use_dock_material {
        &WidgetBackground::SystemGlass
    } else {
        bg
    };
    let palette = resolve_widget_palette_for_style(
        palette_bg,
        mode,
        state.card_style,
        &entry.widget_id,
        state.dark,
        state.reduce_transparency,
        hovered,
        state.aod_mode,
    );
    let body = render_entry_or_fault(state, card, entry, &palette);
    let rim_w = if state.card_style.is_liquid_glass() || mode == WidgetRenderMode::Clear || hovered
    {
        1.2
    } else {
        1.0
    };
    let face = if let Some((px, scrim_alpha)) = local_photo {
        let (scrim_top, scrim_bot) = widget_photo_scrim_gradient(scrim_alpha);
        el().w(w)
            .h(h)
            .radius(outer_r)
            .continuous_corners()
            .clip_rounded(outer_r)
            .border_gradient(rim_w, palette.rim_top, palette.rim_bottom)
            .child(
                el().absolute(0.0, 0.0)
                    .size(w, h)
                    .pixels_fit(px, SurfaceFit::Fill),
            )
            .child(
                el().absolute(0.0, 0.0)
                    .size(w, h)
                    .gradient(scrim_top, scrim_bot),
            )
            .child(el().absolute(0.0, 0.0).size(w, h).child(body))
    } else if use_dock_material {
        // Mirror `shell-ui/src/dock.rs` (`build_dock_glass_pill`): render the unmodified
        // `SurfaceMaterial::dock` background plate as an independent leaf `El`, then layer the
        // rounded-clipped widget content as a sibling on top.
        let glass_plate = desktop_widget_surface_material(state, mode).apply(
            el().key(format!("w{}-e{}-glass-plate", card.card_id, entry.instance_id))
                .absolute(0.0, 0.0)
                .size(w, h)
                .radius(outer_r)
                .continuous_corners(),
        );
        let clipped_body = col()
            .absolute(0.0, 0.0)
            .size(w, h)
            .radius(outer_r)
            .continuous_corners()
            .clip_rounded(outer_r)
            .child(body);
        el().w(w)
            .h(h)
            .radius(outer_r)
            .continuous_corners()
            .child(glass_plate)
            .child(clipped_body)
    } else {
        col()
            .w(w)
            .h(h)
            .radius(outer_r)
            .continuous_corners()
            .clip_rounded(outer_r)
            .gradient(palette.bg_top, palette.bg_bottom)
            .border_gradient(rim_w, palette.rim_top, palette.rim_bottom)
            .child(body)
    };
    (palette, face)
}

/// Renders an Apple Smart Stack vertical relay transition: outer Liquid Glass housing gleams briefly
/// while outgoing & incoming widget cards glide past each other vertically inside a rounded clip.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_stack_relay_body(
    state: &DesktopWidgetsState,
    card: &DesktopWidgetCardView,
    tr: &StackRelayTransition,
    active_entry: Option<&DesktopWidgetItemView>,
    mode: WidgetRenderMode,
    w: f32,
    h: f32,
    outer_r: f32,
) -> El {
    let t = tr.spring.pos.clamp(0.0, 1.0);
    let dir = if tr.direction >= 0.0 { 1.0 } else { -1.0 };
    let inset = 4.0 * (std::f32::consts::PI * t).sin().max(0.0);
    let face_w = (w - inset * 2.0).max(24.0);
    let face_h = (h - inset * 2.0).max(24.0);
    let inner_r = (outer_r - inset * 0.5).max(8.0);
    let (shell_top, shell_bot, rim_top, rim_bot) =
        widget_stack_relay_shell_colors(state.dark, state.reduce_transparency);

    let (_, out_face) = render_card_face_for_entry(
        state,
        card,
        &tr.from_entry,
        mode,
        false,
        face_w,
        face_h,
        inner_r,
    );
    let out_layer = el()
        .key(format!("w{}-relay-out", card.card_id))
        .absolute(inset, inset - dir * t * (h * 0.94))
        .size(face_w, face_h)
        .scale((1.0 - 0.08 * t).clamp(0.88, 1.0))
        .opacity((1.0 - t * 1.12).clamp(0.0, 1.0))
        .child(out_face);

    let in_el = if let Some(next_entry) = active_entry {
        render_card_face_for_entry(
            state,
            card,
            next_entry,
            mode,
            false,
            face_w,
            face_h,
            inner_r,
        )
        .1
    } else {
        el().size(face_w, face_h)
    };
    let in_layer = el()
        .key(format!("w{}-relay-in", card.card_id))
        .absolute(inset, inset + dir * (1.0 - t) * (h * 0.96))
        .size(face_w, face_h)
        .scale((0.92 + 0.08 * t).clamp(0.88, 1.0))
        .opacity((0.28 + 0.72 * t).clamp(0.0, 1.0))
        .child(in_el);

    el()
        .key(format!("w{}-relay-stage", card.card_id))
        .w_full()
        .h_full()
        .radius(outer_r)
        .continuous_corners()
        .clip_rounded(outer_r)
        .gradient(shell_top, shell_bot)
        .border_gradient(1.2, rim_top, rim_bot)
        .child(out_layer)
        .child(in_layer)
}

/// Renders the snapped desktop drop-slot ghost and floating live card preview when a widget is
/// dragged out of Widget Gallery or Edit Stack onto the desktop canvas.
pub(super) fn render_external_drag_preview(
    state: &DesktopWidgetsState,
    preview: &ExternalWidgetDragPreview,
) -> El {
    let (w, h) = preview.size.dimensions_dip();
    let outer_r = preview.size.outer_radius_dip();
    let mut layer = el()
        .key("widget-external-drag-overlay")
        .w_full()
        .h_full()
        .a11y_hidden();

    if preview.merge_target_card_id.is_none() {
        let (slot_fill, slot_border) = widget_drop_slot_colors(state.dark);
        let (sx, sy) = state.work_to_surface_dip(preview.snapped_x, preview.snapped_y);
        layer = layer.child(
            el().key("widget-external-drop-slot")
                .absolute(sx, sy)
                .size(w, h)
                .radius(outer_r)
                .continuous_corners()
                .fill(slot_fill)
                .border(1.5, slot_border),
        );
    }

    let dummy_item = DesktopWidgetItemView {
        instance_id: 88_888,
        widget_id: preview.widget_id.clone(),
        display_name: preview.display_name.clone(),
        enabled: true,
        tree: preview.tree.clone(),
        health: shell_widget_ir::WidgetHealthState::Ok { render_us: 0 },
        ui_issues: Vec::new(),
    };
    let dummy_card = DesktopWidgetCardView {
        card_id: 88_888,
        x_dip: preview.live_x,
        y_dip: preview.live_y,
        size: preview.size,
        mode_override: None,
        smart_rotate_enabled: false,
        active_index: 0,
        entries: vec![dummy_item.clone()],
    };
    let mode = state.appearance_policy.resolve(state.desktop_focused);
    let float_body = if preview.tree.is_some() {
        render_card_face_for_entry(state, &dummy_card, &dummy_item, mode, true, w, h, outer_r).1
    } else {
        let bg = widget_semantic_color(8, state.dark, false);
        let pri = widget_semantic_color(0, state.dark, false);
        col()
            .size(w, h)
            .radius(outer_r)
            .continuous_corners()
            .fill(bg)
            .center()
            .child(
                text(preview.display_name.clone())
                    .font(TextStyle::new(13.0, 650.0))
                    .color(pri),
            )
    };
    let scale = if preview.merge_target_card_id.is_some() {
        STACK_MERGE_DRAG_SCALE
    } else {
        1.02
    };
    let (lx, ly) = state.work_to_surface_dip(preview.live_x, preview.live_y);
    let float_card = float_body
        .key("widget-external-drag-ghost")
        .absolute(lx, ly)
        .scale(scale)
        .shadow(16.0, 36.0, widget_card_shadow_color(state.dark, true))
        .shadow_outside();

    layer.child(float_card)
}
