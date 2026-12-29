//! In-window Quick Location Palette (`Ctrl+P`) and Command Palette (`Ctrl+Shift+P` / `>` prefix)
//! Liquid Glass overlay with fuzzy + Chinese Pinyin ranking (`SR-P2-03`).

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use macos_kit::materials::{
    ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass_with_spec,
};
use macos_kit::tokens::GlassTier;
use nano_core::pinyin::{extract_pinyin_initials_string, has_cjk_ideograph, score_pinyin_fast};
use rune::{
    Color, El, Icon, Key, KeyEvent, TextEdit, TextStyle, Tx, col, el, icon, row, spacer, text,
    text_input,
};

use shell_ui::UiLocale;
use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

/// Fixed centered width of the Quick Location / Command Palette overlay in DIPs.
pub const PALETTE_WIDTH_DIP: f32 = 560.0;

/// Maximum number of keyboard-navigable rows displayed inside the palette at once.
pub const PALETTE_MAX_VISIBLE_ITEMS: usize = 9;

const PALETTE_RADIUS_DIP: f32 = 14.0;
const PALETTE_ROW_HEIGHT_DIP: f32 = 40.0;
const PALETTE_TOP_OFFSET_DIP: f32 = 72.0;

/// Active operating mode of the palette overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FilesPaletteMode {
    /// Jump to recent directories, bookmarks, smart folders, and open tabs (`Ctrl+P`).
    #[default]
    Location,
    /// Execute any file manager action or view command (`Ctrl+Shift+P` or typing `>`).
    Command,
}

/// Visual grouping category for palette result items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FilesPaletteCategory {
    Recent,
    Bookmark,
    SmartFolder,
    OpenTab,
    Command,
}

impl FilesPaletteCategory {
    /// Vector icon shown on the leading edge of a palette row.
    #[must_use]
    pub const fn icon(self) -> &'static Icon {
        match self {
            Self::Recent => &MacIcon::HISTORY_CLOCK,
            Self::Bookmark => &MacIcon::STAR,
            Self::SmartFolder => &MacIcon::SPARKLES,
            Self::OpenTab => &MacIcon::FOLDER,
            Self::Command => &MacIcon::TERMINAL,
        }
    }

    /// Default localized category badge label when an entry leaves `category_badge` empty.
    #[must_use]
    pub const fn default_badge(self, s: &FilesStrings) -> &'static str {
        match self {
            Self::Recent => s.palette_badge_recent,
            Self::Bookmark => s.palette_badge_bookmark,
            Self::SmartFolder => s.palette_badge_smart,
            Self::OpenTab => s.palette_badge_tab,
            Self::Command => s.palette_badge_command,
        }
    }
}

/// Executable payload carried by a [`FilesPaletteEntry`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesPalettePayload {
    /// Navigate the active pane to the target directory or VFS URI.
    NavigatePath(String),
    /// Activate a saved Smart Folder by ID.
    ActivateSmartFolder(String),
    /// Focus an already-open tab inside a pane.
    SwitchTab { pane: usize, tab_index: usize },
    /// Trigger a named file manager command ID.
    RunCommand(String),
}

/// Single searchable entry inside the Quick Location / Command Palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesPaletteEntry {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub category_badge: String,
    pub shortcut_hint: Option<String>,
    pub category: FilesPaletteCategory,
    pub payload: FilesPalettePayload,
}

/// Self-contained UI state for the Quick Location / Command Palette overlay.
#[derive(Clone, Default)]
pub struct FilesPaletteState {
    pub open: bool,
    pub mode: FilesPaletteMode,
    pub query: String,
    pub input_edit: TextEdit,
    pub active_index: usize,
    pub entries: Vec<FilesPaletteEntry>,
}

impl FilesPaletteState {
    /// Opens the palette in `mode` with `entries`, pre-filling `"> "` when opening directly into
    /// Command mode if desired or leaving the input empty in that mode.
    pub fn open_with(&mut self, mode: FilesPaletteMode, entries: Vec<FilesPaletteEntry>) {
        self.open = true;
        self.mode = mode;
        self.query.clear();
        self.input_edit = TextEdit::default();
        self.active_index = 0;
        self.entries = entries;
    }

