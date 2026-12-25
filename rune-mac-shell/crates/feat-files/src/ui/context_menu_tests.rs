//! Unit tests for hierarchical Windows Shell extension submenus and the native menu fallback.

use std::sync::{Arc, Mutex};

use rune::{Env, Runtime};

use shell_ui::UiLocale;
use shell_ui::i18n::files::files_strings;

use super::{
    FilesAction, FilesFileOpAction, FilesContextMenuState, FilesShellMenuEntry, NANOFILES_DEFAULT_SIZE,
    NanoFilesState, files_view,
};

fn click_key(rt: &mut Runtime<NanoFilesState>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing key {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
}

#[test]
fn shell_extension_submenus_expand_cascade_and_invoke_nested_commands() {
    let emitted = Arc::new(Mutex::new(Vec::new()));
    let sink = emitted.clone();
    let mut state = NanoFilesState::sample_state(false, false, false);
    state.on_action = Some(Arc::new(move |act| sink.lock().unwrap().push(act)));

    let target = r"C:\Work\repo\main.rs".to_owned();
    state.context_menu = FilesContextMenuState {
        open: true,
        x_dip: 220.0,
        y_dip: 20.0,
        target_paths: vec![target.clone()],
        shell_extensions: vec![
            FilesShellMenuEntry {
                label: "Open with Code".into(),
                command_id: Some(10),
                enabled: true,
                is_separator: false,
                children: Vec::new(),
            },
            FilesShellMenuEntry {
                label: String::new(),
                command_id: None,
                enabled: false,
                is_separator: true,
                children: Vec::new(),
            },
            FilesShellMenuEntry {
                label: "TortoiseSVN".into(),
                command_id: None,
                enabled: true,
                is_separator: false,
                children: vec![
                    FilesShellMenuEntry {
                        label: "SVN Update".into(),
                        command_id: Some(20),
                        enabled: true,
                        is_separator: false,
                        children: Vec::new(),
                    },
                    FilesShellMenuEntry {
                        label: "More".into(),
                        command_id: None,
                        enabled: true,
                        is_separator: false,
                        children: vec![FilesShellMenuEntry {
                            label: "Clean up".into(),
                            command_id: Some(21),
                            enabled: true,
                            is_separator: false,
                            children: Vec::new(),
                        }],
                    },
                ],
            },
        ],
        ..Default::default()
    };

    let mut rt = Runtime::new(state, files_view, NANOFILES_DEFAULT_SIZE, Env::new(false, 1.0));
    rt.frame(0.0);

    // Top-level leaf, cascading submenu parent, and native Windows fallback are all mounted.
    assert!(rt.find("nf-ctx-item-shell-10").is_some());
    assert!(rt.find("nf-ctx-item-shell-sub-0").is_some());
    assert!(rt.find("nf-ctx-item-native-shell-menu").is_some());

    // Open TortoiseSVN submenu -> shows both direct children and flattened level-3 actions.
    click_key(&mut rt, "nf-ctx-item-shell-sub-0");
    assert_eq!(rt.state.open_context_submenu, Some("shell-sub-0"));
    assert!(rt.find("nanofiles-context-menu-submenu-item-shell-cmd-20").is_some());
    assert!(rt.find("nanofiles-context-menu-submenu-item-shell-cmd-21").is_some());

    // Selecting a level-3 flattened item dispatches InvokeShellMenuCmd(21) and closes menu.
    click_key(&mut rt, "nanofiles-context-menu-submenu-item-shell-cmd-21");
    assert!(!rt.state.context_menu.open);
    assert!(
        emitted
            .lock()
            .unwrap()
            .contains(&FilesAction::FileOp(FilesFileOpAction::InvokeShellMenuCmd(21)))
    );

    // Reopen and click "Show More Options (Windows)…" -> dispatches ShowNativeContextMenu.
    rt.update(|st, _| {
        st.context_menu.open = true;
        st.context_menu.target_paths = vec![target.clone()];
    });
    rt.frame(1.0 / 60.0);
    click_key(&mut rt, "nf-ctx-item-native-shell-menu");
    assert!(!rt.state.context_menu.open);
    assert!(
        emitted
            .lock()
            .unwrap()
            .contains(&FilesAction::FileOp(FilesFileOpAction::ShowNativeContextMenu {
                path: target,
                x_dip: 220.0,
                y_dip: 20.0,
            }))
    );
}

#[test]
fn show_native_menu_i18n_copy_is_complete_across_four_locales() {
    for locale in [
        UiLocale::ZhCn,
        UiLocale::ZhTw,
        UiLocale::ZhHk,
        UiLocale::EnUs,
    ] {
        let label = files_strings(locale).ctx_show_native_menu;
        assert!(!label.trim().is_empty(), "empty label in {locale:?}");
        assert!(!label.contains("DIP"));
        assert!(!label.contains("::"));
    }
    assert_ne!(
        files_strings(UiLocale::ZhCn).ctx_show_native_menu,
        files_strings(UiLocale::EnUs).ctx_show_native_menu
    );
}
