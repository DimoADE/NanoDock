use std::borrow::Cow;
use std::rc::Rc;

use rune::{El, Icon, Key, KeyEvent, PointerEvent, PointerPress, Spring, Tx, col, el};

use crate::overlay_host::FocusManager;
use crate::theme::MacTheme;

use super::header::{
    MacTableCell, MacTableColumn, MacTableGroupTitle, ResizeBinder, SortBinder,
    build_header_with_binder, mac_table_blank_row, make_sort_binder, resolve_list_focus,
};
use super::models::{
    LIST_ROW_HEIGHT_COMPACT_DIP, LIST_ROW_HEIGHT_STANDARD_DIP, LIST_ROW_SELECTION_RADIUS_DIP,
    ListRowDensity, OUTLINE_DISCLOSURE_SPRING, OUTLINE_INDENT_PER_LEVEL_DIP, OutlineKeyAction,
    OutlineNavRow, SortDirection, TABLE_FIRST_COLUMN_INSET_DIP, TABLE_HEADER_BODY_GAP_DIP,
    TABLE_HEADER_FIXED_H_DIP, TABLE_STICKY_EDGE_H_DIP, resolve_outline_arrow_key,
};
use super::virtual_viewport::{VirtualViewportSlice, compute_virtual_window};

#[path = "outline_rows.rs"]
mod rows;
use rows::{
    NativeOutlineBodySpec, OutlineRowCfg, build_lazy_outline_body,
    build_native_virtual_outline_body, build_outline_row, flatten_outline_entries,
    flatten_outline_meta,
};

type Apply = Box<dyn FnOnce(El) -> El>;

/// Tree node rendered inside [`MacOutlineView`].
pub struct MacOutlineNode {
    pub id: String,
    pub label: String,
    pub icon: Option<&'static Icon>,
    pub thumbnail: Option<El>,
    pub cells: Vec<MacTableCell>,
    pub expanded: bool,
    pub selected: bool,
    pub disabled: bool,
    pub zebra_index: Option<usize>,
    pub children: Vec<MacOutlineNode>,
    on_select: Vec<Apply>,
    on_secondary_press: Vec<Apply>,
    on_toggle_press: Vec<Apply>,
    on_toggle_double_press: Vec<Apply>,
}

