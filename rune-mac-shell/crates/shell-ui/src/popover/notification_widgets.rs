//! Two-column widget shelf for Notification Center.

use rune::{El, Spring, col, row};
use shell_widget_ir::{WidgetBackground, WidgetCardStyle, WidgetRenderMode};

use crate::i18n::UiLocale;
use crate::tokens::CC_GAP_DIP;
use crate::widget_renderer::{
    DesktopWidgetItemView, WidgetNodeActionCallback, render_accessory_skeleton,
    render_widget_tree_localized, resolve_widget_palette_for_style,
};

use super::model::PopoverState;
use super::notification::NotificationCenterState;

pub(super) const NC_ACCESSORY_TILE_HEIGHT_DIP: f32 = 66.0;
pub(super) const NC_ACCESSORY_INLINE_HEIGHT_DIP: f32 = 36.0;
pub(super) const NC_ACCESSORY_ROW_GAP_DIP: f32 = 6.0;

/// Maximum strip height (DIPs) occupied when 3–4 Accessory widgets are mounted in a 2×2 grid.
pub const NC_ACCESSORY_STRIP_HEIGHT_DIP: f32 =
    NC_ACCESSORY_TILE_HEIGHT_DIP * 2.0 + NC_ACCESSORY_ROW_GAP_DIP;

fn is_inline_accessory(item: &DesktopWidgetItemView) -> bool {
    item.tree
        .as_ref()
        .is_some_and(|t| t.size == shell_widget_ir::WidgetSize::AccInline)
}

fn build_accessory_rows(items: &[DesktopWidgetItemView]) -> Vec<(f32, Vec<usize>)> {
    let mut rows: Vec<(f32, Vec<usize>)> = Vec::new();
    let mut pending_pair: Vec<usize> = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        if is_inline_accessory(item) {
            if !pending_pair.is_empty() {
                rows.push((NC_ACCESSORY_TILE_HEIGHT_DIP, std::mem::take(&mut pending_pair)));
            }
            rows.push((NC_ACCESSORY_INLINE_HEIGHT_DIP, vec![idx]));
        } else {
            pending_pair.push(idx);
            if pending_pair.len() == 2 {
                rows.push((NC_ACCESSORY_TILE_HEIGHT_DIP, std::mem::take(&mut pending_pair)));
            }
        }
    }
    if !pending_pair.is_empty() {
        rows.push((NC_ACCESSORY_TILE_HEIGHT_DIP, pending_pair));
    }
    rows
}

fn nc_accessory_strip_height_for_items(items: &[DesktopWidgetItemView]) -> f32 {
    if items.is_empty() {
        return 0.0;
    }
    let rows = build_accessory_rows(items);
    let total_h: f32 = rows.iter().map(|(h, _)| *h).sum::<f32>()
        + rows.len().saturating_sub(1) as f32 * NC_ACCESSORY_ROW_GAP_DIP;
    total_h.min(NC_ACCESSORY_STRIP_HEIGHT_DIP)
}

/// Returns additional height (DIPs) reserved in Notification Center when `accessory_widgets` is
/// populated (`0.0` when empty so legacy Notification Center dimensions stay unchanged).
pub fn compute_nc_accessory_section_height_dip(nc: &NotificationCenterState) -> f32 {
    let strip_h = nc_accessory_strip_height_for_items(&nc.accessory_widgets);
    if strip_h <= 0.0 {
        0.0
    } else {
        strip_h + CC_GAP_DIP
    }
}

struct NcAccessorySlotCtx<'a> {
    mode: WidgetRenderMode,
    card_style: WidgetCardStyle,
    dark: bool,
    surface_style: crate::surface_material::GlobalSurfaceStyle,
    reduce_transparency: bool,
    aod_mode: bool,
    card_bg: rune::Color,
    locale: UiLocale,
    on_widget_node_action: &'a Option<WidgetNodeActionCallback>,
}

