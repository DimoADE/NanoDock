//! Liquid Glass modal sheets for Module 1 (FS) workflows:
//! - Encrypted archive password unlock (`FS-P1-03`)
//! - Connect to Remote Server (`WebDAV` / `FTP` / `FTPS` / `SFTP`, `FS-P2-01`)
//! - Create Symbolic Link (`FS-P1-04`)

use macos_kit::MacTheme;
use macos_kit::controls::{ButtonRole, CheckState, MacButton, MacCheckbox};
use macos_kit::overlays::MacSheet;
use rune::{Color, El, Key, KeyEvent, TextEdit, TextStyle, Tx, col, row, spacer, text, text_input};

use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::FilesStrings;

use super::action::{FilesAction, FilesDialogAction, FilesFileOpAction, FilesNavAction};
use super::model::{FilesDialogState, FilesRemoteProtocol};
use super::state::NanoFilesState;

/// Builds the encrypted archive password unlock sheet (`FS-P1-03`).
pub(super) fn build_archive_password_sheet(
    state: &NanoFilesState,
    archive_path: &str,
    inner_path: &str,
    reason: &str,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let pane = state.active_pane;
    let arc_submit = archive_path.to_owned();
    let inner_submit = inner_path.to_owned();
    let arc_enter = archive_path.to_owned();
    let inner_enter = inner_path.to_owned();
    let subtitle = if reason.trim().is_empty() {
        s.dlg_archive_pwd_body.to_owned()
    } else {
        format!("{}\n{}", s.dlg_archive_pwd_body, reason.trim())
    };

    let footer = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(spacer())
        .child(
            MacButton::new(s.dlg_cancel)
                .key("nanofiles-arc-pwd-cancel")
                .cancel_button(true)
                .on_press(|st: &mut NanoFilesState| {
                    st.dialog = FilesDialogState::None;
                    st.archive_password_edit = TextEdit::default();
                    st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
                })
                .build(theme),
        )
        .child(
            MacButton::new(s.dlg_unlock)
                .key("nanofiles-arc-pwd-submit")
                .role(ButtonRole::Prominent)
                .default_button(true)
                .on_press(move |st: &mut NanoFilesState| {
                    submit_archive_password(st, pane, &arc_submit, &inner_submit, None);
                })
                .build(theme),
        );

    let body = col()
        .w_full()
        .px(20.0)
        .gap(8.0)
        .child(
            text(archive_path)
                .font(TextStyle::new(11.0, 460.0))
                .color(palette.label_tertiary)
                .truncate(),
        )
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(
                    text(s.dlg_remote_password)
                        .w(68.0)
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
                            tx.focus("nf-arc-pwd-input", false);
                        })
                        .child(
                            text_input(&state.archive_password_edit, TextStyle::new(12.5, 430.0))
                                .key("nf-arc-pwd-input")
                                .label(s.dlg_archive_pwd_placeholder)
                                .single_line()
                                .grow(1.0)
                                .shrink()
                                .color(palette.label_primary)
                                .on_edit(|st: &mut NanoFilesState| &mut st.archive_password_edit)
                                .on_input_change(|_: &mut NanoFilesState, _tx: &mut Tx| {})
                                .on_submit(move |st: &mut NanoFilesState, tx: &mut Tx| {
                                    submit_archive_password(
                                        st,
                                        pane,
                                        &arc_enter,
                                        &inner_enter,
                                        Some(tx),
                                    );
                                })
                                .on_input_key(cancel_dialog_on_escape),
                        ),
                ),
        );

    let sheet = MacSheet::new()
        .key("nanofiles-archive-password-sheet")
        .title(s.dlg_archive_pwd_title)
        .subtitle(subtitle)
        .width(390.0)
        .no_shadow_margin()
        .child(body)
        .footer(footer)
        .build(theme);

    wrap_sheet_scrim("nanofiles-arc-pwd-scrim", sheet, colors)
}

fn submit_archive_password(
    st: &mut NanoFilesState,
    pane: usize,
    archive_path: &str,
    inner_path: &str,
    tx: Option<&mut Tx>,
) {
    let password = std::mem::take(&mut st.archive_password_edit.text);
    st.archive_password_edit = TextEdit::default();
    st.dialog = FilesDialogState::None;
    st.dispatch(FilesAction::Nav(FilesNavAction::UnlockArchive {
        pane,
        archive_path: archive_path.to_owned(),
        inner_path: inner_path.to_owned(),
        password,
    }));
    if let Some(tx) = tx {
        tx.focus("nanofiles-root", false);
    }
}