    /// Closes the palette and clears the active query.
    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.input_edit = TextEdit::default();
        self.active_index = 0;
    }

    /// Updates the query string and resets `active_index` to the top match.
    pub fn set_query(&mut self, query: String) {
        self.query = query;
        self.active_index = 0;
    }

    /// Switches mode explicitly (clearing any leading `>` prefix when returning to Location mode).
    pub fn set_mode(&mut self, mode: FilesPaletteMode) {
        self.mode = mode;
        if mode == FilesPaletteMode::Location && self.query.trim_start().starts_with('>') {
            let stripped = self
                .query
                .trim_start()
                .trim_start_matches('>')
                .trim_start()
                .to_owned();
            self.query = stripped.clone();
            self.input_edit = TextEdit::new(stripped);
        }
        self.active_index = 0;
    }

    /// Wraps `active_index` up or down across `visible_count` currently displayed rows.
    pub fn move_selection(&mut self, delta: isize, visible_count: usize) {
        if visible_count == 0 {
            self.active_index = 0;
            return;
        }
        let count_i = visible_count as isize;
        let cur_i = (self.active_index % visible_count) as isize;
        self.active_index = (cur_i + delta).rem_euclid(count_i) as usize;
    }

    /// Resolves the active `(mode, filter_text)` accounting for a leading `>` command prefix.
    #[must_use]
    pub fn effective_mode_and_filter(&self) -> (FilesPaletteMode, &str) {
        effective_palette_query(self.mode, &self.query)
    }
}

/// Semantic events emitted by [`build_palette_overlay`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesPaletteEvent {
    Close,
    SetMode(FilesPaletteMode),
    QueryChanged(String),
    MoveSelection(isize),
    SelectIndex(usize),
    ConfirmEntry(FilesPaletteEntry),
}

/// Resolves the effective palette mode and stripped filter query.
///
/// Typing a leading `>` automatically switches into [`FilesPaletteMode::Command`] regardless of
/// the currently selected tab.
#[must_use]
pub fn effective_palette_query(
    mode: FilesPaletteMode,
    query: &str,
) -> (FilesPaletteMode, &str) {
    let trimmed = query.trim_start();
    if let Some(rest) = trimmed.strip_prefix('>') {
        (FilesPaletteMode::Command, rest.trim())
    } else {
        (mode, trimmed.trim_end())
    }
}

/// Scores how well `candidate` matches `query` using exact, prefix, word-boundary, substring,
/// ordered subsequence, and Chinese Pinyin initial heuristics.
#[must_use]
pub fn fuzzy_match_score(candidate: &str, query: &str) -> Option<i32> {
    let q_trimmed = query.trim();
    if q_trimmed.is_empty() {
        return Some(0);
    }
    if candidate.is_empty() {
        return None;
    }

    let cand_lower = candidate.to_lowercase();
    let q_lower = q_trimmed.to_lowercase();

    let mut best = score_direct_or_subsequence(&cand_lower, &q_lower);

    if q_lower.bytes().all(|b| b.is_ascii_alphanumeric()) && has_cjk_ideograph(candidate) {
        let initials = extract_pinyin_initials_string(candidate);
        if let Some(py_score) = score_pinyin_fast(&q_lower, &initials) {
            best = Some(best.map_or(py_score, |cur| cur.max(py_score)));
        }
    }

    best
}

