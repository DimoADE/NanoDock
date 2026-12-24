//! Liquid Glass modal overlays for Password Prompt, Integrity Test Report, Zip Bomb Alert,
//! In-Memory Quick Look, and RenameEntry.

use macos_kit::controls::{ButtonRole, CheckState, MacButton, MacCheckbox};
use macos_kit::icons::MacIcon;
use macos_kit::overlays::MacSheet;
use macos_kit::tokens::MacAccent;
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{El, ScrollSpec, TextStyle, col, el, icon, row, spacer, text, text_input};
use shell_ui::colors::FilesColors;
use shell_ui::i18n::archive::{ArchiveStrings, archive_strings};

use super::model::{ArchiveAction, ArchiveDialogState};
use super::state::NanoArchiveState;

/// Builds the active Liquid Glass modal overlay if a dialog is open.
pub fn build_dialog_overlay(state: &NanoArchiveState, theme: &MacTheme, colors: &FilesColors) -> Option<El> {
    let s = archive_strings(state.locale);
    let sheet = match &state.dialog {
        ArchiveDialogState::None => return None,
        ArchiveDialogState::PasswordPrompt { archive_name, error } => {
            build_password_sheet(state, archive_name, error.as_deref(), s, theme, colors)
        }
        ArchiveDialogState::TestReport {
            archive_name, passed, checked_entries, total_bytes_label, corrupted_items, elapsed_ms,
        } => build_test_report_sheet(
            archive_name, *passed, *checked_entries, total_bytes_label, corrupted_items, *elapsed_ms, s, theme, colors,
        ),
        ArchiveDialogState::ZipBombAlert {
            archive_name, uncompressed_label, packed_label, ratio_label, reason,
        } => build_zip_bomb_sheet(
            archive_name, uncompressed_label, packed_label, ratio_label, reason, s, theme, colors,
        ),
        ArchiveDialogState::QuickLook {
            entry_name, size_label, mime_label, text_preview, is_image, truncated, ..
        } => build_quick_look_sheet(
            entry_name, size_label, mime_label, text_preview, *is_image, *truncated, s, theme, colors,
        ),
        ArchiveDialogState::RenameEntry { entry_path } => build_rename_sheet(state, entry_path, s, theme, colors),
    };

    Some(col().key("archive-modal-scrim").w_full().h_full().fill(colors.modal_scrim).center().child(sheet))
}

fn build_password_sheet(
    state: &NanoArchiveState, archive_name: &str, error: Option<&str>,
    s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors,
) -> El {
    let p = theme.palette();
    let mut body = col().w_full().px(20.0).gap(10.0)
        .child(
            row().w_full().h(30.0).px(8.0).gap(6.0).radius(7.0).center_y()
                .fill(colors.input_well_bg).border(theme.hairline_dip(), colors.input_well_border)
                .child(icon(&MacIcon::LOCK, 13.0).color(theme.accent_color()).a11y_hidden())
                .child(
                    text_input(&state.dialog_password_edit, TextStyle::new(12.5, 460.0))
                        .key("archive-dlg-password-input").label(s.dialog_password_title)
                        .single_line().grow(1.0).shrink().color(p.label_primary)
                        .placeholder(s.wizard_password_placeholder, p.label_tertiary)
                        .on_edit(|st: &mut NanoArchiveState| &mut st.dialog_password_edit),
                )
                .child(
                    el().key("archive-dlg-pw-eye").role("button").label(s.preview)
                        .size(22.0, 22.0).radius(5.0).center().hover(colors.row_hover_bg).hit()
                        .on_press(|st: &mut NanoArchiveState| st.dialog_password_visible = !st.dialog_password_visible)
                        .child(icon(if state.dialog_password_visible { &MacIcon::EYE_SLASH } else { &MacIcon::EYE }, 12.5).color(p.label_secondary).a11y_hidden()),
                ),
        )
        .child(
            MacCheckbox::new(if state.dialog_remember_password { CheckState::Checked } else { CheckState::Unchecked })
                .key("archive-dlg-remember-pw").label(s.dialog_remember_password)
                .on_toggle(|st: &mut NanoArchiveState| st.dialog_remember_password = !st.dialog_remember_password)
                .build(theme),
        );
    if let Some(err) = error {
        body = body.child(text(err).font(TextStyle::new(12.0, 540.0)).color(MacAccent::Red.color(theme.dark, theme.high_contrast)));
    }
    let footer = row().w_full().gap(8.0).center_y().child(spacer())
        .child(MacButton::new(s.cancel).key("archive-dlg-pw-cancel").cancel_button(true)
            .on_press(|st: &mut NanoArchiveState| { st.dialog = ArchiveDialogState::None; st.emit(ArchiveAction::DialogDismiss); }).build(theme))
        .child(MacButton::new(s.dialog_unlock).key("archive-dlg-pw-unlock").role(ButtonRole::Prominent).default_button(true)
            .on_press(|st: &mut NanoArchiveState| {
                let (password, remember) = (st.dialog_password_edit.text.clone(), st.dialog_remember_password);
                st.dialog = ArchiveDialogState::None;
                st.emit(ArchiveAction::DialogConfirmPassword { password, remember });
            }).build(theme));

    MacSheet::new().key("archive-password-sheet").title(s.dialog_password_title).subtitle(archive_name)
        .width(400.0).no_shadow_margin().child(body).footer(footer).build(theme)
}