impl MacOutlineNode {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            thumbnail: None,
            cells: Vec::new(),
            expanded: false,
            selected: false,
            disabled: false,
            zebra_index: None,
            children: Vec::new(),
            on_select: Vec::new(),
            on_secondary_press: Vec::new(),
            on_toggle_press: Vec::new(),
            on_toggle_double_press: Vec::new(),
        }
    }

    pub fn icon(mut self, icon: &'static Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Attaches a `18×18` thumbnail frame (`mac_table_thumbnail_slot`) ahead of the node label.
    pub fn thumbnail(mut self, thumb: El) -> Self {
        self.thumbnail = Some(thumb);
        self
    }

    pub fn cells(mut self, cells: Vec<MacTableCell>) -> Self {
        self.cells = cells;
        self
    }

    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Overrides the logical row index used for alternating zebra striping (`index % 2 == 1`).
    pub fn zebra_index(mut self, index: usize) -> Self {
        self.zebra_index = Some(index);
        self
    }

    pub fn child(mut self, node: MacOutlineNode) -> Self {
        self.children.push(node);
        self
    }

    pub fn children(mut self, nodes: impl IntoIterator<Item = MacOutlineNode>) -> Self {
        self.children.extend(nodes);
        self
    }

    pub fn on_select<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.on_select.push(Box::new(move |e: El| e.on_press(f)));
        self
    }

    pub fn on_select_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.on_select.push(Box::new(move |e: El| e.on_press(f)));
        self
    }

    /// Binds a secondary-button (right-click / context menu) handler receiving the window-space
    /// [`PointerPress`] anchor and transaction handle.
    pub fn on_secondary_press<S: 'static>(
        mut self,
        f: impl Fn(&mut S, PointerPress, &mut Tx) + 'static,
    ) -> Self {
        self.on_secondary_press
            .push(Box::new(move |e: El| e.on_secondary_press(f)));
        self
    }

    /// Binds a secondary-button handler receiving both local and window-space [`PointerEvent`]
    /// coordinates.
    pub fn on_secondary_press_local<S: 'static>(
        mut self,
        f: impl Fn(&mut S, PointerEvent, &mut Tx) + 'static,
    ) -> Self {
        self.on_secondary_press
            .push(Box::new(move |e: El| e.on_secondary_press_local(f)));
        self
    }
    /// Binds expand/collapse BOTH to single-clicking the left `18×24 DIP` chevron hit zone AND to
    /// double-clicking anywhere on the row.
    pub fn on_toggle<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        let shared = Rc::new(f);
        let f_press = Rc::clone(&shared);
        let f_dbl = Rc::clone(&shared);
        self.on_toggle_press
            .push(Box::new(move |e: El| e.on_press(move |s: &mut S| f_press(s))));
        self.on_toggle_double_press.push(Box::new(move |e: El| {
            e.on_double_press(move |s: &mut S| f_dbl(s))
        }));
        self
    }

    /// Transaction-aware variant of [`Self::on_toggle`], wiring both chevron single-click and
    /// whole-row double-click.
    pub fn on_toggle_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        let shared = Rc::new(f);
        let f_press = Rc::clone(&shared);
        let f_dbl = Rc::clone(&shared);
        self.on_toggle_press.push(Box::new(move |e: El| {
            e.on_press(move |s: &mut S, tx: &mut Tx| f_press(s, tx))
        }));
        self.on_toggle_double_press.push(Box::new(move |e: El| {
            e.on_double_press(move |s: &mut S, tx: &mut Tx| f_dbl(s, tx))
        }));
        self
    }
}

/// Lightweight tree metadata node for lazy [`MacOutlineView`] rendering without eagerly
/// constructing UI elements (`El`), cells, thumbnails, or callbacks for collapsed or off-screen rows.
#[derive(Clone, Debug)]
pub struct MacOutlineNodeMeta<T = ()> {
    pub id: String,
    pub expanded: bool,
    pub selected: bool,
    pub disabled: bool,
    pub has_children: bool,
    pub data: T,
    pub children: Vec<MacOutlineNodeMeta<T>>,
}

impl<T> MacOutlineNodeMeta<T> {
    pub fn new(id: impl Into<String>, data: T) -> Self {
        Self {
            id: id.into(),
            expanded: false,
            selected: false,
            disabled: false,
            has_children: false,
            data,
            children: Vec::new(),
        }
    }

    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Explicitly marks whether this node has children (useful when collapsed subtrees omit
    /// populating `children` altogether).
    pub fn has_children(mut self, has_children: bool) -> Self {
        self.has_children = has_children;
        self
    }

    pub fn child(mut self, node: MacOutlineNodeMeta<T>) -> Self {
        self.has_children = true;
        self.children.push(node);
        self
    }

    pub fn children(mut self, nodes: impl IntoIterator<Item = MacOutlineNodeMeta<T>>) -> Self {
        self.children.extend(nodes);
        if !self.children.is_empty() {
            self.has_children = true;
        }
        self
    }

    /// Returns `true` when this node either has materialized `children` or `has_children == true`.
    #[inline]
    pub fn effective_has_children(&self) -> bool {
        self.has_children || !self.children.is_empty()
    }
}

/// Counts the number of visible flattened rows across `roots`, skipping collapsed subtrees
/// without allocating UI nodes.
pub fn count_visible_outline_meta<T>(roots: &[MacOutlineNodeMeta<T>]) -> usize {
    let mut total = 0usize;
    for node in roots {
        total += 1;
        if node.expanded && !node.children.is_empty() {
            total += count_visible_outline_meta(&node.children);
        }
    }
    total
}

struct FlatOutlineMeta<'a, T> {
    meta: &'a MacOutlineNodeMeta<T>,
    depth: usize,
    row_idx: usize,
    has_children: bool,
}