fn build_remote_protocol_pills(
    protocol: FilesRemoteProtocol,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let protocols = [
        FilesRemoteProtocol::WebDav,
        FilesRemoteProtocol::Ftp,
        FilesRemoteProtocol::Ftps,
        FilesRemoteProtocol::Sftp,
    ];
    let mut pills = row().grow(1.0).gap(6.0).center_y();
    for proto in protocols {
        let active = proto == protocol;
        pills = pills.child(
            row()
                .key(format!("nf-remote-proto-{}", proto.label()))
                .role("button")
                .label(proto.label())
                .h(24.0)
                .px(9.0)
                .radius(6.0)
                .center()
                .fill(if active {
                    theme.accent_color()
                } else {
                    colors.input_well_bg
                })
                .border(
                    theme.hairline_dip(),
                    if active {
                        theme.accent_color()
                    } else {
                        colors.input_well_border
                    },
                )
                .hit()
                .no_window_drag()
                .on_press(move |st: &mut NanoFilesState| {
                    if let FilesDialogState::AddRemoteConnection { protocol: cur, .. } =
                        &mut st.dialog
                    {
                        *cur = proto;
                        st.remote_port_edit = TextEdit::new(proto.default_port().to_string());
                    }
                })
                .child(
                    text(proto.label())
                        .font(TextStyle::new(11.5, if active { 600.0 } else { 480.0 }))
                        .color(if active {
                            Color::WHITE
                        } else {
                            palette.label_primary
                        }),
                ),
        );
    }
    pills
}

/// Builds the Connect to Remote Server sheet (`WebDAV` / `FTP` / `FTPS` / `SFTP`, `FS-P2-01`).
pub(super) fn build_add_remote_connection_sheet(
    state: &NanoFilesState,
    protocol: FilesRemoteProtocol,
    allow_insecure_plaintext: bool,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let proto_pills = build_remote_protocol_pills(protocol, theme, colors);

    let plaintext_check = MacCheckbox::new(if allow_insecure_plaintext {
        CheckState::Checked
    } else {
        CheckState::Unchecked
    })
    .key("nf-remote-plaintext")
    .label(s.dlg_remote_allow_plaintext)
    .on_toggle(|st: &mut NanoFilesState| {
        if let FilesDialogState::AddRemoteConnection {
            allow_insecure_plaintext: flag,
            ..
        } = &mut st.dialog
        {
            *flag = !*flag;
        }
    })
    .build(theme);

    let footer = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(spacer())
        .child(
            MacButton::new(s.dlg_cancel)
                .key("nf-remote-cancel")
                .cancel_button(true)
                .on_press(|st: &mut NanoFilesState| {
                    st.dialog = FilesDialogState::None;
                    st.remote_password_edit = TextEdit::default();
                    st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
                })
                .build(theme),
        )
        .child(
            MacButton::new(s.dlg_connect)
                .key("nf-remote-connect")
                .role(ButtonRole::Prominent)
                .default_button(true)
                .on_press(move |st: &mut NanoFilesState| {
                    submit_remote_connection(st, protocol, allow_insecure_plaintext);
                })
                .build(theme),
        );

    let form = col()
        .w_full()
        .px(20.0)
        .gap(9.0)
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(
                    text(s.dlg_remote_protocol)
                        .w(74.0)
                        .font(TextStyle::new(12.0, 500.0))
                        .color(palette.label_secondary),
                )
                .child(proto_pills),
        )
        .child(dialog_input_row(
            "nf-remote-name",
            s.dlg_remote_name,
            &state.remote_name_edit,
            |st| &mut st.remote_name_edit,
            theme,
            colors,
        ))
        .child(dialog_input_row(
            "nf-remote-host",
            s.dlg_remote_host,
            &state.remote_host_edit,
            |st| &mut st.remote_host_edit,
            theme,
            colors,
        ))
        .child(dialog_input_row(
            "nf-remote-port",
            s.dlg_remote_port,
            &state.remote_port_edit,
            |st| &mut st.remote_port_edit,
            theme,
            colors,
        ))
        .child(dialog_input_row(
            "nf-remote-user",
            s.dlg_remote_user,
            &state.remote_user_edit,
            |st| &mut st.remote_user_edit,
            theme,
            colors,
        ))
        .child(dialog_input_row(
            "nf-remote-pass",
            s.dlg_remote_password,
            &state.remote_password_edit,
            |st| &mut st.remote_password_edit,
            theme,
            colors,
        ))
        .child(dialog_input_row(
            "nf-remote-root",
            s.dlg_remote_root,
            &state.remote_root_edit,
            |st| &mut st.remote_root_edit,
            theme,
            colors,
        ))
        .child(row().w_full().pt(2.0).child(plaintext_check));

    let sheet = MacSheet::new()
        .key("nanofiles-remote-connect-sheet")
        .title(s.dlg_remote_title)
        .subtitle(s.dlg_remote_subtitle)
        .width(440.0)
        .no_shadow_margin()
        .child(form)
        .footer(footer)
        .build(theme);

    wrap_sheet_scrim("nanofiles-remote-scrim", sheet, colors)
}

