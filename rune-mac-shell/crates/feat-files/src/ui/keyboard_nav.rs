//! Keyboard cursor navigation (`Up`/`Down`/`Left`/`Right`/`Home`/`End`/`PageUp`/`PageDown`,
//! `Enter`, `Alt+Enter`, `Ctrl+Tab`/`Ctrl+Shift+Tab`, `Ctrl+1..9`) and Type-Ahead jump with
//! Chinese Pinyin initial prefix fallback (`SR-P0-03`).

use std::time::{Duration, Instant};

use nano_core::pinyin::{extract_pinyin_with_spans, has_cjk_ideograph};
use rune::{Key, KeyEvent};

use super::model::{FilesEntryItem, FilesViewMode};

/// Idle duration after which the incremental Type-Ahead query buffer clears automatically.
pub const TYPE_AHEAD_TIMEOUT: Duration = Duration::from_millis(800);

/// Direction or jump command for cursor movement across List, Grid, and Columns views.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CursorMove {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
}

/// High-level keyboard navigation intent parsed from a `KeyEvent` when no text field holds focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilesKeyboardNavIntent {
    /// Move the active focus/selection cursor (with `extend_selection` when `Shift` is held).
    MoveCursor {
        mv: CursorMove,
        extend_selection: bool,
    },
    /// Open the focused/selected entry (`Enter`).
    OpenSelected,
    /// Open native Properties dialog for the current selection (`Alt+Enter`).
    ShowProperties,
    /// Cycle open tabs (`+1` for `Ctrl+Tab`, `-1` for `Ctrl+Shift+Tab`).
    SwitchTabDelta(isize),
    /// Jump directly to tab `1..=8`, or the last tab for `9` (`Ctrl+1..9`).
    SwitchTabDigit(u8),
    /// Append a printable character into the incremental Type-Ahead jump buffer.
    TypeAheadChar(char),
}

/// Rolling 800ms incremental Type-Ahead character buffer for Finder-style keyboard selection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeAheadBuffer {
    query: String,
    last_typed_at: Option<Instant>,
}

impl TypeAheadBuffer {
    /// Creates an empty Type-Ahead buffer.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            query: String::new(),
            last_typed_at: None,
        }
    }

    /// Appends `ch` at timestamp `now`, clearing any prior buffer if [`TYPE_AHEAD_TIMEOUT`]
    /// (`800ms`) has elapsed since the previous keystroke, and returns the updated query slice.
    pub fn push_char(&mut self, ch: char, now: Instant) -> &str {
        if self.is_expired(now) {
            self.query.clear();
        }
        self.query.push(ch);
        self.last_typed_at = Some(now);
        self.query.as_str()
    }

    /// Returns `true` when the buffer has timed out relative to `now`.
    #[must_use]
    pub fn is_expired(&self, now: Instant) -> bool {
        match self.last_typed_at {
            Some(prev) => now.saturating_duration_since(prev) > TYPE_AHEAD_TIMEOUT,
            None => false,
        }
    }

    /// Returns the currently accumulated query string.
    #[must_use]
    pub fn query(&self) -> &str {
        self.query.as_str()
    }

    /// Clears the accumulated query and resets the timestamp.
    pub fn clear(&mut self) {
        self.query.clear();
        self.last_typed_at = None;
    }
}

/// Extracts compact lowercase ASCII/Pinyin initials for a filename (e.g. `"报告.docx"` -> `"bgd"`,
/// `"项目计划"` -> `"xmjh"`), backed by the zero-Win32 `nano_core::pinyin` table.
#[must_use]
pub fn extract_name_pinyin_initials(name: &str) -> String {
    extract_pinyin_with_spans(name)
        .into_iter()
        .map(|(ch, _, _)| ch)
        .collect()
}