enum OutlineEntry {
    Node(Box<MacOutlineNode>),
    GroupTitle(MacTableGroupTitle),
}

enum FlatOutlineItem {
    Row {
        node: Box<MacOutlineNode>,
        depth: usize,
        row_idx: usize,
        has_children: bool,
    },
    GroupTitle(MacTableGroupTitle),
}

type OutlineNavBinder = Box<dyn Fn(Vec<OutlineNavRow>, Option<String>, El) -> El>;

/// macOS 27.0.2 Hierarchical Outline View (`24 DIP` column header + `1px × 14 DIP` vertical
/// separators, `18×24 DIP` independent chevron hit zone with centered `12×12 DIP` vector
/// `ChevronRight` rotating `0° -> 90°` over `150 ms`, strict `16 DIP/level` indentation,
/// `6 DIP`-inset `6 DIP`-squircle selection pills, global [`FocusManager`] exclusivity, and full
/// `↑/↓/←/→` keyboard navigation).
pub struct MacOutlineView {
    key: Option<String>,
    columns: Vec<MacTableColumn>,
    entries: Vec<OutlineEntry>,
    sort: Option<(String, SortDirection)>,
    sort_binder: Option<SortBinder>,
    resize_binder: Option<Rc<ResizeBinder>>,
    nav_binder: Option<OutlineNavBinder>,
    key_binder: Option<Apply>,
    alternating_rows: bool,
    column_separators: bool,
    window_active: bool,
    focused_override: Option<bool>,
    manager_focused_id: Option<Option<String>>,
    sticky_header_edge: bool,
    sticky_header_height: f32,
    first_column_inset: f32,
    min_visible_rows: usize,
    row_height: f32,
    header_height: f32,
    selection_radius: f32,
    indent_per_level: f32,
    virtual_window: Option<(VirtualViewportSlice, bool)>,
    row_index_offset: usize,
    virtual_top_spacer: f32,
    virtual_bottom_spacer: f32,
}

impl Default for MacOutlineView {
    fn default() -> Self {
        Self::new()
    }
}

