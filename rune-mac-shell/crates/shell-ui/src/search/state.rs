//! Reactive UI state, keyboard navigation, formatting utilities, and UTF-8-safe multi-span
//! highlight segmentation for NanoSearch.

use rune::TextEdit;

use crate::i18n::UiLocale;

use super::model::{
    NanoSearchCallbacks, NanoSearchCategory, NanoSearchRowItem, NanoSearchSortColumn,
    NanoSearchSpan, NanoSearchTier, SearchContextMenuTarget,
};

/// Default column widths `[Name, Path, Size, Modified]` in DIPs (`Name` and `Path` flex-grow
/// proportionally while `Size` and `Modified` use crisp fixed widths).
pub const DEFAULT_COLUMN_WIDTHS_DIP: [f32; 4] = [300.0, 320.0, 92.0, 140.0];

/// Complete pure-UI state for a NanoSearch standalone window.
#[derive(Clone)]
pub struct NanoSearchState {
    pub query: String,
    pub query_edit: TextEdit,
    pub category: NanoSearchCategory,
    /// Optional per-category match count badges aligned with [`NanoSearchCategory::ALL`].
    pub category_counts: [Option<usize>; 8],
    pub match_case: bool,
    pub match_path: bool,
    pub use_regex: bool,
    pub sort_by: NanoSearchSortColumn,
    pub sort_asc: bool,
    /// True once the user explicitly clicks a column header to override automatic sort selection.
    pub user_sort_override: bool,
    pub rows: Vec<NanoSearchRowItem>,
    /// Incremented whenever a fresh query replaces `rows` (unchanged when appending lazy pages).
    pub rows_version: u64,
    /// True while a lazy-loaded next page is in flight.
    pub loading_more: bool,
    pub selected_index: Option<usize>,
    pub scroll_offset: f32,
    pub total_matched: usize,
    pub elapsed_ms: f32,
    pub tier: NanoSearchTier,
    pub volume_count: usize,
    pub total_indexed: usize,
    pub memory_mb: f32,
    pub is_scanning: bool,
    pub inspector_open: bool,
    pub syntax_popover_open: bool,
    pub quicklook_open: bool,
    pub quicklook_preview_text: Option<String>,
    pub compact_rows: bool,
    pub column_widths: [f32; 4],
    pub context_menu_open: bool,
    pub context_menu_pos: [f32; 2],
    pub context_menu_target: Option<SearchContextMenuTarget>,
    pub dark: bool,
    pub reduce_transparency: bool,
    pub locale: UiLocale,
    pub dpi_scale: f32,
    pub active: bool,
    pub callbacks: NanoSearchCallbacks,
}

impl Default for NanoSearchState {
    fn default() -> Self {
        Self {
            query: String::new(),
            query_edit: TextEdit::new(""),
            category: NanoSearchCategory::All,
            category_counts: [None; 8],
            match_case: false,
            match_path: false,
            use_regex: false,
            sort_by: NanoSearchSortColumn::Modified,
            sort_asc: false,
            user_sort_override: false,
            rows: Vec::new(),
            rows_version: 0,
            loading_more: false,
            selected_index: None,
            scroll_offset: 0.0,
            total_matched: 0,
            elapsed_ms: 0.0,
            tier: NanoSearchTier::NtfsService,
            volume_count: 0,
            total_indexed: 0,
            memory_mb: 0.0,
            is_scanning: false,
            inspector_open: false,
            syntax_popover_open: false,
            quicklook_open: false,
            quicklook_preview_text: None,
            compact_rows: true,
            column_widths: DEFAULT_COLUMN_WIDTHS_DIP,
            context_menu_open: false,
            context_menu_pos: [0.0, 0.0],
            context_menu_target: None,
            dark: false,
            reduce_transparency: false,
            locale: UiLocale::ZhCn,
            dpi_scale: 1.0,
            active: true,
            callbacks: NanoSearchCallbacks::default(),
        }
    }
}

impl NanoSearchState {
    /// Replaces both `query` and `query_edit` text cleanly.
    pub fn set_query(&mut self, value: impl Into<String>) {
        let next = value.into();
        self.query = next.clone();
        self.query_edit.replace_text(next);
        self.sync_default_sort_for_query();
    }

    /// Clears the current search query and resets selection to the top.
    pub fn clear_query(&mut self) {
        self.query.clear();
        self.query_edit.clear();
        self.sync_default_sort_for_query();
        self.selected_index = if self.rows.is_empty() { None } else { Some(0) };
    }

