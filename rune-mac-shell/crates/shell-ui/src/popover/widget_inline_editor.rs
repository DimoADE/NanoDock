//! Sleek card-anchored inline quick-editor popover for direct on-widget CRUD (Add / Edit / Search
//! tasks, notes, countdown events, and quick translate text) with full CJK IME keyboard focus.

use rune::{Color, El, Key, KeyEvent, Spring, TextStyle, Tx, col, icon, row, text, text_input};
use shell_widget_ir::SfSymbol;

use crate::colors::{
    accent_blue_for, destructive_red_for, fg_muted, fg_primary, fg_secondary, popover_card_border,
    popover_card_fill_accessible, popover_hover_fill,
};
use crate::i18n::UiLocale;
use crate::widget_renderer::icon_for_sf_symbol;

use super::model::{PopoverAction, PopoverState};
use super::widget_settings::{WidgetInlineEditorCommit, WidgetSettingsAction, tr_loc};

/// Logical width (DIPs) of the compact card-anchored inline editor.
pub const WIDGET_INLINE_EDITOR_WIDTH_DIP: f32 = 324.0;

/// Interactive state rendered inside [`super::model::PopoverContent::WidgetInlineEditor`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WidgetInlineEditorState {
    pub instance_id: u64,
    pub kind: String,
    pub target_index: Option<usize>,
    pub title: String,
    pub primary_placeholder: String,
    pub initial_primary: String,
    pub secondary_placeholder: Option<String>,
    pub initial_secondary: String,
    pub allow_delete: bool,
    pub allow_clear: bool,
    pub locale: UiLocale,
}

/// Computes exact logical height (DIPs) for [`WidgetInlineEditorState`].
pub fn widget_inline_editor_size_dip(ed: &WidgetInlineEditorState) -> (f32, f32) {
    let h = if ed.secondary_placeholder.is_some() {
        162.0
    } else {
        122.0
    };
    (WIDGET_INLINE_EDITOR_WIDTH_DIP, h)
}

fn editor_icon(kind: &str) -> SfSymbol {
    match kind {
        "add_task" | "edit_task" => SfSymbol::ListBullet,
        "search_task" | "search_note" => SfSymbol::Search,
        "add_note" | "edit_note" => SfSymbol::NoteText,
        "add_event" => SfSymbol::Calendar,
        "translate_input" => SfSymbol::QuoteBubble,
        _ => SfSymbol::Sliders,
    }
}

fn commit_inline_editor(st: &mut PopoverState, inst_id: u64, kind: &str, target_index: Option<usize>) {
    let (primary, secondary) = st
        .widget_settings_runtime()
        .map(|rt| (rt.edit.text.trim().to_string(), rt.edit_alt.text.trim().to_string()))
        .unwrap_or_default();
    let is_search_or_manual = matches!(kind, "search_task" | "search_note" | "translate_input");
    if primary.is_empty() && !is_search_or_manual {
        return;
    }
    st.callbacks
        .emit_action(PopoverAction::WidgetSettingsAction(
            WidgetSettingsAction::CommitInlineEditor(Box::new(WidgetInlineEditorCommit {
                instance_id: inst_id,
                kind: kind.to_string(),
                target_index,
                primary,
                secondary,
            })),
        ));
    st.callbacks.emit_action(PopoverAction::Dismiss);
}

struct InlineFieldStyle {
    pri: Color,
    muted: Color,
    card_bg: Color,
    border: Color,
    accent: Color,
}

fn render_inline_field(
    box_key: &'static str,
    input_key: &'static str,
    edit: &rune::TextEdit,
    placeholder: String,
    is_secondary: bool,
    ed: &WidgetInlineEditorState,
    st: &InlineFieldStyle,
) -> El {
    let inst_id = ed.instance_id;
    let kind_enter = ed.kind.clone();
    let idx_enter = ed.target_index;
    let font_size = if is_secondary { 12.0 } else { 12.5 };
    let font_weight = if is_secondary { 460.0 } else { 480.0 };
    let field = text_input(edit, TextStyle::new(font_size, font_weight))
        .key(input_key)
        .label(placeholder.clone())
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .color(st.pri)
        .caret(st.accent, st.accent.alpha(0.32))
        .placeholder(placeholder, st.muted)
        .on_edit(move |ps: &mut PopoverState| {
            let rt = ps.widget_settings_runtime_mut_or_init();
            if is_secondary {
                &mut rt.edit_alt
            } else {
                &mut rt.edit
            }
        })
        .on_input_key(move |ps: &mut PopoverState, ev: &KeyEvent, _tx: &mut Tx| {
            if ev.key == Key::Enter {
                commit_inline_editor(ps, inst_id, &kind_enter, idx_enter);
                return true;
            }
            if ev.key == Key::Escape {
                ps.callbacks.emit_action(PopoverAction::Dismiss);
                return true;
            }
            false
        });

    row()
        .key(box_key)
        .w_full()
        .h(32.0)
        .px(10.0)
        .items_center()
        .radius(9.0)
        .fill(st.card_bg)
        .border(1.0, st.border)
        .child(field)
}

