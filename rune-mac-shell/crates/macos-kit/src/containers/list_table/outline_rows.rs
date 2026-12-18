//! Flattening helpers, lazy virtual body rendering, and single-row composition for
//! [`super::MacOutlineView`].

use std::borrow::Cow;
use std::f32::consts::FRAC_PI_2;

use rune::{Align, Anim, Color, El, GrowthSpec, Spring, Transition, col, el, icon, row, text};

use crate::icons::MacIcon;
use crate::theme::MacTheme;

use super::super::header::{
    MacTableColumn, apply_column_box, list_row_selection_colors, mac_table_blank_row, render_cell,
    row_bg_capsule, row_hover_capsule, table_row_text_style, table_zebra_row_color,
};
use super::super::models::{
    OUTLINE_CHEVRON_ICON_SIZE_DIP, OUTLINE_DISCLOSURE_SLOT_H_DIP, OUTLINE_DISCLOSURE_SLOT_W_DIP,
    OutlineNavRow, TABLE_HEADER_BODY_GAP_DIP, TABLE_THUMBNAIL_SLOT_DIP,
};
use super::{
    Apply, FlatOutlineItem, FlatOutlineMeta, MacOutlineNode, MacOutlineNodeMeta, OutlineBodyCfg,
    OutlineEntry,
};

pub(super) struct NativeOutlineBodySpec {
    pub(super) body_key: String,
    pub(super) columns: Vec<MacTableColumn>,
    pub(super) row_height: f32,
    pub(super) selection_radius: f32,
    pub(super) indent_per_level: f32,
    pub(super) alternating_rows: bool,
    pub(super) column_separators: bool,
    pub(super) active_focused: bool,
    pub(super) chev_spring: Spring,
}

pub(super) fn build_native_virtual_outline_body<S: 'static>(
    spec: NativeOutlineBodySpec,
    count: usize,
    key_fn: impl for<'a> Fn(&'a S, usize) -> Cow<'a, str> + 'static,
    row_fn: impl Fn(&S, usize) -> (MacOutlineNode, usize, bool) + 'static,
    theme: MacTheme,
) -> El {
    let hairline = theme.hairline_dip();
    let stride = (spec.row_height + 1.0).max(1.0);
    col()
        .key(spec.body_key)
        .w_full()
        .py(TABLE_HEADER_BODY_GAP_DIP)
        .gap(1.0)
        .growth(GrowthSpec::default())
        .virtual_rows(count, stride, key_fn, move |st: &S, idx| {
            let (node, depth, has_children) = row_fn(st, idx);
            let row_cfg = OutlineRowCfg {
                columns: &spec.columns,
                row_height: spec.row_height,
                selection_radius: spec.selection_radius,
                indent_per_level: spec.indent_per_level,
                alternating_rows: spec.alternating_rows,
                column_separators: spec.column_separators,
                active_focused: spec.active_focused,
                hairline,
                chev_spring: spec.chev_spring,
            };
            build_outline_row(node, depth, idx, has_children, &row_cfg, &theme)
        })
        .virtual_overscan(2.5, 1.5)
}

