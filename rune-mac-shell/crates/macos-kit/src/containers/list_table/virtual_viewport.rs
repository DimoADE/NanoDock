//! O(1) virtual viewport slicing and Finder-style type-ahead jump helpers for large tables and
//! outline views (100,000+ rows at 60fps).

use std::ops::Range;

use super::models::LIST_ROW_HEIGHT_STANDARD_DIP;

/// Default number of off-screen overscan rows rendered above and below the visible viewport.
pub const DEFAULT_VIRTUAL_OVERSCAN_ROWS: usize = 8;

/// Input parameters for computing a virtualized table or outline viewport slice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualViewportSpec {
    /// Total number of logical rows in the backing dataset.
    pub total_rows: usize,
    /// Uniform logical row height (or row stride) in DIPs.
    pub row_height: f32,
    /// Current vertical scroll offset in DIPs (clamped to valid scroll bounds).
    pub scroll_offset: f32,
    /// Visible viewport height in DIPs.
    pub viewport_height: f32,
    /// Extra rows buffered above and below the visible window (default [`DEFAULT_VIRTUAL_OVERSCAN_ROWS`]).
    pub overscan_rows: usize,
}

impl Default for VirtualViewportSpec {
    fn default() -> Self {
        Self {
            total_rows: 0,
            row_height: LIST_ROW_HEIGHT_STANDARD_DIP,
            scroll_offset: 0.0,
            viewport_height: 0.0,
            overscan_rows: DEFAULT_VIRTUAL_OVERSCAN_ROWS,
        }
    }
}

impl VirtualViewportSpec {
    /// Creates a viewport specification with default overscan (`8` rows).
    #[inline]
    pub const fn new(
        total_rows: usize,
        row_height: f32,
        scroll_offset: f32,
        viewport_height: f32,
    ) -> Self {
        Self {
            total_rows,
            row_height,
            scroll_offset,
            viewport_height,
            overscan_rows: DEFAULT_VIRTUAL_OVERSCAN_ROWS,
        }
    }

    /// Overrides the off-screen overscan row buffer count.
    #[inline]
    pub const fn with_overscan(mut self, overscan_rows: usize) -> Self {
        self.overscan_rows = overscan_rows;
        self
    }
}

/// Output slice describing which global row indices to materialize and the exact top/bottom spacer
/// heights required to keep scrollbar thumb metrics accurate.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VirtualViewportSlice {
    /// Inclusive starting global row index (`0..=total_rows`).
    pub start_index: usize,
    /// Exclusive ending global row index (`start_index <= end_index <= total_rows`).
    pub end_index: usize,
    /// Height in DIPs of the leading spacer representing skipped rows `0..start_index`.
    pub top_spacer_height: f32,
    /// Height in DIPs of the trailing spacer representing skipped rows `end_index..total_rows`.
    pub bottom_spacer_height: f32,
    /// Total virtualized content height in DIPs (`total_rows * row_height`).
    pub total_content_height: f32,
    /// Inclusive starting global row index (synchronized alias for [`Self::start_index`]).
    pub start: usize,
    /// Exclusive ending global row index (synchronized alias for [`Self::end_index`]).
    pub end: usize,
    /// Vertical spacer height above the rendered slice, in DIPs (synchronized with [`Self::top_spacer_height`]).
    pub top_spacer_dip: f32,
    /// Vertical spacer height below the rendered slice, in DIPs (synchronized with [`Self::bottom_spacer_height`]).
    pub bottom_spacer_dip: f32,
    /// Total logical row count in the backing dataset.
    pub total_rows: usize,
}

impl VirtualViewportSlice {
    #[inline]
    const fn from_parts(
        start: usize,
        end: usize,
        top_spacer: f32,
        bottom_spacer: f32,
        total_content_height: f32,
        total_rows: usize,
    ) -> Self {
        Self {
            start_index: start,
            end_index: end,
            top_spacer_height: top_spacer,
            bottom_spacer_height: bottom_spacer,
            total_content_height,
            start,
            end,
            top_spacer_dip: top_spacer,
            bottom_spacer_dip: bottom_spacer,
            total_rows,
        }
    }

    /// Number of materialized rows in `[start_index, end_index)`.
    #[inline]
    pub const fn visible_count(&self) -> usize {
        self.end_index.saturating_sub(self.start_index)
    }

    /// Number of rows contained in `start..end`.
    #[inline]
    pub const fn visible_len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Returns `true` when zero rows are materialized.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.start_index >= self.end_index
    }

    /// Returns the half-open global index range `start_index..end_index`.
    #[inline]
    pub const fn range(&self) -> Range<usize> {
        self.start_index..self.end_index
    }
}