fn score_direct_or_subsequence(cand_lower: &str, q_lower: &str) -> Option<i32> {
    if cand_lower == q_lower {
        return Some(1_200);
    }
    if cand_lower.starts_with(q_lower) {
        let len_penalty = (cand_lower.chars().count().saturating_sub(q_lower.chars().count()) as i32)
            .min(180);
        return Some(1_050 - len_penalty);
    }

    if let Some(pos) = cand_lower.find(q_lower) {
        let at_boundary = pos == 0
            || cand_lower[..pos]
                .chars()
                .next_back()
                .is_some_and(is_palette_separator);
        let base = if at_boundary { 920 } else { 780 };
        let pos_penalty = (pos as i32 * 4).min(160);
        return Some(base - pos_penalty);
    }

    score_ordered_subsequence(cand_lower, q_lower)
}

fn score_ordered_subsequence(cand_lower: &str, q_lower: &str) -> Option<i32> {
    let cand_chars: Vec<char> = cand_lower.chars().collect();
    let q_chars: Vec<char> = q_lower.chars().collect();
    if q_chars.len() > cand_chars.len() {
        return None;
    }

    let mut score = 600i32;
    let mut prev_match: Option<usize> = None;
    let mut search_from = 0usize;

    for &qc in &q_chars {
        let mut found = None;
        for (idx, &cc) in cand_chars.iter().enumerate().skip(search_from) {
            if cc == qc {
                found = Some(idx);
                break;
            }
        }
        let idx = found?;
        let at_boundary = idx == 0 || is_palette_separator(cand_chars[idx - 1]);
        if at_boundary {
            score += 24;
        }
        if let Some(prev) = prev_match {
            if idx == prev + 1 {
                score += 20;
            } else {
                let gap = (idx - prev - 1) as i32;
                score -= (gap * 6).min(60);
            }
        } else {
            score -= (idx as i32 * 3).min(45);
        }
        prev_match = Some(idx);
        search_from = idx + 1;
    }

    Some(score.max(100))
}

#[inline]
fn is_palette_separator(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '/' | '\\' | '-' | '_' | '.' | ':')
}

/// Ranks `entries` for `query` (automatically restricting to [`FilesPaletteCategory::Command`]
/// when `query` begins with `>`), returning `(entry_index, score)` sorted by descending score.
#[cfg(test)]
#[must_use]
pub fn rank_palette_entries(entries: &[FilesPaletteEntry], query: &str) -> Vec<(usize, i32)> {
    let trimmed = query.trim_start();
    if let Some(rest) = trimmed.strip_prefix('>') {
        rank_palette_entries_for_mode(entries, FilesPaletteMode::Command, rest.trim())
    } else {
        rank_entries_inner(entries, None, trimmed.trim_end())
    }
}

/// Ranks `entries` filtered by the effective palette mode (`Location` excludes commands unless
/// `>` is typed; `Command` shows only command entries).
#[must_use]
pub fn rank_palette_entries_for_mode(
    entries: &[FilesPaletteEntry],
    mode: FilesPaletteMode,
    query: &str,
) -> Vec<(usize, i32)> {
    let (effective_mode, filter) = effective_palette_query(mode, query);
    rank_entries_inner(entries, Some(effective_mode), filter)
}

fn rank_entries_inner(
    entries: &[FilesPaletteEntry],
    mode_filter: Option<FilesPaletteMode>,
    filter: &str,
) -> Vec<(usize, i32)> {
    let mut ranked: Vec<(usize, i32)> = Vec::new();

    for (idx, entry) in entries.iter().enumerate() {
        if let Some(mode) = mode_filter {
            let is_cmd = entry.category == FilesPaletteCategory::Command;
            match mode {
                FilesPaletteMode::Command if !is_cmd => continue,
                FilesPaletteMode::Location if is_cmd => continue,
                _ => {}
            }
        }

        if filter.is_empty() {
            let base_boost = category_default_priority(entry.category);
            ranked.push((idx, base_boost));
            continue;
        }

        let title_score = fuzzy_match_score(&entry.title, filter);
        let subtitle_score = fuzzy_match_score(&entry.subtitle, filter).map(|s| s - 220);
        let badge_score = fuzzy_match_score(&entry.category_badge, filter).map(|s| s - 320);

        let best = [title_score, subtitle_score, badge_score]
            .into_iter()
            .flatten()
            .max();

        if let Some(score) = best {
            ranked.push((idx, score + category_tiebreak_boost(entry.category)));
        }
    }

    ranked.sort_by(|&(idx_a, score_a), &(idx_b, score_b)| {
        score_b
            .cmp(&score_a)
            .then_with(|| entries[idx_a].title.cmp(&entries[idx_b].title))
            .then_with(|| idx_a.cmp(&idx_b))
    });
    ranked
}

