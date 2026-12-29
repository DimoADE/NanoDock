//! Floating file-transfer progress popover mounted in `DualPlaneOverlayHost` (`OP-P0-03`, `OP-P1-05`, `OP-P2-02`).

use macos_kit::MacTheme;
use macos_kit::controls::{CheckState, MacCheckbox, MacProgressBar, ProgressBarSize};
use macos_kit::icons::MacIcon;
use macos_kit::materials::{
    ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass_with_spec,
};
use macos_kit::tokens::{GlassTier, MacTextStyleExt};
use rune::{El, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};

use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

use super::model::{
    FilesAction, FilesFileOpAction, FilesTransferFailureItem, FilesTransferStatus,
    NANOFILES_COMMAND_BAR_HEIGHT_DIP, NANOFILES_TAB_BAR_HEIGHT_DIP, NANOFILES_TOOLBAR_HEIGHT_DIP,
};
use super::state::NanoFilesState;
use super::tab_bar::should_show_top_tab_bar;

const POPOVER_WIDTH_DIP: f32 = 368.0;
const POPOVER_MAX_HEIGHT_DIP: f32 = 380.0;

/// Formats a byte-per-second throughput rate into concise human-readable units (e.g. `184.2 MB/s`).
#[must_use]
pub fn format_transfer_speed(bytes_per_sec: u64) -> String {
    if bytes_per_sec == 0 {
        return String::new();
    }
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let rate = bytes_per_sec as f64;
    if rate >= GB {
        format!("{:.2} GB/s", rate / GB)
    } else if rate >= MB {
        format!("{:.1} MB/s", rate / MB)
    } else if rate >= KB {
        format!("{:.0} KB/s", (rate / KB).max(1.0))
    } else {
        format!("{bytes_per_sec} B/s")
    }
}