fn submit_remote_connection(
    st: &mut NanoFilesState,
    protocol: FilesRemoteProtocol,
    allow_insecure_plaintext: bool,
) {
    let host = st.remote_host_edit.text.trim().to_owned();
    if host.is_empty() {
        return;
    }
    let name = st.remote_name_edit.text.trim().to_owned();
    let display_name = if name.is_empty() { host.clone() } else { name };
    let port = st
        .remote_port_edit
        .text
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|&p| p > 0)
        .unwrap_or_else(|| protocol.default_port());
    let username = st.remote_user_edit.text.trim().to_owned();
    let password = std::mem::take(&mut st.remote_password_edit.text);
    st.remote_password_edit = TextEdit::default();
    let root_raw = st.remote_root_edit.text.trim();
    let root_path = if root_raw.is_empty() {
        "/".to_owned()
    } else {
        root_raw.to_owned()
    };
    st.dialog = FilesDialogState::None;
    st.dispatch(FilesAction::Nav(FilesNavAction::SaveRemoteConnection {
        name: display_name,
        protocol,
        host,
        port,
        username,
        password,
        root_path,
        allow_insecure_plaintext,
    }));
}

/// Builds the Create Symbolic Link sheet (`FS-P1-04`).
pub(super) fn build_create_symlink_sheet(
    state: &NanoFilesState,
    parent_dir: &str,
    is_dir: bool,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let pane = state.active_pane;
    let dir_owned = parent_dir.to_owned();
    let dir_check = MacCheckbox::new(if is_dir {
        CheckState::Checked
    } else {
        CheckState::Unchecked
    })
    .key("nf-symlink-is-dir")
    .label(s.dlg_symlink_is_dir)
    .on_toggle(|st: &mut NanoFilesState| {
        if let FilesDialogState::CreateSymlink { is_dir: flag, .. } = &mut st.dialog {
            *flag = !*flag;
        }
    })
    .build(theme);

    let footer = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(spacer())
        .child(
            MacButton::new(s.dlg_cancel)
                .key("nf-symlink-cancel")
                .cancel_button(true)
                .on_press(|st: &mut NanoFilesState| {
                    st.dialog = FilesDialogState::None;
                    st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
                })
                .build(theme),
        )
        .child(
            MacButton::new(s.dlg_create)
                .key("nf-symlink-create")
                .role(ButtonRole::Prominent)
                .default_button(true)
                .on_press(move |st: &mut NanoFilesState| {
                    let link_name = st.symlink_name_edit.text.trim().to_owned();
                    let target_path = st.symlink_target_edit.text.trim().to_owned();
                    if link_name.is_empty() || target_path.is_empty() {
                        return;
                    }
                    st.dialog = FilesDialogState::None;
                    st.dispatch(FilesAction::FileOp(FilesFileOpAction::SubmitCreateSymlink {
                        pane,
                        parent_dir: dir_owned.clone(),
                        link_name,
                        target_path,
                        is_dir,
                    }));
                })
                .build(theme),
        );

    let body = col()
        .w_full()
        .px(20.0)
        .gap(10.0)
        .child(dialog_input_row(
            "nf-symlink-name",
            s.dlg_symlink_name,
            &state.symlink_name_edit,
            |st| &mut st.symlink_name_edit,
            theme,
            colors,
        ))
        .child(dialog_input_row(
            "nf-symlink-target",
            s.dlg_symlink_target,
            &state.symlink_target_edit,
            |st| &mut st.symlink_target_edit,
            theme,
            colors,
        ))
        .child(row().w_full().pt(2.0).child(dir_check));

    let sheet = MacSheet::new()
        .key("nanofiles-create-symlink-sheet")
        .title(s.dlg_symlink_title)
        .width(420.0)
        .no_shadow_margin()
        .child(body)
        .footer(footer)
        .build(theme);

    wrap_sheet_scrim("nanofiles-symlink-scrim", sheet, colors)
}

fn dialog_input_row(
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
                        .on_input_key(cancel_dialog_on_escape),
                ),
        )
}

fn cancel_dialog_on_escape(st: &mut NanoFilesState, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.key == Key::Escape {
        st.dialog = FilesDialogState::None;
        st.dispatch(FilesAction::Dialog(FilesDialogAction::Cancel));
        tx.focus("nanofiles-root", false);
        true
    } else {
        false
    }
}

fn wrap_sheet_scrim(key: &'static str, sheet: El, colors: &FilesColors) -> El {
    col()
        .key(key)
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