const fn category_default_priority(category: FilesPaletteCategory) -> i32 {
    match category {
        FilesPaletteCategory::OpenTab => 40,
        FilesPaletteCategory::SmartFolder => 30,
        FilesPaletteCategory::Bookmark => 20,
        FilesPaletteCategory::Recent => 10,
        FilesPaletteCategory::Command => 10,
    }
}

const fn category_tiebreak_boost(category: FilesPaletteCategory) -> i32 {
    match category {
        FilesPaletteCategory::OpenTab => 12,
        FilesPaletteCategory::SmartFolder => 10,
        FilesPaletteCategory::Bookmark => 8,
        FilesPaletteCategory::Recent => 4,
        FilesPaletteCategory::Command => 0,
    }
}

/// Builds the centered 560 DIP Liquid Glass Quick Location / Command Palette overlay when open.
///
/// Renders Light, Dark, and Reduce Transparency cleanly (`GlassTier::MediumLarge` when translucent,
/// opaque high-contrast surface under Reduce Transparency).
pub fn build_palette_overlay<S, L, F>(
    palette: &FilesPaletteState,
    locale: UiLocale,
    theme: &MacTheme,
    colors: &FilesColors,
    edit_lens: L,
    on_event: F,
) -> Option<El>
where
    S: 'static,
    L: for<'a> Fn(&'a mut S) -> &'a mut TextEdit + Copy + 'static,
    F: Fn(&mut S, FilesPaletteEvent) + Clone + 'static,
{
    if !palette.open {
        return None;
    }

    let s = files_strings(locale);
    let (effective_mode, _) = palette.effective_mode_and_filter();
    let ranked = rank_palette_entries_for_mode(&palette.entries, palette.mode, &palette.query);
    let visible: Vec<(usize, &FilesPaletteEntry)> = ranked
        .into_iter()
        .take(PALETTE_MAX_VISIBLE_ITEMS)
        .filter_map(|(idx, _)| palette.entries.get(idx).map(|entry| (idx, entry)))
        .collect();
    let active_idx = if visible.is_empty() {
        0
    } else {
        palette.active_index.min(visible.len() - 1)
    };
    let active_entry = visible.get(active_idx).map(|(_, entry)| (*entry).clone());

    let header = build_palette_header(
        PaletteHeaderCtx {
            palette,
            effective_mode,
            active_entry,
            strings: s,
            theme,
            colors,
        },
        edit_lens,
        on_event.clone(),
    );
    let list = build_palette_list(&visible, active_idx, s, theme, colors, on_event.clone());
    let footer = build_palette_footer(s, theme, colors);

    let hairline = theme.hairline_dip();
    let card = col()
        .key("nanofiles-palette-card")
        .role("dialog")
        .label(match effective_mode {
            FilesPaletteMode::Location => s.palette_mode_location,
            FilesPaletteMode::Command => s.palette_mode_command,
        })
        .w(PALETTE_WIDTH_DIP)
        .radius(PALETTE_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(PALETTE_RADIUS_DIP)
        .border(1.0, colors.palette_border)
        .hit()
        .no_window_drag()
        .on_press(|_: &mut S| {})
        .child(header)
        .child(el().w_full().h(hairline).fill(colors.hairline).a11y_hidden())
        .child(list)
        .child(el().w_full().h(hairline).fill(colors.hairline).a11y_hidden())
        .child(footer);

    let styled = if theme.reduce_transparency {
        card.fill(colors.palette_surface_bg)
    } else {
        apply_liquid_glass_with_spec(
            card,
            theme,
            GlassTier::MediumLarge,
            PALETTE_RADIUS_DIP,
            None,
            1.0,
        )
    };
    let elevated = apply_elevation_shadow_level(styled, theme, ShadowElevation::Popover);

    let dismiss_cb = on_event;
    Some(
        col()
            .key("nanofiles-palette-scrim")
            .w_full()
            .h_full()
            .pt(PALETTE_TOP_OFFSET_DIP)
            .fill(colors.modal_scrim)
            .hit()
            .no_window_drag()
            .on_background_press(move |st: &mut S, tx: &mut Tx| {
                dismiss_cb(st, FilesPaletteEvent::Close);
                tx.focus("nanofiles-root", false);
            })
            .child(row().w_full().center().child(elevated)),
    )
}

struct PaletteHeaderCtx<'a> {
    palette: &'a FilesPaletteState,
    effective_mode: FilesPaletteMode,
    active_entry: Option<FilesPaletteEntry>,
    strings: &'a FilesStrings,
    theme: &'a MacTheme,
    colors: &'a FilesColors,
}

