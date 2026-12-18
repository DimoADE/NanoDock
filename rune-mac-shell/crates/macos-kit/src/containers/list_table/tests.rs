use super::*;
use crate::tokens::colors::srgb_hex;
use rune::{Cx, Env, Mods, Runtime};

#[test]
fn table_and_outline_verify_macos27_colors_and_interactions() {
    let light_theme = MacTheme::light();
    let dark_theme = MacTheme::dark();
    assert_eq!(
        list_row_selection_colors(true, true, false, &dark_theme),
        (srgb_hex(0x007AFF, 1.0), Color::WHITE, Color::WHITE)
    );
    assert_eq!(
        list_row_selection_colors(true, false, false, &dark_theme).0,
        Color::WHITE.alpha(0.11)
    );
    assert_eq!(
        list_row_selection_colors(true, false, false, &light_theme).0,
        Color::BLACK.alpha(0.08)
    );
    assert!((TABLE_HEADER_FIXED_H_DIP - 24.0).abs() < 1e-3);
    assert!((TABLE_HEADER_SEP_H_DIP - 14.0).abs() < 1e-3);
    assert!((TABLE_ROW_BG_INSET_X_DIP - 6.0).abs() < 1e-3);
    assert!((LIST_ROW_SELECTION_RADIUS_DIP - 6.0).abs() < 1e-3);
    assert!((LIST_ROW_HEIGHT_COMPACT_DIP - 24.0).abs() < 1e-3);
    assert!((LIST_ROW_HEIGHT_STANDARD_DIP - 28.0).abs() < 1e-3);
    assert!((OUTLINE_INDENT_PER_LEVEL_DIP - 16.0).abs() < 1e-3);
    assert!((OUTLINE_DISCLOSURE_SLOT_W_DIP - 18.0).abs() < 1e-3);
    assert!((OUTLINE_DISCLOSURE_SLOT_H_DIP - 24.0).abs() < 1e-3);
    assert!((OUTLINE_CHEVRON_ICON_SIZE_DIP - 12.0).abs() < 1e-3);

    struct State {
        focus: FocusManager,
        sorted_by: String,
        sort_dir: SortDirection,
        selected_row: usize,
        expanded: bool,
        selected_outline: String,
    }

    fn view(s: &State, _: &mut Cx<State>) -> El {
        let theme = MacTheme::dark();
        let table = MacTable::new()
            .key("files-table")
            .focus_manager(&s.focus)
            .sticky_header_edge(true)
            .column(MacTableColumn::new("name", "Name").flex(1.0).sortable(true))
            .column(
                MacTableColumn::new("size", "Size")
                    .width(80.0)
                    .align(Align::End)
                    .sortable(true),
            )
            .sort(s.sorted_by.clone(), s.sort_dir)
            .on_sort(|st: &mut State, col_id, dir, _| {
                st.sorted_by = col_id.to_owned();
                st.sort_dir = dir;
            })
            .group_title("Today")
            .row(
                MacTableRow::new(
                    "row-0",
                    vec![MacTableCell::text("Report.pdf"), MacTableCell::tabular("2.4 MB")],
                )
                .thumbnail(mac_table_thumbnail_icon(
                    &MacIcon::DOC,
                    theme.accent_color(),
                    &theme,
                ))
                .selected(s.selected_row == 0)
                .on_press(|st: &mut State| {
                    st.focus.focus("files-table");
                    st.selected_row = 0;
                }),
            )
            .row(
                MacTableRow::new(
                    "row-1",
                    vec![MacTableCell::text("Notes.txt"), MacTableCell::tabular("12 KB")],
                )
                .selected(s.selected_row == 1)
                .on_press(|st: &mut State| {
                    st.focus.focus("files-table");
                    st.selected_row = 1;
                }),
            )
            .min_visible_rows(4)
            .build(&theme);

        let outline = MacOutlineView::new()
            .key("tree")
            .focus_manager(&s.focus)
            .column(MacTableColumn::new("item", "Item").flex(1.0))
            .column(MacTableColumn::new("kind", "Kind").width(80.0))
            .on_navigate(|st: &mut State, action, _| match action {
                OutlineKeyAction::Select(id) => st.selected_outline = id,
                OutlineKeyAction::SetExpanded { id, expanded } => {
                    if id == "src" {
                        st.expanded = expanded;
                    }
                }
            })
            .root(
                MacOutlineNode::new("src", "src")
                    .icon(&MacIcon::FOLDER)
                    .expanded(s.expanded)
                    .selected(s.selected_outline == "src")
                    .cells(vec![MacTableCell::text("Folder")])
                    .on_select_tx(|st: &mut State, tx| {
                        st.focus.focus("tree");
                        st.selected_outline = "src".to_owned();
                        tx.focus("tree", false);
                    })
                    .on_toggle(|st: &mut State| st.expanded = !st.expanded)
                    .child(
                        MacOutlineNode::new("lib", "lib.rs")
                            .icon(&MacIcon::DOC)
                            .selected(s.selected_outline == "lib")
                            .cells(vec![MacTableCell::text("Rust")])
                            .on_select_tx(|st: &mut State, tx| {
                                st.focus.focus("tree");
                                st.selected_outline = "lib".to_owned();
                                tx.focus("tree", false);
                            }),
                    ),
            )
            .build(&theme);

        let list = MacList::new()
            .key("simple-list")
            .focus_manager(&s.focus)
            .compact(true)
            .title("Recent")
            .item(MacListItem::new("item-a", "Document A").selected(true))
            .item(MacListItem::new("item-b", "Document B").detail("10:42"))
            .build(&theme);

        col().w(340.0).gap(8.0).child(table).child(outline).child(list)
    }

    let mut rt = Runtime::new(
        State {
            focus: FocusManager::new(),
            sorted_by: "name".into(),
            sort_dir: SortDirection::Ascending,
            selected_row: 0,
            expanded: false,
            selected_outline: "src".into(),
        },
        view,
        (360.0, 560.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);

    // Verify `80pt` sticky edge, `24pt` fixed header, `14pt` centered column separator,
    // `28pt` standard row, `6pt` inset selection capsule, `24pt` compact list row, and
    // `18×24` outline disclosure slot.
    let (sticky_rect, _) = rt
        .presented("mac-table-sticky-edge")
        .expect("sticky hard edge");
    assert!((sticky_rect[3] - TABLE_STICKY_EDGE_H_DIP).abs() < 1e-3);
    let (hdr_rect, _) = rt.presented("mac-table-header").expect("table header");
    assert!((hdr_rect[3] - TABLE_HEADER_FIXED_H_DIP).abs() < 1e-3);
    let (sep_rect, _) = rt.presented("col-sep-name").expect("column separator");
    assert!((sep_rect[3] - TABLE_HEADER_SEP_H_DIP).abs() < 1e-3);
    let (row0_rect, _) = rt.presented("row-0").expect("row 0");
    assert!((row0_rect[3] - LIST_ROW_HEIGHT_STANDARD_DIP).abs() < 1e-3);
    let (row0_bg, _) = rt.presented("row-0-bg").expect("row 0 inset bg capsule");
    assert!(
        (row0_bg[0] - (row0_rect[0] + 6.0)).abs() < 0.2
            && (row0_bg[2] - (row0_rect[2] - 12.0)).abs() < 0.2,
        "selection pill must be inset 6 DIP left/right: row={row0_rect:?}, bg={row0_bg:?}"
    );
    let (item_a, _) = rt.presented("item-a").expect("compact list item");
    assert!((item_a[3] - LIST_ROW_HEIGHT_COMPACT_DIP).abs() < 1e-3);
    assert!(rt.presented("table-blank-row-2").is_some());
    assert!(rt.presented("table-blank-row-3").is_some());
    assert!(rt.presented("sort-indicator-name").is_some());

    let (disc_rect, _) = rt
        .presented("outline-disc-src")
        .expect("18x24 outline disclosure");
    assert!((disc_rect[2] - OUTLINE_DISCLOSURE_SLOT_W_DIP).abs() < 1e-3);
    assert!((disc_rect[3] - OUTLINE_DISCLOSURE_SLOT_H_DIP).abs() < 1e-3);
    let (chev_rect, _) = rt
        .presented("outline-chev-src")
        .expect("12x12 vector chevron");
    assert!((chev_rect[2] - 12.0).abs() < 0.5 && (chev_rect[3] - 12.0).abs() < 0.5);

    // Clicking Size column sorts by "size".
    let (sx, sy) = rt.find("col-hdr-size").expect("size header");
    rt.pointer_down(sx, sy);
    rt.pointer_up(sx, sy);
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.sorted_by, "size");

    // Clicking outline disclosure independently expands child "lib" (`+16 DIP` deeper indent).
    assert!(rt.presented("lib").is_none());
    let (dx, dy) = rt.find("outline-disc-src").expect("src disclosure");
    rt.pointer_down(dx, dy);
    rt.pointer_up(dx, dy);
    rt.frame(2.0 / 60.0);
    assert!(rt.state.expanded);
    assert!(rt.presented("lib").is_some());
    let (disc_child, _) = rt.presented("outline-disc-lib").expect("child disclosure slot");
    assert!(
        ((disc_child[0] - disc_rect[0]) - 16.0).abs() < 0.5,
        "child depth indent must increase by strict 16 DIP: parent={disc_rect:?}, child={disc_child:?}"
    );

    // Clicking row "src" focuses ONLY "tree" in FocusManager, then keyboard navigation works:
    // ↓ -> "lib", ← -> parent "src", ← -> collapse "src", → -> expand "src".
    let (rx, ry) = rt.find("src").expect("src row");
    rt.pointer_down(rx, ry);
    rt.pointer_up(rx, ry);
    rt.frame(3.0 / 60.0);
    assert!(rt.state.focus.is_focused("tree"));
    assert!(!rt.state.focus.is_focused("files-table"));
    assert!(!rt.state.focus.is_focused("simple-list"));

    rt.key(KeyEvent { key: Key::Down, mods: Mods::default() });
    rt.frame(4.0 / 60.0);
    assert_eq!(rt.state.selected_outline, "lib");

    rt.key(KeyEvent { key: Key::Left, mods: Mods::default() });
    rt.frame(5.0 / 60.0);
    assert_eq!(rt.state.selected_outline, "src");

    rt.key(KeyEvent { key: Key::Left, mods: Mods::default() });
    rt.frame(6.0 / 60.0);
    assert!(!rt.state.expanded);

    rt.key(KeyEvent { key: Key::Right, mods: Mods::default() });
    rt.frame(7.0 / 60.0);
    assert!(rt.state.expanded);

    // Verify exact Module 5 Responder Focus & zebra RGBA tokens in Dark & Light modes.
    let dark_t = MacTheme::dark();
    let light_t = MacTheme::light();
    let (d_act_bg, d_act_fg1, d_act_fg2) = list_row_selection_colors(true, true, false, &dark_t);
    assert_eq!(d_act_bg, srgb_hex(0x007AFF, 1.0));
    assert_eq!(d_act_fg1, Color::WHITE);
    assert_eq!(d_act_fg2, Color::WHITE);
    let (d_inact_bg, d_inact_fg1, _) = list_row_selection_colors(true, false, false, &dark_t);
    assert!((d_inact_bg.a - 0.11).abs() < 1e-3);
    assert_eq!(d_inact_fg1, dark_t.palette().label_primary);
    let (l_inact_bg, l_inact_fg1, _) = list_row_selection_colors(true, false, false, &light_t);
    assert!((l_inact_bg.a - 0.08).abs() < 1e-3);
    assert_eq!(l_inact_fg1, light_t.palette().label_primary);
    assert!((table_zebra_row_color(&dark_t).a - 0.025).abs() < 1e-4);
    assert!((table_zebra_row_color(&light_t).a - 0.025).abs() < 1e-4);

    // Double-clicking whole row "src" also toggles collapse!
    rt.pointer_down(rx, ry);
    rt.pointer_up(rx, ry);
    rt.frame(8.0 / 60.0);
    rt.pointer_down(rx, ry);
    rt.pointer_up(rx, ry);
    rt.frame(9.0 / 60.0);
    assert!(!rt.state.expanded);
}