/// Computes an O(1) virtual viewport slice with safe clamping for empty tables, non-finite inputs,
/// negative/overscrolled offsets, and 100,000+ row datasets.
pub fn compute_virtual_slice(spec: VirtualViewportSpec) -> VirtualViewportSlice {
    if spec.total_rows == 0 || !spec.row_height.is_finite() || spec.row_height <= 0.0 {
        return VirtualViewportSlice::from_parts(0, 0, 0.0, 0.0, 0.0, spec.total_rows);
    }

    let row_h = spec.row_height as f64;
    let total_rows = spec.total_rows;
    let total_height_f64 = (total_rows as f64) * row_h;
    let total_content_height = total_height_f64 as f32;

    let viewport_h = if spec.viewport_height.is_finite() && spec.viewport_height > 0.0 {
        spec.viewport_height as f64
    } else {
        0.0
    };
    if viewport_h <= 0.0 {
        return VirtualViewportSlice::from_parts(
            0,
            0,
            0.0,
            total_content_height,
            total_content_height,
            total_rows,
        );
    }

    let max_scroll = (total_height_f64 - viewport_h).max(0.0);
    let scroll_y = if spec.scroll_offset.is_finite() {
        (spec.scroll_offset as f64).clamp(0.0, max_scroll)
    } else {
        0.0
    };

    let first_visible = ((scroll_y / row_h).floor() as usize).min(total_rows);
    let last_visible_excl = (((scroll_y + viewport_h) / row_h).ceil() as usize).min(total_rows);

    let start_index = first_visible.saturating_sub(spec.overscan_rows);
    let end_index = last_visible_excl
        .saturating_add(spec.overscan_rows)
        .min(total_rows)
        .max(start_index);

    let top_spacer_height = ((start_index as f64) * row_h) as f32;
    let bottom_spacer_height = (((total_rows - end_index) as f64) * row_h) as f32;

    VirtualViewportSlice::from_parts(
        start_index,
        end_index,
        top_spacer_height,
        bottom_spacer_height,
        total_content_height,
        total_rows,
    )
}

/// Computes the visible row range `[start, end)` plus top/bottom spacer heights in DIPs using
/// explicit scalar arguments.
///
/// Guards against zero/negative/non-finite `row_height_dip`, `scroll_y_dip`, and
/// `viewport_height_dip` so callers never panic or produce NaN layout sizes.
pub fn compute_virtual_window(
    total_rows: usize,
    row_height_dip: f32,
    scroll_y_dip: f32,
    viewport_height_dip: f32,
    overscan_rows: usize,
) -> VirtualViewportSlice {
    if total_rows == 0 || !row_height_dip.is_finite() || row_height_dip <= 0.0 {
        return VirtualViewportSlice::from_parts(0, 0, 0.0, 0.0, 0.0, total_rows);
    }

    let scroll_y = if scroll_y_dip.is_finite() {
        scroll_y_dip.max(0.0)
    } else {
        0.0
    };
    let viewport_h = if viewport_height_dip.is_finite() {
        viewport_height_dip.max(0.0)
    } else {
        0.0
    };

    let max_rows_f = total_rows as f32;
    let first_visible = (scroll_y / row_height_dip)
        .floor()
        .clamp(0.0, max_rows_f) as usize;
    let visible_count = if viewport_h <= 0.0 {
        0
    } else {
        ((viewport_h / row_height_dip).ceil().clamp(0.0, max_rows_f) as usize).saturating_add(1)
    };

    let start = first_visible.saturating_sub(overscan_rows).min(total_rows);
    let end = first_visible
        .saturating_add(visible_count)
        .saturating_add(overscan_rows)
        .min(total_rows)
        .max(start);

    let top_spacer_dip = (start as f32) * row_height_dip;
    let bottom_spacer_dip = (total_rows.saturating_sub(end) as f32) * row_height_dip;
    let total_content_height = ((total_rows as f64) * (row_height_dip as f64)) as f32;

    VirtualViewportSlice::from_parts(
        start,
        end,
        top_spacer_dip,
        bottom_spacer_dip,
        total_content_height,
        total_rows,
    )
}

/// Finder-style case-insensitive prefix type-ahead jump over row labels.
///
/// - Returns `None` when `query` is empty or no label matches.
/// - When `start_after` is `Some(anchor)`, prefers the first matching row strictly after `anchor`
///   and wraps around to `0..=anchor` if none follow.
/// - Uses a zero-allocation ASCII fast path for common filenames and falls back to Unicode
///   lowercasing otherwise.
pub fn type_ahead_jump<'a>(
    labels: impl IntoIterator<Item = &'a str>,
    query: &str,
    start_after: Option<usize>,
) -> Option<usize> {
    if query.is_empty() {
        return None;
    }

    let ascii_query = query.is_ascii();
    let query_lower = if ascii_query {
        String::new()
    } else {
        query.to_lowercase()
    };

    let mut first_match: Option<usize> = None;
    for (idx, label) in labels.into_iter().enumerate() {
        let matched = if ascii_query {
            label.len() >= query.len()
                && label.is_char_boundary(query.len())
                && label.as_bytes()[..query.len()].eq_ignore_ascii_case(query.as_bytes())
        } else {
            label.to_lowercase().starts_with(&query_lower)
        };
        if !matched {
            continue;
        }
        match start_after {
            None => return Some(idx),
            Some(anchor) => {
                if idx > anchor {
                    return Some(idx);
                }
                if first_match.is_none() {
                    first_match = Some(idx);
                }
            }
        }
    }

    first_match
}