fn build_palette_header<S, L, F>(
    ctx: PaletteHeaderCtx<'_>,
    edit_lens: L,
    on_event: F,
) -> El
where
    S: 'static,
    L: for<'a> Fn(&'a mut S) -> &'a mut TextEdit + Copy + 'static,
    F: Fn(&mut S, FilesPaletteEvent) + Clone + 'static,
{
    let PaletteHeaderCtx {
        palette,
        effective_mode,
        active_entry,
        strings: s,
        theme,
        colors,
    } = ctx;
    let pal = theme.palette();
    let mode_tabs = build_mode_tabs(effective_mode, s, theme, colors, on_event.clone());

    let placeholder = match effective_mode {
        FilesPaletteMode::Location => s.palette_location_placeholder,
        FilesPaletteMode::Command => s.palette_command_placeholder,
    };
    let leading_icon = match effective_mode {
        FilesPaletteMode::Location => &MacIcon::SEARCH,
        FilesPaletteMode::Command => &MacIcon::TERMINAL,
    };

    let on_change = on_event.clone();
    let on_submit_cb = on_event.clone();
    let submit_entry = active_entry.clone();
    let on_key_cb = on_event;

    let input_row = row()
        .key("nanofiles-palette-input-well")
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(8.0)
        .radius(9.0)
        .continuous_corners()
        .center_y()
        .fill(colors.palette_input_bg)
        .border(theme.hairline_dip(), colors.input_well_border)
        .on_mount(|_st: &mut S, tx: &mut Tx| {
            tx.focus("nanofiles-palette-input", true);
        })
        .child(
            icon(leading_icon, 14.0)
                .color(theme.accent_color())
                .a11y_hidden(),
        )
        .child(
            text_input(&palette.input_edit, TextStyle::new(13.5, 460.0))
                .key("nanofiles-palette-input")
                .label(placeholder)
                .single_line()
                .grow(1.0)
                .shrink()
                .color(pal.label_primary)
                .placeholder(placeholder, pal.label_tertiary)
                .on_edit(edit_lens)
                .on_input_change(move |st: &mut S, _tx: &mut Tx| {
                    let next_query = edit_lens(st).text.clone();
                    on_change(st, FilesPaletteEvent::QueryChanged(next_query));
                })
                .on_submit(move |st: &mut S, tx: &mut Tx| {
                    if let Some(entry) = submit_entry.clone() {
                        on_submit_cb(st, FilesPaletteEvent::ConfirmEntry(entry));
                        tx.focus("nanofiles-root", false);
                    }
                })
                .on_input_key(move |st: &mut S, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                    Key::Escape => {
                        on_key_cb(st, FilesPaletteEvent::Close);
                        tx.focus("nanofiles-root", false);
                        true
                    }
                    Key::Up => {
                        on_key_cb(st, FilesPaletteEvent::MoveSelection(-1));
                        true
                    }
                    Key::Down => {
                        on_key_cb(st, FilesPaletteEvent::MoveSelection(1));
                        true
                    }
                    Key::Enter => {
                        if let Some(entry) = active_entry.clone() {
                            on_key_cb(st, FilesPaletteEvent::ConfirmEntry(entry));
                            tx.focus("nanofiles-root", false);
                        }
                        true
                    }
                    _ => false,
                }),
        );

    col()
        .key("nanofiles-palette-header")
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .child(mode_tabs)
        .child(input_row)
}

