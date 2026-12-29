//! Integration & unit tests for Wave 2 Module 2 (Search & Index `SR` 10 items) across
//! `DirectorySearchServiceAdapter`, `FilesWindowController` search session / smart folders /
//! indexed child directory sizes / reveal-in-folder / palette, keyboard navigation & Type-Ahead,
//! and offline `--snap` visual verification scenes.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use nano_config::NanoFilesPreferences;
use nano_i18n::UiLocale;
use nano_shell_api::{
    ChildDirSizeSummary, DirectorySearchCategory, DirectorySearchHit, DirectorySearchMatchSpan,
    DirectorySearchRequest, DirectorySearchScope, DirectorySearchService, FeatureError,
};
use rune::{App, AppSpec, Env, Key, KeyEvent, Mods, Runtime};
use shell_files::fs_listing::{FolderSizeResult, IndexSearchProvider, SearchOptions};
use shell_files::{
    BrowseLocation, DirSnapshot, FileEntry, FilesEvent, FilterSpec, SearchCategoryFilter as CoreCat,
    SearchMatchSpan, SearchScope as CoreScope, SmartFolderDef,
};

use crate::ui::{
    FilesAction, FilesContextCommand, FilesFileOpAction, FilesNavAction, FilesPaletteCategory,
    FilesPaletteMode, FilesSelectionAction, FilesSortField, FilesTabAction, FilesViewAction,
    FilesViewMode, NANOFILES_DEFAULT_SIZE, NanoFilesState, SearchCategoryFilter, SearchScope,
    files_view, handle_files_key_shortcut,
};

use super::bridge::{DirectorySearchServiceAdapter, HeadlessFilesHostBridge};
use super::controller::FilesWindowController;
use super::scenes::{FILES_SCENES, apply_initial_scene};
use super::workspace::TabMeta;

fn make_headless_controller() -> Arc<Mutex<FilesWindowController>> {
    let app = App::new(AppSpec::new(
        "NanoFiles-Module2-Test",
        NANOFILES_DEFAULT_SIZE,
        NanoFilesState::default,
        files_view,
    ));
    let ctrl = FilesWindowController::new(
        app.handle(),
        Arc::new(HeadlessFilesHostBridge),
        NanoFilesPreferences::default(),
        UiLocale::ZhCn,
        false,
        false,
        false,
        true,
    );
    let arc = Arc::new(Mutex::new(ctrl));
    arc.lock().unwrap().self_weak = Arc::downgrade(&arc);
    arc
}

struct MockDirectorySearchService {
    ready: bool,
    recorded_reqs: Mutex<Vec<DirectorySearchRequest>>,
    hits: Vec<DirectorySearchHit>,
    child_sizes: Vec<ChildDirSizeSummary>,
}

impl DirectorySearchService for MockDirectorySearchService {
    fn is_index_ready(&self) -> bool {
        self.ready
    }

    fn search_directory(
        &self,
        req: &DirectorySearchRequest,
    ) -> Result<Vec<DirectorySearchHit>, FeatureError> {
        self.recorded_reqs.lock().unwrap().push(req.clone());
        Ok(self.hits.clone())
    }

    fn query_child_dir_sizes(&self, _parent_dir: &str) -> Option<Vec<ChildDirSizeSummary>> {
        Some(self.child_sizes.clone())
    }
}