#[test]
fn multi_select_and_column_resize_models_follow_interactions_spec() {
    let mut sel = TableSelectionModel::new();
    sel.click(1, false, false, 6);
    assert_eq!(sel.selected_indices(), &[1]);

    // `Cmd+Click` toggles row 4 into selection.
    sel.click(4, true, false, 6);
    assert_eq!(sel.selected_indices(), &[1, 4]);

    // `Shift+Click` selects inclusive range from anchor (4) to 2 => [2, 3, 4].
    sel.click(2, false, true, 6);
    assert_eq!(sel.selected_indices(), &[2, 3, 4]);

    // `Cmd+Click` removes row 3.
    sel.click(3, true, false, 6);
    assert_eq!(sel.selected_indices(), &[2, 4]);

    // Arrow navigation moves cursor cleanly.
    sel.move_selection(1, false, 6);
    assert_eq!(sel.selected_indices(), &[4]);

    let mut cols = TableColumnResizeState::new([(200.0, 80.0, 420.0), (100.0, 60.0, 220.0)]);
    assert!((cols.resize_column(0, 40.0) - 80.0).abs() < 1e-3);
    assert!((cols.auto_fit_column(1, 148.0, 24.0) - 172.0).abs() < 1e-3);
    assert_eq!(cols.width_of(1), Some(172.0));
}

