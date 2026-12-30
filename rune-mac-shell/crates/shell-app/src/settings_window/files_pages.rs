//! NanoFiles settings pages (indices 18..=20: General & View, Browsing & Preview, System & Integration).

use crate::state::ShellRuntime;
use shell_ui::UiLocale;
use shell_ui::settings_window::{
    Control::{Choice, Command, Detail, Excluded, Section, Switch},
    Label::*,
};
use shell_win32::{MAX_NEW_FILE_TEMPLATES, NanoFilesNewItemTemplate, ShellSettings};

use super::{Pages, choices};

/// Removes a configured "New File" template matching a formatted `"Label (.ext)"` or bare `"ext"`.
pub(crate) fn remove_new_file_template(
    templates: &mut Vec<NanoFilesNewItemTemplate>,
    entry: &str,
) {
    let ext_hint = entry
        .rsplit_once("(.")
        .and_then(|(_, rest)| rest.strip_suffix(')'))
        .map(str::trim)
        .or_else(|| {
            let trimmed = entry.trim().trim_start_matches('.');
            (!trimmed.is_empty()).then_some(trimmed)
        });
    templates.retain(|t| {
        let formatted = format!("{} (.{})", t.label, t.extension);
        let ext_match = ext_hint.is_some_and(|e| t.extension.eq_ignore_ascii_case(e));
        formatted != entry && !ext_match
    });
}

/// Appends the next unused preset from the common file-type pool, or a custom `.dat` fallback.
pub(crate) fn append_next_new_file_template(
    templates: &mut Vec<NanoFilesNewItemTemplate>,
    locale: UiLocale,
) {
    if templates.len() >= MAX_NEW_FILE_TEMPLATES {
        return;
    }
    const POOL: [(&str, &str, &str); 10] = [
        ("Python 脚本", "Python Script", "py"),
        ("Rust 源文件", "Rust Source", "rs"),
        ("HTML 网页", "HTML Document", "html"),
        ("CSS 样式表", "CSS Stylesheet", "css"),
        ("YAML 配置", "YAML Config", "yaml"),
        ("CSV 表格", "CSV Table", "csv"),
        ("批处理脚本", "Batch Script", "bat"),
        ("日志文件", "Log File", "log"),
        ("XML 文档", "XML Document", "xml"),
        ("SQL 脚本", "SQL Script", "sql"),
    ];
    let is_en = matches!(locale, UiLocale::EnUs);
    for (zh, en, ext) in POOL {
        if !templates.iter().any(|t| t.extension.eq_ignore_ascii_case(ext)) {
            templates.push(NanoFilesNewItemTemplate {
                label: if is_en { en } else { zh }.to_owned(),
                extension: ext.to_owned(),
            });
            return;
        }
    }
    let base_label = if is_en { "New File" } else { "新文件" };
    if !templates.iter().any(|t| t.extension.eq_ignore_ascii_case("dat")) {
        templates.push(NanoFilesNewItemTemplate {
            label: base_label.to_owned(),
            extension: "dat".to_owned(),
        });
        return;
    }
    for idx in 2..=MAX_NEW_FILE_TEMPLATES {
        let ext = format!("dat{idx}");
        if !templates.iter().any(|t| t.extension.eq_ignore_ascii_case(&ext)) {
            templates.push(NanoFilesNewItemTemplate {
                label: format!("{base_label} {idx}"),
                extension: ext,
            });
            return;
        }
    }
}

