//! Modal dialogs and sheets (`ConfirmDelete`, `Conflict`, `BatchRename`, `NewFolder`)
//! mounted in `DualPlaneOverlayHost`.

use std::path::PathBuf;

use macos_kit::MacTheme;
use macos_kit::controls::{ButtonRole, CheckState, MacButton, MacCheckbox};
use macos_kit::icons::MacIcon;
use macos_kit::overlays::{AlertAction, AlertLayout, MacAlert, MacSheet};
use rune::{
    El, Key, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, spacer, text, text_input,
};

use shell_files::BatchRenameRule;
use shell_files::ops::{preview_batch_rename, validate_batch_rename_regex};
use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

use super::model::{
    BatchRenamePreviewRow, FilesAction, FilesDialogAction, FilesDialogState, FilesFileOpAction,
    FilesNavAction, FilesSelectionAction,
};
use super::state::NanoFilesState;

/// Builds the active modal dialog (`ConfirmDelete`, `Conflict`, `BatchRename`, `NewFolder`).
pub fn build_dialog_overlay(
    state: &NanoFilesState,
    theme: &MacTheme,
    colors: &FilesColors,
) -> Option<El> {
    let s = files_strings(state.locale);
    match &state.dialog {
        FilesDialogState::None => None,
        FilesDialogState::ConfirmEject(path) | FilesDialogState::EjectFailed(path) => {
            let failed = matches!(state.dialog, FilesDialogState::EjectFailed(_));
            let title = if failed { s.sb_eject_failed } else { s.sb_eject };
            let mut alert = MacAlert::new(title, path.clone())
                .key("nf-eject-alert")
                .key_prefix("nf-eject")
                .icon(&MacIcon::HARD_DRIVE)
                .action(AlertAction::cancel(s.dlg_cancel).on_press(|st: &mut NanoFilesState| {
                    st.dialog = FilesDialogState::None;
                }));
            if !failed {
                let target = path.clone();
                alert = alert.action(AlertAction::primary(s.sb_eject).on_press(move |st: &mut NanoFilesState| {
                    st.dialog = FilesDialogState::None;
                    st.dispatch(FilesAction::Nav(FilesNavAction::EjectDisk(target.clone())));
                }));
            }
            Some(col().w_full().h_full().fill(colors.modal_scrim).center().child(alert.build(theme)))
        }
        FilesDialogState::Rename { .. } => Some(build_new_folder_sheet(state, s, theme, colors)),
        FilesDialogState::ConfirmDelete {
            paths,
            permanent,
            dont_ask_again,
        } => Some(build_delete_alert(
            paths.len(),
            *permanent,
            *dont_ask_again,
            s,
            theme,
            colors,
        )),
        FilesDialogState::Conflict {
            source_name,
            dest_path,
            source_size,
            source_modified,
            dest_size,
            dest_modified,
            remaining_conflicts,
            apply_to_all,
        } => Some(super::dialogs_fs::build_conflict_alert(
            super::dialogs_fs::ConflictAlertProps {
                source_name,
                dest_path,
                source_size,
                source_modified,
                dest_size,
                dest_modified,
                remaining_conflicts: *remaining_conflicts,
                apply_to_all: *apply_to_all,
            },
            s,
            theme,
            colors,
        )),
        FilesDialogState::BatchRename {
            paths,
            case_sensitive,
            use_regex,
            preserve_extension,
            regex_error,
            preview_rows,
            ..
        } => Some(build_batch_rename_sheet(
            state,
            BatchRenameViewProps {
                paths,
                case_sensitive: *case_sensitive,
                use_regex: *use_regex,
                preserve_extension: *preserve_extension,
                regex_error: regex_error.as_deref(),
                preview_rows,
            },
            s,
            theme,
            colors,
        )),
        FilesDialogState::NewFolder { .. } => Some(build_new_folder_sheet(state, s, theme, colors)),
        FilesDialogState::AddSidebarGroup { .. } => {
            Some(build_add_sidebar_group_sheet(state, s, theme, colors))
        }
        FilesDialogState::ArchivePassword {
            archive_path,
            inner_path,
            reason,
        } => Some(super::dialogs_fs::build_archive_password_sheet(
            state,
            archive_path,
            inner_path,
            reason,
            s,
            theme,
            colors,
        )),
        FilesDialogState::AddRemoteConnection {
            protocol,
            allow_insecure_plaintext,
        } => Some(super::dialogs_fs::build_add_remote_connection_sheet(
            state,
            *protocol,
            *allow_insecure_plaintext,
            s,
            theme,
            colors,
        )),
        FilesDialogState::CreateSymlink { parent_dir, is_dir } => {
            Some(super::dialogs_fs::build_create_symlink_sheet(
                state,
                parent_dir,
                *is_dir,
                s,
                theme,
                colors,
            ))
        }
        FilesDialogState::SaveSmartFolder { query, .. } => {
            Some(super::dialogs_fs::build_save_smart_folder_sheet(
                state, query, s, theme, colors,
            ))
        }
    }
}