#[test]
fn virtual_viewport_window_handles_scroll_and_edge_cases() {
    // Empty / invalid row height guards.
    let empty = compute_virtual_window(0, 24.0, 100.0, 240.0, 4);
    assert_eq!(empty.start, 0);
    assert_eq!(empty.end, 0);
    assert_eq!(empty.top_spacer_dip, 0.0);
    assert_eq!(empty.bottom_spacer_dip, 0.0);
    assert!(empty.is_empty());

    for bad_h in [0.0, -24.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let s = compute_virtual_window(200, bad_h, 50.0, 200.0, 3);
        assert_eq!(s.start, 0);
        assert_eq!(s.end, 0);
        assert_eq!(s.top_spacer_dip, 0.0);
        assert_eq!(s.bottom_spacer_dip, 0.0);
        assert_eq!(s.total_rows, 200);
    }

    // Negative / NaN scroll or viewport height clamped safely.
    let neg_scroll = compute_virtual_window(100, 24.0, -50.0, 120.0, 2);
    assert_eq!(neg_scroll.start, 0);
    assert_eq!(neg_scroll.end, 8); // ceil(120/24)+1 = 6, +2 overscan
    assert_eq!(neg_scroll.top_spacer_dip, 0.0);
    assert!((neg_scroll.bottom_spacer_dip - 92.0 * 24.0).abs() < 1e-3);

    let nan_inputs = compute_virtual_window(50, 24.0, f32::NAN, f32::NAN, 3);
    assert_eq!(nan_inputs.start, 0);
    assert_eq!(nan_inputs.end, 3);

    // Mid-list scroll with overscan.
    let mid = compute_virtual_window(1000, 24.0, 2400.0, 240.0, 5);
    assert_eq!(mid.start, 95);
    assert_eq!(mid.end, 116); // first=100, visible=11, overscan=5 => 116
    assert_eq!(mid.visible_len(), 21);
    assert!((mid.top_spacer_dip - 95.0 * 24.0).abs() < 1e-3);
    assert!((mid.bottom_spacer_dip - (1000.0 - 116.0) * 24.0).abs() < 1e-3);

    // Scrolled past end clamps cleanly without underflow.
    let past_end = compute_virtual_window(20, 24.0, 10_000.0, 240.0, 2);
    assert_eq!(past_end.start, 18);
    assert_eq!(past_end.end, 20);
    assert_eq!(past_end.bottom_spacer_dip, 0.0);
}

