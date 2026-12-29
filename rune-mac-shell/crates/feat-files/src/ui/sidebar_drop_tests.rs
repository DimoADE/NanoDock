//! Unit tests for sidebar folder drop targeting (custom groups, quick access, bookmarks,
//! virtual path exclusion), group header pinning preservation, and auto-scroll-into-view.

use std::sync::{Arc, Mutex};

use rune::{Env, Runtime};

use super::{
    FilesAction, FilesFileOpAction, FilesNavAction, FilesCustomSidebarGroup, FilesEntryIconKind, FilesEntryItem, FilesSidebarEntry,
    FilesSidebarIcon, FilesSidebarSectionKind, NANOFILES_DEFAULT_SIZE, NanoFilesState, files_view,
};

#[test]
fn sidebar_folder_bounds_hit_custom_group_item_before_group_and_skip_virtual_paths() {
    let emitted: Arc<Mutex<Vec<FilesAction>>> = Arc::new(Mutex::new(Vec::new()));
    let sink = emitted.clone();

    let mut st = NanoFilesState::sample_state(false, false, false);
    st.on_action = Some(Arc::new(move |act| sink.lock().unwrap().push(act)));
    st.show_drop_shelf = false;
    let pinned_dir = r"C:\Work\PinnedTarget".to_owned();
    st.custom_sidebar_groups.push(FilesCustomSidebarGroup {
        id: "work".into(),
        title: "Work".into(),
        paths: vec![pinned_dir.clone()],
    });
    st.sidebar_items.push(FilesSidebarEntry {
        id: "trash".into(),
        path: "shell:RecycleBinFolder".into(),
        label: "Recycle Bin".into(),
        icon: FilesSidebarIcon::Trash,
        section: FilesSidebarSectionKind::Bookmarks,
        badge: None,
        disk_usage: None,
    });

    let scale = 1.5_f32;
    let mut rt = Runtime::new(st, files_view, NANOFILES_DEFAULT_SIZE, Env::new(false, scale));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);

    // 1. Concrete folder row inside custom group hits both `sidebar_folder_at` and `group_at`,
    //    allowing OLE/internal drop to prioritize transferring files into that folder.
    let (item_x, item_y) = rt.find("nanofiles-sb-cg-work-0").unwrap();
    let item_px = [item_x * scale, item_y * scale];
    assert_eq!(
        rt.state.drop_bounds.sidebar_folder_at(item_px).as_deref(),
        Some(pinned_dir.as_str())
    );
    assert_eq!(
        rt.state.drop_bounds.group_at(item_px).as_deref(),
        Some("work")
    );

    // 2. Virtual shell URIs such as `shell:RecycleBinFolder` must not register as folder targets.
    let (trash_x, trash_y) = rt.find("nanofiles-sb-trash").unwrap();
    assert_eq!(
        rt.state
            .drop_bounds
            .sidebar_folder_at([trash_x * scale, trash_y * scale]),
        None
    );

    // 3. External file drag/drop onto the concrete folder row highlights `sidebar_drop_hover_path`
    //    (not `group_hover`) and dispatches `DropFilesIntoPath` rather than `PinFolders`.
    let temp_dir = std::env::temp_dir();
    rt.drag_files(vec![temp_dir.clone()], Some((item_x, item_y)));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.state.sidebar_drop_hover_path.as_deref(),
        Some(pinned_dir.as_str())
    );
    assert_eq!(rt.state.group_hover, None);

    rt.drop_files(vec![temp_dir.clone()], Some((item_x, item_y)));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.sidebar_drop_hover_path, None);

    // 4. Dropping a directory onto the group's header area (outside concrete rows) still highlights
    //    `group_hover` and dispatches `PinFolders`.
    let (sec_rect, _) = rt.presented("nanofiles-sec-custom-work").unwrap();
    let header_x = sec_rect[0] + 24.0;
    let header_y = sec_rect[1] + 10.0;
    assert_eq!(
        rt.state
            .drop_bounds
            .sidebar_folder_at([header_x * scale, header_y * scale]),
        None
    );
    assert_eq!(
        rt.state
            .drop_bounds
            .group_at([header_x * scale, header_y * scale])
            .as_deref(),
        Some("work")
    );
    rt.drag_files(vec![temp_dir.clone()], Some((header_x, header_y)));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.group_hover.as_deref(), Some("work"));
    assert_eq!(rt.state.sidebar_drop_hover_path, None);

    rt.drop_files(vec![temp_dir.clone()], Some((header_x, header_y)));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.group_hover, None);

    let actions = emitted.lock().unwrap().clone();
    let temp_str = temp_dir.to_string_lossy().into_owned();
    assert!(
        actions.iter().any(|a| matches!(
            a,
            FilesAction::FileOp(FilesFileOpAction::DropFilesIntoPath { target_path, paths, .. })
                if target_path == &pinned_dir && paths == &vec![temp_str.clone()]
        )),
        "expected DropFilesIntoPath for custom group folder row, got {actions:?}"
    );
    assert!(
        actions.iter().any(|a| matches!(
            a,
            FilesAction::Nav(FilesNavAction::PinFolders { group, paths })
                if group == "work" && paths == &vec![temp_str.clone()]
        )),
        "expected PinFolders when dropping onto group header, got {actions:?}"
    );
}