fn build_mode_tabs<S, F>(
    effective_mode: FilesPaletteMode,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, FilesPaletteEvent) + Clone + 'static,
{
    let pal = theme.palette();
    let mut track = row()
        .key("nanofiles-palette-mode-tabs")
        .role("tablist")
        .label(s.palette_mode_location)
        .h(24.0)
        .padding(2.0)
        .gap(2.0)
        .radius(8.0)
        .continuous_corners()
        .center_y()
        .fill(colors.search_scope_track_bg);

    for (mode, key, label, glyph) in [
        (
            FilesPaletteMode::Location,
            "nanofiles-palette-tab-location",
            s.palette_mode_location,
            &MacIcon::FOLDER,
        ),
        (
            FilesPaletteMode::Command,
            "nanofiles-palette-tab-command",
            s.palette_mode_command,
            &MacIcon::TERMINAL,
        ),
    ] {
        let active = mode == effective_mode;
        let fg = if active {
            colors.search_scope_active_fg
        } else {
            pal.label_secondary
        };
        let cb = on_event.clone();
        track = track.child(
            row()
                .key(key)
                .role("tab")
                .label(label)
                .h(20.0)
                .px(9.0)
                .gap(5.0)
                .radius(6.0)
                .continuous_corners()
                .center_y()
                .fill(if active {
                    colors.search_scope_active_bg
                } else {
                    Color::TRANSPARENT
                })
                .hover(if active {
                    colors.search_scope_active_bg
                } else {
                    colors.palette_row_hover_bg
                })
                .hit()
                .no_window_drag()
                .on_press(move |st: &mut S| cb(st, FilesPaletteEvent::SetMode(mode)))
                .child(icon(glyph, 11.5).color(fg).a11y_hidden())
                .child(
                    text(label)
                        .font(TextStyle::new(11.5, if active { 600.0 } else { 500.0 }))
                        .color(fg),
                ),
        );
    }

    row()
        .w_full()
        .center_y()
        .child(track)
        .child(spacer())
        .child(
            text(if effective_mode == FilesPaletteMode::Location {
                "Ctrl+P"
            } else {
                "Ctrl+Shift+P"
            })
            .font(TextStyle::new(10.5, 500.0))
            .color(pal.label_tertiary),
        )
}

fn build_palette_list<S, F>(
    visible: &[(usize, &FilesPaletteEntry)],
    active_idx: usize,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, FilesPaletteEvent) + Clone + 'static,
{
    let pal = theme.palette();

    if visible.is_empty() {
        return col()
            .key("nanofiles-palette-empty")
            .w_full()
            .h(120.0)
            .gap(6.0)
            .center()
            .child(
                icon(&MacIcon::SEARCH, 22.0)
                    .color(pal.label_tertiary)
                    .a11y_hidden(),
            )
            .child(
                text(s.palette_empty)
                    .font(TextStyle::new(12.5, 480.0))
                    .color(pal.label_secondary),
            );
    }

    let mut list = col()
        .key("nanofiles-palette-list")
        .role("listbox")
        .label(s.palette_mode_location)
        .w_full()
        .padding(6.0)
        .gap(2.0);

    for (row_idx, (_, entry)) in visible.iter().enumerate() {
        list = list.child(build_palette_row(
            row_idx,
            entry,
            row_idx == active_idx,
            s,
            theme,
            colors,
            on_event.clone(),
        ));
    }

    list
}

