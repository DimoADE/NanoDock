use std::borrow::Cow;
use std::rc::Rc;

use rune::{
    Align, Anim, Color, El, GrowthSpec, KeyEvent, PointerEvent, PointerPress, Spring, Transition,
    Tx, col, el, row,
};

use crate::overlay_host::FocusManager;
use crate::theme::MacTheme;

use super::header::{
    MacTableCell, MacTableColumn, MacTableGroupTitle, ResizeBinder, SortBinder,
    build_header_with_binder, list_row_selection_colors, mac_table_blank_row, make_sort_binder,
    render_cell, resolve_list_focus, row_bg_capsule, row_hover_capsule, table_zebra_row_color,
};
use super::models::{
    LIST_ROW_HEIGHT_COMPACT_DIP, LIST_ROW_HEIGHT_STANDARD_DIP, LIST_ROW_SELECTION_RADIUS_DIP,
    ListRowDensity, SortDirection, TABLE_FIRST_COLUMN_INSET_DIP, TABLE_HEADER_BODY_GAP_DIP,
    TABLE_HEADER_FIXED_H_DIP, TABLE_STICKY_EDGE_H_DIP,
};
use super::virtual_viewport::{VirtualViewportSlice, compute_virtual_window};

type Apply = Box<dyn FnOnce(El) -> El>;

/// Data row for [`MacTable`].
pub struct MacTableRow {
    pub id: String,
    pub cells: Vec<MacTableCell>,
    pub thumbnail: Option<El>,
    pub selected: bool,
    pub disabled: bool,
    pub zebra_index: Option<usize>,
    actions: Vec<Apply>,
}

impl MacTableRow {
    pub fn new(id: impl Into<String>, cells: Vec<MacTableCell>) -> Self {
        Self {
            id: id.into(),
            cells,
            thumbnail: None,
            selected: false,
            disabled: false,
            zebra_index: None,
            actions: Vec::new(),
        }
    }

    /// Attaches a leading `18×18` thumbnail slot (typically from [`mac_table_thumbnail_slot`]).
    pub fn thumbnail(mut self, thumb: El) -> Self {
        self.thumbnail = Some(thumb);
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

    /// Overrides the logical row index used for alternating zebra striping (`index % 2 == 1`),
    /// keeping stripe polarity rock-solid while scrolling a virtualized viewport slice.
    pub fn zebra_index(mut self, index: usize) -> Self {
        self.zebra_index = Some(index);
        self
    }

    pub fn on_press<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.actions.push(Box::new(move |e: El| e.on_press(f)));
        self
    }

    pub fn on_press_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut Tx) + 'static) -> Self {
        self.actions.push(Box::new(move |e: El| e.on_press(f)));
        self
    }

    pub fn on_double_press<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.actions
            .push(Box::new(move |e: El| e.on_double_press(f)));
        self
    }

    /// Binds a secondary-button (right-click / context menu) handler receiving the window-space
    /// [`PointerPress`] anchor and transaction handle.
    pub fn on_secondary_press<S: 'static>(
        mut self,
        f: impl Fn(&mut S, PointerPress, &mut Tx) + 'static,
    ) -> Self {
        self.actions
            .push(Box::new(move |e: El| e.on_secondary_press(f)));
        self
    }

    /// Binds a secondary-button handler receiving both local and window-space [`PointerEvent`]
    /// coordinates.
    pub fn on_secondary_press_local<S: 'static>(
        mut self,
        f: impl Fn(&mut S, PointerEvent, &mut Tx) + 'static,
    ) -> Self {
        self.actions
            .push(Box::new(move |e: El| e.on_secondary_press_local(f)));
        self
    }
}

enum TableBodyEntry {
    Row(Box<MacTableRow>),
    GroupTitle(MacTableGroupTitle),
}