#[test]
fn directory_search_adapter_forwards_all_options_global_and_child_dir_sizes() {
    let svc = Arc::new(MockDirectorySearchService {
        ready: true,
        recorded_reqs: Mutex::new(Vec::new()),
        hits: vec![DirectorySearchHit {
            path: r"C:\Work\report_2026.pdf".into(),
            name: "report_2026.pdf".into(),
            is_dir: false,
            size_bytes: 4096,
            modified_unix_secs: Some(1_767_000_000),
            match_spans: vec![DirectorySearchMatchSpan { start: 0, end: 6 }],
            is_similar_fallback: false,
        }],
        child_sizes: vec![ChildDirSizeSummary {
            path: r"C:\Work\Docs".into(),
            total_bytes: 9_876_543,
            file_count: 14,
            dir_count: 2,
        }],
    });
    let adapter = DirectorySearchServiceAdapter::new(svc.clone());
    assert!(adapter.is_ready());

    let opts = SearchOptions {
        filter: FilterSpec {
            query: "ext:pdf report".into(),
            show_hidden: true,
            ..FilterSpec::default()
        },
        max_results: 150,
        max_depth: 1,
        scope: CoreScope::CurrentLevelOnly,
        category: CoreCat::Document,
        match_case: true,
        match_path: true,
        use_regex: true,
        fuzzy: false,
        ..SearchOptions::default()
    };

    let indexed = adapter
        .search_indexed(Path::new(r"C:\Work"), &opts)
        .expect("indexed hits");
    assert_eq!(indexed.len(), 1);
    assert_eq!(
        indexed[0].match_spans,
        vec![SearchMatchSpan { start: 0, end: 6 }]
    );

    let global = adapter.search_global(&opts).expect("global hits");
    assert_eq!(global.len(), 1);

    let reqs = svc.recorded_reqs.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].scope, DirectorySearchScope::CurrentLevelOnly);
    assert!(!reqs[0].recursive);
    assert_eq!(reqs[0].category, DirectorySearchCategory::Document);
    assert!(reqs[0].match_case && reqs[0].match_path && reqs[0].use_regex && !reqs[0].fuzzy);
    assert!(reqs[0].show_hidden);
    assert_eq!(reqs[0].max_results, 150);

    assert_eq!(reqs[1].scope, DirectorySearchScope::GlobalAllDrives);
    assert!(reqs[1].recursive);

    let sizes = adapter
        .query_child_dir_sizes(Path::new(r"C:\Work"))
        .expect("child dir sizes");
    assert_eq!(sizes.len(), 1);
    assert_eq!(sizes[0].path, PathBuf::from(r"C:\Work\Docs"));
    assert_eq!(sizes[0].total_bytes, 9_876_543);
    assert_eq!(sizes[0].file_count, 14);
    assert_eq!(sizes[0].dir_count, 2);
    assert!(!sizes[0].cancelled);

    // Metadata-aware search preserves `is_similar_fallback` from `DirectorySearchHit` (`SR-P1-03`).
    let similar_svc = Arc::new(MockDirectorySearchService {
        ready: true,
        recorded_reqs: Mutex::new(Vec::new()),
        hits: vec![DirectorySearchHit {
            path: r"C:\Work\reprot_2026.pdf".into(),
            name: "reprot_2026.pdf".into(),
            is_dir: false,
            size_bytes: 1024,
            modified_unix_secs: Some(1_767_000_000),
            match_spans: vec![DirectorySearchMatchSpan { start: 0, end: 6 }],
            is_similar_fallback: true,
        }],
        child_sizes: Vec::new(),
    });
    let similar_adapter = DirectorySearchServiceAdapter::new(similar_svc);
    let dir_meta = similar_adapter
        .search_directory_with_meta(Path::new(r"C:\Work"), "report", &opts, 50)
        .expect("dir meta hits");
    assert!(dir_meta.is_similar_fallback);
    assert_eq!(dir_meta.entries.len(), 1);
    let global_meta = similar_adapter
        .search_global_with_meta("report", &opts, 50)
        .expect("global meta hits");
    assert!(global_meta.is_similar_fallback);
    assert_eq!(global_meta.entries.len(), 1);
}

