//! NanoIsland v3 Page 3: Dedicated Repeating Todos Island (Top-Bottom layout + real TextEdit).
//!
//! Pure declarative Rune UI aligned with `shell-island-core::daily` todo snapshots and actions.

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{
    Color, El, ScrollSpec, Spring, TextStyle, TxHandler, col, el, icon, row, spacer, text,
    text_input,
};
use shell_island_core::{DailyAction, IslandAction, TodoItem, TodoRepeatRule};

use shell_ui::colors::IslandPalette;
use nano_i18n::UiLocale;
use nano_i18n::island::loc4;
use crate::ui::motion_effects::apply_island_press;
use crate::ui::state::NanoIslandState;

use super::{
    edit_todo_draft, focus_todo_draft, press_hub_action, submit_todo_draft, wheel_scroll_list,
};

fn press_daily(action: DailyAction) -> TxHandler {
    press_hub_action(IslandAction::Daily(action))
}

fn repeat_badge_label(rule: TodoRepeatRule, locale: UiLocale) -> Option<&'static str> {
    match rule {
        TodoRepeatRule::Once => None,
        TodoRepeatRule::Daily => Some(loc4(locale, "每天", "每天", "每日", "Daily")),
        TodoRepeatRule::WeeklyMask(_) => Some(loc4(locale, "每周", "每週", "每週", "Weekly")),
    }
}

fn render_sort_pills(sort_mode: u8, locale: UiLocale, palette: &IslandPalette) -> El {
    let orig = sort_mode == 0;
    let tab = |key: &'static str, lbl: &'static str, a11y: &'static str, active: bool, mode: u8| {
        el().key(key)
            .role("tab")
            .label(a11y)
            .px(6.0)
            .py(2.0)
            .radius(5.0)
            .fill(if active {
                palette.chip_active_bg
            } else {
                Color::TRANSPARENT
            })
            .hover(palette.pill_button_bg)
            .center()
            .hit()
            .on_press(press_daily(DailyAction::SetTodoSortMode(mode)))
            .child(
                text(lbl)
                    .font(TextStyle::new(10.0, if active { 640.0 } else { 500.0 }))
                    .color(if active {
                        palette.text_primary
                    } else {
                        palette.text_muted
                    }),
            )
    };
    row()
        .key("island-todos-sort-pills")
        .padding(1.5)
        .gap(2.0)
        .radius(6.5)
        .fill(palette.card_subtle_bg)
        .child(tab(
            "island-todos-sort-orig",
            loc4(locale, "原始", "原始", "原始", "Manual"),
            loc4(locale, "原始排序", "原始排序", "原始排序", "Manual Order"),
            orig,
            0,
        ))
        .child(tab(
            "island-todos-sort-remind",
            loc4(locale, "提醒", "提醒", "提醒", "Time"),
            loc4(locale, "按提醒排序", "按提醒排序", "按提醒排序", "By Reminder"),
            !orig,
            1,
        ))
}

fn render_focus_dnd_toggle(active: bool, locale: UiLocale, palette: &IslandPalette) -> El {
    row()
        .key("island-todos-focus-dnd")
        .role("switch")
        .label(if active {
            loc4(locale, "关闭专注勿扰", "關閉專注勿擾", "關閉專注勿擾", "Disable Focus DND")
        } else {
            loc4(locale, "开启专注勿扰", "開啟專注勿擾", "開啟專注勿擾", "Enable Focus DND")
        })
        .h(21.0)
        .px(6.5)
        .gap(3.5)
        .radius(6.5)
        .fill(if active {
            palette.accent_daily.alpha(0.20)
        } else {
            palette.card_subtle_bg
        })
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(press_daily(DailyAction::ToggleFocusDnd))
        .child(
            icon(&MacIcon::MOON, 10.5).color(if active {
                palette.accent_daily
            } else {
                palette.text_muted
            }),
        )
        .child(
            text(loc4(locale, "专注勿扰", "專注勿擾", "專注勿擾", "DND"))
                .font(TextStyle::new(10.0, if active { 640.0 } else { 520.0 }))
                .color(if active {
                    palette.accent_daily
                } else {
                    palette.text_secondary
                }),
        )
}