#[allow(clippy::too_many_arguments)]
fn build_test_report_sheet(
    archive_name: &str, passed: bool, checked_entries: usize, total_bytes_label: &str,
    corrupted_items: &[String], elapsed_ms: u64, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors,
) -> El {
    let status_c = if passed {
        MacAccent::Green.color(theme.dark, theme.high_contrast)
    } else {
        MacAccent::Red.color(theme.dark, theme.high_contrast)
    };
    let title = if passed { s.dialog_test_passed } else { s.dialog_test_failed };
    let glyph = if passed { &MacIcon::SHIELD_CHECK } else { &MacIcon::EXCLAMATION_TRIANGLE };
    let stats = format!("{checked_entries} {} · {total_bytes_label} · {elapsed_ms} ms", s.items_unit);

    let mut body = col().w_full().px(20.0).gap(12.0).child(
        row().w_full().px(12.0).py(12.0).gap(10.0).radius(10.0).center_y()
            .fill(status_c.alpha(if theme.dark { 0.18 } else { 0.10 }))
            .child(icon(glyph, 22.0).color(status_c).a11y_hidden())
            .child(
                col().gap(2.0)
                    .child(text(title).font(TextStyle::new(13.5, 620.0)).color(status_c))
                    .child(text(stats).font(TextStyle::new(12.0, 480.0).tabular_nums()).color(theme.palette().label_secondary)),
            ),
    );
    if !corrupted_items.is_empty() {
        let mut errs = col().w_full().gap(4.0).px(10.0).py(10.0);
        for item in corrupted_items {
            errs = errs.child(text(item).font(TextStyle::new(11.5, 480.0)).color(status_c).truncate());
        }
        body = body.child(col().w_full().max_h(120.0).radius(8.0).fill(colors.quick_look_code_bg).scroll(ScrollSpec::default()).child(errs));
    }

    let footer = row().w_full().child(spacer()).child(
        MacButton::new(s.dialog_close).key("archive-dlg-test-close").role(ButtonRole::Prominent).default_button(true)
            .on_press(|st: &mut NanoArchiveState| { st.dialog = ArchiveDialogState::None; st.emit(ArchiveAction::DialogDismiss); }).build(theme),
    );
    MacSheet::new().key("archive-test-report-sheet").title(title).subtitle(archive_name)
        .width(440.0).no_shadow_margin().child(body).footer(footer).build(theme)
}

#[allow(clippy::too_many_arguments)]
fn build_zip_bomb_sheet(
    archive_name: &str, uncompressed_label: &str, packed_label: &str, ratio_label: &str,
    reason: &str, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors,
) -> El {
    let red = MacAccent::Red.color(theme.dark, theme.high_contrast);
    let metrics = row().w_full().gap(8.0)
        .child(bomb_metric(s.col_packed, packed_label, theme, colors))
        .child(bomb_metric(s.col_size, uncompressed_label, theme, colors))
        .child(bomb_metric(s.col_ratio, ratio_label, theme, colors));

    let body = col().w_full().px(20.0).gap(12.0)
        .child(
            row().w_full().min_w(0.0).px(12.0).py(12.0).gap(10.0).radius(10.0).center_y()
                .fill(red.alpha(if theme.dark { 0.20 } else { 0.11 })).border(theme.hairline_dip(), red.alpha(0.45))
                .child(icon(&MacIcon::EXCLAMATION_TRIANGLE, 22.0).color(red).a11y_hidden())
                .child(text(reason).font(TextStyle::new(12.5, 520.0)).color(theme.palette().label_primary).wrap().min_w(0.0).grow(1.0).shrink()),
        )
        .child(metrics);

    let footer = row().w_full().gap(8.0).center_y().child(spacer())
        .child(MacButton::new(s.dialog_bomb_browse_only).key("archive-dlg-bomb-browse")
            .on_press(|st: &mut NanoArchiveState| { st.dialog = ArchiveDialogState::None; st.emit(ArchiveAction::DialogBombBrowseOnly); }).build(theme))
        .child(MacButton::new(s.dialog_bomb_abort).key("archive-dlg-bomb-abort").role(ButtonRole::ProminentDestructive).default_button(true)
            .on_press(|st: &mut NanoArchiveState| { st.dialog = ArchiveDialogState::None; st.emit(ArchiveAction::DialogBombAbort); }).build(theme));

    MacSheet::new().key("archive-zip-bomb-sheet").title(s.dialog_bomb_title).subtitle(archive_name)
        .width(460.0).no_shadow_margin().child(body).footer(footer).build(theme)
}