fn build_delete_alert(
    count: usize,
    permanent: bool,
    dont_ask_again: bool,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let title = if permanent {
        s.dlg_delete_perm_title
    } else {
        s.dlg_delete_trash_title
    };
    let body = format!(
        "{} ({count} {})",
        if permanent {
            s.dlg_delete_perm_body
        } else {
            s.dlg_delete_trash_body
        },
        s.items_unit
    );
    let confirm_label = if permanent {
        s.ctx_delete_permanently
    } else {
        s.ctx_move_to_trash
    };

    let mut alert = MacAlert::new(title, body)
        .key("nanofiles-delete-alert")
        .key_prefix("nf-del")
        .icon(&MacIcon::TRASH)
        .layout(AlertLayout::SideBySide)
        .action(AlertAction::cancel(s.dlg_cancel).on_press(|st: &mut NanoFilesState| {
            st.dialog = FilesDialogState::None;
            st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
        }))
        .action(AlertAction::destructive(confirm_label).on_press(move |st: &mut NanoFilesState| {
            let suppress = matches!(
                st.dialog,
                FilesDialogState::ConfirmDelete {
                    dont_ask_again: true,
                    ..
                }
            );
            st.dialog = FilesDialogState::None;
            st.dispatch(FilesAction::Dialog(FilesDialogAction::ConfirmDelete {
                dont_ask_again: suppress,
            }));
        }));

    if permanent {
        let checkbox = MacCheckbox::new(if dont_ask_again {
            CheckState::Checked
        } else {
            CheckState::Unchecked
        })
        .key("nanofiles-delete-dont-ask")
        .label(s.dlg_dont_ask_again)
        .on_toggle(|st: &mut NanoFilesState| {
            if let FilesDialogState::ConfirmDelete { dont_ask_again, .. } = &mut st.dialog {
                *dont_ask_again = !*dont_ask_again;
            }
        })
        .build(theme);
        alert = alert.accessory(row().w_full().center_y().pt(2.0).child(checkbox));
    }

    let alert = alert.build(theme);

    col().key("nanofiles-delete-scrim")
        .w_full()
        .h_full()
        .fill(colors.modal_scrim)
        .center()
        .child(alert)
}