fn build_palette_row<S, F>(
    row_idx: usize,
    entry: &FilesPaletteEntry,
    selected: bool,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, FilesPaletteEvent) + Clone + 'static,
{
    let pal = theme.palette();
    let badge = if entry.category_badge.is_empty() {
        entry.category.default_badge(s)
    } else {
        entry.category_badge.as_str()
    };
    let fg_primary = if selected {
        colors.palette_row_selected_fg
    } else {
        pal.label_primary
    };
    let fg_secondary = if selected {
        colors.palette_row_selected_fg.alpha(0.84)
    } else {
        pal.label_secondary
    };
    let entry_owned = entry.clone();
    let press_cb = on_event.clone();
    let hover_cb = on_event;

    let mut item = row()
        .key(format!("nanofiles-palette-row-{row_idx}-{}", entry.id))
        .role("option")
        .label(&entry.title)
        .w_full()
        .h(PALETTE_ROW_HEIGHT_DIP)
        .px(10.0)
        .gap(10.0)
        .radius(8.0)
        .continuous_corners()
        .center_y()
        .fill(if selected {
            colors.palette_row_selected_bg
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected {
            colors.palette_row_selected_bg
        } else {
            colors.palette_row_hover_bg
        })
        .hit()
        .no_window_drag()
        .on_hover(move |st: &mut S| hover_cb(st, FilesPaletteEvent::SelectIndex(row_idx)))
        .on_press(move |st: &mut S, tx: &mut Tx| {
            press_cb(st, FilesPaletteEvent::ConfirmEntry(entry_owned.clone()));
            tx.focus("nanofiles-root", false);
        })
        .child(
            icon(entry.category.icon(), 15.0)
                .color(if selected {
                    colors.palette_row_selected_fg
                } else {
                    theme.accent_color()
                })
                .a11y_hidden(),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(&entry.title)
                        .font(TextStyle::new(13.0, if selected { 600.0 } else { 520.0 }))
                        .color(fg_primary)
                        .truncate(),
                )
                .child(
                    text(&entry.subtitle)
                        .font(TextStyle::new(11.0, 430.0))
                        .color(fg_secondary)
                        .truncate(),
                ),
        )
        .child(
            row()
                .h(18.0)
                .px(6.0)
                .radius(5.0)
                .center()
                .fill(if selected {
                    Color::WHITE.alpha(0.22)
                } else {
                    colors.palette_badge_bg
                })
                .child(
                    text(badge)
                        .font(TextStyle::new(10.0, 580.0))
                        .color(if selected {
                            colors.palette_row_selected_fg
                        } else {
                            colors.palette_badge_fg
                        }),
                ),
        );

    if let Some(hint) = &entry.shortcut_hint
        && !hint.is_empty()
    {
        item = item.child(build_keycap(hint, selected, theme, colors));
    }

    item
}