/// macOS 27.0.2 Multi-Column Data Table (`24 DIP` fixed header with `1px × 14 DIP` vertical
/// separators + bottom divider, `24/28 DIP` rows, `6 DIP` inset `6 DIP` squircle selection/zebra
/// capsules, and global [`FocusManager`] Responder Focus exclusivity).
pub struct MacTable {
    key: Option<String>,
    columns: Vec<MacTableColumn>,
    entries: Vec<TableBodyEntry>,
    sort: Option<(String, SortDirection)>,
    sort_binder: Option<SortBinder>,
    resize_binder: Option<Rc<ResizeBinder>>,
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
    virtual_window: Option<(VirtualViewportSlice, bool)>,
    row_index_offset: usize,
    virtual_top_spacer: f32,
    virtual_bottom_spacer: f32,
}

impl Default for MacTable {
    fn default() -> Self {
        Self::new()
    }
}

impl MacTable {
    pub fn new() -> Self {
        Self {
            key: None,
            columns: Vec::new(),
            entries: Vec::new(),
            sort: None,
            sort_binder: None,
            resize_binder: None,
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

    pub fn row(mut self, row: MacTableRow) -> Self {
        self.entries.push(TableBodyEntry::Row(Box::new(row)));
        self
    }

    pub fn rows(mut self, rows: impl IntoIterator<Item = MacTableRow>) -> Self {
        self.entries
            .extend(rows.into_iter().map(|r| TableBodyEntry::Row(Box::new(r))));
        self
    }

    /// Inserts a `45pt` [`MacTableGroupTitle`] section header in the table stream.
    pub fn group_title(mut self, title: impl Into<String>) -> Self {
        self.entries
            .push(TableBodyEntry::GroupTitle(MacTableGroupTitle::new(title)));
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

    /// Registers an interactive column-separator drag/double-click callback receiving
    /// `(col_idx, proposed_width_dip, auto_fit_double_click, tx)`.
    pub fn on_column_resize(
        mut self,
        f: impl Fn(usize, f32, bool, &mut Tx) + 'static,
    ) -> Self {
        self.resize_binder = Some(Rc::new(Box::new(f)));
        self
    }

    /// Binds keyboard navigation directly on the focused table container.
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

    /// Explicitly marks whether this table owns active Responder Focus (`#007AFF` blue vs neutral gray).
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused_override = Some(focused);
        self
    }

    /// Connects this table's key to the window-wide [`FocusManager`] for exclusive list focus.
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

    /// Enables the `80pt` sticky `Scroll Edge Effect - Hard` backdrop above/behind the column header.
    pub fn sticky_header_edge(mut self, enabled: bool) -> Self {
        self.sticky_header_edge = enabled;
        self
    }

    /// Overrides the sticky `Scroll Edge Effect - Hard` backdrop height (default `80.0pt`).
    pub fn sticky_header_height(mut self, height: f32) -> Self {
        self.sticky_header_height = height.max(TABLE_HEADER_FIXED_H_DIP);
        self
    }

    /// Overrides the first-column left inset (default `16.0 DIP`).
    pub fn first_column_inset(mut self, inset_dip: f32) -> Self {
        self.first_column_inset = inset_dip.max(8.0);
        self
    }

    /// Pads trailing empty space with blank zebra rows until at least `count` total rows are rendered.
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

    /// Enables virtualized viewport rendering for this table.
    ///
    /// Accepts either full rows (automatically slicing to `slice.start..slice.end`) or
    /// pre-sliced rows (`rows.len() <= slice.visible_len()` when `slice.start > 0`), inserting
    /// transparent top/bottom spacers and preserving global row parity for zebra striping.
    pub fn virtual_window(mut self, slice: VirtualViewportSlice) -> Self {
        self.virtual_window = Some((slice, false));
        self
    }

    /// Enables virtualized viewport rendering when the caller has already sliced rows to
    /// `slice.start..slice.end`, offsetting zebra-stripe parity by `slice.start`.
    pub fn virtual_window_pre_sliced(mut self, slice: VirtualViewportSlice) -> Self {
        self.virtual_window = Some((slice, true));
        self
    }

    /// Sets the global row index corresponding to the first materialized row in this table
    /// (ensuring alternating zebra parity remains continuous across virtualized slices).
    pub fn row_index_offset(mut self, offset: usize) -> Self {
        self.row_index_offset = offset;
        self
    }

    /// Inserts leading (`top`) and trailing (`bottom`) virtual spacer heights in DIPs so a
    /// surrounding scroll container preserves exact total content height and scrollbar metrics.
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
        let mut root = col().w_full().role("table").focusable(true).no_focus_ring();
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

        let fallback_col = MacTableColumn::new("col", "");
        let row_cfg = TableRowCfg {
            columns: &self.columns,
            fallback_col: &fallback_col,
            row_height: self.row_height,
            selection_radius: self.selection_radius,
            first_column_inset: self.first_column_inset,
            alternating_rows: self.alternating_rows,
            column_separators: self.column_separators,
            active_focused,
            hairline: theme.hairline_dip(),
        };
        let body_cfg = TableBodyCfg {
            virtual_window: self.virtual_window,
            row_index_offset: self.row_index_offset,
            virtual_top_spacer: self.virtual_top_spacer,
            virtual_bottom_spacer: self.virtual_bottom_spacer,
            min_visible_rows: self.min_visible_rows,
        };
        let body = build_table_body(self.entries, &body_cfg, &row_cfg, theme);
        root.child(body)
    }

    /// Lazily builds the table from a data slice, invoking `row_factory(item, global_row_idx)`
    /// **only** for rows within the configured [`Self::virtual_window`] (or all rows when no
    /// virtual window is set).
    pub fn build_lazy<T>(
        self,
        items: &[T],
        theme: &MacTheme,
        row_factory: impl FnMut(&T, usize) -> MacTableRow,
    ) -> El {
        self.build_lazy_inner(items, None, theme, row_factory)
    }

    /// Single-pass virtualized variant of [`Self::build_lazy`] that automatically computes
    /// [`compute_virtual_window`] from `items.len()` and `self.row_height` before invoking
    /// `row_factory` strictly for the visible slice.
    pub fn build_lazy_virtual<T>(
        self,
        items: &[T],
        scroll_y_dip: f32,
        viewport_height_dip: f32,
        overscan_rows: usize,
        theme: &MacTheme,
        row_factory: impl FnMut(&T, usize) -> MacTableRow,
    ) -> El {
        self.build_lazy_inner(
            items,
            Some((scroll_y_dip, viewport_height_dip, overscan_rows)),
            theme,
            row_factory,
        )
    }

    /// Builds the table using Rune's native [`El::virtual_rows`] engine inside an enclosing
    /// scroll viewport (such as [`crate::containers::MacScrollArea`]).
    ///
    /// Unlike manual spacer slicing, Rune remounts visible rows and a generous 2.5-viewport
    /// overscan buffer in the same frame as wheel deceleration, scrollbar dragging, or jumps,
    /// preventing blank gaps during rapid scrolling.
    pub fn build_native_virtual_rows<S: 'static>(
        self,
        count: usize,
        key_fn: impl for<'a> Fn(&'a S, usize) -> Cow<'a, str> + 'static,
        row_fn: impl Fn(&S, usize) -> MacTableRow + 'static,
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
            self.key.as_deref().unwrap_or("mac-table")
        );
        let mut root = col().w_full().role("table").focusable(true).no_focus_ring();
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

        let columns = self.columns;
        let fallback_col = MacTableColumn::new("col", "");
        let row_height = self.row_height;
        let selection_radius = self.selection_radius;
        let first_column_inset = self.first_column_inset;
        let alternating_rows = self.alternating_rows;
        let column_separators = self.column_separators;
        let hairline = theme.hairline_dip();
        let theme_owned = *theme;
        let stride = (row_height + 1.0).max(1.0);

        let body = col()
            .key(body_key)
            .w_full()
            .py(TABLE_HEADER_BODY_GAP_DIP)
            .gap(1.0)
            .growth(GrowthSpec::default())
            .virtual_rows(count, stride, key_fn, move |st: &S, idx| {
                let row_cfg = TableRowCfg {
                    columns: &columns,
                    fallback_col: &fallback_col,
                    row_height,
                    selection_radius,
                    first_column_inset,
                    alternating_rows,
                    column_separators,
                    active_focused,
                    hairline,
                };
                build_table_row(row_fn(st, idx), idx, &row_cfg, &theme_owned)
            })
            .virtual_overscan(2.5, 1.5);

        root.child(body)
    }

    fn build_lazy_inner<T>(
        self,
        items: &[T],
        auto_viewport: Option<(f32, f32, usize)>,
        theme: &MacTheme,
        row_factory: impl FnMut(&T, usize) -> MacTableRow,
    ) -> El {
        let active_focused = resolve_list_focus(
            self.window_active,
            self.focused_override,
            self.manager_focused_id.as_ref(),
            self.key.as_deref(),
        );
        let mut root = col().w_full().role("table").focusable(true).no_focus_ring();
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

        let virtual_window = if let Some((scroll_y, viewport_h, overscan)) = auto_viewport {
            Some((
                compute_virtual_window(
                    items.len(),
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

        let fallback_col = MacTableColumn::new("col", "");
        let row_cfg = TableRowCfg {
            columns: &self.columns,
            fallback_col: &fallback_col,
            row_height: self.row_height,
            selection_radius: self.selection_radius,
            first_column_inset: self.first_column_inset,
            alternating_rows: self.alternating_rows,
            column_separators: self.column_separators,
            active_focused,
            hairline: theme.hairline_dip(),
        };
        let body_cfg = TableBodyCfg {
            virtual_window,
            row_index_offset: self.row_index_offset,
            virtual_top_spacer: self.virtual_top_spacer,
            virtual_bottom_spacer: self.virtual_bottom_spacer,
            min_visible_rows: self.min_visible_rows,
        };
        let body = build_lazy_table_body(items, &body_cfg, &row_cfg, theme, row_factory);
        root.child(body)
    }
}

struct TableBodyCfg {
    virtual_window: Option<(VirtualViewportSlice, bool)>,
    row_index_offset: usize,
    virtual_top_spacer: f32,
    virtual_bottom_spacer: f32,
    min_visible_rows: usize,
}

fn build_virtual_window_table_body(
    entries: Vec<TableBodyEntry>,
    slice: VirtualViewportSlice,
    explicit_pre_sliced: bool,
    row_cfg: &TableRowCfg<'_>,
    theme: &MacTheme,
) -> El {
    let mut body = col().w_full().py(TABLE_HEADER_BODY_GAP_DIP).gap(1.0);
    if slice.top_spacer_dip.is_finite() && slice.top_spacer_dip > 0.0 {
        body = body.child(
            el().key("table-virtual-top-spacer")
                .w_full()
                .h(slice.top_spacer_dip)
                .a11y_hidden(),
        );
    }
    let row_count = entries
        .iter()
        .filter(|e| matches!(e, TableBodyEntry::Row(_)))
        .count();
    let is_pre_sliced =
        explicit_pre_sliced || (slice.start > 0 && row_count <= slice.visible_len());
    let mut local_row_idx = 0usize;
    for entry in entries {
        match entry {
            TableBodyEntry::GroupTitle(group) => {
                if is_pre_sliced || (local_row_idx >= slice.start && local_row_idx < slice.end) {
                    body = body.child(
                        group
                            .first_column_inset(row_cfg.first_column_inset)
                            .build(theme),
                    );
                }
            }
            TableBodyEntry::Row(item) => {
                let global_idx = if is_pre_sliced {
                    slice.start.saturating_add(local_row_idx)
                } else {
                    local_row_idx
                };
                if is_pre_sliced || (global_idx >= slice.start && global_idx < slice.end) {
                    body = body.child(build_table_row(*item, global_idx, row_cfg, theme));
                }
                local_row_idx += 1;
            }
        }
    }
    if slice.bottom_spacer_dip.is_finite() && slice.bottom_spacer_dip > 0.0 {
        body = body.child(
            el().key("table-virtual-bottom-spacer")
                .w_full()
                .h(slice.bottom_spacer_dip)
                .a11y_hidden(),
        );
    }
    body
}

fn build_table_body(
    entries: Vec<TableBodyEntry>,
    body_cfg: &TableBodyCfg,
    row_cfg: &TableRowCfg<'_>,
    theme: &MacTheme,
) -> El {
    if let Some((slice, explicit_pre_sliced)) = body_cfg.virtual_window {
        return build_virtual_window_table_body(
            entries,
            slice,
            explicit_pre_sliced,
            row_cfg,
            theme,
        );
    }

    let mut body = col().w_full().py(TABLE_HEADER_BODY_GAP_DIP).gap(1.0);
    if body_cfg.virtual_top_spacer > 0.0 {
        body = body.child(
            el().key("mac-table-virtual-top-spacer")
                .w_full()
                .h(body_cfg.virtual_top_spacer)
                .a11y_hidden(),
        );
    }
    let mut data_row_idx = body_cfg.row_index_offset;
    let mut rendered_rows = 0usize;
    for entry in entries {
        match entry {
            TableBodyEntry::GroupTitle(group) => {
                body = body.child(
                    group
                        .first_column_inset(row_cfg.first_column_inset)
                        .build(theme),
                );
            }
            TableBodyEntry::Row(item) => {
                body = body.child(build_table_row(*item, data_row_idx, row_cfg, theme));
                data_row_idx += 1;
                rendered_rows += 1;
            }
        }
    }
    while rendered_rows < body_cfg.min_visible_rows {
        body = body.child(mac_table_blank_row(
            data_row_idx,
            row_cfg.row_height,
            row_cfg.selection_radius,
            row_cfg.alternating_rows,
            theme,
        ));
        data_row_idx += 1;
        rendered_rows += 1;
    }
    if body_cfg.virtual_bottom_spacer > 0.0 {
        body = body.child(
            el().key("mac-table-virtual-bottom-spacer")
                .w_full()
                .h(body_cfg.virtual_bottom_spacer)
                .a11y_hidden(),
        );
    }
    body
}

fn build_lazy_table_body<T>(
    items: &[T],
    body_cfg: &TableBodyCfg,
    row_cfg: &TableRowCfg<'_>,
    theme: &MacTheme,
    mut row_factory: impl FnMut(&T, usize) -> MacTableRow,
) -> El {
    let mut body = col().w_full().py(TABLE_HEADER_BODY_GAP_DIP).gap(1.0);
    if let Some((slice, explicit_pre_sliced)) = body_cfg.virtual_window {
        if slice.top_spacer_dip.is_finite() && slice.top_spacer_dip > 0.0 {
            body = body.child(
                el().key("table-virtual-top-spacer")
                    .w_full()
                    .h(slice.top_spacer_dip)
                    .a11y_hidden(),
            );
        }
        let is_pre_sliced =
            explicit_pre_sliced || (slice.start > 0 && items.len() <= slice.visible_len());
        if is_pre_sliced {
            for (local_idx, item) in items.iter().enumerate() {
                let global_idx = slice.start.saturating_add(local_idx);
                let row = row_factory(item, global_idx);
                body = body.child(build_table_row(row, global_idx, row_cfg, theme));
            }
        } else {
            let start = slice.start.min(items.len());
            let end = slice.end.min(items.len()).max(start);
            for (offset, item) in items[start..end].iter().enumerate() {
                let global_idx = start + offset;
                let row = row_factory(item, global_idx);
                body = body.child(build_table_row(row, global_idx, row_cfg, theme));
            }
        }
        if slice.bottom_spacer_dip.is_finite() && slice.bottom_spacer_dip > 0.0 {
            body = body.child(
                el().key("table-virtual-bottom-spacer")
                    .w_full()
                    .h(slice.bottom_spacer_dip)
                    .a11y_hidden(),
            );
        }
        return body;
    }

    if body_cfg.virtual_top_spacer > 0.0 {
        body = body.child(
            el().key("mac-table-virtual-top-spacer")
                .w_full()
                .h(body_cfg.virtual_top_spacer)
                .a11y_hidden(),
        );
    }
    let mut data_row_idx = body_cfg.row_index_offset;
    let mut rendered_rows = 0usize;
    for item in items {
        let row = row_factory(item, data_row_idx);
        body = body.child(build_table_row(row, data_row_idx, row_cfg, theme));
        data_row_idx += 1;
        rendered_rows += 1;
    }
    while rendered_rows < body_cfg.min_visible_rows {
        body = body.child(mac_table_blank_row(
            data_row_idx,
            row_cfg.row_height,
            row_cfg.selection_radius,
            row_cfg.alternating_rows,
            theme,
        ));
        data_row_idx += 1;
        rendered_rows += 1;
    }
    if body_cfg.virtual_bottom_spacer > 0.0 {
        body = body.child(
            el().key("mac-table-virtual-bottom-spacer")
                .w_full()
                .h(body_cfg.virtual_bottom_spacer)
                .a11y_hidden(),
        );
    }
    body
}

struct TableRowCfg<'a> {
    columns: &'a [MacTableColumn],
    fallback_col: &'a MacTableColumn,
    row_height: f32,
    selection_radius: f32,
    first_column_inset: f32,
    alternating_rows: bool,
    column_separators: bool,
    active_focused: bool,
    hairline: f32,
}

fn build_table_row(
    item: MacTableRow,
    data_row_idx: usize,
    cfg: &TableRowCfg<'_>,
    theme: &MacTheme,
) -> El {
    let (sel_fill, primary_fg, secondary_fg) =
        list_row_selection_colors(item.selected, cfg.active_focused, item.disabled, theme);
    let zebra_idx = item.zebra_index.unwrap_or(data_row_idx);
    let row_bg = if item.selected {
        sel_fill
    } else if cfg.alternating_rows && zebra_idx % 2 == 1 {
        table_zebra_row_color(theme)
    } else {
        Color::TRANSPARENT
    };

    let col_count = cfg.columns.len();
    let mut cells_row = row().w_full().h(cfg.row_height).center_y();
    let mut thumb = item.thumbnail;
    let cell_count = item.cells.len();

    for (cidx, cell) in item.cells.into_iter().enumerate() {
        let col_def = if cidx < col_count {
            &cfg.columns[cidx]
        } else {
            cfg.fallback_col
        };
        let is_first = cidx == 0;
        let is_last = cidx + 1 == col_count.max(cell_count);
        let fg = if is_first { primary_fg } else { secondary_fg };
        let cell_thumb = if is_first { thumb.take() } else { None };
        let pl_dip = if is_first { cfg.first_column_inset } else { 10.0 };
        let pr_dip = if is_last && col_def.align == Align::End {
            16.0
        } else {
            8.0
        };

        cells_row = cells_row.child(render_cell(cell, col_def, fg, pl_dip, pr_dip, cell_thumb));
        if cfg.column_separators && cidx + 1 < col_count && cidx + 1 < cell_count {
            cells_row = cells_row.child(el().w(cfg.hairline).h(cfg.row_height).a11y_hidden());
        }
    }

    let row_id = item.id;
    let interactive = !item.disabled && !item.actions.is_empty();
    let mut r = el()
        .key(row_id.clone())
        .role("row")
        .w_full()
        .h(cfg.row_height);
    if row_bg.a > 0.0 {
        r = r.child(
            row_bg_capsule(row_bg, cfg.selection_radius)
                .key(format!("{row_id}-bg"))
                .transition(Transition::none()),
        );
    }
    if interactive && !item.selected {
        r = r
            .hover_group()
            .hover_motion(Anim::INSTANT, Anim::INSTANT)
            .child(
                row_hover_capsule(cfg.selection_radius, theme)
                    .key(format!("{row_id}-hover"))
                    .transition(Transition::none()),
            );
    }
    r = r.child(
        cells_row
            .key(format!("{row_id}-cells"))
            .transition(Transition::none())
            .motion(Spring::NONE),
    );

    if interactive {
        r = r.hit();
        for act in item.actions {
            r = act(r);
        }
    }
    r
}