#[test]
fn search_tokens_scope_category_similar_fallback_and_tab_session_persistence() {
    let ctrl_arc = make_headless_controller();
    let weak = Arc::downgrade(&ctrl_arc);
    let mut ui = NanoFilesState::default();
    let mut ctrl = ctrl_arc.lock().unwrap();

    // Seed two tabs: Tab 0 in C:\Work, Tab 1 in C:\Media.
    ctrl.panes[0].tabs[0].location = BrowseLocation::Local(PathBuf::from(r"C:\Work"));
    ctrl.panes[0].tabs[0].loading = false;
    ctrl.panes[0]
        .tabs
        .push(TabMeta::new(2, BrowseLocation::Local(PathBuf::from(r"C:\Media"))));
    ctrl.panes[0].tabs[1].loading = false;

    // Trigger DSL search with visual filter tokens and options on Tab 0.
    ctrl.handle_action(
        FilesAction::Nav(FilesNavAction::SetSearchScope(SearchScope::ThisPc)),
        &mut ui,
        &weak,
    );
    ctrl.handle_action(
        FilesAction::Nav(FilesNavAction::SetSearchCategory(
            SearchCategoryFilter::Documents,
        )),
        &mut ui,
        &weak,
    );
    ctrl.handle_action(
        FilesAction::Nav(FilesNavAction::TriggerSearch(
            r#"ext:rs content:"TODO" router"#.into(),
        )),
        &mut ui,
        &weak,
    );
    assert!(ui.search_active);
    let tab0 = ui.primary_pane.tabs[0].clone();
    assert_eq!(tab0.search_scope, SearchScope::ThisPc);
    assert_eq!(tab0.search_category, SearchCategoryFilter::Documents);
    assert_eq!(tab0.search_tokens.len(), 2);

    // Insert quick filter and remove one token cleanly.
    ctrl.handle_action(
        FilesAction::Nav(FilesNavAction::InsertQuickFilter("size:>10mb".into())),
        &mut ui,
        &weak,
    );
    assert!(ui.search_query.contains("size:>10mb"));
    ctrl.handle_action(
        FilesAction::Nav(FilesNavAction::RemoveSearchToken("ext:rs".into())),
        &mut ui,
        &weak,
    );
    assert!(!ui.search_query.contains("ext:rs"));
    assert!(ui.search_query.contains("size:>10mb"));

    // Simulate receiving a streaming partial chunk followed by final similar-results snapshot.
    ctrl.panes[0].tabs[0].search_generation = 77;
    let mut hit = FileEntry::new(
        PathBuf::from(r"C:\Work\sub\router_impl.rs"),
        "router_impl.rs".into(),
        false,
        false,
        Some(2048),
        1_767_000_000,
        1_767_000_000,
        false,
        false,
        false,
    );
    hit.match_spans = vec![SearchMatchSpan { start: 0, end: 6 }];
    hit.content_snippet = Some("L12: // TODO: router".into());

    let partial = DirSnapshot {
        generation: 77,
        location: BrowseLocation::GlobalSearch {
            query: ui.search_query.clone(),
        },
        entries: vec![hit.clone()],
        total_count: 1,
        total_size_bytes: 2048,
        is_network_path: false,
        truncated: false,
        is_partial: true,
        is_similar_fallback: false,
    };
    ctrl.apply_dir_snapshot(partial, true, &mut ui);
    assert!(ui.primary_pane.tabs[0].search_streaming);
    assert!(!ui.primary_pane.tabs[0].search_is_similar);

    let final_snap = DirSnapshot {
        generation: 77,
        location: BrowseLocation::GlobalSearch {
            query: ui.search_query.clone(),
        },
        entries: vec![hit],
        total_count: 1,
        total_size_bytes: 2048,
        is_network_path: false,
        truncated: false,
        is_partial: false,
        is_similar_fallback: true,
    };
    ctrl.apply_dir_snapshot(final_snap, true, &mut ui);
    let synced_tab0 = &ui.primary_pane.tabs[0];
    assert!(!synced_tab0.search_streaming);
    assert!(synced_tab0.search_is_similar);
    assert_eq!(synced_tab0.entries.len(), 1);
    assert_eq!(synced_tab0.entries[0].match_spans, vec![(0, 6)]);
    assert_eq!(
        synced_tab0.entries[0].content_snippet.as_deref(),
        Some("L12: // TODO: router")
    );
    assert_eq!(
        synced_tab0.entries[0].parent_location.as_deref(),
        Some(r"C:\Work\sub")
    );

    // Switch to Tab 1 -> search bar clears for Tab 1; mark Tab 0 dirty via dir change -> switch
    // back to Tab 0 restores query/scope/tokens and clears dirty flag via auto-rerun.
    ctrl.handle_action(FilesAction::Tab(FilesTabAction::Switch(0, 1)), &mut ui, &weak);
    assert!(!ui.search_active);
    assert!(ui.search_query.is_empty());

    ctrl.apply_directory_changes(
        &[PathBuf::from(r"C:\Work\sub")],
        false,
        &mut ui,
        &weak,
        false,
    );
    assert!(ctrl.panes[0].tabs[0].search.needs_rerun);

    ctrl.handle_action(FilesAction::Tab(FilesTabAction::Switch(0, 0)), &mut ui, &weak);
    assert!(ui.search_active);
    assert!(ui.search_query.contains("size:>10mb"));
    assert!(!ctrl.panes[0].tabs[0].search.needs_rerun);
}