impl MacOutlineView {
    pub fn new() -> Self {
        Self {
            key: None,
            columns: Vec::new(),
            entries: Vec::new(),
            sort: None,
            sort_binder: None,
            resize_binder: None,
            nav_binder: None,
            key_binder: None,
            alternating_rows: true,
            column_separators: true,
            window_active: true,
            focused_override: None,
            manager_focused_id: None,
            sticky_header_edge: false,
            sticky_header_height: TABLE_STICKY_EDGE_H_DIP,
            first_column_inset: TABLE_FIRST_COLUMN_INSET_DIP,
            min_visible_rows: 0,
            row_height: LIST_ROW_HEIGHT_STANDARD_DIP,
            header_height: TABLE_HEADER_FIXED_H_DIP,
            selection_radius: LIST_ROW_SELECTION_RADIUS_DIP,
            indent_per_level: OUTLINE_INDENT_PER_LEVEL_DIP,
            virtual_window: None,
            row_index_offset: 0,
            virtual_top_spacer: 0.0,
            virtual_bottom_spacer: 0.0,
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn column(mut self, col_def: MacTableColumn) -> Self {
        self.columns.push(col_def);
        self
    }

    pub fn columns(mut self, cols: impl IntoIterator<Item = MacTableColumn>) -> Self {
        self.columns.extend(cols);
        self
    }

    pub fn root(mut self, node: MacOutlineNode) -> Self {
        self.entries.push(OutlineEntry::Node(Box::new(node)));
        self
    }

    pub fn roots(mut self, nodes: impl IntoIterator<Item = MacOutlineNode>) -> Self {
        self.entries
            .extend(nodes.into_iter().map(|n| OutlineEntry::Node(Box::new(n))));
        self
    }

    /// Inserts a `45pt` [`MacTableGroupTitle`] group header into the outline view.
    pub fn group_title(mut self, title: impl Into<String>) -> Self {
        self.entries
            .push(OutlineEntry::GroupTitle(MacTableGroupTitle::new(title)));
        self
    }

    pub fn sort(mut self, column_id: impl Into<String>, direction: SortDirection) -> Self {
        self.sort = Some((column_id.into(), direction));
        self
    }

    pub fn on_sort<S: 'static>(
        mut self,
        f: impl Fn(&mut S, &str, SortDirection, &mut Tx) + 'static,
    ) -> Self {
        self.sort_binder = Some(make_sort_binder(f));
        self
    }

    pub fn on_column_resize(
        mut self,
        f: impl Fn(usize, f32, bool, &mut Tx) + 'static,
    ) -> Self {
        self.resize_binder = Some(Rc::new(Box::new(f)));
        self
    }

    /// Wires full macOS `↑ / ↓ / ← / →` outline keyboard navigation (`Select` across visible rows,
    /// `SetExpanded` / parent-child jumps on `← / →`).
    pub fn on_navigate<S: 'static>(
        mut self,
        f: impl Fn(&mut S, OutlineKeyAction, &mut Tx) + 'static,
    ) -> Self {
        let cb = Rc::new(f);
        self.nav_binder = Some(Box::new(
            move |visible_rows: Vec<OutlineNavRow>, selected_id: Option<String>, el_in: El| {
                let cb = Rc::clone(&cb);
                el_in.on_key(move |s: &mut S, ev: &KeyEvent, tx: &mut Tx| {
                    let is_arrow = matches!(ev.key, Key::Up | Key::Down | Key::Left | Key::Right);
                    if !is_arrow {
                        return false;
                    }
                    if let Some(action) =
                        resolve_outline_arrow_key(&visible_rows, selected_id.as_deref(), &ev.key)
                    {
                        cb(s, action, tx);
                    }
                    true
                })
            },
        ));
        self
    }