    /// Synchronizes default sort column when the user has not manually overridden sorting:
    /// empty query sorts by modified time descending; active search sorts by relevance descending.
    pub fn sync_default_sort_for_query(&mut self) {
        if self.user_sort_override {
            return;
        }
        if self.query.trim().is_empty() {
            self.sort_by = NanoSearchSortColumn::Modified;
            self.sort_asc = false;
        } else {
            self.sort_by = NanoSearchSortColumn::Relevance;
            self.sort_asc = false;
        }
    }

    /// Appends a syntax recipe snippet into the query string separated by a space when non-empty.
    pub fn insert_syntax_snippet(&mut self, snippet: &str) {
        let trimmed = self.query.trim_end();
        let next = if trimmed.is_empty() {
            snippet.to_owned()
        } else {
            format!("{trimmed} {snippet}")
        };
        self.set_query(next);
    }

    /// Dismisses transient overlays (context menu and syntax popover).
    pub fn dismiss_popups(&mut self) {
        self.close_context_menu();
        self.syntax_popover_open = false;
    }

    /// Opens the row context menu and binds it to the exact target identity and `rows_version`.
    pub fn open_context_menu_for_row(&mut self, row_idx: usize, pos: [f32; 2]) -> bool {
        let Some(row) = self.rows.get(row_idx) else {
            self.close_context_menu();
            return false;
        };
        self.syntax_popover_open = false;
        self.selected_index = Some(row_idx);
        self.context_menu_open = true;
        self.context_menu_pos = pos;
        self.context_menu_target = Some(SearchContextMenuTarget {
            row_idx,
            node_id: row.node_id,
            full_path: row.full_path.clone(),
            is_dir: row.is_dir,
            rows_version: self.rows_version,
        });
        true
    }

    /// Closes the context menu and clears its bound target.
    pub fn close_context_menu(&mut self) {
        self.context_menu_open = false;
        self.context_menu_target = None;
    }

    /// Returns the active context-menu target only when it still matches both `rows_version`
    /// and the current row's `(node_id, full_path)`.
    #[must_use]
    pub fn active_context_menu_target(&self) -> Option<&SearchContextMenuTarget> {
        if !self.context_menu_open {
            return None;
        }
        let target = self.context_menu_target.as_ref()?;
        if target.rows_version != self.rows_version {
            return None;
        }
        let row = self.rows.get(target.row_idx)?;
        if row.node_id == target.node_id && row.full_path == target.full_path {
            Some(target)
        } else {
            None
        }
    }

    /// Replaces `rows` with a fresh query result, bumps `rows_version`, and closes any open
    /// context menu so pending clicks can never hit a shifted or replaced file.
    pub fn apply_refreshed_rows(&mut self, next_rows: Vec<NanoSearchRowItem>) {
        self.rows = next_rows;
        self.rows_version = self.rows_version.wrapping_add(1);
        self.close_context_menu();
        self.selected_index = (!self.rows.is_empty()).then_some(0);
    }

    /// Returns the currently selected row item, if valid.
    #[inline]
    pub fn selected_row(&self) -> Option<&NanoSearchRowItem> {
        let idx = self.selected_index?;
        self.rows.get(idx)
    }

    /// Advances keyboard selection to the next result row (clamped at the last row).
    pub fn select_next(&mut self) -> Option<usize> {
        if self.rows.is_empty() {
            self.selected_index = None;
            return None;
        }
        let next = match self.selected_index {
            Some(i) => (i + 1).min(self.rows.len() - 1),
            None => 0,
        };
        self.selected_index = Some(next);
        Some(next)
    }

    /// Moves keyboard selection to the previous result row (clamped at row `0`).
    pub fn select_prev(&mut self) -> Option<usize> {
        if self.rows.is_empty() {
            self.selected_index = None;
            return None;
        }
        let prev = match self.selected_index {
            Some(i) => i.saturating_sub(1),
            None => 0,
        };
        self.selected_index = Some(prev);
        Some(prev)
    }

    /// Selects a category by `Alt+1..=8` hotkey and returns the activated category.
    pub fn select_category_by_hotkey(&mut self, slot: u8) -> Option<NanoSearchCategory> {
        let cat = NanoSearchCategory::from_hotkey(slot)?;
        self.category = cat;
        Some(cat)
    }