#[test]
fn virtual_table_and_outline_render_only_sliced_rows_with_spacers_and_zebra_parity() {
    let slice = compute_virtual_window(100, 24.0, 240.0, 72.0, 1);
    assert_eq!(slice.start, 9);
    assert_eq!(slice.end, 15);

    struct State {
        slice: VirtualViewportSlice,
        last_ctx_id: Option<String>,
    }

    fn view(s: &State, _: &mut Cx<State>) -> El {
        let slice = s.slice;
        let theme = MacTheme::dark();
        let rows = (0..100).map(|i| {
            let id = format!("vrow-{i}");
            let id_cb = id.clone();
            MacTableRow::new(id, vec![MacTableCell::text(format!("Proc {i}"))])
                .on_secondary_press(move |st: &mut State, _pt, _tx| {
                    st.last_ctx_id = Some(id_cb.clone());
                })
        });
        let table = MacTable::new()
            .key("vtable")
            .compact(true)
            .column(MacTableColumn::new("name", "Process").flex(1.0))
            .rows(rows)
            .virtual_window(slice)
            .build(&theme);

        let pre_rows = (slice.start..slice.end).map(|i| {
            MacTableRow::new(
                format!("prow-{i}"),
                vec![MacTableCell::text(format!("Pre {i}"))],
            )
        });
        let pre_table = MacTable::new()
            .key("ptable")
            .compact(true)
            .column(MacTableColumn::new("name", "Process").flex(1.0))
            .rows(pre_rows)
            .virtual_window_pre_sliced(slice)
            .build(&theme);

        let nodes = (0..100).map(|i| {
            let id = format!("vnode-{i}");
            let id_cb = id.clone();
            MacOutlineNode::new(id, format!("Node {i}")).on_secondary_press(
                move |st: &mut State, _pt, _tx| {
                    st.last_ctx_id = Some(id_cb.clone());
                },
            )
        });
        let outline = MacOutlineView::new()
            .key("voutline")
            .compact(true)
            .column(MacTableColumn::new("name", "Process").flex(1.0))
            .roots(nodes)
            .virtual_window(slice)
            .build(&theme);

        col().w(320.0).child(table).child(pre_table).child(outline)
    }

    let mut rt = Runtime::new(
        State {
            slice,
            last_ctx_id: None,
        },
        view,
        (360.0, 900.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);

    // Only rows in slice.start..slice.end are mounted.
    assert!(rt.presented("vrow-8").is_none());
    assert!(rt.presented("vrow-9").is_some());
    assert!(rt.presented("vrow-14").is_some());
    assert!(rt.presented("vrow-15").is_none());

    // Global row 9 is odd -> zebra capsule present; global row 10 is even -> no zebra capsule.
    assert!(rt.presented("vrow-9-bg").is_some());
    assert!(rt.presented("vrow-10-bg").is_none());
    assert!(rt.presented("prow-9-bg").is_some());
    assert!(rt.presented("prow-10-bg").is_none());

    // Top & bottom spacers match computed DIP heights.
    let (top_sp, _) = rt
        .presented("table-virtual-top-spacer")
        .expect("table top spacer");
    assert!((top_sp[3] - slice.top_spacer_dip).abs() < 1e-2);
    let (bot_sp, _) = rt
        .presented("table-virtual-bottom-spacer")
        .expect("table bottom spacer");
    assert!((bot_sp[3] - slice.bottom_spacer_dip).abs() < 1e-2);

    // Outline view virtualizes identically.
    assert!(rt.presented("vnode-8").is_none());
    assert!(rt.presented("vnode-9").is_some());
    assert!(rt.presented("vnode-14").is_some());
    assert!(rt.presented("vnode-15").is_none());
    assert!(rt.presented("vnode-9-bg").is_some());
    assert!(rt.presented("vnode-10-bg").is_none());
    assert!(rt.presented("outline-virtual-top-spacer").is_some());
    assert!(rt.presented("outline-virtual-bottom-spacer").is_some());
    assert!(rt.state.last_ctx_id.is_none());
}

#[test]
fn virtual_viewport_slice_handles_100k_rows_and_edge_bounds() {
    let default_spec = VirtualViewportSpec::default();
    assert_eq!(default_spec.overscan_rows, DEFAULT_VIRTUAL_OVERSCAN_ROWS);
    assert_eq!(default_spec.overscan_rows, 8);

    // Empty table and invalid row heights always yield a safe zero slice.
    let empty = compute_virtual_slice(VirtualViewportSpec::new(0, 28.0, 120.0, 560.0));
    assert_eq!(empty.start_index, 0);
    assert_eq!(empty.end_index, 0);
    assert_eq!(empty.top_spacer_height, 0.0);
    assert_eq!(empty.bottom_spacer_height, 0.0);
    assert_eq!(empty.total_content_height, 0.0);
    assert!(empty.is_empty());

    let bad_row_h = compute_virtual_slice(VirtualViewportSpec::new(100, 0.0, 0.0, 400.0));
    assert!(bad_row_h.is_empty());

    let zero_vp = compute_virtual_slice(VirtualViewportSpec::new(1_000, 28.0, 0.0, 0.0));
    assert!(zero_vp.is_empty());
    assert_eq!(zero_vp.total_content_height, 28_000.0);
    assert_eq!(zero_vp.bottom_spacer_height, 28_000.0);

    // 100,000-row dataset @ 28 DIP/row, 560 DIP viewport (20 visible rows), default overscan = 8.
    let top = compute_virtual_slice(VirtualViewportSpec::new(100_000, 28.0, 0.0, 560.0));
    assert_eq!(top.start_index, 0);
    assert_eq!(top.end_index, 28);
    assert_eq!(top.top_spacer_height, 0.0);
    assert_eq!(top.total_content_height, 2_800_000.0);
    assert_eq!(top.bottom_spacer_height, (100_000 - 28) as f32 * 28.0);

    // Mid-dataset slice around row 50,000.
    let mid_scroll = 50_000.0 * 28.0;
    let mid = compute_virtual_slice(VirtualViewportSpec::new(100_000, 28.0, mid_scroll, 560.0));
    assert_eq!(mid.start_index, 49_992);
    assert_eq!(mid.end_index, 50_028);
    assert_eq!(mid.visible_count(), 36);
    assert_eq!(mid.range(), 49_992..50_028);
    let rendered_h = mid.visible_count() as f32 * 28.0;
    assert!(
        ((mid.top_spacer_height + rendered_h + mid.bottom_spacer_height) - mid.total_content_height)
            .abs()
            < 1.0
    );

    // Overscrolled past bottom clamps cleanly to the trailing viewport window.
    let bottom = compute_virtual_slice(VirtualViewportSpec::new(
        100_000,
        28.0,
        9_999_999.0,
        560.0,
    ));
    assert_eq!(bottom.start_index, 99_972);
    assert_eq!(bottom.end_index, 100_000);
    assert_eq!(bottom.bottom_spacer_height, 0.0);

    // Negative and NaN scroll offsets clamp safely to 0.
    let neg = compute_virtual_slice(VirtualViewportSpec::new(100_000, 28.0, -500.0, 560.0));
    assert_eq!(neg, top);
    let nan = compute_virtual_slice(VirtualViewportSpec::new(100_000, 28.0, f32::NAN, 560.0));
    assert_eq!(nan, top);

    // Small dataset fits wholly inside viewport with zero spacers.
    let small = compute_virtual_slice(VirtualViewportSpec::new(5, 28.0, 0.0, 560.0));
    assert_eq!(small.start_index, 0);
    assert_eq!(small.end_index, 5);
    assert_eq!(small.top_spacer_height, 0.0);
    assert_eq!(small.bottom_spacer_height, 0.0);
}

#[test]
fn virtual_table_zebra_parity_spacers_and_secondary_press_remain_stable() {
    struct State {
        offset: usize,
        right_clicked: Option<String>,
    }

    fn view(s: &State, _: &mut Cx<State>) -> El {
        let theme = MacTheme::dark();
        let slice = compute_virtual_slice(
            VirtualViewportSpec::new(10_000, LIST_ROW_HEIGHT_STANDARD_DIP, s.offset as f32 * 28.0, 84.0)
                .with_overscan(0),
        );
        let rows = slice.range().map(|global_idx| {
            let id = format!("vrow-{global_idx}");
            let id_cb = id.clone();
            MacTableRow::new(
                id,
                vec![MacTableCell::text(format!("Item {global_idx}"))],
            )
            .zebra_index(global_idx)
            .on_secondary_press(move |st: &mut State, _press, _tx| {
                st.right_clicked = Some(id_cb.clone());
            })
        });

        let table = MacTable::new()
            .key("vtable")
            .column(MacTableColumn::new("name", "Name").flex(1.0))
            .virtual_slice(slice)
            .rows(rows)
            .build(&theme);

        // Also test an outline view with odd row_index_offset and secondary press.
        let outline = MacOutlineView::new()
            .key("voutline")
            .row_index_offset(5)
            .virtual_spacers(140.0, 280.0)
            .root(
                MacOutlineNode::new("node-5", "Folder 5")
                    .on_secondary_press(|st: &mut State, _press, _tx| {
                        st.right_clicked = Some("node-5".into());
                    }),
            )
            .root(MacOutlineNode::new("node-6", "Folder 6").zebra_index(6))
            .build(&theme);

        col().w(360.0).child(table).child(outline)
    }

    // Start at odd offset 5: row 5 gets zebra bg (`vrow-5-bg`), row 6 has no zebra bg,
    // row 7 gets zebra bg (`vrow-7-bg`).
    let mut rt = Runtime::new(
        State {
            offset: 5,
            right_clicked: None,
        },
        view,
        (380.0, 900.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);

    let (top_sp, _) = rt
        .presented("mac-table-virtual-top-spacer")
        .expect("top virtual spacer");
    assert!((top_sp[3] - 5.0 * 28.0).abs() < 0.5);
    assert!(rt.presented("mac-table-virtual-bottom-spacer").is_some());
    assert!(rt.presented("vrow-5-bg").is_some(), "odd global row 5 must show zebra stripe");
    assert!(rt.presented("vrow-6-bg").is_none(), "even global row 6 must remain transparent");
    assert!(rt.presented("vrow-7-bg").is_some(), "odd global row 7 must show zebra stripe");

    // Outline view with row_index_offset=5: node-5 is odd (zebra), node-6 is even (transparent).
    assert!(rt.presented("mac-outline-virtual-top-spacer").is_some());
    assert!(rt.presented("mac-outline-virtual-bottom-spacer").is_some());
    assert!(rt.presented("node-5-bg").is_some(), "outline odd offset row 5 must show zebra");
    assert!(rt.presented("node-6-bg").is_none(), "outline even row 6 must remain transparent");

    // Scroll by +1 row to even offset 6: row 6 stays transparent, row 7 keeps its zebra stripe!
    rt.update(|s, _| s.offset = 6);
    rt.frame(1.0 / 60.0);
    assert!(rt.presented("vrow-6-bg").is_none(), "row 6 must stay transparent after scroll");
    assert!(rt.presented("vrow-7-bg").is_some(), "row 7 must keep zebra stripe after scroll");
    assert!(rt.presented("vrow-8-bg").is_none(), "row 8 must be transparent");
    assert!(rt.state.right_clicked.is_none());
}

#[test]
fn type_ahead_jump_supports_prefix_case_insensitivity_and_wrap_around() {
    let items = [
        "Alpha.txt",
        "Beta.rs",
        "apricot.png",
        "Cargo.toml",
        "Archive.zip",
        "下载文档.pdf",
    ];

    assert_eq!(type_ahead_jump(items, "", None), None);
    assert_eq!(type_ahead_jump(items, "z", None), None);
    assert_eq!(type_ahead_jump(items, "a", None), Some(0));
    assert_eq!(type_ahead_jump(items, "a", Some(0)), Some(2));
    assert_eq!(type_ahead_jump(items, "a", Some(2)), Some(4));
    // Wraps cleanly back to index 0 after the final matching item.
    assert_eq!(type_ahead_jump(items, "a", Some(4)), Some(0));
    // Multi-character prefix match (case-insensitive).
    assert_eq!(type_ahead_jump(items, "AP", Some(0)), Some(2));
    assert_eq!(type_ahead_jump(items, "car", None), Some(3));
    // Single-match wrap retains the unique matching item.
    assert_eq!(type_ahead_jump(items, "beta", Some(1)), Some(1));
    // Unicode prefix match.
    assert_eq!(type_ahead_jump(items, "下载", None), Some(5));
}

#[test]
fn outline_and_table_build_lazy_materialize_only_visible_window_and_skip_collapsed_subtrees() {
    use std::cell::Cell;
    use std::rc::Rc;

    // 50 root groups, each with 10 children = 550 total nodes.
    // Only groups 0 and 10 are expanded => 50 + 20 = 70 visible rows (480 collapsed children skipped!).
    let mut roots = Vec::with_capacity(50);
    for g in 0..50usize {
        let mut group = MacOutlineNodeMeta::new(format!("grp-{g}"), format!("Group {g}"))
            .expanded(g == 0 || g == 10)
            .selected(g == 10);
        for c in 0..10usize {
            group = group.child(MacOutlineNodeMeta::new(
                format!("grp-{g}-child-{c}"),
                format!("Child {g}.{c}"),
            ));
        }
        roots.push(group);
    }
    assert_eq!(count_visible_outline_meta(&roots), 70);

    let outline_calls = Rc::new(Cell::new(0usize));
    let table_calls = Rc::new(Cell::new(0usize));
    let outline_calls_view = Rc::clone(&outline_calls);
    let table_calls_view = Rc::clone(&table_calls);
    let roots_rc = Rc::new(roots);
    let table_items: Rc<Vec<usize>> = Rc::new((0..500usize).collect());

    #[derive(Clone)]
    struct LazyState {
        roots: Rc<Vec<MacOutlineNodeMeta<String>>>,
        items: Rc<Vec<usize>>,
        outline_calls: Rc<Cell<usize>>,
        table_calls: Rc<Cell<usize>>,
        selected_id: String,
    }

    fn view(s: &LazyState, _: &mut Cx<LazyState>) -> El {
        let theme = MacTheme::dark();
        s.outline_calls.set(0);
        s.table_calls.set(0);

        // Scroll to row 20 (20 * 28 = 560 DIP), viewport 140 DIP (~6 rows), overscan 1 => ~9 rows.
        let outline = MacOutlineView::new()
            .key("lazy-outline")
            .column(MacTableColumn::new("name", "Process").flex(1.0))
            .column(MacTableColumn::new("idx", "Row").width(64.0))
            .row_height(28.0)
            .on_navigate(|st: &mut LazyState, action, _| {
                if let OutlineKeyAction::Select(id) = action {
                    st.selected_id = id;
                }
            })
            .build_lazy_virtual(&s.roots, 20.0 * 28.0, 140.0, 1, &theme, |meta, row_idx| {
                s.outline_calls.set(s.outline_calls.get() + 1);
                MacOutlineNode::new(meta.id.clone(), meta.data.clone())
                    .selected(meta.selected)
                    .cells(vec![MacTableCell::tabular(row_idx.to_string())])
            });

        let table = MacTable::new()
            .key("lazy-table")
            .column(MacTableColumn::new("name", "Name").flex(1.0))
            .row_height(28.0)
            .build_lazy_virtual(&s.items, 100.0 * 28.0, 140.0, 1, &theme, |&item, row_idx| {
                s.table_calls.set(s.table_calls.get() + 1);
                assert_eq!(item, row_idx);
                MacTableRow::new(
                    format!("lazy-row-{item}"),
                    vec![MacTableCell::text(format!("Item {item}"))],
                )
            });

        col().w(360.0).child(outline).child(table)
    }

    let mut rt = Runtime::new(
        LazyState {
            roots: roots_rc,
            items: table_items,
            outline_calls: outline_calls_view,
            table_calls: table_calls_view,
            selected_id: "grp-10".to_owned(),
        },
        view,
        (380.0, 800.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);

    // Out of 550 outline nodes (70 visible), only the ~8-9 rows in slice 19..27 were built!
    let o_calls = outline_calls.get();
    assert!(
        (6..=12).contains(&o_calls),
        "expected lazy outline to materialize only visible slice (~8 rows), got {o_calls}"
    );
    // Group 10 is at visible index 20 (grp-0 + 10 children + grp-1..grp-9 = 20):
    assert!(rt.presented("grp-10").is_some());
    assert!(
        rt.presented("outline-chev-grp-10").is_some(),
        "lazy outline must render disclosure chevron from meta.has_children without building children"
    );
    assert!(rt.presented("grp-10-child-0").is_some());
    // Collapsed group 1's children and off-screen group 0 must NOT be present:
    assert!(rt.presented("grp-0").is_none());
    assert!(rt.presented("grp-1-child-0").is_none());
    assert!(rt.presented("outline-virtual-top-spacer").is_some());
    assert!(rt.presented("outline-virtual-bottom-spacer").is_some());

    // Out of 500 table items, only the ~8 rows around index 100 were materialized!
    let t_calls = table_calls.get();
    assert!(
        (6..=12).contains(&t_calls),
        "expected lazy table to materialize only visible slice (~8 rows), got {t_calls}"
    );
    assert!(rt.presented("lazy-row-100").is_some());
    assert!(rt.presented("lazy-row-0").is_none());
    assert!(rt.presented("lazy-row-499").is_none());
    assert!(rt.presented("table-virtual-top-spacer").is_some());
    assert!(rt.presented("table-virtual-bottom-spacer").is_some());
    // Global zebra parity preserved: 100 is even (no bg), 101 is odd (zebra bg).
    assert!(rt.presented("lazy-row-100-bg").is_none());
    assert!(rt.presented("lazy-row-101-bg").is_some());
}