pub(super) fn build_lazy_outline_body<T>(
    flat_meta: &[FlatOutlineMeta<'_, T>],
    mut row_counter: usize,
    body_cfg: &OutlineBodyCfg,
    row_cfg: &OutlineRowCfg<'_>,
    theme: &MacTheme,
    mut row_factory: impl FnMut(&MacOutlineNodeMeta<T>, usize) -> MacOutlineNode,
) -> El {
    let mut body = col().w_full().py(TABLE_HEADER_BODY_GAP_DIP).gap(1.0);
    if let Some((slice, explicit_pre_sliced)) = body_cfg.virtual_window {
        if slice.top_spacer_dip.is_finite() && slice.top_spacer_dip > 0.0 {
            body = body.child(
                el().key("outline-virtual-top-spacer")
                    .w_full()
                    .h(slice.top_spacer_dip)
                    .a11y_hidden(),
            );
        }
        let is_pre_sliced =
            explicit_pre_sliced || (slice.start > 0 && flat_meta.len() <= slice.visible_len());
        let visible_slice = if is_pre_sliced {
            flat_meta
        } else {
            let start = slice.start.min(flat_meta.len());
            let end = slice.end.min(flat_meta.len()).max(start);
            &flat_meta[start..end]
        };
        for item in visible_slice {
            let global_idx = if is_pre_sliced {
                slice.start.saturating_add(item.row_idx)
            } else {
                item.row_idx
            };
            let mut node = row_factory(item.meta, global_idx);
            let has_children = item.has_children || !node.children.is_empty();
            node.expanded = item.meta.expanded || node.expanded;
            body = body.child(build_outline_row(
                node,
                item.depth,
                global_idx,
                has_children,
                row_cfg,
                theme,
            ));
        }
        if slice.bottom_spacer_dip.is_finite() && slice.bottom_spacer_dip > 0.0 {
            body = body.child(
                el().key("outline-virtual-bottom-spacer")
                    .w_full()
                    .h(slice.bottom_spacer_dip)
                    .a11y_hidden(),
            );
        }
        return body;
    }

    if body_cfg.virtual_top_spacer > 0.0 {
        body = body.child(
            el().key("mac-outline-virtual-top-spacer")
                .w_full()
                .h(body_cfg.virtual_top_spacer)
                .a11y_hidden(),
        );
    }
    let mut rendered_rows = 0usize;
    for item in flat_meta {
        let mut node = row_factory(item.meta, item.row_idx);
        let has_children = item.has_children || !node.children.is_empty();
        node.expanded = item.meta.expanded || node.expanded;
        body = body.child(build_outline_row(
            node,
            item.depth,
            item.row_idx,
            has_children,
            row_cfg,
            theme,
        ));
        rendered_rows += 1;
    }
    while rendered_rows < body_cfg.min_visible_rows {
        body = body.child(mac_table_blank_row(
            row_counter,
            row_cfg.row_height,
            row_cfg.selection_radius,
            row_cfg.alternating_rows,
            theme,
        ));
        row_counter += 1;
        rendered_rows += 1;
    }
    if body_cfg.virtual_bottom_spacer > 0.0 {
        body = body.child(
            el().key("mac-outline-virtual-bottom-spacer")
                .w_full()
                .h(body_cfg.virtual_bottom_spacer)
                .a11y_hidden(),
        );
    }
    body
}

struct FlattenAcc<I> {
    need_nav: bool,
    row_counter: usize,
    out: Vec<I>,
    nav_rows: Vec<OutlineNavRow>,
    selected_id: Option<String>,
}

pub(super) fn flatten_outline_meta<'a, T>(
    roots: &'a [MacOutlineNodeMeta<T>],
    row_index_offset: usize,
    need_nav: bool,
) -> (
    Vec<FlatOutlineMeta<'a, T>>,
    Vec<OutlineNavRow>,
    Option<String>,
    usize,
) {
    fn flatten<'a, T>(
        node: &'a MacOutlineNodeMeta<T>,
        parent_id: Option<&str>,
        depth: usize,
        acc: &mut FlattenAcc<FlatOutlineMeta<'a, T>>,
    ) {
        let idx = acc.row_counter;
        acc.row_counter += 1;
        let has_children = node.effective_has_children();
        let expanded = node.expanded;
        if acc.need_nav {
            if node.selected && acc.selected_id.is_none() {
                acc.selected_id = Some(node.id.clone());
            }
            if !node.disabled {
                acc.nav_rows.push(OutlineNavRow {
                    id: node.id.clone(),
                    parent_id: parent_id.map(str::to_owned),
                    has_children,
                    expanded,
                });
            }
        }
        acc.out.push(FlatOutlineMeta {
            meta: node,
            depth,
            row_idx: idx,
            has_children,
        });
        if expanded && !node.children.is_empty() {
            for child in &node.children {
                flatten(child, Some(&node.id), depth + 1, acc);
            }
        }
    }

    let mut acc = FlattenAcc {
        need_nav,
        row_counter: row_index_offset,
        out: Vec::with_capacity(roots.len()),
        nav_rows: Vec::new(),
        selected_id: None,
    };
    for root in roots {
        flatten(root, None, 0, &mut acc);
    }
    (acc.out, acc.nav_rows, acc.selected_id, acc.row_counter)
}