/// Formats estimated remaining seconds into a concise ETA string (e.g. `~14s`, `~2m 15s`, `~1h 05m`).
#[must_use]
pub fn format_transfer_eta(eta_secs: Option<u64>, prefix: &str) -> String {
    let Some(secs) = eta_secs else {
        return String::new();
    };
    let dur = if secs >= 3_600 {
        format!("~{}h {:02}m", secs / 3_600, (secs % 3_600) / 60)
    } else if secs >= 60 {
        format!("~{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("~{secs}s")
    };
    if prefix.is_empty() {
        dur
    } else {
        format!("{prefix} {dur}")
    }
}

/// Builds the floating transfer progress popover anchored below the command bar.
pub fn build_transfer_popover_overlay(
    state: &NanoFilesState,
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> Option<El> {
    if !state.show_transfer_popover {
        return None;
    }
    let s = files_strings(state.locale);
    let palette = theme.palette();

    let mut list = col().w_full().gap(10.0);
    if state.transfers.is_empty() {
        list = list.child(
            text(s.transfer_empty)
                .font(TextStyle::new(12.0, 450.0))
                .color(palette.label_tertiary),
        );
    } else {
        for task in &state.transfers {
            let expanded = !state.collapsed_failed_transfer_ids.contains(&task.task_id);
            list = list.child(build_transfer_row(task, expanded, s, theme, colors));
        }
    }

    let verify_toggle = MacCheckbox::new(if state.verify_after_copy {
        CheckState::Checked
    } else {
        CheckState::Unchecked
    })
    .key("nanofiles-transfer-verify-toggle")
    .label(s.transfer_verify_label)
    .on_toggle(|st: &mut NanoFilesState| {
        st.verify_after_copy = !st.verify_after_copy;
        st.dispatch(FilesAction::FileOp(FilesFileOpAction::ToggleVerifyAfterCopy));
    })
    .build(theme);

    let card = col()
        .key("nanofiles-transfer-popover")
        .w(POPOVER_WIDTH_DIP)
        .max_h(POPOVER_MAX_HEIGHT_DIP)
        .padding(14.0)
        .gap(10.0)
        .radius(14.0)
        .continuous_corners()
        .clip_rounded(14.0)
        .border(1.0, colors.quick_look_border)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(
                    text(s.transfer_title)
                        .font(TextStyle::new(13.0, 620.0))
                        .color(palette.label_primary),
                )
                .child(spacer())
                .child(
                    el()
                        .key("nanofiles-transfer-close")
                        .role("button")
                        .label(s.dlg_close)
                        .size(20.0, 20.0)
                        .radius(10.0)
                        .center()
                        .hover(colors.row_hover_bg)
                        .hit()
                        .on_press(|st: &mut NanoFilesState| {
                            st.show_transfer_popover = false;
                        })
                        .child(
                            icon(&MacIcon::XMARK, 10.0)
                                .color(palette.label_secondary)
                                .a11y_hidden(),
                        ),
                ),
        )
        .child(
            row()
                .key("nanofiles-transfer-verify-row")
                .w_full()
                .center_y()
                .child(verify_toggle),
        )
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
        .child(
            col()
                .w_full()
                .max_h(280.0)
                .scroll(ScrollSpec::default())
                .child(list),
        );

    let styled = if theme.reduce_transparency {
        card.fill(colors.quick_look_surface_bg)
    } else {
        apply_liquid_glass_with_spec(card, theme, GlassTier::MediumLarge, 14.0, None, 1.0)
    };
    let card_shadowed = apply_elevation_shadow_level(styled, theme, ShadowElevation::Popover);

    let tab_h = if should_show_top_tab_bar(state) {
        NANOFILES_TAB_BAR_HEIGHT_DIP
    } else {
        0.0
    };
    let anchor_y = tab_h + NANOFILES_TOOLBAR_HEIGHT_DIP + NANOFILES_COMMAND_BAR_HEIGHT_DIP + 8.0;
    let x = (win_w - POPOVER_WIDTH_DIP - 24.0).clamp(8.0, (win_w - POPOVER_WIDTH_DIP - 8.0).max(8.0));
    let y = anchor_y.clamp(8.0, (win_h - 320.0).max(8.0));

    Some(
        el().key("nanofiles-transfer-backdrop")
            .w_full()
            .h_full()
            .on_background_press(|st: &mut NanoFilesState| {
                st.show_transfer_popover = false;
            })
            .child(
                el().absolute(x, y)
                    .child(card_shadowed.hit().on_press(|_: &mut NanoFilesState| {})),
            ),
    )
}

fn build_transfer_row(
    task: &FilesTransferStatus,
    failed_expanded: bool,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let id = task.task_id;
    let finished = task.finished;
    let paused = task.paused && !finished;
    let subtitle = if let Some(err) = &task.error {
        format!("{}: {err}", s.transfer_failed)
    } else if finished {
        s.transfer_finished.to_owned()
    } else if paused {
        format!(
            "{} · {} ({}/{})",
            s.transfer_paused, task.current_item, task.items_done, task.items_total
        )
    } else {
        format!(
            "{} ({}/{})",
            task.current_item, task.items_done, task.items_total
        )
    };

    let mut header = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            text(&task.label)
                .font(TextStyle::new(12.0, 560.0))
                .color(palette.label_primary)
                .truncate()
                .grow(1.0)
                .shrink(),
        );

    if paused {
        header = header.child(
            row()
                .key(format!("nanofiles-xfer-paused-pill-{id}"))
                .h(18.0)
                .px(6.0)
                .radius(9.0)
                .center()
                .fill(colors.acl_banner_bg)
                .child(
                    text(s.transfer_paused)
                        .font(TextStyle::new(10.0, 600.0))
                        .color(colors.acl_banner_fg),
                ),
        );
    }

    if !finished {
        let pause_label = if paused { s.transfer_resume } else { s.transfer_pause };
        header = header.child(
            row()
                .key(format!("nanofiles-xfer-pause-{id}"))
                .role("button")
                .label(pause_label)
                .h(20.0)
                .px(7.0)
                .radius(6.0)
                .center()
                .fill(colors.search_option_bg)
                .hover(colors.search_option_hover_bg)
                .hit()
                .on_press(move |st: &mut NanoFilesState| {
                    st.dispatch(FilesAction::FileOp(FilesFileOpAction::TogglePauseTransfer(id)));
                })
                .child(
                    text(pause_label)
                        .font(TextStyle::new(10.5, 560.0))
                        .color(palette.label_primary),
                ),
        );
    }

    header = header.child(
        el()
            .key(format!("nanofiles-xfer-act-{id}"))
            .role("button")
            .label(if finished { s.transfer_dismiss } else { s.transfer_cancel })
            .size(20.0, 20.0)
            .radius(10.0)
            .center()
            .hover(colors.row_hover_bg)
            .hit()
            .on_press(move |st: &mut NanoFilesState| {
                if finished {
                    st.dispatch(FilesAction::FileOp(FilesFileOpAction::DismissTransfer(id)));
                } else {
                    st.dispatch(FilesAction::FileOp(FilesFileOpAction::CancelTransfer(id)));
                }
            })
            .child(
                icon(&MacIcon::XMARK, 10.0)
                    .color(palette.label_secondary)
                    .a11y_hidden(),
            ),
    );

    let bar = MacProgressBar::new(Some(task.progress.clamp(0.0, 1.0)))
        .bar_size(ProgressBarSize::Small)
        .width(Some(POPOVER_WIDTH_DIP - 32.0))
        .build(theme);

    let speed_str = format_transfer_speed(task.bytes_per_sec);
    let eta_str = format_transfer_eta(task.eta_secs, s.transfer_eta_prefix);
    let has_metrics = !finished && (!speed_str.is_empty() || !eta_str.is_empty());

    let mut card = col()
        .key(format!("nanofiles-xfer-{id}"))
        .w_full()
        .gap(5.0)
        .child(header)
        .child(bar)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    text(subtitle)
                        .font(TextStyle::new(11.0, 440.0))
                        .color(if task.error.is_some() {
                            colors.transfer_error_fg
                        } else {
                            palette.label_secondary
                        })
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .children(has_metrics.then(|| {
                    let metric_text = match (speed_str.is_empty(), eta_str.is_empty()) {
                        (false, false) => format!("{speed_str} · {eta_str}"),
                        (false, true) => speed_str,
                        (true, false) => eta_str,
                        (true, true) => String::new(),
                    };
                    text(metric_text)
                        .font(TextStyle::new(10.5, 560.0).tabular_nums())
                        .color(theme.accent_color())
                })),
        );

    if !task.failed_items.is_empty() {
        card = card.child(build_failed_items_section(
            id,
            &task.failed_items,
            failed_expanded,
            s,
            theme,
            colors,
        ));
    }
    card
}

