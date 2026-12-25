use super::{CcThemeContext, bento_card_frame};
use crate::popover::floating_panels::{EDIT_HEIGHT, EDIT_ROW};
use crate::popover::{ControlCenterState, ControlTile, PopoverContent, PopoverState};
use crate::tokens::CC_MODULE_RADIUS_DIP;
use rune::{El, TextStyle, row, spacer, text};

pub(super) fn tile_alpha(cc: &ControlCenterState, reduce: bool) -> f32 {
    if reduce {
        1.0
    } else if cc.glass_tinted {
        0.32
    } else {
        0.22
    }
}

fn edit(state: &mut PopoverState, change: impl FnOnce(&mut ControlCenterState)) {
    let PopoverContent::ControlCenter(cc) = &mut state.content else {
        return;
    };
    let previous = cc.control_tiles.clone();
    change(cc);
    let tiles = (previous != cc.control_tiles).then(|| cc.control_tiles.clone());
    let editing = cc.editing_controls;
    state
        .callbacks
        .emit_action(crate::popover::PopoverAction::UpdateControlLayout { tiles, editing });
}

pub(super) fn edit_button(cc: &ControlCenterState, ctx: &CcThemeContext) -> El {
    let locale = cc.locale.to_u8() as usize;
    let label = if cc.editing_controls {
        ["完成", "完成", "完成", "Done"][locale]
    } else {
        [
            "编辑控制项",
            "編輯控制項目",
            "編輯控制項目",
            "Edit Controls",
        ][locale]
    };
    let button = bento_card_frame(
        row()
            .key("cc-edit-controls")
            .role("button")
            .label(label)
            .w(if cc.editing_controls { 86.0 } else { 132.0 })
            .h(EDIT_HEIGHT)
            .radius(EDIT_HEIGHT * 0.5)
            .continuous_corners()
            .fill(ctx.card_bg)
            .center()
            .hover(ctx.hover_bg)
            .press(ctx.pill_press),
        ctx.dark,
        false,
        ctx.reduce_transparency,
        ctx.surface_style,
    )
    .child(
        text(label)
            .font(TextStyle::new(13.0, 550.0))
            .color(ctx.primary),
    )
    .on_press(|state: &mut PopoverState| {
        if !state.active_slider_drag {
            edit(state, |cc| cc.editing_controls = !cc.editing_controls);
        }
    });
    row().w_full().h(EDIT_HEIGHT).center().child(button)
}

fn button(
    symbol: &'static str,
    label: &'static str,
    tile: ControlTile,
    ctx: &CcThemeContext,
) -> El {
    row()
        .key(format!("cc-edit-{tile:?}-{symbol}"))
        .size(30.0, 30.0)
        .radius(15.0)
        .center()
        .role("button")
        .label(label)
        .hover(ctx.hover_bg)
        .press(ctx.pill_press)
        .child(
            text(symbol)
                .font(TextStyle::new(17.0, 550.0))
                .color(ctx.primary),
        )
        .on_press(move |state: &mut PopoverState| {
            edit(state, |cc| {
                let tiles = &mut cc.control_tiles;
                match tiles.iter().position(|t| *t == tile) {
                    None if symbol == "+" => tiles.push(tile),
                    Some(i) if symbol == "−" => {
                        tiles.remove(i);
                    }
                    Some(i) if symbol == "↑" && i > 0 => tiles.swap(i, i - 1),
                    Some(i) if symbol == "↓" && i + 1 < tiles.len() => tiles.swap(i, i + 1),
                    _ => {}
                }
            });
        })
}

pub(super) fn build_editor(mut grid: El, cc: &ControlCenterState, ctx: &CcThemeContext) -> El {
    let locale = cc.locale.to_u8() as usize;
    let labels = [
        ["连接", "連線", "連線", "Connections"],
        ["快捷控制", "快速控制", "快速控制", "Quick Controls"],
        ["夜览", "夜覽", "夜覽", "Night Light"],
        ["显示器", "顯示器", "顯示器", "Display"],
        ["声音", "聲音", "聲音", "Sound"],
        ["正在播放", "播放中", "播放中", "Now Playing"],
    ];
    let tiles = cc.control_tiles.iter().copied().chain(
        ControlTile::ALL
            .into_iter()
            .filter(|tile| !cc.control_tiles.contains(tile)),
    );
    for (index, tile) in tiles.enumerate() {
        let mut item = bento_card_frame(
            row()
                .key(format!("cc-edit-{tile:?}"))
                .w_full()
                .h(EDIT_ROW)
                .center_y()
                .px(10.0)
                .radius(CC_MODULE_RADIUS_DIP)
                .continuous_corners()
                .fill(ctx.card_bg),
            ctx.dark,
            false,
            ctx.reduce_transparency,
            ctx.surface_style,
        )
        .child(
            text(labels[tile as usize][locale])
                .font(TextStyle::new(13.0, 500.0))
                .color(ctx.primary),
        )
        .child(spacer());
        if index < cc.control_tiles.len() {
            if index > 0 {
                item = item.child(button(
                    "↑",
                    ["上移", "上移", "上移", "Move up"][locale],
                    tile,
                    ctx,
                ));
            }
            if index + 1 < cc.control_tiles.len() {
                item = item.child(button(
                    "↓",
                    ["下移", "下移", "下移", "Move down"][locale],
                    tile,
                    ctx,
                ));
            }
            item = item.child(button(
                "−",
                ["移除", "移除", "移除", "Remove"][locale],
                tile,
                ctx,
            ));
        } else {
            item = item.child(button(
                "+",
                ["添加", "加入", "加入", "Add"][locale],
                tile,
                ctx,
            ));
        }
        grid = grid.child(item);
    }
    grid.child(edit_button(cc, ctx))
}