/// Renders the compact 2-column Bento Accessory shelf inside Notification Center.
pub(super) fn render_nc_accessory_strip(
    nc: &NotificationCenterState,
    dark: bool,
    surface_style: crate::surface_material::GlobalSurfaceStyle,
    reduce_transparency: bool,
    on_widget_node_action: Option<WidgetNodeActionCallback>,
) -> El {
    let card_bg = super::notification::card_tint(surface_style, dark, reduce_transparency);
    let mode = if nc.aod_mode {
        WidgetRenderMode::Vibrant
    } else {
        WidgetRenderMode::FullColor
    };
    let card_style = nc.widget_card_style;
    let slot_ctx = NcAccessorySlotCtx {
        mode,
        card_style,
        dark,
        surface_style,
        reduce_transparency,
        aod_mode: nc.aod_mode,
        card_bg,
        locale: nc.locale,
        on_widget_node_action: &on_widget_node_action,
    };

    let rows = build_accessory_rows(&nc.accessory_widgets);
    let total_h: f32 = rows.iter().map(|(h, _)| *h).sum::<f32>()
        + rows.len().saturating_sub(1) as f32 * NC_ACCESSORY_ROW_GAP_DIP;
    let strip_h = total_h.min(NC_ACCESSORY_STRIP_HEIGHT_DIP);

    let mut strip = col()
        .key("nc-accessory-widgets")
        .w_full()
        .h(strip_h)
        .gap(NC_ACCESSORY_ROW_GAP_DIP);

    if total_h > NC_ACCESSORY_STRIP_HEIGHT_DIP + 0.5 {
        strip = strip.scroll(rune::ScrollSpec::default());
    }
    for (row_h, indices) in rows {
        let mut r = row()
            .w_full()
            .h(row_h)
            .gap(NC_ACCESSORY_ROW_GAP_DIP);
        for idx in indices {
            if let Some(item) = nc.accessory_widgets.get(idx) {
                r = r.child(render_accessory_slot(idx, item, row_h, &slot_ctx));
            }
        }
        strip = strip.child(r);
    }

    strip
}

fn render_accessory_slot(
    idx: usize,
    item: &DesktopWidgetItemView,
    row_h: f32,
    ctx: &NcAccessorySlotCtx<'_>,
) -> El {
    let widget_id = item.widget_id.clone();
    let inst_id = item.instance_id;
    let custom_bg = item
        .tree
        .as_ref()
        .map(|t| &t.background)
        .unwrap_or(&WidgetBackground::SystemGlass);
    let palette = resolve_widget_palette_for_style(
        custom_bg,
        ctx.mode,
        ctx.card_style,
        &item.widget_id,
        ctx.dark,
        ctx.reduce_transparency,
        false,
        ctx.aod_mode,
    );
    let corner_r = if row_h <= NC_ACCESSORY_INLINE_HEIGHT_DIP + 1.0 {
        12.0
    } else {
        16.0
    };

    let slot = col()
        .key(format!("nc-acc-{idx}"))
        .role("button")
        .label(item.display_name.clone())
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h(row_h)
        .radius(corner_r)
        .continuous_corners()
        .clip_rounded(corner_r)
        .hover_brightness(1.08)
        .hit()
        .on_press(move |st: &mut PopoverState| {
            let _ = st
                .callbacks
                .emit_action(crate::popover::PopoverAction::MenuAction(format!(
                    "widgets:nc_tap:{widget_id}:{inst_id}"
                )));
        })
        .on_secondary_press(move |st: &mut PopoverState, _, _| {
            let _ = st
                .callbacks
                .emit_action(crate::popover::PopoverAction::MenuAction(format!(
                    "widgets:nc_settings:{inst_id}"
                )));
        })
        .motion(Spring::NONE);

    let slot = if ctx.card_style.is_original_card() {
        slot.gradient(palette.bg_top, palette.bg_bottom)
            .border_gradient(1.0, palette.rim_top, palette.rim_bottom)
    } else if !ctx.reduce_transparency && ctx.surface_style.is_liquid_glass() {
        let base = if matches!(custom_bg, WidgetBackground::SystemGlass) {
            slot.fill(ctx.card_bg)
        } else {
            slot.gradient(palette.bg_top, palette.bg_bottom)
        };
        super::notification::card_surface(base, ctx.surface_style, ctx.dark, false)
    } else {
        let base = if !ctx.aod_mode && !matches!(custom_bg, WidgetBackground::SystemGlass) {
            slot.gradient(palette.bg_top, palette.bg_bottom)
        } else {
            slot.fill(ctx.card_bg)
        };
        super::notification::card_surface(
            base,
            ctx.surface_style.with_frosted(true),
            ctx.dark,
            ctx.reduce_transparency,
        )
    };
    if let Some(tree) = item.tree.as_ref().filter(|t| !t.skeleton_loading) {
        slot.child(render_widget_tree_localized(
            item.instance_id,
            tree,
            &palette,
            ctx.dark,
            ctx.locale,
            ctx.on_widget_node_action.clone(),
        ))
    } else {
        slot.child(render_accessory_skeleton(
            item.instance_id,
            shell_widget_ir::WidgetSize::AccRect,
            ctx.dark,
        ))
    }
}