#[test]
fn child_dir_sizes_batch_update_and_resort_by_size() {
    let ctrl_arc = make_headless_controller();
    let mut ui = NanoFilesState::default();
    let mut ctrl = ctrl_arc.lock().unwrap();

    ctrl.sort_field = FilesSortField::Size;
    ctrl.panes[0].tabs[0].location = BrowseLocation::Local(PathBuf::from(r"C:\Root"));
    ctrl.panes[0].tabs[0].loading = false;
    ctrl.panes[0].tabs[0].raw_entries = vec![
        FileEntry::new(
            PathBuf::from(r"C:\Root\SmallDir"),
            "SmallDir".into(),
            true,
            false,
            None,
            100,
            100,
            false,
            false,
            false,
        ),
        FileEntry::new(
            PathBuf::from(r"C:\Root\HugeDir"),
            "HugeDir".into(),
            true,
            false,
            None,
            100,
            100,
            false,
            false,
            false,
        ),
    ];

    ctrl.handle_search_v2_event(
        FilesEvent::ChildDirSizesComputed {
            parent: PathBuf::from(r"C:\Root"),
            sizes: vec![
                FolderSizeResult {
                    path: PathBuf::from(r"C:\Root\SmallDir"),
                    total_bytes: 1_024,
                    file_count: 1,
                    dir_count: 0,
                    cancelled: false,
                },
                FolderSizeResult {
                    path: PathBuf::from(r"C:\Root\HugeDir"),
                    total_bytes: 50 * 1024 * 1024,
                    file_count: 42,
                    dir_count: 3,
                    cancelled: false,
                },
            ],
            from_index: true,
        },
        &mut ui,
    );

    let entries = &ui.primary_pane.tabs[0].entries;
    assert_eq!(entries.len(), 2);
    // Default sort_dir is Desc, so HugeDir sorts before SmallDir once sizes arrive.
    assert_eq!(entries[0].name, "HugeDir");
    assert_eq!(entries[0].size_label, "50.0 MB");
    assert_eq!(entries[1].name, "SmallDir");
    assert_eq!(entries[1].size_label, "1 KB");
}