/// Recomputes live batch-rename preview rows and regex validation inside `state.dialog`.
pub fn recompute_batch_rename_preview(state: &mut NanoFilesState) {
    let start_index = state
        .batch_start_index_edit
        .text
        .trim()
        .parse::<u32>()
        .unwrap_or(1)
        .max(1);
    let zero_pad_width = state
        .batch_zero_pad_edit
        .text
        .trim()
        .parse::<u8>()
        .unwrap_or(0)
        .min(12);
    let prefix = state.batch_prefix_edit.text.clone();
    let suffix = state.batch_suffix_edit.text.clone();
    let find = state.batch_find_edit.text.clone();
    let replace = state.batch_replace_edit.text.clone();
    let sequence_template = state.batch_template_edit.text.clone();

    let FilesDialogState::BatchRename {
        paths,
        prefix: d_prefix,
        suffix: d_suffix,
        find: d_find,
        replace: d_replace,
        sequence_template: d_template,
        start_index: d_start,
        zero_pad_width: d_pad,
        case_sensitive,
        use_regex,
        preserve_extension,
        regex_error,
        preview_rows,
    } = &mut state.dialog
    else {
        return;
    };

    *d_prefix = prefix.clone();
    *d_suffix = suffix.clone();
    *d_find = find.clone();
    *d_replace = replace.clone();
    *d_template = sequence_template.clone();
    *d_start = start_index;
    *d_pad = zero_pad_width;

    *regex_error = if *use_regex && !find.is_empty() {
        validate_batch_rename_regex(&find, *case_sensitive).err()
    } else {
        None
    };

    let rule = BatchRenameRule {
        prefix,
        suffix,
        find,
        replace,
        case_sensitive: *case_sensitive,
        sequence_template: (!sequence_template.is_empty()).then_some(sequence_template),
        start_index: start_index as usize,
        zero_pad_width: usize::from(zero_pad_width),
        use_regex: *use_regex,
        preserve_extension: *preserve_extension,
    };
    let pbufs: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    *preview_rows = preview_batch_rename(&pbufs, &rule)
        .into_iter()
        .map(|item| BatchRenamePreviewRow {
            original: item
                .original
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            target: item.new_name,
            changed: item.changed,
            collision: item.collision,
        })
        .collect();
}

struct BatchRenameViewProps<'a> {
    paths: &'a [String],
    case_sensitive: bool,
    use_regex: bool,
    preserve_extension: bool,
    regex_error: Option<&'a str>,
    preview_rows: &'a [BatchRenamePreviewRow],
}

fn build_batch_rename_footer(
    submit_paths: Vec<String>,
    disabled: bool,
    s: &FilesStrings,
    theme: &MacTheme,
) -> El {
    row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(spacer())
        .child(
            MacButton::new(s.dlg_cancel)
                .key("nanofiles-br-cancel")
                .cancel_button(true)
                .on_press_tx(|st: &mut NanoFilesState, tx: &mut Tx| {
                    st.dialog = FilesDialogState::None;
                    st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
                    tx.focus("nanofiles-root", false);
                })
                .build(theme),
        )
        .child(
            MacButton::new(s.dlg_apply)
                .key("nanofiles-br-apply")
                .role(ButtonRole::Prominent)
                .default_button(true)
                .disabled(disabled)
                .on_press_tx(move |st: &mut NanoFilesState, tx: &mut Tx| {
                    recompute_batch_rename_preview(st);
                    if let FilesDialogState::BatchRename {
                        prefix,
                        suffix,
                        find,
                        replace,
                        sequence_template,
                        start_index,
                        zero_pad_width,
                        case_sensitive,
                        use_regex,
                        preserve_extension,
                        regex_error,
                        preview_rows,
                        ..
                    } = &st.dialog
                    {
                        if regex_error.is_some() || preview_rows.iter().any(|r| r.collision) {
                            return;
                        }
                        let action = FilesAction::FileOp(FilesFileOpAction::SubmitBatchRename {
                            paths: submit_paths.clone(),
                            prefix: prefix.clone(),
                            suffix: suffix.clone(),
                            find: find.clone(),
                            replace: replace.clone(),
                            sequence_template: sequence_template.clone(),
                            start_index: *start_index,
                            zero_pad_width: *zero_pad_width,
                            case_sensitive: *case_sensitive,
                            use_regex: *use_regex,
                            preserve_extension: *preserve_extension,
                        });
                        st.dialog = FilesDialogState::None;
                        st.dispatch(action);
                        tx.focus("nanofiles-root", false);
                    }
                })
                .build(theme),
        )
}