pub(super) fn flatten_outline_entries(
    entries: Vec<OutlineEntry>,
    row_index_offset: usize,
    need_nav: bool,
) -> (
    Vec<FlatOutlineItem>,
    Vec<OutlineNavRow>,
    Option<String>,
    usize,
) {
    fn flatten(
        node: MacOutlineNode,
        parent_id: Option<&str>,
        depth: usize,
        acc: &mut FlattenAcc<FlatOutlineItem>,
    ) {
        let idx = acc.row_counter;
        acc.row_counter += 1;
        let has_children = !node.children.is_empty();
        let expanded = node.expanded;
        if acc.need_nav {
            if node.selected && acc.selected_id.is_none() {
                acc.selected_id = Some(node.id.clone());
            }
            if !node.disabled {
                acc.nav_rows.push(OutlineNavRow {
                    id: node.id.clone(),
                    parent_id: parent_id.map(str::to_owned),
                    has_children,
                    expanded,
                });
            }
        }
        let child_parent_id = if acc.need_nav && has_children && expanded {
            Some(node.id.clone())
        } else {
            None
        };
        let mut cur = node;
        let kids = std::mem::take(&mut cur.children);
        acc.out.push(FlatOutlineItem::Row {
            node: Box::new(cur),
            depth,
            row_idx: idx,
            has_children,
        });
        if has_children && expanded {
            for child in kids {
                flatten(child, child_parent_id.as_deref(), depth + 1, acc);
            }
        }
    }

    let mut acc = FlattenAcc {
        need_nav,
        row_counter: row_index_offset,
        out: Vec::new(),
        nav_rows: Vec::new(),
        selected_id: None,
    };
    for entry in entries {
        match entry {
            OutlineEntry::Node(n) => flatten(*n, None, 0, &mut acc),
            OutlineEntry::GroupTitle(gt) => acc.out.push(FlatOutlineItem::GroupTitle(gt)),
        }
    }
    (acc.out, acc.nav_rows, acc.selected_id, acc.row_counter)
}

pub(super) struct OutlineRowCfg<'a> {
    pub(super) columns: &'a [MacTableColumn],
    pub(super) row_height: f32,
    pub(super) selection_radius: f32,
    pub(super) indent_per_level: f32,
    pub(super) alternating_rows: bool,
    pub(super) column_separators: bool,
    pub(super) active_focused: bool,
    pub(super) hairline: f32,
    pub(super) chev_spring: Spring,
}

struct DisclosureSlotCfg<'a> {
    node_id: &'a str,
    expanded: bool,
    selected: bool,
    disabled: bool,
    has_children: bool,
    on_toggle_press: Vec<Apply>,
}

fn build_outline_disclosure_slot(
    slot: DisclosureSlotCfg<'_>,
    cfg: &OutlineRowCfg<'_>,
    theme: &MacTheme,
) -> El {
    // Independent `18×24 DIP` left chevron hit zone hosting a centered `12×12 DIP`
    // vector `ChevronRight` rotating smoothly `0° -> 90°` over `150 ms`.
    let mut disc_slot = row()
        .key(format!("outline-disc-{}", slot.node_id))
        .size(OUTLINE_DISCLOSURE_SLOT_W_DIP, OUTLINE_DISCLOSURE_SLOT_H_DIP)
        .center();
    if !slot.has_children {
        return disc_slot;
    }

    let palette = theme.palette();
    let disc_color = if slot.selected && cfg.active_focused {
        Color::WHITE
    } else if slot.disabled {
        palette.label_tertiary
    } else {
        palette.label_secondary
    };
    let chev = icon(&MacIcon::CHEVRON_RIGHT, OUTLINE_CHEVRON_ICON_SIZE_DIP)
        .key(format!("outline-chev-{}", slot.node_id))
        .color(disc_color)
        .icon_rotation(if slot.expanded { FRAC_PI_2 } else { 0.0 })
        .motion(cfg.chev_spring);
    if !slot.on_toggle_press.is_empty() && !slot.disabled {
        let mut btn = disc_slot
            .role("button")
            .label(if slot.expanded { "Collapse" } else { "Expand" })
            .hover(if slot.selected && cfg.active_focused {
                Color::WHITE.alpha(0.16)
            } else {
                palette.fill_quaternary
            })
            .radius(4.0)
            .hit()
            .child(chev);
        for act in slot.on_toggle_press {
            btn = act(btn);
        }
        disc_slot = btn;
    } else {
        disc_slot = disc_slot.child(chev.a11y_hidden());
    }
    disc_slot
}