fn render_progress_bar(ratio: f32, palette: &IslandPalette) -> El {
    let mut track = row()
        .key("island-todos-progress-track")
        .w(60.0)
        .h(4.0)
        .radius(2.0)
        .clip_rounded(2.0)
        .fill(palette.progress_track);
    if ratio >= 0.999 {
        track = track.child(
            el().grow(1.0)
                .h(4.0)
                .radius(2.0)
                .fill(palette.accent_im)
                .motion(Spring::NONE),
        );
    } else if ratio > 0.005 {
        track = track
            .child(
                el().grow(ratio)
                    .h(4.0)
                    .radius(2.0)
                    .fill(palette.accent_im)
                    .motion(Spring::NONE),
            )
            .child(el().grow(1.0 - ratio).h(4.0));
    }
    track
}

fn render_top_summary_bar(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.daily;
    let locale = s.locale;
    let total = snap.todos.len();
    let done = snap.todos.iter().filter(|t| t.completed).count();
    let raw_ratio = if total > 0 {
        (done as f32 / total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let ratio = if !s.reduce_motion && s.fx.todo_ratio_initialized {
        s.fx.todo_ratio_spring.value().clamp(0.0, 1.0)
    } else {
        raw_ratio
    };

    row()
        .key("island-todos-summary-bar")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(loc4(locale, "今日完成", "今日完成", "今日完成", "Done"))
                .font(TextStyle::new(10.5, 540.0))
                .color(palette.text_muted),
        )
        .child(
            row()
                .gap(1.0)
                .center_y()
                .child(
                    text(done.to_string())
                        .font(TextStyle::new(12.0, 720.0).tabular_nums())
                        .color(palette.text_primary),
                )
                .child(
                    text(format!("/{total}"))
                        .font(TextStyle::new(10.5, 560.0).tabular_nums())
                        .color(palette.text_muted),
                ),
        )
        .child(render_progress_bar(ratio, palette))
        .child(spacer())
        .child(render_sort_pills(snap.todo_sort_mode, locale, palette))
        .child(apply_island_press(
            render_focus_dnd_toggle(snap.health.focus_dnd_active, locale, palette),
            s,
        ))
}

fn render_todo_input_bar(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let hint = loc4(
        s.locale,
        "输入待办事项…",
        "輸入待辦事項…",
        "輸入待辦事項…",
        "Add a todo…",
    );
    let add_text = loc4(s.locale, "添加", "新增", "新增", "Add");
    let focused = s.todo_draft.focused;
    row()
        .key("island-todos-input-bar")
        .w_full()
        .h(26.0)
        .px(7.0)
        .gap(6.0)
        .radius(8.0)
        .fill(palette.card_subtle_bg)
        .border(
            1.0,
            if focused {
                palette.accent_im.alpha(0.75)
            } else {
                Color::TRANSPARENT
            },
        )
        .center_y()
        .hit()
        .on_press(focus_todo_draft())
        .child(
            text_input(&s.todo_draft, TextStyle::new(11.5, 480.0))
                .key("island-todos-draft-input")
                .label(hint)
                .single_line()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .color(palette.text_primary)
                .placeholder(hint, palette.text_muted)
                .on_edit_handler(edit_todo_draft())
                .on_submit_handler(submit_todo_draft()),
        )
        .child(
            el().key("island-todos-draft-add")
                .role("button")
                .label(add_text)
                .px(8.0)
                .py(2.5)
                .radius(6.0)
                .fill(palette.accent_im.alpha(0.22))
                .hover(palette.accent_im.alpha(0.34))
                .center()
                .hit()
                .on_press(submit_todo_draft())
                .child(
                    text(add_text)
                        .font(TextStyle::new(10.5, 640.0))
                        .color(palette.accent_im),
                ),
        )
}

fn render_todo_row(
    idx: usize,
    todo: &TodoItem,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let toggle_label = if todo.completed {
        format!(
            "{} {}",
            loc4(locale, "取消完成", "取消完成", "取消完成", "Uncheck"),
            todo.title
        )
    } else {
        format!(
            "{} {}",
            loc4(locale, "完成待办", "完成待辦", "完成待辦", "Complete"),
            todo.title
        )
    };
    let checkbox = el()
        .key(format!("island-todo-check-{idx}"))
        .role("checkbox")
        .label(toggle_label)
        .size(16.0, 16.0)
        .radius(8.0)
        .fill(if todo.completed {
            palette.accent_im
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.4,
            if todo.completed {
                palette.accent_im
            } else {
                palette.text_muted
            },
        )
        .hover(palette.pill_button_hover)
        .center()
        .hit()
        .on_press(press_daily(DailyAction::ToggleTodo(todo.id.clone())))
        .child(if todo.completed {
            icon(&MacIcon::CHECKMARK, 9.5).color(palette.on_accent)
        } else {
            el().size(1.0, 1.0)
        });

    let mut content = row()
        .key(format!("island-todo-row-{idx}"))
        .w_full()
        .px(5.0)
        .py(4.0)
        .gap(7.0)
        .radius(7.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .child(checkbox)
        .child(
            text(todo.title.clone())
                .font(TextStyle::new(11.5, if todo.completed { 460.0 } else { 580.0 }))
                .color(if todo.completed {
                    palette.text_muted
                } else {
                    palette.text_primary
                })
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );

    if let Some(tag) = repeat_badge_label(todo.repeat, locale) {
        content = content.child(
            text(tag)
                .font(TextStyle::new(9.5, 580.0))
                .color(palette.accent_daily),
        );
    }
    if todo.remind_at_unix_secs.is_some() {
        content = content.child(icon(&MacIcon::BELL, 10.5).color(palette.accent_warning));
    }

    let del_prefix = loc4(locale, "删除待办", "刪除待辦", "刪除待辦", "Delete todo");
    content.child(
        el().key(format!("island-todo-delete-{idx}"))
            .role("button")
            .label(format!("{del_prefix} {}", todo.title))
            .size(19.0, 19.0)
            .radius(5.0)
            .hover(palette.accent_danger.alpha(0.20))
            .center()
            .hit()
            .on_press(press_daily(DailyAction::DeleteTodo(todo.id.clone())))
            .child(icon(&MacIcon::TRASH, 10.5).color(palette.text_muted)),
    )
}

/// Renders the dedicated NanoIsland v3 Repeating Todos page in a clean top-bottom layout.
pub fn render_todos_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.daily;
    let locale = s.locale;
    let mut ordered: Vec<&TodoItem> = snap.todos.iter().collect();
    if snap.todo_sort_mode == 1 {
        ordered.sort_by_key(|t| (t.completed, t.remind_at_unix_secs.unwrap_or(i64::MAX)));
    }

    let list_el = if ordered.is_empty() {
        col()
            .key("island-daily-todos-empty")
            .w_full()
            .grow(1.0)
            .py(12.0)
            .gap(5.0)
            .center()
            .child(icon(&MacIcon::CHECKMARK_CIRCLE, 18.0).color(palette.accent_im))
            .child(
                text(loc4(
                    locale,
                    "暂无待办事项，专注当下",
                    "尚無待辦事項，專注當下",
                    "暫無待辦事項，專注當下",
                    "No todos yet — stay focused",
                ))
                .font(TextStyle::new(11.0, 540.0))
                .color(palette.text_muted),
            )
    } else {
        let mut list = col().key("island-daily-todos-tab").w_full().gap(2.0);
        for (idx, todo) in ordered.into_iter().enumerate() {
            if idx > 0 {
                list = list.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.55)));
            }
            list = list.child(render_todo_row(idx, todo, locale, palette));
        }
        col()
            .key("island-todos-list-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .hit()
            .on_wheel_handler(wheel_scroll_list("island-todos-list-scroll"))
            .child(list)
    };

    col()
        .key("island-page-todos")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_top_summary_bar(s, palette))
        .child(render_todo_input_bar(s, palette))
        .child(list_el)
}