    /// Toggles sorting on `column`, flipping direction if already active.
    pub fn toggle_sort(&mut self, column: NanoSearchSortColumn) {
        self.user_sort_override = true;
        if self.sort_by == column {
            self.sort_asc = !self.sort_asc;
        } else {
            self.sort_by = column;
            self.sort_asc = column.default_ascending();
        }
    }
}

/// One contiguous slice of text with highlight state produced by [`split_highlight_segments`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HighlightSegment<'a> {
    pub text: &'a str,
    pub highlighted: bool,
}

/// Splits `text` into alternating plain and highlighted segments from arbitrary UTF-8 byte spans.
///
/// Safely handles:
/// - Unsorted or overlapping spans (merged in linear order),
/// - Out-of-bounds spans (clamped to `text.len()`),
/// - Mid-codepoint offsets on multi-byte UTF-8 characters (snapped to valid char boundaries so
///   rendering never panics on Chinese/emoji filenames).
pub fn split_highlight_segments<'a>(
    text: &'a str,
    spans: &[NanoSearchSpan],
) -> Vec<HighlightSegment<'a>> {
    if text.is_empty() {
        return Vec::new();
    }
    if spans.is_empty() {
        return vec![HighlightSegment {
            text,
            highlighted: false,
        }];
    }

    let len = text.len();
    let mut normalized: Vec<(usize, usize)> = spans
        .iter()
        .filter_map(|span| {
            let s = floor_char_boundary(text, span.start.min(len));
            let e = ceil_char_boundary(text, span.end.min(len));
            (s < e).then_some((s, e))
        })
        .collect();

    if normalized.is_empty() {
        return vec![HighlightSegment {
            text,
            highlighted: false,
        }];
    }

    normalized.sort_unstable_by_key(|&(s, e)| (s, e));
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(normalized.len());
    for (s, e) in normalized {
        if let Some(last) = merged.last_mut()
            && s <= last.1
        {
            last.1 = last.1.max(e);
        } else {
            merged.push((s, e));
        }
    }

    let mut out = Vec::with_capacity(merged.len() * 2 + 1);
    let mut cursor = 0usize;
    for (s, e) in merged {
        if cursor < s {
            out.push(HighlightSegment {
                text: &text[cursor..s],
                highlighted: false,
            });
        }
        out.push(HighlightSegment {
            text: &text[s..e],
            highlighted: true,
        });
        cursor = e;
    }
    if cursor < len {
        out.push(HighlightSegment {
            text: &text[cursor..len],
            highlighted: false,
        });
    }
    out
}

#[inline]
fn floor_char_boundary(text: &str, mut index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

#[inline]
fn ceil_char_boundary(text: &str, mut index: usize) -> usize {
    if index >= text.len() {
        return text.len();
    }
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

/// Formats an optional byte count for the table `Size` column and inspector (`"--"` for folders
/// or unhydrated entries).
pub fn format_file_size(bytes: Option<u64>, is_dir: bool) -> String {
    if is_dir {
        return "--".to_owned();
    }
    let Some(b) = bytes else {
        return "--".to_owned();
    };
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    const TB: f64 = 1024.0 * 1024.0 * 1024.0 * 1024.0;
    let bf = b as f64;
    if b < 1024 {
        format!("{b} B")
    } else if bf < MB {
        let v = bf / KB;
        if v >= 100.0 {
            format!("{v:.0} KB")
        } else {
            format!("{v:.1} KB")
        }
    } else if bf < GB {
        let v = bf / MB;
        if v >= 100.0 {
            format!("{v:.0} MB")
        } else {
            format!("{v:.1} MB")
        }
    } else if bf < TB {
        format!("{:.2} GB", bf / GB)
    } else {
        format!("{:.2} TB", bf / TB)
    }
}

/// Formats an integer with ASCII comma thousands separators (e.g. `1248920` -> `"1,248,920"`).
pub fn format_thousands(n: usize) -> String {
    let raw = n.to_string();
    let bytes = raw.as_bytes();
    let len = bytes.len();
    if len <= 3 {
        return raw;
    }
    let mut out = String::with_capacity(len + (len - 1) / 3);
    for (idx, &b) in bytes.iter().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Formats query latency in milliseconds cleanly (e.g. `0.4 ms`, `3.2 ms`, `42 ms`).
pub fn format_elapsed_ms(ms: f32) -> String {
    let clamped = ms.max(0.0);
    if clamped < 10.0 {
        format!("{clamped:.1} ms")
    } else {
        format!("{clamped:.0} ms")
    }
}