#[test]
fn smart_folders_save_activate_remove_and_reveal_in_folder() {
    let ctrl_arc = make_headless_controller();
    let weak = Arc::downgrade(&ctrl_arc);
    let mut ui = NanoFilesState::default();
    let mut ctrl = ctrl_arc.lock().unwrap();

    ctrl.panes[0].tabs[0].location = BrowseLocation::Local(PathBuf::from(r"C:\Projects"));
    ctrl.handle_action(
        FilesAction::Nav(FilesNavAction::TriggerSearch("ext:md spec".into())),
        &mut ui,
        &weak,
    );
    ctrl.handle_action(
        FilesAction::Nav(FilesNavAction::SaveSmartFolder {
            name: "项目规格".into(),
        }),
        &mut ui,
        &weak,
    );
    assert_eq!(ui.smart_folders.len(), 1);
    let sf_id = ui.smart_folders[0].id.clone();

    // Clear search then re-activate smart folder.
    ctrl.handle_action(FilesAction::Nav(FilesNavAction::ClearSearch), &mut ui, &weak);
    assert!(!ui.search_active);

    ctrl.handle_action(
        FilesAction::Nav(FilesNavAction::ActivateSmartFolder(sf_id.clone())),
        &mut ui,
        &weak,
    );
    assert!(ui.search_active);
    assert_eq!(ui.search_query, "ext:md spec");

    // RevealInFolder via context command navigates to file's parent and arms pending_select.
    ctrl.handle_action(
        FilesAction::FileOp(FilesFileOpAction::ContextCommand {
            pane: 0,
            paths: vec![r"C:\Projects\Docs\roadmap.md".into()],
            command: FilesContextCommand::RevealInFolder,
        }),
        &mut ui,
        &weak,
    );
    assert!(!ui.search_active);
    assert_eq!(
        ctrl.panes[0].tabs[0].location,
        BrowseLocation::Local(PathBuf::from(r"C:\Projects\Docs"))
    );
    assert_eq!(
        ctrl.pending_select.as_ref().map(|p| p.paths.as_slice()),
        Some(&[PathBuf::from(r"C:\Projects\Docs\roadmap.md")][..])
    );

    // SmartFoldersUpdated event synchronizes sidebar list and RemoveSmartFolder deletes it.
    ctrl.handle_search_v2_event(
        FilesEvent::SmartFoldersUpdated(vec![SmartFolderDef {
            id: sf_id.clone(),
            name: "Synced Smart".into(),
            query: "ext:rs".into(),
            root: None,
            scope: CoreScope::Global,
            category: CoreCat::Document,
            use_regex: false,
            match_case: false,
        }]),
        &mut ui,
    );
    assert_eq!(ui.smart_folders[0].name, "Synced Smart");

    ctrl.handle_action(
        FilesAction::Nav(FilesNavAction::RemoveSmartFolder(sf_id)),
        &mut ui,
        &weak,
    );
    assert!(ui.smart_folders.is_empty());
}