#[test]
fn pending_scroll_to_scrolls_out_of_view_highlighted_item_into_viewport() {
    let mut st = NanoFilesState::sample_state(false, false, false);
    let entries: Vec<FilesEntryItem> = (0..100)
        .map(|i| FilesEntryItem {
            id: format!(r"C:\Work\file-{i:03}.txt"),
            path: format!(r"C:\Work\file-{i:03}.txt"),
            name: format!("file-{i:03}.txt"),
            display_name: format!("file-{i:03}.txt"),
            kind_label: "TXT".into(),
            size_label: "1 KB".into(),
            modified_label: "2026/12/20 10:00".into(),
            is_dir: false,
            is_archive: false,
            is_hidden: false,
            depth: 0,
            expanded: false,
            has_children: false,
            icon_kind: FilesEntryIconKind::Document,
            thumbnail: None,
            cloud_state: Default::default(),
            link_target: None,
            vcs_status: Default::default(),
            tag_ids: Vec::new(),
            match_spans: Vec::new(),
            content_snippet: None,
            parent_location: None,
        })
        .collect();
    if let Some(tab) = st.primary_pane.current_tab_mut() {
        tab.entries = entries;
        tab.selected_ids = vec![r"C:\Work\file-080.txt".into()];
        tab.focused_index = Some(80);
        tab.scroll_offset = 0.0;
        tab.pending_scroll_to = Some((1, 80));
    }

    let mut rt = Runtime::new(st, files_view, NANOFILES_DEFAULT_SIZE, Env::new(false, 1.0));
    rt.frame(0.0);
    rt.frame(1.0 / 60.0);

    let tab = rt.state.active_tab().unwrap();
    assert_eq!(tab.pending_scroll_to, None, "pending_scroll_to must be consumed on mount");
    assert!(
        tab.scroll_offset > 1000.0,
        "out-of-view item at index 80 must scroll viewport down, got offset={}",
        tab.scroll_offset
    );

    // An item already inside the visible viewport does not reset scroll_offset.
    let saved_offset = tab.scroll_offset;
    rt.update(|state, _| {
        if let Some(t) = state.active_tab_mut() {
            t.pending_scroll_to = Some((2, 80));
        }
    });
    rt.frame(1.0 / 60.0);
    let tab_after = rt.state.active_tab().unwrap();
    assert_eq!(tab_after.pending_scroll_to, None);
    assert!(
        (tab_after.scroll_offset - saved_offset).abs() < 0.01,
        "already visible item must preserve scroll_offset"
    );
}