    /// Registers a raw keyboard handler on the focused outline view.
    pub fn on_key<S: 'static>(
        mut self,
        f: impl Fn(&mut S, &KeyEvent, &mut Tx) -> bool + 'static,
    ) -> Self {
        self.key_binder = Some(Box::new(move |e: El| e.on_key(f)));
        self
    }

    pub fn alternating_rows(mut self, alternating: bool) -> Self {
        self.alternating_rows = alternating;
        self
    }

    pub fn column_separators(mut self, show: bool) -> Self {
        self.column_separators = show;
        self
    }

    pub fn window_active(mut self, active: bool) -> Self {
        self.window_active = active;
        self
    }

    /// Explicitly marks whether this outline view owns active Responder Focus (`#007AFF` vs gray).
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused_override = Some(focused);
        self
    }

    /// Connects this outline view's key to the window-wide [`FocusManager`] for exclusive list focus.
    pub fn focus_manager(mut self, focus: &FocusManager) -> Self {
        self.manager_focused_id = Some(focus.focused().map(|id| id.as_str().to_owned()));
        self
    }

    /// Selects standardized compact (`24 DIP`) or standard (`28 DIP`) data row height.
    pub fn row_density(mut self, density: ListRowDensity) -> Self {
        self.row_height = density.row_height_dip();
        self
    }

    /// Convenience setter toggling compact (`24 DIP`) vs standard (`28 DIP`) rows.
    pub fn compact(mut self, compact: bool) -> Self {
        self.row_height = if compact {
            LIST_ROW_HEIGHT_COMPACT_DIP
        } else {
            LIST_ROW_HEIGHT_STANDARD_DIP
        };
        self
    }

    pub fn sticky_header_edge(mut self, enabled: bool) -> Self {
        self.sticky_header_edge = enabled;
        self
    }

    pub fn sticky_header_height(mut self, height: f32) -> Self {
        self.sticky_header_height = height.max(TABLE_HEADER_FIXED_H_DIP);
        self
    }

    pub fn first_column_inset(mut self, inset_dip: f32) -> Self {
        self.first_column_inset = inset_dip.max(8.0);
        self
    }

    pub fn min_visible_rows(mut self, count: usize) -> Self {
        self.min_visible_rows = count;
        self
    }

    pub fn row_height(mut self, height: f32) -> Self {
        self.row_height = height.max(16.0);
        self
    }

    pub fn header_height(mut self, height: f32) -> Self {
        self.header_height = height.max(16.0);
        self
    }

    pub fn selection_radius(mut self, radius: f32) -> Self {
        self.selection_radius = radius.max(0.0);
        self
    }

    pub fn indent_per_level(mut self, indent: f32) -> Self {
        self.indent_per_level = indent.max(8.0);
        self
    }

    /// Enables virtualized viewport rendering for flattened visible outline rows.
    ///
    /// Automatically slices full flattened rows to `slice.start..slice.end` or offsets
    /// pre-sliced rows when `row_count <= slice.visible_len()` and `slice.start > 0`.
    pub fn virtual_window(mut self, slice: VirtualViewportSlice) -> Self {
        self.virtual_window = Some((slice, false));
        self
    }

    /// Enables virtualized viewport rendering when the caller has already sliced visible nodes
    /// to `slice.start..slice.end`, preserving global zebra-stripe parity.
    pub fn virtual_window_pre_sliced(mut self, slice: VirtualViewportSlice) -> Self {
        self.virtual_window = Some((slice, true));
        self
    }

    /// Sets the global row index corresponding to the first materialized outline row.
    pub fn row_index_offset(mut self, offset: usize) -> Self {
        self.row_index_offset = offset;
        self
    }

    /// Inserts leading (`top`) and trailing (`bottom`) virtual spacer heights in DIPs.
    pub fn virtual_spacers(mut self, top: f32, bottom: f32) -> Self {
        self.virtual_top_spacer = if top.is_finite() { top.max(0.0) } else { 0.0 };
        self.virtual_bottom_spacer = if bottom.is_finite() {
            bottom.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// Applies both [`Self::row_index_offset`] and [`Self::virtual_spacers`] from a computed
    /// [`VirtualViewportSlice`].
    pub fn virtual_slice(self, slice: VirtualViewportSlice) -> Self {
        self.row_index_offset(slice.start_index)
            .virtual_spacers(slice.top_spacer_height, slice.bottom_spacer_height)
    }

    pub fn build(self, theme: &MacTheme) -> El {
        let active_focused = resolve_list_focus(
            self.window_active,
            self.focused_override,
            self.manager_focused_id.as_ref(),
            self.key.as_deref(),
        );
        let mut root = col().w_full().role("tree").focusable(true).no_focus_ring();
        if let Some(k) = self.key {
            root = root.key(k);
        }

        if !self.columns.is_empty() {
            let sort_ref = self.sort.as_ref().map(|(id, dir)| (id.as_str(), *dir));
            root = root.child(build_header_with_binder(
                &self.columns,
                self.header_height,
                self.first_column_inset,
                sort_ref,
                self.column_separators,
                self.sticky_header_edge,
                self.sticky_header_height,
                self.sort_binder.as_ref(),
                self.resize_binder.as_ref(),
                theme,
            ));
        }

        let initial_offset = if self.virtual_window.is_some() {
            0
        } else {
            self.row_index_offset
        };
        let need_nav = self.nav_binder.is_some();
        let (flat_items, nav_rows, selected_id, row_counter) =
            flatten_outline_entries(self.entries, initial_offset, need_nav);

        if let Some(nav_binder) = self.nav_binder {
            root = nav_binder(nav_rows, selected_id, root);
        } else if let Some(kb) = self.key_binder {
            root = kb(root);
        }

        let chev_spring = if theme.reduce_motion {
            Spring::NONE
        } else {
            OUTLINE_DISCLOSURE_SPRING
        };
        let row_cfg = OutlineRowCfg {
            columns: &self.columns,
            row_height: self.row_height,
            selection_radius: self.selection_radius,
            indent_per_level: self.indent_per_level,
            alternating_rows: self.alternating_rows,
            column_separators: self.column_separators,
            active_focused,
            hairline: theme.hairline_dip(),
            chev_spring,
        };
        let body_cfg = OutlineBodyCfg {
            virtual_window: self.virtual_window,
            virtual_top_spacer: self.virtual_top_spacer,
            virtual_bottom_spacer: self.virtual_bottom_spacer,
            first_column_inset: self.first_column_inset,
            min_visible_rows: self.min_visible_rows,
        };
        let body = build_outline_body(flat_items, row_counter, &body_cfg, &row_cfg, theme);
        root.child(body)
    }

    /// Lazily builds the outline view from lightweight [`MacOutlineNodeMeta`] trees, skipping
    /// collapsed subtrees and invoking `row_factory(meta, global_row_idx)` **only** for visible
    /// rows inside the configured [`Self::virtual_window`] (or all visible rows if unvirtualized).
    ///
    /// The disclosure chevron automatically uses `meta.effective_has_children()` and
    /// `meta.expanded`, so `row_factory` only needs to construct the single visible row without
    /// populating `.children(...)`.
    pub fn build_lazy<T>(
        self,
        roots: &[MacOutlineNodeMeta<T>],
        theme: &MacTheme,
        row_factory: impl FnMut(&MacOutlineNodeMeta<T>, usize) -> MacOutlineNode,
    ) -> El {
        self.build_lazy_inner(roots, None, theme, row_factory)
    }

    /// Single-pass virtualized variant of [`Self::build_lazy`] that flattens visible metadata
    /// once, automatically computes [`compute_virtual_window`] from `self.row_height`, and
    /// materializes rows strictly inside the visible viewport window.
    pub fn build_lazy_virtual<T>(
        self,
        roots: &[MacOutlineNodeMeta<T>],
        scroll_y_dip: f32,
        viewport_height_dip: f32,
        overscan_rows: usize,
        theme: &MacTheme,
        row_factory: impl FnMut(&MacOutlineNodeMeta<T>, usize) -> MacOutlineNode,
    ) -> El {
        self.build_lazy_inner(
            roots,
            Some((scroll_y_dip, viewport_height_dip, overscan_rows)),
            theme,
            row_factory,
        )
    }

    /// Builds the outline view using Rune's native [`El::virtual_rows`] engine inside an
    /// enclosing scroll viewport (such as [`crate::containers::MacScrollArea`]).
    ///
    /// `row_fn(state, flat_index)` returns `(node, depth, has_children)` for each visible
    /// flattened row index in `0..count`.
    pub fn build_native_virtual_rows<S: 'static>(
        self,
        count: usize,
        key_fn: impl for<'a> Fn(&'a S, usize) -> Cow<'a, str> + 'static,
        row_fn: impl Fn(&S, usize) -> (MacOutlineNode, usize, bool) + 'static,
        theme: &MacTheme,
    ) -> El {
        let active_focused = resolve_list_focus(
            self.window_active,
            self.focused_override,
            self.manager_focused_id.as_ref(),
            self.key.as_deref(),
        );
        let body_key = format!(
            "{}-vbody",
            self.key.as_deref().unwrap_or("mac-outline")
        );
        let mut root = col().w_full().role("tree").focusable(true).no_focus_ring();
        if let Some(k) = self.key {
            root = root.key(k);
        }
        if let Some(kb) = self.key_binder {
            root = kb(root);
        }

        if !self.columns.is_empty() {
            let sort_ref = self.sort.as_ref().map(|(id, dir)| (id.as_str(), *dir));
            root = root.child(build_header_with_binder(
                &self.columns,
                self.header_height,
                self.first_column_inset,
                sort_ref,
                self.column_separators,
                self.sticky_header_edge,
                self.sticky_header_height,
                self.sort_binder.as_ref(),
                self.resize_binder.as_ref(),
                theme,
            ));
        }

        let body = build_native_virtual_outline_body(
            NativeOutlineBodySpec {
                body_key,
                columns: self.columns,
                row_height: self.row_height,
                selection_radius: self.selection_radius,
                indent_per_level: self.indent_per_level,
                alternating_rows: self.alternating_rows,
                column_separators: self.column_separators,
                active_focused,
                chev_spring: if theme.reduce_motion {
                    Spring::NONE
                } else {
                    OUTLINE_DISCLOSURE_SPRING
                },
            },
            count,
            key_fn,
            row_fn,
            *theme,
        );

        root.child(body)
    }

    fn build_lazy_inner<T>(
        self,
        roots: &[MacOutlineNodeMeta<T>],
        auto_viewport: Option<(f32, f32, usize)>,
        theme: &MacTheme,
        row_factory: impl FnMut(&MacOutlineNodeMeta<T>, usize) -> MacOutlineNode,
    ) -> El {
        let active_focused = resolve_list_focus(
            self.window_active,
            self.focused_override,
            self.manager_focused_id.as_ref(),
            self.key.as_deref(),
        );
        let mut root = col().w_full().role("tree").focusable(true).no_focus_ring();
        if let Some(k) = self.key {
            root = root.key(k);
        }

        if !self.columns.is_empty() {
            let sort_ref = self.sort.as_ref().map(|(id, dir)| (id.as_str(), *dir));
            root = root.child(build_header_with_binder(
                &self.columns,
                self.header_height,
                self.first_column_inset,
                sort_ref,
                self.column_separators,
                self.sticky_header_edge,
                self.sticky_header_height,
                self.sort_binder.as_ref(),
                self.resize_binder.as_ref(),
                theme,
            ));
        }

        let initial_offset = if auto_viewport.is_some() || self.virtual_window.is_some() {
            0
        } else {
            self.row_index_offset
        };
        let need_nav = self.nav_binder.is_some();
        let (flat_meta, nav_rows, selected_id, row_counter) =
            flatten_outline_meta(roots, initial_offset, need_nav);

        if let Some(nav_binder) = self.nav_binder {
            root = nav_binder(nav_rows, selected_id, root);
        } else if let Some(kb) = self.key_binder {
            root = kb(root);
        }

        let virtual_window = if let Some((scroll_y, viewport_h, overscan)) = auto_viewport {
            Some((
                compute_virtual_window(
                    flat_meta.len(),
                    self.row_height,
                    scroll_y,
                    viewport_h,
                    overscan,
                ),
                false,
            ))
        } else {
            self.virtual_window
        };

        let chev_spring = if theme.reduce_motion {
            Spring::NONE
        } else {
            OUTLINE_DISCLOSURE_SPRING
        };
        let row_cfg = OutlineRowCfg {
            columns: &self.columns,
            row_height: self.row_height,
            selection_radius: self.selection_radius,
            indent_per_level: self.indent_per_level,
            alternating_rows: self.alternating_rows,
            column_separators: self.column_separators,
            active_focused,
            hairline: theme.hairline_dip(),
            chev_spring,
        };
        let body_cfg = OutlineBodyCfg {
            virtual_window,
            virtual_top_spacer: self.virtual_top_spacer,
            virtual_bottom_spacer: self.virtual_bottom_spacer,
            first_column_inset: self.first_column_inset,
            min_visible_rows: self.min_visible_rows,
        };
        let body = build_lazy_outline_body(
            &flat_meta,
            row_counter,
            &body_cfg,
            &row_cfg,
            theme,
            row_factory,
        );
        root.child(body)
    }
}

