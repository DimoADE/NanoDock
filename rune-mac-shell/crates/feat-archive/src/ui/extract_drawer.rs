//! Collapsible right-side Smart Extract drawer inside the NanoArchive Explorer view.
//!
//! Opens automatically when the user invokes "Smart Extract" from NanoFiles so they can
//! inspect archive contents on the left while adjusting destination folder, extract mode,
//! conflict policy, and monitoring live extraction progress on the right.

use macos_kit::controls::{ButtonRole, MacButton, MacSwitch};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::MacAccent;
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{Color, El, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};
use shell_ui::colors::{FilesColors, MonitorPalette, monitor_palette};
use shell_ui::i18n::archive::{ArchiveStrings, archive_strings};

use super::model::{
    ArchiveAction, ArchiveTabState, ExtractConflictOption, ExtractModeOption, ProgressHudStatus,
};
use super::state::NanoArchiveState;

const EXTRACT_DRAWER_WIDTH_DIP: f32 = 264.0;

/// Builds the collapsible right-side Smart Extract configuration & live progress drawer.
pub fn build_extract_drawer(
    state: &NanoArchiveState,
    tab: &ArchiveTabState,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let s = archive_strings(state.locale);
    let mon = monitor_palette(state.dark, state.reduce_transparency);
    let panel = &state.extract_panel;
    let has_sel = !tab.selected_ids.is_empty();

    let header = build_drawer_header(s, theme, colors);
    let dest_box = build_dest_picker(panel.dest_dir.as_str(), s, theme, colors);

    let mut mode_row = row().w_full().gap(4.0);
    for mode in ExtractModeOption::ALL {
        let sel = panel.mode == mode;
        mode_row = mode_row.child(option_pill(
            format!("archive-ext-mode-{mode:?}"),
            mode.label(s),
            sel,
            move |st| st.extract_panel.mode = mode,
            theme,
        ));
    }

    let mut conflict_r1 = row().w_full().gap(4.0);
    let mut conflict_r2 = row().w_full().gap(4.0);
    for (i, conf) in ExtractConflictOption::ALL.into_iter().enumerate() {
        let sel = panel.conflict == conf;
        let pill = option_pill(
            format!("archive-ext-conf-{conf:?}"),
            conf.label(s),
            sel,
            move |st| st.extract_panel.conflict = conf,
            theme,
        );
        if i < 2 {
            conflict_r1 = conflict_r1.child(pill);
        } else {
            conflict_r2 = conflict_r2.child(pill);
        }
    }

    let mut body = col()
        .key("archive-extract-drawer-body")
        .w_full()
        .px(12.0)
        .py(10.0)
        .gap(12.0)
        .child(section(s.extract_dest_dir, dest_box, theme))
        .child(section(s.extract_mode, mode_row, theme))
        .child(section(
            s.extract_conflict,
            col().w_full().gap(4.0).child(conflict_r1).child(conflict_r2),
            theme,
        ))
        .child(
            col()
                .w_full()
                .gap(7.0)
                .child(drawer_switch(
                    "archive-ext-only-sel",
                    s.extract_only_selected,
                    panel.only_selected && has_sel,
                    !has_sel,
                    |st| st.extract_panel.only_selected = !st.extract_panel.only_selected,
                    theme,
                ))
                .child(drawer_switch(
                    "archive-ext-open-after",
                    s.extract_open_after,
                    panel.open_after,
                    false,
                    |st| st.extract_panel.open_after = !st.extract_panel.open_after,
                    theme,
                )),
        );

    if let Some(status) = panel.status {
        body = body.child(build_progress_card(state, status, s, theme, &mon, colors));
    }

    let running = matches!(
        panel.status,
        Some(ProgressHudStatus::Running | ProgressHudStatus::Paused)
    );
    let footer = row()
        .key("archive-extract-drawer-footer")
        .w_full()
        .px(12.0)
        .py(10.0)
        .child(
            MacButton::new(s.extract_start_now)
                .key("archive-extract-start-btn")
                .icon(&MacIcon::ARCHIVE_EXTRACT)
                .role(ButtonRole::Prominent)
                .disabled(running)
                .on_press(|st: &mut NanoArchiveState| st.emit(ArchiveAction::ExtractDrawerStart))
                .build(theme)
                .w_full(),
        );

    col()
        .key("archive-extract-drawer")
        .w(EXTRACT_DRAWER_WIDTH_DIP)
        .h_full()
        .min_h(0.0)
        .fill(colors.command_bar_bg)
        .child(header)
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
        .child(
            el().key("archive-extract-drawer-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body),
        )
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
        .child(footer)
}

fn build_drawer_header(s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors) -> El {
    let p = theme.palette();
    row()
        .key("archive-extract-drawer-head")
        .w_full()
        .h(38.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .child(
            icon(&MacIcon::ARCHIVE_EXTRACT, 13.0)
                .color(theme.accent_color())
                .a11y_hidden(),
        )
        .child(
            text(s.extract_drawer_title)
                .font(TextStyle::new(12.5, 620.0))
                .color(p.label_primary),
        )
        .child(spacer())
        .child(
            el().key("archive-extract-drawer-close")
                .role("button")
                .label(s.dialog_close)
                .size(22.0, 22.0)
                .radius(6.0)
                .center()
                .hover(colors.row_hover_bg)
                .hit()
                .on_press(|st: &mut NanoArchiveState| {
                    st.extract_panel.open = false;
                    st.emit(ArchiveAction::ExtractDrawerToggle(false));
                })
                .child(icon(&MacIcon::XMARK, 9.5).color(p.label_secondary).a11y_hidden()),
        )
}

fn build_dest_picker(
    dest_dir: &str,
    s: &ArchiveStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let p = theme.palette();
    let dest_display = if dest_dir.is_empty() { "..." } else { dest_dir };
    row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h(26.0)
                .px(8.0)
                .radius(7.0)
                .center_y()
                .fill(colors.input_well_bg)
                .border(theme.hairline_dip(), colors.input_well_border)
                .child(
                    text(dest_display)
                        .font(TextStyle::new(11.0, 460.0))
                        .color(p.label_primary)
                        .truncate()
                        .shrink(),
                ),
        )
        .child(
            el().key("archive-extract-browse-btn")
                .role("button")
                .label(s.extract_browse)
                .h(26.0)
                .px(8.0)
                .radius(7.0)
                .center()
                .fill(p.fill_tertiary)
                .hover(colors.row_hover_bg)
                .hit()
                .on_press(|st: &mut NanoArchiveState| st.emit(ArchiveAction::ExtractDrawerBrowseDest))
                .child(
                    text(s.extract_browse)
                        .font(TextStyle::new(11.0, 540.0))
                        .color(p.label_primary),
                ),
        )
}

fn build_progress_card(
    state: &NanoArchiveState,
    status: ProgressHudStatus,
    s: &ArchiveStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
    colors: &FilesColors,
) -> El {
    let panel = &state.extract_panel;
    let p = theme.palette();
    let pct = (panel.progress.clamp(0.0, 1.0) * 100.0).round() as u32;
    let tint = match status {
        ProgressHudStatus::Completed => MacAccent::Green.color(theme.dark, theme.high_contrast),
        ProgressHudStatus::Failed => MacAccent::Red.color(theme.dark, theme.high_contrast),
        ProgressHudStatus::Paused => MacAccent::Orange.color(theme.dark, theme.high_contrast),
        ProgressHudStatus::Running => theme.accent_color(),
    };
    let track_w = EXTRACT_DRAWER_WIDTH_DIP - 44.0;
    let fill_w = (track_w * panel.progress.clamp(0.0, 1.0)).max(if pct > 0 { 4.0 } else { 0.0 });
    let tid = panel.active_task_id.unwrap_or(0);

    let mut card = col()
        .key("archive-extract-progress-card")
        .w_full()
        .px(10.0)
        .py(9.0)
        .gap(6.0)
        .radius(10.0)
        .continuous_corners()
        .fill(mon.card_fill)
        .border(theme.hairline_dip(), mon.card_border)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(s.extract_progress)
                        .font(TextStyle::new(11.0, 620.0))
                        .color(p.label_primary),
                )
                .child(spacer())
                .child(
                    text(format!("{pct}%"))
                        .font(TextStyle::new(11.0, 620.0).tabular_nums())
                        .color(tint),
                ),
        )
        .child(
            el().w(track_w)
                .h(5.0)
                .radius(2.5)
                .fill(p.fill_tertiary)
                .clip_rounded(2.5)
                .child(el().w(fill_w).h(5.0).radius(2.5).fill(tint)),
        );

    let detail = if let Some(ref err) = panel.error_message {
        err.as_str()
    } else if !panel.current_file.is_empty() {
        panel.current_file.as_str()
    } else if status == ProgressHudStatus::Completed {
        s.done
    } else {
        ""
    };
    if !detail.is_empty() {
        card = card.child(
            text(detail)
                .font(TextStyle::new(10.5, 440.0))
                .color(if status == ProgressHudStatus::Failed {
                    tint
                } else {
                    p.label_secondary
                })
                .truncate(),
        );
    }

    if matches!(status, ProgressHudStatus::Running | ProgressHudStatus::Paused) {
        let meta = if panel.eta_label.is_empty() {
            panel.speed_label.clone()
        } else {
            format!("{} · {}", panel.speed_label, panel.eta_label)
        };
        card = card.child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(meta)
                        .font(TextStyle::new(10.0, 480.0).tabular_nums())
                        .color(p.label_tertiary)
                        .truncate()
                        .shrink(),
                )
                .child(spacer())
                .child(mini_btn(
                    "archive-ext-pause",
                    if status == ProgressHudStatus::Paused { s.resume } else { s.pause },
                    move |st| {
                        let act = if status == ProgressHudStatus::Paused {
                            ArchiveAction::QueueResume(tid)
                        } else {
                            ArchiveAction::QueuePause(tid)
                        };
                        st.emit(act);
                    },
                    theme,
                    colors,
                ))
                .child(mini_btn(
                    "archive-ext-cancel",
                    s.cancel,
                    move |st| st.emit(ArchiveAction::QueueCancel(tid)),
                    theme,
                    colors,
                )),
        );
    } else if status == ProgressHudStatus::Completed && !panel.output_dir.is_empty() {
        let out = panel.output_dir.clone();
        card = card.child(mini_btn(
            "archive-ext-open-folder",
            s.open_folder,
            move |st| st.emit(ArchiveAction::QueueRevealFolder(out.clone())),
            theme,
            colors,
        ));
    }

    card
}