fn render_inline_footer(
    ed: &WidgetInlineEditorState,
    dark: bool,
    reduce_transparency: bool,
) -> El {
    let sec = fg_secondary(dark);
    let card_bg = popover_card_fill_accessible(dark, reduce_transparency);
    let hover_bg = popover_hover_fill(dark);
    let accent = accent_blue_for(dark);
    let danger = destructive_red_for(dark);
    let loc = ed.locale;
    let inst_id = ed.instance_id;

    let mut footer = row().w_full().items_center().gap(6.0);
    if ed.allow_delete
        && let Some(del_idx) = ed.target_index
    {
        let del_kind = ed.kind.clone();
        let del_lbl = tr_loc(loc, "删除", "刪除", "Delete");
        footer = footer.child(
            row()
                .key("w-inline-del")
                .role("button")
                .label(del_lbl)
                .h(28.0)
                .px(10.0)
                .gap(4.0)
                .center()
                .radius(8.0)
                .fill(card_bg)
                .hover(hover_bg)
                .hit()
                .on_press(move |st: &mut PopoverState| {
                    st.callbacks
                        .emit_action(PopoverAction::WidgetSettingsAction(
                            WidgetSettingsAction::DeleteInlineItem {
                                instance_id: inst_id,
                                kind: del_kind.clone(),
                                index: del_idx,
                            },
                        ));
                    st.callbacks.emit_action(PopoverAction::Dismiss);
                })
                .motion(Spring::NONE)
                .child(icon(icon_for_sf_symbol(SfSymbol::Trash), 11.5).color(danger))
                .child(text(del_lbl).font(TextStyle::new(11.5, 600.0)).color(danger)),
        );
    } else if ed.allow_clear {
        let clr_kind = ed.kind.clone();
        let clr_lbl = tr_loc(loc, "清空", "清空", "Clear");
        footer = footer.child(
            row()
                .key("w-inline-clear")
                .role("button")
                .label(clr_lbl)
                .h(28.0)
                .px(10.0)
                .center()
                .radius(8.0)
                .fill(card_bg)
                .hover(hover_bg)
                .hit()
                .on_press(move |st: &mut PopoverState| {
                    st.callbacks
                        .emit_action(PopoverAction::WidgetSettingsAction(
                            WidgetSettingsAction::CommitInlineEditor(Box::new(
                                WidgetInlineEditorCommit {
                                    instance_id: inst_id,
                                    kind: clr_kind.clone(),
                                    target_index: None,
                                    primary: String::new(),
                                    secondary: String::new(),
                                },
                            )),
                        ));
                    st.callbacks.emit_action(PopoverAction::Dismiss);
                })
                .motion(Spring::NONE)
                .child(text(clr_lbl).font(TextStyle::new(11.5, 580.0)).color(sec)),
        );
    }

    let cancel_lbl = tr_loc(loc, "取消", "取消", "Cancel");
    let save_lbl = tr_loc(loc, "确定", "確定", "Save");
    let kind_save = ed.kind.clone();
    let idx_save = ed.target_index;
    footer
        .child(rune::spacer())
        .child(
            row()
                .key("w-inline-cancel")
                .role("button")
                .label(cancel_lbl)
                .h(28.0)
                .px(10.0)
                .center()
                .radius(8.0)
                .fill(card_bg)
                .hover(hover_bg)
                .hit()
                .on_press(|st: &mut PopoverState| {
                    st.callbacks.emit_action(PopoverAction::Dismiss);
                })
                .motion(Spring::NONE)
                .child(text(cancel_lbl).font(TextStyle::new(11.5, 580.0)).color(sec)),
        )
        .child(
            row()
                .key("w-inline-save")
                .role("button")
                .label(save_lbl)
                .h(28.0)
                .px(14.0)
                .center()
                .radius(8.0)
                .fill(accent)
                .hover(accent)
                .hit()
                .on_press(move |st: &mut PopoverState| {
                    commit_inline_editor(st, inst_id, &kind_save, idx_save);
                })
                .motion(Spring::NONE)
                .child(
                    text(save_lbl)
                        .font(TextStyle::new(11.5, 640.0))
                        .color(Color::WHITE),
                ),
        )
}

pub(super) fn widget_inline_editor_body(
    s: &PopoverState,
    ed: &WidgetInlineEditorState,
    dark: bool,
    reduce_transparency: bool,
) -> El {
    let field_style = InlineFieldStyle {
        pri: fg_primary(dark),
        muted: fg_muted(dark),
        card_bg: popover_card_fill_accessible(dark, reduce_transparency),
        border: popover_card_border(dark),
        accent: accent_blue_for(dark),
    };
    let fallback_edit = rune::TextEdit::default();
    let (edit_primary, edit_secondary) = s
        .widget_settings_runtime()
        .map_or((&fallback_edit, &fallback_edit), |rt| (&rt.edit, &rt.edit_alt));

    let header = row()
        .w_full()
        .items_center()
        .gap(6.0)
        .child(icon(icon_for_sf_symbol(editor_icon(&ed.kind)), 14.0).color(field_style.accent))
        .child(
            text(ed.title.clone())
                .font(TextStyle::new(13.0, 660.0))
                .color(field_style.pri)
                .grow(1.0)
                .truncate(),
        )
        .child(
            text("Enter")
                .font(TextStyle::new(10.5, 520.0))
                .color(field_style.muted),
        );

    let mut body = col()
        .key("popover-widget-inline-editor")
        .w_full()
        .h_full()
        .padding(12.0)
        .gap(8.0)
        .child(header)
        .child(render_inline_field(
            "w-inline-box-1",
            "w-inline-edit-1",
            edit_primary,
            ed.primary_placeholder.clone(),
            false,
            ed,
            &field_style,
        ));

    if let Some(ph2) = &ed.secondary_placeholder {
        body = body.child(render_inline_field(
            "w-inline-box-2",
            "w-inline-edit-2",
            edit_secondary,
            ph2.clone(),
            true,
            ed,
            &field_style,
        ));
    }

    body.child(render_inline_footer(ed, dark, reduce_transparency))
}