#[test]
fn palette_location_and_command_execution_and_keyboard_nav_type_ahead() {
    let ctrl_arc = make_headless_controller();
    let weak = Arc::downgrade(&ctrl_arc);
    let mut ui = NanoFilesState::sample_state(true, false, false);
    let mut ctrl = ctrl_arc.lock().unwrap();
    ctrl.visits = vec![r"C:\Projects\NanoDock".into()];

    // Open Location palette and verify aggregated categories.
    ctrl.handle_action(
        FilesAction::View(FilesViewAction::OpenPalette(FilesPaletteMode::Location)),
        &mut ui,
        &weak,
    );
    assert!(ui.palette.open);
    assert_eq!(ui.palette.mode, FilesPaletteMode::Location);
    assert!(
        ui.palette
            .entries
            .iter()
            .any(|e| e.category == FilesPaletteCategory::OpenTab)
    );
    assert!(
        ui.palette
            .entries
            .iter()
            .any(|e| e.category == FilesPaletteCategory::Recent)
    );
    assert!(
        ui.palette
            .entries
            .iter()
            .any(|e| e.category == FilesPaletteCategory::Command)
    );

    // Execute Command Palette commands.
    ctrl.handle_action(
        FilesAction::Nav(FilesNavAction::RunPaletteCommand("view.grid".into())),
        &mut ui,
        &weak,
    );
    assert_eq!(ui.view_mode, FilesViewMode::Grid);

    ctrl.handle_action(
        FilesAction::Nav(FilesNavAction::RunPaletteCommand("search.global".into())),
        &mut ui,
        &weak,
    );
    assert!(ui.search_active);
    assert_eq!(ui.primary_pane.tabs[0].search_scope, SearchScope::ThisPc);

    // Keyboard navigation + Type-Ahead in pure UI shortcut handler.
    let actions: Arc<Mutex<Vec<FilesAction>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&actions);
    let mut st = NanoFilesState::sample_state(false, false, false);
    st.on_action = Some(Arc::new(move |act| sink.lock().unwrap().push(act)));

    let mut rt = Runtime::new(st, files_view, NANOFILES_DEFAULT_SIZE, Env::new(false, 1.0));
    rt.frame(0.0);
    // Press Down arrow -> moves focus from 1 to 2 and schedules pending_scroll_to.
    rt.update(|state, tx| {
        let handled = handle_files_key_shortcut(
            state,
            &KeyEvent {
                key: Key::Down,
                mods: Mods::default(),
            },
            tx,
        );
        assert!(handled);
        assert_eq!(state.primary_pane.tabs[0].focused_index, Some(2));
        assert!(state.primary_pane.tabs[0].pending_scroll_to.is_some());

        // Press Shift+Down -> extends selection.
        assert!(handle_files_key_shortcut(
            state,
            &KeyEvent {
                key: Key::Down,
                mods: Mods {
                    shift: true,
                    ..Mods::default()
                },
            },
            tx,
        ));

        // Type-Ahead "pf" -> matches "评分细则.pdf" by Chinese Pinyin initials!
        assert!(handle_files_key_shortcut(
            state,
            &KeyEvent {
                key: Key::Text("p".into()),
                mods: Mods::default(),
            },
            tx,
        ));
        assert!(handle_files_key_shortcut(
            state,
            &KeyEvent {
                key: Key::Text("f".into()),
                mods: Mods::default(),
            },
            tx,
        ));
        assert_eq!(
            state.primary_pane.tabs[0]
                .focused_index
                .and_then(|idx| state.primary_pane.tabs[0].entries.get(idx))
                .map(|e| e.name.as_str()),
            Some("评分细则.pdf")
        );

        // Press Ctrl+Shift+P -> opens Command Palette overlay.
        assert!(handle_files_key_shortcut(
            state,
            &KeyEvent {
                key: Key::Command('p'),
                mods: Mods {
                    ctrl: true,
                    shift: true,
                    ..Mods::default()
                },
            },
            tx,
        ));
        assert!(state.palette.open);
        assert_eq!(state.palette.mode, FilesPaletteMode::Command);

        // Press Esc -> closes Palette overlay.
        assert!(handle_files_key_shortcut(
            state,
            &KeyEvent {
                key: Key::Escape,
                mods: Mods::default(),
            },
            tx,
        ));
        assert!(!state.palette.open);
    });
    let emitted = actions.lock().unwrap();
    assert!(emitted.iter().any(|a| matches!(
        a,
        FilesAction::Selection(FilesSelectionAction::SelectEntry {
            index: 2,
            shift: false,
            ..
        })
    )));
    assert!(emitted.iter().any(|a| matches!(
        a,
        FilesAction::Selection(FilesSelectionAction::SelectEntry { shift: true, .. })
    )));
    assert!(emitted.iter().any(|a| matches!(
        a,
        FilesAction::View(FilesViewAction::OpenPalette(FilesPaletteMode::Command))
    )));
}

#[test]
fn module2_sr_offline_scenes_build_across_light_dark_rt_and_palette() {
    for scene in [
        "files-sr-v2-light",
        "files-sr-v2-dark",
        "files-sr-v2-rt",
        "files-palette-dark",
    ] {
        assert!(
            FILES_SCENES.iter().any(|(name, _)| *name == scene),
            "missing registered scene {scene}"
        );
        let mut st = NanoFilesState::default();
        apply_initial_scene(&mut st, scene);
        if scene == "files-palette-dark" {
            assert!(st.palette.open);
        } else {
            assert!(st.search_active);
            let tab = st.active_tab().expect("active tab");
            assert!(tab.search_is_similar);
            assert!(tab.search_streaming);
            assert!(!tab.search_tokens.is_empty());
            assert!(!st.smart_folders.is_empty());
        }
        let mut rt = Runtime::new(
            st,
            files_view,
            NANOFILES_DEFAULT_SIZE,
            Env::new(scene.contains("dark") || scene.contains("rt"), 1.0),
        );
        rt.frame(0.0);
        assert!(rt.presented("nanofiles-root").is_some());
        if scene == "files-palette-dark" {
            assert!(rt.presented("nanofiles-palette-card").is_some());
        } else {
            assert!(rt.presented("nanofiles-search-bar").is_some());
            assert!(rt.presented("nanofiles-search-similar-banner").is_some());
            assert!(rt.presented("nanofiles-sec-smart-folders").is_some());
        }
    }
}