fn option_pill(
    key: String,
    label: &'static str,
    selected: bool,
    on_press: impl Fn(&mut NanoArchiveState) + 'static,
    theme: &MacTheme,
) -> El {
    let p = theme.palette();
    let accent = theme.accent_color();
    el().key(key)
        .role("radio")
        .label(label)
        .grow(1.0)
        .h(24.0)
        .px(5.0)
        .radius(6.5)
        .center()
        .fill(if selected {
            accent.alpha(if theme.dark { 0.24 } else { 0.13 })
        } else {
            p.fill_tertiary
        })
        .border(theme.hairline_dip(), if selected { accent } else { Color::TRANSPARENT })
        .hit()
        .on_press(on_press)
        .child(
            text(label)
                .font(TextStyle::new(10.5, if selected { 600.0 } else { 460.0 }))
                .color(if selected { accent } else { p.label_primary })
                .truncate(),
        )
}

fn mini_btn(
    key: &'static str,
    label: &'static str,
    on_press: impl Fn(&mut NanoArchiveState) + 'static,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .h(22.0)
        .px(8.0)
        .radius(6.0)
        .center()
        .fill(theme.palette().fill_tertiary)
        .hover(colors.row_hover_bg)
        .hit()
        .on_press(on_press)
        .child(
            text(label)
                .font(TextStyle::new(10.5, 540.0))
                .color(theme.palette().label_primary),
        )
}

fn section(title: &'static str, content: El, theme: &MacTheme) -> El {
    col()
        .w_full()
        .gap(5.0)
        .child(
            text(title)
                .font(TextStyle::new(11.0, 600.0))
                .color(theme.palette().label_secondary),
        )
        .child(content)
}

fn drawer_switch(
    key: &'static str,
    label: &'static str,
    on: bool,
    disabled: bool,
    on_toggle: impl Fn(&mut NanoArchiveState) + 'static,
    theme: &MacTheme,
) -> El {
    row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(label)
                .font(TextStyle::new(11.0, 460.0))
                .color(if disabled {
                    theme.palette().label_tertiary
                } else {
                    theme.palette().label_primary
                })
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(
            MacSwitch::new(on)
                .key(key)
                .disabled(disabled)
                .on_toggle(on_toggle)
                .build(theme),
        )
}