fn build_failed_items_section(
    task_id: u64,
    items: &[FilesTransferFailureItem],
    expanded: bool,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let toggle_label = format!("{} ({})", s.transfer_failed_items_title, items.len());
    let mut section = col()
        .key(format!("nanofiles-xfer-failed-sec-{task_id}"))
        .w_full()
        .padding(8.0)
        .gap(6.0)
        .radius(8.0)
        .fill(colors.toast_error_bg)
        .border(theme.hairline_dip(), colors.toast_error_border)
        .child(
            row()
                .key(format!("nanofiles-xfer-failed-toggle-{task_id}"))
                .role("button")
                .label(toggle_label.clone())
                .w_full()
                .gap(6.0)
                .center_y()
                .hover(colors.row_hover_bg)
                .hit()
                .on_press(move |st: &mut NanoFilesState| {
                    if let Some(pos) = st
                        .collapsed_failed_transfer_ids
                        .iter()
                        .position(|&x| x == task_id)
                    {
                        st.collapsed_failed_transfer_ids.remove(pos);
                    } else {
                        st.collapsed_failed_transfer_ids.push(task_id);
                    }
                })
                .child(
                    icon(&MacIcon::EXCLAMATION_TRIANGLE, 11.5)
                        .color(colors.toast_error_fg)
                        .a11y_hidden(),
                )
                .child(
                    text(toggle_label)
                        .font(TextStyle::new(11.0, 600.0))
                        .color(colors.toast_error_fg)
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    icon(
                        if expanded {
                            &MacIcon::CHEVRON_DOWN
                        } else {
                            &MacIcon::CHEVRON_RIGHT
                        },
                        9.5,
                    )
                    .color(colors.toast_error_fg)
                    .a11y_hidden(),
                ),
        );

    if expanded {
        for (idx, item) in items.iter().enumerate() {
            section = section.child(build_failed_item_row(task_id, idx, item, s, theme, colors));
        }
    }
    section
}

fn build_failed_item_row(
    task_id: u64,
    idx: usize,
    item: &FilesTransferFailureItem,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let retry_path = item.path.clone();
    let skip_path = item.path.clone();
    let lock_hint = item
        .locking_processes
        .first()
        .map(|p| format!("{} · {}", item.reason, p.format_badge()))
        .unwrap_or_else(|| item.reason.clone());

    row()
        .key(format!("nanofiles-xfer-failed-item-{task_id}-{idx}"))
        .w_full()
        .gap(6.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(&item.name)
                        .font(TextStyle::new(11.0, 560.0))
                        .color(palette.label_primary)
                        .truncate(),
                )
                .child(
                    text(lock_hint)
                        .font(TextStyle::new(10.0, 440.0))
                        .color(palette.label_secondary)
                        .truncate(),
                ),
        )
        .child(
            row()
                .key(format!("nanofiles-xfer-retry-{task_id}-{idx}"))
                .role("button")
                .label(s.transfer_retry_item)
                .h(20.0)
                .px(7.0)
                .radius(5.0)
                .center()
                .fill(colors.props_card_bg)
                .hover(colors.search_option_hover_bg)
                .hit()
                .on_press(move |st: &mut NanoFilesState| {
                    st.dispatch(FilesAction::FileOp(FilesFileOpAction::RetryTransferItem {
                        task_id,
                        path: retry_path.clone(),
                    }));
                })
                .child(
                    text(s.transfer_retry_item)
                        .font(TextStyle::new(10.0, 560.0))
                        .color(palette.label_primary),
                ),
        )
        .child(
            row()
                .key(format!("nanofiles-xfer-skip-{task_id}-{idx}"))
                .role("button")
                .label(s.transfer_skip_item)
                .h(20.0)
                .px(7.0)
                .radius(5.0)
                .center()
                .fill(colors.props_card_bg)
                .hover(colors.search_option_hover_bg)
                .hit()
                .on_press(move |st: &mut NanoFilesState| {
                    st.dispatch(FilesAction::FileOp(FilesFileOpAction::SkipTransferItem {
                        task_id,
                        path: skip_path.clone(),
                    }));
                })
                .child(
                    text(s.transfer_skip_item)
                        .font(TextStyle::new(10.0, 500.0))
                        .color(palette.label_secondary),
                ),
        )
}