struct OutlineBodyCfg {
    virtual_window: Option<(VirtualViewportSlice, bool)>,
    virtual_top_spacer: f32,
    virtual_bottom_spacer: f32,
    first_column_inset: f32,
    min_visible_rows: usize,
}

fn build_virtual_window_outline_body(
    flat_items: Vec<FlatOutlineItem>,
    row_counter: usize,
    window: (VirtualViewportSlice, bool),
    first_column_inset: f32,
    row_cfg: &OutlineRowCfg<'_>,
    theme: &MacTheme,
) -> El {
    let (slice, explicit_pre_sliced) = window;
    let mut body = col().w_full().py(TABLE_HEADER_BODY_GAP_DIP).gap(1.0);
    if slice.top_spacer_dip.is_finite() && slice.top_spacer_dip > 0.0 {
        body = body.child(
            el().key("outline-virtual-top-spacer")
                .w_full()
                .h(slice.top_spacer_dip)
                .a11y_hidden(),
        );
    }
    let is_pre_sliced =
        explicit_pre_sliced || (slice.start > 0 && row_counter <= slice.visible_len());
    let mut last_row_idx = 0usize;
    for item in flat_items {
        match item {
            FlatOutlineItem::GroupTitle(gt) => {
                if is_pre_sliced || (last_row_idx >= slice.start && last_row_idx < slice.end) {
                    body = body.child(gt.first_column_inset(first_column_inset).build(theme));
                }
            }
            FlatOutlineItem::Row {
                node,
                depth,
                row_idx,
                has_children,
            } => {
                last_row_idx = row_idx;
                let global_idx = if is_pre_sliced {
                    slice.start.saturating_add(row_idx)
                } else {
                    row_idx
                };
                if is_pre_sliced || (global_idx >= slice.start && global_idx < slice.end) {
                    body = body.child(build_outline_row(
                        *node,
                        depth,
                        global_idx,
                        has_children,
                        row_cfg,
                        theme,
                    ));
                }
            }
        }
    }
    if slice.bottom_spacer_dip.is_finite() && slice.bottom_spacer_dip > 0.0 {
        body = body.child(
            el().key("outline-virtual-bottom-spacer")
                .w_full()
                .h(slice.bottom_spacer_dip)
                .a11y_hidden(),
        );
    }
    body
}