fn build_batch_rename_toggles(
    props: &BatchRenameViewProps<'_>,
    s: &FilesStrings,
    theme: &MacTheme,
) -> El {
    row()
        .w_full()
        .gap(12.0)
        .wrap()
        .center_y()
        .child(
            MacCheckbox::new(if props.case_sensitive { CheckState::Checked } else { CheckState::Unchecked })
                .key("nanofiles-br-case")
                .label(s.search_opt_case)
                .on_toggle(|st: &mut NanoFilesState| {
                    if let FilesDialogState::BatchRename { case_sensitive, .. } = &mut st.dialog {
                        *case_sensitive = !*case_sensitive;
                    }
                    recompute_batch_rename_preview(st);
                })
                .build(theme),
        )
        .child(
            MacCheckbox::new(if props.use_regex { CheckState::Checked } else { CheckState::Unchecked })
                .key("nanofiles-br-regex")
                .label(s.batch_regex)
                .on_toggle(|st: &mut NanoFilesState| {
                    if let FilesDialogState::BatchRename { use_regex, .. } = &mut st.dialog {
                        *use_regex = !*use_regex;
                    }
                    recompute_batch_rename_preview(st);
                })
                .build(theme),
        )
        .child(
            MacCheckbox::new(if props.preserve_extension { CheckState::Checked } else { CheckState::Unchecked })
                .key("nanofiles-br-preserve-ext")
                .label(s.batch_preserve_ext)
                .on_toggle(|st: &mut NanoFilesState| {
                    if let FilesDialogState::BatchRename { preserve_extension, .. } = &mut st.dialog {
                        *preserve_extension = !*preserve_extension;
                    }
                    recompute_batch_rename_preview(st);
                })
                .build(theme),
        )
}

fn build_batch_rename_sheet(
    state: &NanoFilesState,
    props: BatchRenameViewProps<'_>,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let disabled = props.preview_rows.iter().any(|r| r.collision) || props.regex_error.is_some();
    let footer = build_batch_rename_footer(props.paths.to_vec(), disabled, s, theme);
    let toggles = build_batch_rename_toggles(&props, s, theme);

    let mut form = col()
        .w_full()
        .px(20.0)
        .gap(8.0)
        .child(batch_field_row("br-prefix", s.dlg_prefix, &state.batch_prefix_edit, |st| &mut st.batch_prefix_edit, theme, colors))
        .child(batch_field_row("br-suffix", s.dlg_suffix, &state.batch_suffix_edit, |st| &mut st.batch_suffix_edit, theme, colors))
        .child(batch_field_row("br-find", s.dlg_find, &state.batch_find_edit, |st| &mut st.batch_find_edit, theme, colors))
        .child(batch_field_row("br-replace", s.dlg_replace, &state.batch_replace_edit, |st| &mut st.batch_replace_edit, theme, colors))
        .child(batch_field_row("br-template", s.batch_template_label, &state.batch_template_edit, |st| &mut st.batch_template_edit, theme, colors))
        .child(
            row()
                .w_full()
                .gap(10.0)
                .child(batch_field_row("br-start", s.batch_start_index, &state.batch_start_index_edit, |st| &mut st.batch_start_index_edit, theme, colors))
                .child(batch_field_row("br-pad", s.batch_zero_pad, &state.batch_zero_pad_edit, |st| &mut st.batch_zero_pad_edit, theme, colors)),
        )
        .child(toggles);

    if let Some(err) = props.regex_error {
        form = form.child(
            row()
                .key("nanofiles-br-regex-err")
                .w_full()
                .px(8.0)
                .py(5.0)
                .radius(6.0)
                .fill(colors.hash_mismatch_bg)
                .child(text(err).font(TextStyle::new(11.0, 520.0)).color(colors.hash_mismatch_fg).truncate()),
        );
    }

    form = form.child(build_batch_preview_table(props.preview_rows, s, theme, colors));

    let sheet = MacSheet::new()
        .key("nanofiles-batch-rename-sheet")
        .title(s.dlg_batch_rename_title)
        .subtitle(s.dlg_batch_rename_subtitle)
        .width(520.0)
        .no_shadow_margin()
        .child(form)
        .footer(footer)
        .build(theme);

    col().key("nanofiles-br-scrim")
        .w_full()
        .h_full()
        .fill(colors.modal_scrim)
        .center()
        .hit()
        .no_window_drag()
        .on_background_press(|st: &mut NanoFilesState, tx: &mut Tx| {
            st.dialog = FilesDialogState::None;
            st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
            tx.focus("nanofiles-root", false);
        })
        .child(
            col()
                .hit()
                .no_window_drag()
                .on_background_press(|_: &mut NanoFilesState| {})
                .child(sheet),
        )
}