fn build_palette_footer(s: &FilesStrings, theme: &MacTheme, colors: &FilesColors) -> El {
    let pal = theme.palette();
    row()
        .key("nanofiles-palette-footer")
        .w_full()
        .h(30.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .child(footer_hint("↑↓", s.palette_hint_navigate, pal.label_tertiary, theme, colors))
        .child(footer_hint("↵", s.palette_hint_confirm, pal.label_tertiary, theme, colors))
        .child(footer_hint(">", s.palette_hint_switch_cmd, pal.label_tertiary, theme, colors))
        .child(spacer())
        .child(footer_hint("Esc", s.palette_hint_close, pal.label_tertiary, theme, colors))
}

fn footer_hint(
    keys: &str,
    label: &str,
    label_color: Color,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    row()
        .gap(4.0)
        .center_y()
        .child(build_keycap(keys, false, theme, colors))
        .child(text(label).font(TextStyle::new(10.5, 460.0)).color(label_color))
}

fn build_keycap(
    keys: &str,
    selected: bool,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    row()
        .h(18.0)
        .px(5.0)
        .radius(4.5)
        .center()
        .fill(if selected {
            Color::WHITE.alpha(0.20)
        } else {
            colors.palette_shortcut_bg
        })
        .border(
            theme.hairline_dip(),
            if selected {
                Color::WHITE.alpha(0.38)
            } else {
                colors.palette_shortcut_border
            },
        )
        .child(
            text(keys)
                .font(TextStyle::new(10.0, 560.0))
                .color(if selected {
                    colors.palette_row_selected_fg
                } else {
                    colors.palette_shortcut_fg
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_ui::colors::files_colors;

    fn sample_entries() -> Vec<FilesPaletteEntry> {
        vec![
            FilesPaletteEntry {
                id: "loc-docs".to_owned(),
                title: "文档".to_owned(),
                subtitle: "C:\\Users\\Demo\\Documents".to_owned(),
                category_badge: "书签".to_owned(),
                shortcut_hint: None,
                category: FilesPaletteCategory::Bookmark,
                payload: FilesPalettePayload::NavigatePath("C:\\Users\\Demo\\Documents".to_owned()),
            },
            FilesPaletteEntry {
                id: "loc-repo".to_owned(),
                title: "NanoDock".to_owned(),
                subtitle: "C:\\Projects\\NanoDock".to_owned(),
                category_badge: "最近".to_owned(),
                shortcut_hint: None,
                category: FilesPaletteCategory::Recent,
                payload: FilesPalettePayload::NavigatePath("C:\\Projects\\NanoDock".to_owned()),
            },
            FilesPaletteEntry {
                id: "cmd-new-tab".to_owned(),
                title: "新建标签页".to_owned(),
                subtitle: "New Tab".to_owned(),
                category_badge: "命令".to_owned(),
                shortcut_hint: Some("Ctrl+T".to_owned()),
                category: FilesPaletteCategory::Command,
                payload: FilesPalettePayload::RunCommand("tab.new".to_owned()),
            },
            FilesPaletteEntry {
                id: "cmd-batch-rename".to_owned(),
                title: "批量重命名".to_owned(),
                subtitle: "Batch Rename".to_owned(),
                category_badge: "命令".to_owned(),
                shortcut_hint: Some("F2".to_owned()),
                category: FilesPaletteCategory::Command,
                payload: FilesPalettePayload::RunCommand("file.batch_rename".to_owned()),
            },
        ]
    }

    #[test]
    fn ranking_supports_fuzzy_pinyin_and_command_prefix() {
        let entries = sample_entries();

        // Prefix & subsequence fuzzy matching
        let hits = rank_palette_entries(&entries, "ndock");
        assert_eq!(hits.first().map(|(idx, _)| *idx), Some(1));

        // Chinese Pinyin initials matching
        let py_hits = rank_palette_entries(&entries, "wd");
        assert_eq!(py_hits.first().map(|(idx, _)| *idx), Some(0));

        // Leading `>` auto-switches to Command mode and filters only commands
        let cmd_hits = rank_palette_entries(&entries, "> bren");
        assert_eq!(cmd_hits.len(), 1);
        assert_eq!(cmd_hits[0].0, 3);
    }

    #[test]
    fn palette_state_and_overlay_render_all_theme_variants() {
        let mut palette = FilesPaletteState::default();
        palette.open_with(FilesPaletteMode::Location, sample_entries());
        palette.move_selection(-1, 2);
        assert_eq!(palette.active_index, 1);

        palette.set_query("> tab".to_owned());
        assert_eq!(
            palette.effective_mode_and_filter(),
            (FilesPaletteMode::Command, "tab")
        );

        for (dark, rt) in [(false, false), (true, false), (false, true), (true, true)] {
            let theme = MacTheme {
                dark,
                reduce_transparency: rt,
                ..Default::default()
            };
            let colors = files_colors(dark, rt);
            let el = build_palette_overlay(
                &palette,
                UiLocale::ZhCn,
                &theme,
                &colors,
                |st: &mut FilesPaletteState| &mut st.input_edit,
                |_st: &mut FilesPaletteState, _ev| {},
            );
            assert!(el.is_some());
        }
    }
}