/// Finds the best Type-Ahead match index over `entries`.
///
/// 1. First delegates to [`macos_kit::type_ahead_jump`] for zero-allocation case-insensitive
///    prefix matching against `entry.name` (wrapping around `start_after`).
/// 2. If no direct filename prefix matches and `query` is pure ASCII alphanumeric, falls back to
///    Chinese Pinyin initial prefix matching (e.g. `"bg"` -> `"报告.docx"`, `"xm"` -> `"项目"`).
#[must_use]
pub fn find_type_ahead_index(
    entries: &[FilesEntryItem],
    query: &str,
    start_after: Option<usize>,
) -> Option<usize> {
    let trimmed = query.trim();
    if trimmed.is_empty() || entries.is_empty() {
        return None;
    }

    if let Some(hit) = macos_kit::type_ahead_jump(
        entries.iter().map(|entry| entry.name.as_str()),
        trimmed,
        start_after,
    ) {
        return Some(hit);
    }

    if !trimmed.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }

    let query_lower = trimmed.to_ascii_lowercase();
    let mut first_match: Option<usize> = None;

    for (idx, entry) in entries.iter().enumerate() {
        if !has_cjk_ideograph(&entry.name) {
            continue;
        }
        let initials = extract_name_pinyin_initials(&entry.name);
        if !initials.starts_with(&query_lower) {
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

/// Computes the next focused entry index for List, Grid, and Columns views without ever
/// exceeding `0..len`.
///
/// - Returns `None` when `len == 0`.
/// - When `current` is `None`, forward moves (`Down`/`Right`/`PageDown`/`Home`) select `0` and
///   backward moves (`Up`/`Left`/`PageUp`/`End`) select `len - 1`.
/// - In `Grid` mode, `Up`/`Down` stride by `grid_cols.max(1)` while clamping safely on the top
///   and bottom rows (moving down from the penultimate row clamps to `len - 1` when the last row
///   is partially filled).
#[must_use]
pub fn compute_next_cursor_index(
    current: Option<usize>,
    len: usize,
    view_mode: FilesViewMode,
    grid_cols: usize,
    page_rows: usize,
    mv: CursorMove,
) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let last = len - 1;
    let step = page_rows.max(1);

    match mv {
        CursorMove::Home => return Some(0),
        CursorMove::End => return Some(last),
        _ => {}
    }

    let Some(cur) = current.map(|idx| idx.min(last)) else {
        return Some(match mv {
            CursorMove::Up | CursorMove::Left | CursorMove::PageUp => last,
            CursorMove::Down
            | CursorMove::Right
            | CursorMove::PageDown
            | CursorMove::Home
            | CursorMove::End => 0,
        });
    };

    match view_mode {
        FilesViewMode::List | FilesViewMode::Columns => Some(match mv {
            CursorMove::Up => cur.saturating_sub(1),
            CursorMove::Down => cur.saturating_add(1).min(last),
            CursorMove::Left | CursorMove::Right => cur,
            CursorMove::PageUp => cur.saturating_sub(step),
            CursorMove::PageDown => cur.saturating_add(step).min(last),
            CursorMove::Home => 0,
            CursorMove::End => last,
        }),
        FilesViewMode::Grid | FilesViewMode::Photos => {
            let cols = grid_cols.max(1);
            let page_stride = step.saturating_mul(cols);
            Some(match mv {
                CursorMove::Left => cur.saturating_sub(1),
                CursorMove::Right => cur.saturating_add(1).min(last),
                CursorMove::Up => cur.checked_sub(cols).unwrap_or(cur),
                CursorMove::Down => {
                    let cur_row = cur / cols;
                    let last_row = last / cols;
                    if cur_row < last_row {
                        cur.saturating_add(cols).min(last)
                    } else {
                        cur
                    }
                }
                CursorMove::PageUp => cur.saturating_sub(page_stride),
                CursorMove::PageDown => cur.saturating_add(page_stride).min(last),
                CursorMove::Home => 0,
                CursorMove::End => last,
            })
        }
    }
}

/// Computes the wrapped tab index for `Ctrl+Tab` (`delta = 1`) and `Ctrl+Shift+Tab` (`delta = -1`).
#[must_use]
pub fn compute_tab_switch_index(current: usize, total: usize, delta: isize) -> Option<usize> {
    if total == 0 {
        return None;
    }
    if total == 1 {
        return Some(0);
    }
    let total_i = total as isize;
    let cur_i = (current % total) as isize;
    let next = (cur_i + delta).rem_euclid(total_i) as usize;
    Some(next)
}

/// Maps `Ctrl+1..=8` to 0-based tab indices (`0..=7`) when present, and `Ctrl+9` to the last tab.
#[must_use]
pub fn digit_to_tab_index(digit: u8, total: usize) -> Option<usize> {
    if total == 0 {
        return None;
    }
    match digit {
        1..=8 => {
            let idx = (digit - 1) as usize;
            (idx < total).then_some(idx)
        }
        9 => Some(total - 1),
        _ => None,
    }
}

/// Parses a `KeyEvent` into a semantic [`FilesKeyboardNavIntent`] when no text input is focused.
#[must_use]
pub fn resolve_files_nav_key(
    ev: &KeyEvent,
    _view_mode: FilesViewMode,
) -> Option<FilesKeyboardNavIntent> {
    let ctrl = ev.mods.ctrl || ev.mods.cmd;
    let alt = ev.mods.alt;
    let shift = ev.mods.shift;

    if ctrl && !alt {
        if ev.key == Key::Tab {
            return Some(FilesKeyboardNavIntent::SwitchTabDelta(if shift { -1 } else { 1 }));
        }
        if !shift && let Some(digit) = parse_shortcut_digit(&ev.key) {
            return Some(FilesKeyboardNavIntent::SwitchTabDigit(digit));
        }
        return None;
    }

    if alt && !ctrl && !shift && ev.key == Key::Enter {
        return Some(FilesKeyboardNavIntent::ShowProperties);
    }

    if alt {
        return None;
    }

    match &ev.key {
        Key::Up => Some(FilesKeyboardNavIntent::MoveCursor {
            mv: CursorMove::Up,
            extend_selection: shift,
        }),
        Key::Down => Some(FilesKeyboardNavIntent::MoveCursor {
            mv: CursorMove::Down,
            extend_selection: shift,
        }),
        Key::Left => Some(FilesKeyboardNavIntent::MoveCursor {
            mv: CursorMove::Left,
            extend_selection: shift,
        }),
        Key::Right => Some(FilesKeyboardNavIntent::MoveCursor {
            mv: CursorMove::Right,
            extend_selection: shift,
        }),
        Key::Home => Some(FilesKeyboardNavIntent::MoveCursor {
            mv: CursorMove::Home,
            extend_selection: shift,
        }),
        Key::End => Some(FilesKeyboardNavIntent::MoveCursor {
            mv: CursorMove::End,
            extend_selection: shift,
        }),
        Key::PageUp => Some(FilesKeyboardNavIntent::MoveCursor {
            mv: CursorMove::PageUp,
            extend_selection: shift,
        }),
        Key::PageDown => Some(FilesKeyboardNavIntent::MoveCursor {
            mv: CursorMove::PageDown,
            extend_selection: shift,
        }),
        Key::Enter if !shift => Some(FilesKeyboardNavIntent::OpenSelected),
        Key::Text(txt) => {
            let mut chars = txt.chars();
            let ch = chars.next()?;
            if chars.next().is_some() || ch.is_control() || ch.is_whitespace() {
                return None;
            }
            Some(FilesKeyboardNavIntent::TypeAheadChar(ch))
        }
        _ => None,
    }
}

fn parse_shortcut_digit(key: &Key) -> Option<u8> {
    let ch = match key {
        Key::Command(c) => *c,
        Key::Text(txt) if txt.len() == 1 => txt.chars().next()?,
        _ => return None,
    };
    if ('1'..='9').contains(&ch) {
        Some(ch as u8 - b'0')
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::model::{FilesCloudState, FilesEntryIconKind, FilesVcsStatus};
    use rune::Mods;

    fn sample_entry(name: &str) -> FilesEntryItem {
        FilesEntryItem {
            id: name.to_owned(),
            path: format!("C:\\Demo\\{name}"),
            name: name.to_owned(),
            display_name: name.to_owned(),
            kind_label: String::new(),
            size_label: String::new(),
            modified_label: String::new(),
            is_dir: false,
            is_archive: false,
            is_hidden: false,
            depth: 0,
            expanded: false,
            has_children: false,
            icon_kind: FilesEntryIconKind::Document,
            thumbnail: None,
            cloud_state: FilesCloudState::Local,
            link_target: None,
            vcs_status: FilesVcsStatus::None,
            tag_ids: Vec::new(),
            match_spans: Vec::new(),
            content_snippet: None,
            parent_location: None,
        }
    }

    #[test]
    fn type_ahead_buffer_resets_after_800ms() {
        let mut buf = TypeAheadBuffer::new();
        let t0 = Instant::now();
        assert_eq!(buf.push_char('a', t0), "a");
        assert_eq!(buf.push_char('b', t0 + Duration::from_millis(400)), "ab");
        assert_eq!(buf.push_char('c', t0 + Duration::from_millis(1300)), "c");
        buf.clear();
        assert!(buf.query().is_empty());
    }

    #[test]
    fn type_ahead_matches_ascii_and_chinese_pinyin_initials() {
        let entries = vec![
            sample_entry("Alpha.txt"),
            sample_entry("报告.docx"),
            sample_entry("项目计划.xlsx"),
            sample_entry("Beta.rs"),
        ];
        assert_eq!(find_type_ahead_index(&entries, "be", None), Some(3));
        assert_eq!(find_type_ahead_index(&entries, "bg", None), Some(1));
        assert_eq!(find_type_ahead_index(&entries, "xmjh", None), Some(2));
        assert_eq!(find_type_ahead_index(&entries, "bg", Some(1)), Some(1));
        assert_eq!(find_type_ahead_index(&entries, "zzz", None), None);
    }

    #[test]
    fn cursor_navigation_handles_list_grid_and_columns() {
        assert_eq!(
            compute_next_cursor_index(None, 0, FilesViewMode::List, 1, 10, CursorMove::Down),
            None
        );
        assert_eq!(
            compute_next_cursor_index(Some(2), 10, FilesViewMode::List, 1, 5, CursorMove::PageDown),
            Some(7)
        );
        assert_eq!(
            compute_next_cursor_index(Some(2), 10, FilesViewMode::List, 1, 5, CursorMove::End),
            Some(9)
        );
        // Grid 3 columns x 10 items: row 2 is indices 6,7,8; row 3 is index 9.
        assert_eq!(
            compute_next_cursor_index(Some(1), 10, FilesViewMode::Grid, 3, 2, CursorMove::Down),
            Some(4)
        );
        assert_eq!(
            compute_next_cursor_index(Some(8), 10, FilesViewMode::Grid, 3, 2, CursorMove::Down),
            Some(9)
        );
        assert_eq!(
            compute_next_cursor_index(Some(1), 10, FilesViewMode::Grid, 3, 2, CursorMove::Up),
            Some(1)
        );
        assert_eq!(
            compute_next_cursor_index(Some(5), 10, FilesViewMode::Columns, 1, 4, CursorMove::Home),
            Some(0)
        );
    }

    #[test]
    fn tab_switching_and_key_intent_resolution() {
        assert_eq!(compute_tab_switch_index(0, 3, -1), Some(2));
        assert_eq!(compute_tab_switch_index(2, 3, 1), Some(0));
        assert_eq!(digit_to_tab_index(1, 4), Some(0));
        assert_eq!(digit_to_tab_index(9, 4), Some(3));
        assert_eq!(digit_to_tab_index(5, 4), None);

        let alt_enter = KeyEvent {
            key: Key::Enter,
            mods: Mods {
                alt: true,
                ..Mods::default()
            },
        };
        assert_eq!(
            resolve_files_nav_key(&alt_enter, FilesViewMode::List),
            Some(FilesKeyboardNavIntent::ShowProperties)
        );

        let ctrl_shift_tab = KeyEvent {
            key: Key::Tab,
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Mods::default()
            },
        };
        assert_eq!(
            resolve_files_nav_key(&ctrl_shift_tab, FilesViewMode::List),
            Some(FilesKeyboardNavIntent::SwitchTabDelta(-1))
        );
    }
}