impl ShellRuntime {
    pub(super) fn files_settings(&self, cfg: &ShellSettings, pages: &mut Pages) {
        let choice = choices(self.locale());
        let files = &cfg.preferences.files;
        let strings = shell_ui::i18n::files::files_strings(self.locale());

        let mut general = vec![
            (Layout, Section),
            (FilesStartupLocation, Choice(files.startup_location as usize, vec![
                strings.home_folder, strings.folder_home, strings.folder_downloads, strings.folder_documents,
            ])),
            (
                FilesDefaultView,
                choice(
                    files.default_view as usize,
                    &[ListView, FilesViewIcons, FilesViewColumns],
                ),
            ),
            (
                FilesDefaultSort,
                choice(
                    files.default_sort as usize,
                    &[ByName, FilesSortModified, FilesSortSize, FilesSortKind],
                ),
            ),
            (FilesFoldersFirst, Switch(files.folders_first)),
            (FilesShowHidden, Switch(files.show_hidden_files)),
            (FilesShowExtensions, Switch(files.show_extensions)),
            (Interface, Section),
            (FilesShowDropShelf, Switch(files.show_drop_shelf)),
            (FilesShowPathBar, Switch(files.show_path_bar)),
            (FilesDoubleClickOpen, Switch(files.double_click_open)),
            (FilesCompactRows, Switch(files.compact_rows)),
            (
                FilesDefaultTerminal,
                Choice(
                    files.default_terminal as usize,
                    vec!["Windows Terminal", "PowerShell", "CMD"],
                ),
            ),
            (FilesNewMenuSection, Section),
            (
                FilesNewMenuCount,
                Detail(files.new_file_templates.len().to_string()),
            ),
        ];
        general.extend(files.new_file_templates.iter().map(|t| {
            (
                FilesNewMenuSection,
                Excluded(format!("{} (.{})", t.label, t.extension)),
            )
        }));
        general.push((FilesAddNewTemplate, Command));
        general.push((FilesResetNewTemplates, Command));
        pages[18] = general;

        pages[19] = vec![
            (FilesQuickLook, Switch(files.quick_look_enabled)),
            (FilesBrowseArchives, Switch(files.browse_archives_as_folders)),
            (FilesShowThumbnails, Switch(files.show_thumbnails)),
            (
                FilesCalculateFolderSizes,
                Switch(files.calculate_folder_sizes),
            ),
            (
                FilesConfirmPermanentDelete,
                Switch(files.confirm_permanent_delete),
            ),
            (Data, Section),
            (FilesClearThumbnailCache, Command),
        ];

        let status = |requested: bool, active: bool, label: shell_ui::settings_window::Label| {
            let value = if active {
                label
            } else if requested && files.enabled {
                FilesInactive
            } else {
                Off
            };
            Detail(value.text(self.locale()).to_owned())
        };
        let mut integration = vec![
            (FilesEnabled, Switch(files.enabled)),
            (FilesInterceptDockFinder, Switch(files.intercept_dock_finder)),
            (
                FilesInterceptRadialExplorer,
                Switch(files.intercept_radial_explorer),
            ),
            (FilesInterceptWinE, Switch(files.intercept_win_e)),
            (
                FilesWinEStatus,
                status(
                    files.intercept_win_e,
                    !self.is_headless && shell_win32::WinEHotkeyHook::installed(),
                    FilesWatching,
                ),
            ),
            (FilesDefaultHandler, Switch(files.default_file_manager)),
            (
                FilesHandlerStatus,
                status(
                    files.default_file_manager,
                    !self.is_headless && files.default_file_manager
                        && shell_win32::folder_handler::registered(),
                    FilesRegistered,
                ),
            ),
            (FilesExternalFolders, Switch(files.intercept_external_folders)),
            (FilesReveal, Switch(files.intercept_reveal)),
            (FilesNewTab, Switch(files.open_in_new_tab)),
            (FilesShiftBypass, Switch(files.shift_bypass)),
            (FilesRestoreExplorer, Command),
            (FilesIndexForSpotlight, Switch(files.index_for_spotlight)),
            (FilesBookmarksSection, Section),
            (
                FilesCustomBookmarkCount,
                Detail(files.custom_bookmarks.len().to_string()),
            ),
            (FilesAddBookmark, Command),
            (FilesResetBookmarks, Command),
        ];
        integration.extend(
            files
                .custom_bookmarks
                .iter()
                .map(|path| (FilesBookmarksSection, Excluded(path.clone()))),
        );
        pages[20] = integration;
    }
}