fn bomb_metric(label: &str, value: &str, theme: &MacTheme, colors: &FilesColors) -> El {
    let p = theme.palette();
    col().grow(1.0).px(10.0).py(10.0).gap(2.0).radius(8.0)
        .fill(colors.quick_look_code_bg).border(theme.hairline_dip(), colors.hairline)
        .child(text(label).font(TextStyle::new(10.5, 500.0)).color(p.label_tertiary))
        .child(text(value).font(TextStyle::new(13.0, 640.0).tabular_nums()).color(p.label_primary))
}

#[allow(clippy::too_many_arguments)]
fn build_quick_look_sheet(
    entry_name: &str, size_label: &str, mime_label: &str, text_preview: &str,
    is_image: bool, truncated: bool, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors,
) -> El {
    let p = theme.palette();
    let preview = if is_image {
        col().w_full().h(220.0).radius(10.0).fill(colors.quick_look_code_bg).border(theme.hairline_dip(), colors.hairline).center().gap(8.0)
            .child(icon(&MacIcon::PHOTO, 36.0).color(theme.accent_color()).a11y_hidden())
            .child(text(format!("{entry_name} ({size_label})")).font(TextStyle::new(12.5, 520.0)).color(p.label_secondary))
    } else {
        col().w_full().h(240.0).px(12.0).py(12.0).radius(10.0)
            .fill(colors.quick_look_code_bg).border(theme.hairline_dip(), colors.hairline).scroll(ScrollSpec::default())
            .child(text(text_preview).font(TextStyle::new(12.0, 440.0)).color(p.label_primary))
    };

    let mut body = col().w_full().px(20.0).gap(8.0).child(preview);
    if truncated {
        body = body.child(text("In-memory preview capped at 16 MB").font(TextStyle::new(11.0, 460.0)).color(p.label_tertiary));
    }
    let footer = row().w_full().child(spacer()).child(
        MacButton::new(s.dialog_close).key("archive-dlg-ql-close").role(ButtonRole::Prominent)
            .on_press(|st: &mut NanoArchiveState| { st.dialog = ArchiveDialogState::None; st.emit(ArchiveAction::DialogDismiss); }).build(theme),
    );
    MacSheet::new().key("archive-quick-look-sheet").title(entry_name).subtitle(format!("{mime_label} · {size_label}"))
        .width(540.0).no_shadow_margin().child(body).footer(footer).build(theme)
}

fn build_rename_sheet(state: &NanoArchiveState, entry_path: &str, s: &ArchiveStrings, theme: &MacTheme, colors: &FilesColors) -> El {
    let target = entry_path.to_owned();
    let body = col().w_full().px(20.0).child(
        row().w_full().h(30.0).px(8.0).radius(7.0).center_y()
            .fill(colors.input_well_bg).border(theme.hairline_dip(), colors.input_well_border)
            .child(
                text_input(&state.inline_rename_edit, TextStyle::new(12.5, 460.0))
                    .key("archive-dlg-rename-input").label(s.rename_item).single_line().grow(1.0)
                    .color(theme.palette().label_primary).on_edit(|st: &mut NanoArchiveState| &mut st.inline_rename_edit),
            ),
    );
    let footer = row().w_full().gap(8.0).child(spacer())
        .child(MacButton::new(s.cancel).key("archive-dlg-rename-cancel").cancel_button(true)
            .on_press(|st: &mut NanoArchiveState| { st.dialog = ArchiveDialogState::None; st.emit(ArchiveAction::DialogDismiss); }).build(theme))
        .child(MacButton::new(s.rename_item).key("archive-dlg-rename-ok").role(ButtonRole::Prominent).default_button(true)
            .on_press(move |st: &mut NanoArchiveState| {
                let new_name = st.inline_rename_edit.text.trim().to_owned();
                st.dialog = ArchiveDialogState::None;
                if !new_name.is_empty() { st.emit(ArchiveAction::CommitRename { entry_path: target.clone(), new_name }); }
            }).build(theme));

    MacSheet::new().key("archive-rename-sheet").title(s.rename_item).width(360.0)
        .no_shadow_margin().child(body).footer(footer).build(theme)
}