fn build_batch_preview_table(
    rows: &[BatchRenamePreviewRow],
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let mut body = col().w_full().gap(4.0).padding(6.0);
    for (idx, item) in rows.iter().enumerate() {
        let row_bg = if item.collision {
            colors.hash_mismatch_bg
        } else {
            rune::Color::TRANSPARENT
        };
        let target_fg = if item.collision {
            colors.hash_mismatch_fg
        } else if item.changed {
            theme.accent_color()
        } else {
            palette.label_secondary
        };
        let mut r = row()
            .key(format!("nanofiles-br-prev-{idx}"))
            .w_full()
            .px(6.0)
            .py(3.0)
            .gap(8.0)
            .radius(5.0)
            .center_y()
            .fill(row_bg)
            .child(
                text(&item.original)
                    .font(TextStyle::new(11.0, 440.0))
                    .color(palette.label_secondary)
                    .truncate()
                    .grow(1.0)
                    .shrink(),
            )
            .child(text("→").font(TextStyle::new(11.0, 500.0)).color(palette.label_tertiary))
            .child(
                text(&item.target)
                    .font(TextStyle::new(11.0, if item.changed || item.collision { 580.0 } else { 440.0 }))
                    .color(target_fg)
                    .truncate()
                    .grow(1.0)
                    .shrink(),
            );
        if item.collision {
            r = r.child(
                row()
                    .h(16.0)
                    .px(5.0)
                    .radius(4.0)
                    .center()
                    .fill(colors.toast_error_border)
                    .child(
                        text(s.batch_collision_badge)
                            .font(TextStyle::new(9.5, 620.0))
                            .color(colors.hash_mismatch_fg),
                    ),
            );
        }
        body = body.child(r);
    }

    col()
        .key("nanofiles-br-preview-table")
        .w_full()
        .radius(8.0)
        .fill(colors.quick_look_code_bg)
        .border(theme.hairline_dip(), colors.props_card_border)
        .child(
            row()
                .w_full()
                .px(10.0)
                .py(5.0)
                .gap(8.0)
                .child(
                    text(s.batch_preview_original)
                        .font(TextStyle::new(10.5, 600.0))
                        .color(palette.label_secondary)
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    text(s.batch_preview_target)
                        .font(TextStyle::new(10.5, 600.0))
                        .color(palette.label_secondary)
                        .grow(1.0)
                        .shrink(),
                ),
        )
        .child(el().w_full().h(theme.hairline_dip()).fill(colors.hairline).a11y_hidden())
        .child(
            col()
                .w_full()
                .max_h(144.0)
                .scroll(ScrollSpec::default())
                .child(body),
        )
}

fn batch_field_row(
    key: &'static str,
    label: &'static str,
    edit: &TextEdit,
    lens: fn(&mut NanoFilesState) -> &mut TextEdit,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    row()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(
            text(label)
                .w(72.0)
                .font(TextStyle::new(11.5, 500.0))
                .color(palette.label_secondary),
        )
        .child(
            row()
                .grow(1.0)
                .shrink()
                .h(25.0)
                .px(8.0)
                .radius(6.0)
                .center_y()
                .fill(colors.input_well_bg)
                .border(1.0, colors.input_well_border)
                .child(
                    text_input(edit, TextStyle::new(12.0, 440.0))
                        .key(key)
                        .label(label)
                        .single_line()
                        .grow(1.0)
                        .shrink()
                        .color(palette.label_primary)
                        .on_edit(lens)
                        .on_input_change(|st: &mut NanoFilesState, _tx: &mut Tx| {
                            recompute_batch_rename_preview(st);
                        })
                        .on_input_key(|st: &mut NanoFilesState, ev: &KeyEvent, tx: &mut Tx| {
                            if ev.key == Key::Escape {
                                st.dialog = FilesDialogState::None;
                                st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
                                tx.focus("nanofiles-root", false);
                                true
                            } else {
                                false
                            }
                        }),
                ),
        )
}