pub(crate) fn set_files_value(
    files: &mut shell_win32::NanoFilesPreferences,
    label: shell_ui::settings_window::Label,
    v: u32,
) {
    let on = v != 0;
    match label {
        FilesEnabled => files.enabled = on,
        FilesStartupLocation => files.startup_location = v,
        FilesDefaultView => files.default_view = v,
        FilesDefaultSort => files.default_sort = v,
        FilesFoldersFirst => files.folders_first = on,
        FilesShowHidden => files.show_hidden_files = on,
        FilesShowExtensions => files.show_extensions = on,
        FilesShowDropShelf => files.show_drop_shelf = on,
        FilesShowPathBar => files.show_path_bar = on,
        FilesDoubleClickOpen => files.double_click_open = on,
        FilesCompactRows => files.compact_rows = on,
        FilesQuickLook => files.quick_look_enabled = on,
        FilesBrowseArchives => files.browse_archives_as_folders = on,
        FilesShowThumbnails => files.show_thumbnails = on,
        FilesCalculateFolderSizes => files.calculate_folder_sizes = on,
        FilesConfirmPermanentDelete => files.confirm_permanent_delete = on,
        FilesDefaultTerminal => files.default_terminal = v,
        FilesInterceptDockFinder => files.intercept_dock_finder = on,
        FilesInterceptRadialExplorer => files.intercept_radial_explorer = on,
        FilesInterceptWinE => files.intercept_win_e = on,
        FilesDefaultHandler => {
            files.default_file_manager = on;
            if on {
                // AI tools, Electron IDEs, and browsers frequently launch `explorer.exe <dir>`
                // or `SHOpenFolderAndSelectItems`, bypassing Shell verbs; enable external folder
                // and reveal handoff together so default file manager takeover works out of the box.
                files.intercept_external_folders = true;
                files.intercept_reveal = true;
            }
        }
        FilesExternalFolders => files.intercept_external_folders = on,
        FilesReveal => files.intercept_reveal = on,
        FilesNewTab => files.open_in_new_tab = on,
        FilesShiftBypass => files.shift_bypass = on,
        FilesIndexForSpotlight => files.index_for_spotlight = on,
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    use shell_ui::{
        DockState, MenuBarState, PopoverState, SpotlightState, UiLocale,
        settings_window::{Change, Control, Label},
    };
    use shell_win32::{MonitorMetrics, NanoFilesPreferences, PinStore, ShellSettingsStore};

    use crate::state::{ShellRuntime, UiIconStore};

    fn build_headless_runtime(tag: &str) -> (ShellRuntime, Vec<PathBuf>) {
        let base = std::env::temp_dir().join(format!(
            "nanodock_files_settings_{tag}_{}",
            std::process::id()
        ));
        let pin_path = base.with_extension("pins.json");
        let settings_path = base.with_extension("settings.json");
        let _ = std::fs::remove_file(&pin_path);
        let _ = std::fs::remove_file(&settings_path);
        let layout = crate::layout::compute_shell_layout_from_metrics(MonitorMetrics::from_raw(
            0, 0, 1920, 1080, 96,
        ));
        let mb = rune::App::new(rune::AppSpec::new(
            "MB",
            layout.menubar_size_dip,
            MenuBarState::default,
            shell_ui::menubar_view,
        ));
        let dock = rune::App::new(rune::AppSpec::new(
            "Dock",
            layout.dock_size_dip,
            DockState::default,
            shell_ui::dock_view,
        ));
        let pop = rune::App::new(rune::AppSpec::new(
            "Pop",
            (320.0, 240.0),
            PopoverState::default,
            shell_ui::popover_view,
        ));
        let spot = rune::App::new(rune::AppSpec::new(
            "Spot",
            (640.0, 64.0),
            SpotlightState::default,
            shell_ui::spotlight_view,
        ));
        let runtime = ShellRuntime::new(
            layout,
            true,
            Arc::new(UiIconStore::default()),
            mb.handle(),
            dock.handle(),
            pop.handle(),
            spot.handle(),
            Vec::new(),
            PinStore::load_or_seed_at(pin_path.clone(), Vec::new),
            ShellSettingsStore::load_or_default_at(settings_path.clone()),
            UiLocale::ZhCn,
            false,
            None,
        );
        (runtime, vec![pin_path, settings_path])
    }

    #[test]
    fn nanofiles_settings_pages_persist_broadcast_and_reset_bookmarks() {
        let (runtime, cleanup) = build_headless_runtime("persist");
        let synced = Arc::new(Mutex::new(Vec::<NanoFilesPreferences>::new()));
        let opened = Arc::new(Mutex::new(Vec::<Option<PathBuf>>::new()));
        let (synced_cb, opened_cb) = (Arc::clone(&synced), Arc::clone(&opened));
        let _guard = crate::features::files_bridge::test_hooks::install_test_hooks(
            Some(Arc::new(move |p| synced_cb.lock().unwrap().push(p.clone()))),
            Some(Arc::new(move |p| opened_cb.lock().unwrap().push(p))),
        );

        // Initial pages 18..=20 and 7th shortcut OpenFiles exist with default values.
        let data = runtime.settings_data();
        assert!(!data.pages[18].is_empty());
        assert!(!data.pages[19].is_empty());
        assert!(!data.pages[20].is_empty());
        assert!(data.pages[17].iter().any(|(l, c)| {
            *l == Label::ShortcutOpenFiles
                && matches!(c, Control::ShortcutBinding(sc) if sc.chord == "Alt+E")
        }));
        assert!(data.pages[20].iter().any(|(l, c)| {
            *l == Label::FilesInterceptWinE && matches!(c, Control::Switch(true))
        }));

        // Persist view, sort, toggles, and terminal changes & verify live sync callback fires.
        assert_eq!(runtime.files_preferences().startup_location, 0);
        runtime.change_preference(Change::Set(Label::FilesStartupLocation, 3)).unwrap();
        runtime
            .change_preference(Change::Set(Label::FilesDefaultView, 2))
            .unwrap();
        runtime
            .change_preference(Change::Set(Label::FilesDefaultSort, 3))
            .unwrap();
        runtime
            .change_preference(Change::Set(Label::FilesShowHidden, 1))
            .unwrap();
        runtime
            .change_preference(Change::Set(Label::FilesQuickLook, 0))
            .unwrap();
        runtime
            .change_preference(Change::Set(Label::FilesDefaultTerminal, 1))
            .unwrap();
        runtime
            .change_preference(Change::Set(Label::FilesIndexForSpotlight, 0))
            .unwrap();
        assert_eq!(synced.lock().unwrap().len(), 7);

        let reloaded = ShellSettingsStore::load_or_default_at(cleanup[1].clone());
        let files = &reloaded.settings().preferences.files;
        assert_eq!(files.startup_location, 3);
        assert_eq!(files.default_view, 2);
        assert_eq!(files.default_sort, 3);
        assert!(files.show_hidden_files);
        assert!(!files.quick_look_enabled);
        assert_eq!(files.default_terminal, 1);
        assert!(!files.index_for_spotlight);

        // Seed custom bookmarks, remove one, then reset all via FilesResetBookmarks.
        {
            let mut store = runtime.stores.settings_store.lock().unwrap();
            let mut cfg = store.settings().clone();
            cfg.preferences.files.custom_bookmarks =
                vec![r"C:\Projects".into(), r"D:\Archive".into()];
            store.update(cfg).unwrap();
        }
        let with_bm = runtime.settings_data();
        assert!(with_bm.pages[20].iter().any(|(l, c)| {
            *l == Label::FilesCustomBookmarkCount && matches!(c, Control::Detail(v) if v == "2")
        }));
        runtime
            .change_preference(Change::RemoveEntry(
                Label::FilesBookmarksSection,
                r"C:\Projects".into(),
            ))
            .unwrap();
        assert_eq!(runtime.files_preferences().custom_bookmarks, [r"D:\Archive"]);
        runtime
            .change_preference(Change::Command(Label::FilesResetBookmarks))
            .unwrap();
        assert!(runtime.files_preferences().custom_bookmarks.is_empty());

        let defaults = runtime.files_preferences();
        assert!(defaults.open_in_new_tab && defaults.shift_bypass && defaults.intercept_win_e);
        assert!(!defaults.default_file_manager && !defaults.intercept_external_folders && !defaults.intercept_reveal);
        runtime.change_preference(Change::Set(Label::FilesDefaultHandler, 1)).unwrap();
        let linked = runtime.files_preferences();
        assert!(linked.default_file_manager && linked.intercept_external_folders && linked.intercept_reveal);
        runtime.change_preference(Change::Set(Label::FilesReveal, 0)).unwrap();
        assert!(!runtime.files_preferences().intercept_reveal);
        runtime.change_preference(Change::Set(Label::FilesReveal, 1)).unwrap();
        let enabled = runtime.files_preferences();
        assert!(enabled.default_file_manager && enabled.intercept_win_e && enabled.intercept_external_folders && enabled.intercept_reveal);
        runtime.change_preference(Change::Command(Label::FilesRestoreExplorer)).unwrap();
        let restored = ShellSettingsStore::load_or_default_at(cleanup[1].clone());
        let mut expected_restored = defaults;
        expected_restored.intercept_win_e = false;
        assert_eq!(restored.settings().preferences.files, expected_restored);

        // New menu templates: verify section, add preset, remove by formatted entry, reset defaults.
        let before_tpls = runtime.files_preferences().new_file_templates.len();
        runtime.change_preference(Change::Command(Label::FilesAddNewTemplate)).unwrap();
        let after_add = runtime.files_preferences().new_file_templates;
        assert_eq!(after_add.len(), before_tpls + 1);
        assert!(after_add.iter().any(|t| t.extension == "py"));
        let p18 = &runtime.settings_data().pages[18];
        assert!(p18.iter().any(|(l, c)| {
            *l == Label::FilesNewMenuCount && matches!(c, Control::Detail(v) if v == &after_add.len().to_string())
        }));
        runtime.change_preference(Change::RemoveEntry(Label::FilesNewMenuSection, "Python 脚本 (.py)".into())).unwrap();
        assert!(!runtime.files_preferences().new_file_templates.iter().any(|t| t.extension == "py"));
        runtime.change_preference(Change::Command(Label::FilesResetNewTemplates)).unwrap();
        assert_eq!(runtime.files_preferences().new_file_templates, shell_win32::default_new_file_templates());

        // Open hook dispatches path cleanly.
        runtime.open_files(Some(PathBuf::from(r"C:\Temp")));
        assert_eq!(
            *opened.lock().unwrap(),
            vec![Some(PathBuf::from(r"C:\Temp"))]
        );

        for path in cleanup {
            let _ = std::fs::remove_file(path);
        }
    }
}
