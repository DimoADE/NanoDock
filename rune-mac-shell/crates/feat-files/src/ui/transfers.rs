//! Floating file-transfer progress popover mounted in `DualPlaneOverlayHost`.

use macos_kit::MacTheme;
use macos_kit::controls::{MacProgressBar, ProgressBarSize};
use macos_kit::icons::MacIcon;
use macos_kit::materials::{
    ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass_with_spec,
};
use macos_kit::tokens::GlassTier;
use rune::{El, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};

use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

use super::model::{
    FilesAction, FilesFileOpAction, FilesTransferStatus, NANOFILES_COMMAND_BAR_HEIGHT_DIP,
    NANOFILES_TAB_BAR_HEIGHT_DIP, NANOFILES_TOOLBAR_HEIGHT_DIP,
};
use super::state::NanoFilesState;
use super::tab_bar::should_show_top_tab_bar;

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
            list = list.child(build_transfer_row(task, s, theme, colors));
        }
    }

    let card = col()
        .key("nanofiles-transfer-popover")
        .w(320.0)
        .max_h(260.0)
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
            col()
                .w_full()
                .max_h(196.0)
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
    let x = (win_w - 344.0).clamp(8.0, (win_w - 328.0).max(8.0));
    let y = anchor_y.clamp(8.0, (win_h - 270.0).max(8.0));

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
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let id = task.task_id;
    let finished = task.finished;
    let subtitle = if let Some(err) = &task.error {
        format!("{}: {err}", s.transfer_failed)
    } else if finished {
        s.transfer_finished.to_owned()
    } else {
        format!(
            "{} ({}/{})",
            task.current_item, task.items_done, task.items_total
        )
    };

    let action_btn = el()
        .key(format!("nanofiles-xfer-act-{id}"))
        .role("button")
        .label(if finished {
            s.transfer_dismiss
        } else {
            s.transfer_cancel
        })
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
        );

    let bar = MacProgressBar::new(Some(task.progress.clamp(0.0, 1.0)))
        .bar_size(ProgressBarSize::Small)
        .width(Some(288.0))
        .build(theme);

    col()
        .key(format!("nanofiles-xfer-{id}"))
        .w_full()
        .gap(5.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(&task.label)
                        .font(TextStyle::new(12.0, 550.0))
                        .color(palette.label_primary)
                        .truncate()
                        .grow(1.0)
                        .shrink(),
                )
                .child(action_btn),
        )
        .child(bar)
        .child(
            text(subtitle)
                .font(TextStyle::new(11.0, 420.0))
                .color(if task.error.is_some() {
                    colors.transfer_error_fg
                } else {
                    palette.label_secondary
                })
                .truncate(),
        )
}