fn submit_rename_or_new_folder(st: &mut NanoFilesState, pane: usize, tx: Option<&mut Tx>) {
    let name = st.new_folder_edit.text.trim().to_owned();
    if let FilesDialogState::Rename { pane, path } = &st.dialog {
        if !name.is_empty() {
            let orig = path.rsplit(['\\', '/']).next().unwrap_or_default();
            if name != orig {
                st.dispatch(FilesAction::Selection(FilesSelectionAction::CommitInlineRename(*pane, path.clone(), name)));
            } else {
                st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
            }
            st.dialog = FilesDialogState::None;
            if let Some(tx) = tx {
                tx.focus("nanofiles-root", false);
            }
        }
        return;
    }
    let final_name = if name.is_empty() {
        files_strings(st.locale).dlg_new_folder_placeholder.to_owned()
    } else {
        name
    };
    st.dialog = FilesDialogState::None;
    st.dispatch(FilesAction::FileOp(FilesFileOpAction::SubmitNewFolder(pane, final_name)));
    if let Some(tx) = tx {
        tx.focus("nanofiles-root", false);
    }
}

fn build_new_folder_sheet(
    state: &NanoFilesState,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let pane = state.active_pane;
    let renaming = matches!(state.dialog, FilesDialogState::Rename { .. });
    let footer = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(spacer())
        .child(
            MacButton::new(s.dlg_cancel)
                .key("nanofiles-nf-cancel")
                .cancel_button(true)
                .on_press_tx(|st: &mut NanoFilesState, tx: &mut Tx| {
                    st.dialog = FilesDialogState::None;
                    st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
                    tx.focus("nanofiles-root", false);
                })
                .build(theme),
        )
        .child(
            MacButton::new(if renaming { s.ctx_rename } else { s.dlg_create })
                .key("nanofiles-nf-create")
                .role(ButtonRole::Prominent)
                .default_button(true)
                .on_press_tx(move |st: &mut NanoFilesState, tx: &mut Tx| {
                    submit_rename_or_new_folder(st, pane, Some(tx));
                })
                .build(theme),
        );

    let palette = theme.palette();
    let body = col().w_full().px(20.0).child(
        row()
            .w_full()
            .gap(10.0)
            .center_y()
            .child(
                text(s.col_name)
                    .w(74.0)
                    .font(TextStyle::new(12.0, 500.0))
                    .color(palette.label_secondary),
            )
            .child(
                row()
                    .grow(1.0)
                    .shrink()
                    .h(26.0)
                    .px(8.0)
                    .radius(6.0)
                    .center_y()
                    .fill(colors.input_well_bg)
                    .border(1.0, colors.input_well_border)
                    .on_mount(|_st: &mut NanoFilesState, tx: &mut Tx| {
                        tx.focus("nf-name", false);
                    })
                    .child(
                        text_input(&state.new_folder_edit, TextStyle::new(12.5, 430.0))
                            .key("nf-name")
                            .label(s.col_name)
                            .single_line()
                            .select_all_on_focus(false)
                            .grow(1.0)
                            .shrink()
                            .color(palette.label_primary)
                            .on_edit(|st: &mut NanoFilesState| &mut st.new_folder_edit)
                            .on_input_change(|_: &mut NanoFilesState, _tx: &mut Tx| {})
                            .on_submit(move |st: &mut NanoFilesState, tx: &mut Tx| {
                                submit_rename_or_new_folder(st, pane, Some(tx));
                            })
                            .on_input_key(|st: &mut NanoFilesState, ev: &KeyEvent, tx: &mut Tx| {
                                if ev.key == Key::Escape {
                                    st.dialog = FilesDialogState::None;
                                    st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
                                    tx.focus("nanofiles-root", false);
                                    true
                                } else {
                                    false
                                }
                            }),
                    ),
            ),
    );

    let sheet = MacSheet::new()
        .key("nanofiles-new-folder-sheet")
        .title(if renaming { s.ctx_rename } else { s.dlg_new_folder_title })
        .width(360.0)
        .no_shadow_margin()
        .child(body)
        .footer(footer)
        .build(theme);

    col().key("nanofiles-nf-scrim")
        .w_full()
        .h_full()
        .fill(colors.modal_scrim)
        .center()
        .hit()
        .no_window_drag()
        .on_background_press(|st: &mut NanoFilesState, tx: &mut Tx| {
            st.dialog = FilesDialogState::None;
            st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
            tx.focus("nanofiles-root", false);
        })
        .child(
            col()
                .hit()
                .no_window_drag()
                .on_background_press(|_: &mut NanoFilesState| {})
                .child(sheet),
        )
}