pub(super) fn build_outline_row(
    node: MacOutlineNode,
    depth: usize,
    row_idx: usize,
    has_children: bool,
    cfg: &OutlineRowCfg<'_>,
    theme: &MacTheme,
) -> El {
    let (sel_fill, primary_fg, secondary_fg) =
        list_row_selection_colors(node.selected, cfg.active_focused, node.disabled, theme);
    let zebra_idx = node.zebra_index.unwrap_or(row_idx);
    let bg = if node.selected {
        sel_fill
    } else if cfg.alternating_rows && zebra_idx % 2 == 1 {
        table_zebra_row_color(theme)
    } else {
        Color::TRANSPARENT
    };

    let disc_slot = build_outline_disclosure_slot(
        DisclosureSlotCfg {
            node_id: &node.id,
            expanded: node.expanded,
            selected: node.selected,
            disabled: node.disabled,
            has_children,
            on_toggle_press: node.on_toggle_press,
        },
        cfg,
        theme,
    );

    // Strict `16 DIP` indentation increment per child depth level (`12 + depth * 16`).
    let mut lead_cell = row()
        .h_full()
        .pl(12.0 + (depth as f32) * cfg.indent_per_level)
        .pr(8.0)
        .gap(4.0)
        .center_y()
        .child(disc_slot);
    if let Some(thumb) = node.thumbnail {
        lead_cell = lead_cell.child(thumb);
    } else if let Some(ic) = node.icon {
        lead_cell = lead_cell.child(
            row()
                .size(TABLE_THUMBNAIL_SLOT_DIP, TABLE_THUMBNAIL_SLOT_DIP)
                .center()
                .a11y_hidden()
                .child(icon(ic, 13.0).color(primary_fg)),
        );
    }
    lead_cell = lead_cell.child(
        text(node.label.clone())
            .font(table_row_text_style(false))
            .color(primary_fg)
            .truncate()
            .grow(1.0)
            .shrink(),
    );

    let col_count = cfg.columns.len();
    let mut cells_row = row().w_full().h(cfg.row_height).center_y();
    if col_count > 0 {
        lead_cell = apply_column_box(lead_cell, &cfg.columns[0]);
        cells_row = cells_row.child(lead_cell);
        for (cidx, cell) in node.cells.into_iter().enumerate() {
            let col_pos = cidx + 1;
            if col_pos >= col_count {
                break;
            }
            let col_def = &cfg.columns[col_pos];
            let is_last = col_pos + 1 == col_count;
            let pr_dip = if is_last && col_def.align == Align::End {
                16.0
            } else {
                8.0
            };
            if cfg.column_separators {
                cells_row = cells_row.child(el().w(cfg.hairline).h(cfg.row_height).a11y_hidden());
            }
            cells_row =
                cells_row.child(render_cell(cell, col_def, secondary_fg, 10.0, pr_dip, None));
        }
    } else {
        cells_row = cells_row.child(lead_cell.grow(1.0).shrink().min_w(0.0));
    }

    let node_id = node.id;
    let has_row_select = !node.disabled && !node.on_select.is_empty();
    let has_row_secondary = !node.disabled && !node.on_secondary_press.is_empty();
    let has_row_dbl = has_children && !node.disabled && !node.on_toggle_double_press.is_empty();
    let interactive = has_row_select || has_row_secondary || has_row_dbl;

    let mut r = el()
        .key(node_id.clone())
        .role("treeitem")
        .label(node.label)
        .w_full()
        .h(cfg.row_height);
    if bg.a > 0.0 {
        r = r.child(
            row_bg_capsule(bg, cfg.selection_radius)
                .key(format!("{node_id}-bg"))
                .transition(Transition::none()),
        );
    }
    if interactive && !node.selected {
        r = r
            .hover_group()
            .hover_motion(Anim::INSTANT, Anim::INSTANT)
            .child(
                row_hover_capsule(cfg.selection_radius, theme)
                    .key(format!("{node_id}-hover"))
                    .transition(Transition::none()),
            );
    }
    r = r.child(
        cells_row
            .key(format!("{node_id}-cells"))
            .transition(Transition::none())
            .motion(Spring::NONE),
    );

    if interactive {
        r = r.hit();
        for act in node.on_select {
            r = act(r);
        }
        for act in node.on_secondary_press {
            r = act(r);
        }
        if has_row_dbl {
            for act in node.on_toggle_double_press {
                r = act(r);
            }
        }
    }
    r
}