fn build_outline_body(
    flat_items: Vec<FlatOutlineItem>,
    mut row_counter: usize,
    body_cfg: &OutlineBodyCfg,
    row_cfg: &OutlineRowCfg<'_>,
    theme: &MacTheme,
) -> El {
    if let Some(window) = body_cfg.virtual_window {
        return build_virtual_window_outline_body(
            flat_items,
            row_counter,
            window,
            body_cfg.first_column_inset,
            row_cfg,
            theme,
        );
    }

    let mut body = col().w_full().py(TABLE_HEADER_BODY_GAP_DIP).gap(1.0);
    if body_cfg.virtual_top_spacer > 0.0 {
        body = body.child(
            el().key("mac-outline-virtual-top-spacer")
                .w_full()
                .h(body_cfg.virtual_top_spacer)
                .a11y_hidden(),
        );
    }
    let mut rendered_rows = 0usize;
    for item in flat_items {
        match item {
            FlatOutlineItem::GroupTitle(gt) => {
                body = body.child(
                    gt.first_column_inset(body_cfg.first_column_inset)
                        .build(theme),
                );
            }
            FlatOutlineItem::Row {
                node,
                depth,
                row_idx,
                has_children,
            } => {
                body = body.child(build_outline_row(
                    *node,
                    depth,
                    row_idx,
                    has_children,
                    row_cfg,
                    theme,
                ));
                rendered_rows += 1;
            }
        }
    }
    while rendered_rows < body_cfg.min_visible_rows {
        body = body.child(mac_table_blank_row(
            row_counter,
            row_cfg.row_height,
            row_cfg.selection_radius,
            row_cfg.alternating_rows,
            theme,
        ));
        row_counter += 1;
        rendered_rows += 1;
    }
    if body_cfg.virtual_bottom_spacer > 0.0 {
        body = body.child(
            el().key("mac-outline-virtual-bottom-spacer")
                .w_full()
                .h(body_cfg.virtual_bottom_spacer)
                .a11y_hidden(),
        );
    }
    body
}