fn build_add_sidebar_group_sheet(
    state: &NanoFilesState,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let footer = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(spacer())
        .child(
            MacButton::new(s.dlg_cancel)
                .key("nanofiles-sg-cancel")
                .cancel_button(true)
                .on_press_tx(|st: &mut NanoFilesState, tx: &mut Tx| {
                    st.dialog = FilesDialogState::None;
                    st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
                    tx.focus("nanofiles-root", false);
                })
                .build(theme),
        )
        .child(
            MacButton::new(s.dlg_create)
                .key("nanofiles-sg-create")
                .role(ButtonRole::Prominent)
                .default_button(true)
                .on_press_tx(|st: &mut NanoFilesState, tx: &mut Tx| {
                    let name = st.sidebar_group_edit.text.trim().to_owned();
                    let final_name = if name.is_empty() {
                        files_strings(st.locale).dlg_add_group_placeholder.to_owned()
                    } else {
                        name
                    };
                    if let FilesDialogState::AddSidebarGroup { paths, .. } = std::mem::take(&mut st.dialog) {
                        st.dispatch(if paths.is_empty() {
                            FilesAction::Nav(FilesNavAction::AddSidebarGroup(final_name))
                        } else {
                            FilesAction::Nav(FilesNavAction::CreatePinnedGroup { name: final_name, paths })
                        });
                        tx.focus("nanofiles-root", false);
                    }
                })
                .build(theme),
        );

    let body = col().w_full().px(20.0).child(sheet_field_row(
        "sb-group-name",
        s.col_name,
        &state.sidebar_group_edit,
        |st| &mut st.sidebar_group_edit,
        theme,
        colors,
    ));

    let sheet = MacSheet::new()
        .key("nanofiles-add-group-sheet")
        .title(s.dlg_add_group_title)
        .width(360.0)
        .no_shadow_margin()
        .child(body)
        .footer(footer)
        .build(theme);

    col().key("nanofiles-sg-scrim")
        .w_full()
        .h_full()
        .fill(colors.modal_scrim)
        .center()
        .hit()
        .no_window_drag()
        .on_background_press(|st: &mut NanoFilesState, tx: &mut Tx| {
            st.dialog = FilesDialogState::None;
            st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
            tx.focus("nanofiles-root", false);
        })
        .child(
            col()
                .hit()
                .no_window_drag()
                .on_background_press(|_: &mut NanoFilesState| {})
                .child(sheet),
        )
}

fn sheet_field_row(
    key: &'static str,
    label: &'static str,
    edit: &TextEdit,
    lens: fn(&mut NanoFilesState) -> &mut TextEdit,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    row()
        .w_full()
        .gap(10.0)
        .center_y()
        .child(
            text(label)
                .w(74.0)
                .font(TextStyle::new(12.0, 500.0))
                .color(palette.label_secondary),
        )
        .child(
            row()
                .grow(1.0)
                .shrink()
                .h(26.0)
                .px(8.0)
                .radius(6.0)
                .center_y()
                .fill(colors.input_well_bg)
                .border(1.0, colors.input_well_border)
                .child(
                    text_input(edit, TextStyle::new(12.5, 430.0))
                        .key(key)
                        .label(label)
                        .single_line()
                        .grow(1.0)
                        .shrink()
                        .color(palette.label_primary)
                        .on_edit(lens)
                        .on_input_change(|_: &mut NanoFilesState, _tx: &mut Tx| {})
                        .on_input_key(|st: &mut NanoFilesState, ev: &KeyEvent, tx: &mut Tx| {
                            if ev.key == Key::Escape {
                                st.dialog = FilesDialogState::None;
                                st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
                                tx.focus("nanofiles-root", false);
                                true
                            } else {
                                false
                            }
                        }),
                ),
        )
}
