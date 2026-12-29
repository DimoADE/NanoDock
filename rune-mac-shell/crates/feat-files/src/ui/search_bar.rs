//! Liquid Glass search scope bar, 8-category filter chips, visual filter token capsules,
//! quick-filter DSL insertion strip, and similar-results fallback banner (`SR-P0-02`, `SR-P1-02`).

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, TextStyle, col, el, icon, row, spacer, text};

use shell_ui::UiLocale;
use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

/// Active search scope segmented toggle (`CurrentFolder` / `CurrentLevelOnly` / `ThisPc`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchScope {
    /// Recursive search inside the currently active folder tree.
    #[default]
    CurrentFolder,
    /// Non-recursive search limited to immediate children of the active folder.
    CurrentLevelOnly,
    /// Instant index-backed whole-PC search across all indexed volumes.
    ThisPc,
}

impl SearchScope {
    /// Canonical left-to-right display order for the scope segmented control.
    pub const ALL: [Self; 3] = [Self::CurrentFolder, Self::CurrentLevelOnly, Self::ThisPc];

    /// Stable element key suffix for this scope segment.
    #[must_use]
    pub const fn key_suffix(self) -> &'static str {
        match self {
            Self::CurrentFolder => "current-tree",
            Self::CurrentLevelOnly => "current-level",
            Self::ThisPc => "this-pc",
        }
    }

    /// Localized display label for this scope segment.
    #[must_use]
    pub const fn label(self, s: &FilesStrings) -> &'static str {
        match self {
            Self::CurrentFolder => s.search_scope_current_tree,
            Self::CurrentLevelOnly => s.search_scope_current_only,
            Self::ThisPc => s.search_scope_this_pc,
        }
    }
}

/// Eight-category quick filter chip bar aligned with NanoSearch & Everything presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SearchCategoryFilter {
    #[default]
    All,
    Folders,
    Documents,
    Images,
    Videos,
    Audio,
    Archives,
    Apps,
}

impl SearchCategoryFilter {
    /// Canonical display order of all 8 quick category filter chips.
    pub const ALL: [Self; 8] = [
        Self::All,
        Self::Folders,
        Self::Documents,
        Self::Images,
        Self::Videos,
        Self::Audio,
        Self::Archives,
        Self::Apps,
    ];

    /// Stable element key suffix for this category chip.
    #[must_use]
    pub const fn key_suffix(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Folders => "folders",
            Self::Documents => "documents",
            Self::Images => "images",
            Self::Videos => "videos",
            Self::Audio => "audio",
            Self::Archives => "archives",
            Self::Apps => "apps",
        }
    }

    /// Localized display label for this category chip.
    #[must_use]
    pub const fn label(self, s: &FilesStrings) -> &'static str {
        match self {
            Self::All => s.search_cat_all,
            Self::Folders => s.search_cat_folders,
            Self::Documents => s.search_cat_documents,
            Self::Images => s.search_cat_images,
            Self::Videos => s.search_cat_videos,
            Self::Audio => s.search_cat_audio,
            Self::Archives => s.search_cat_archives,
            Self::Apps => s.search_cat_apps,
        }
    }

    /// Pure vector `MacIcon` paired with this category chip.
    #[must_use]
    pub const fn icon(self) -> &'static Icon {
        match self {
            Self::All => &MacIcon::SEARCH,
            Self::Folders => &MacIcon::FOLDER,
            Self::Documents => &MacIcon::DOC,
            Self::Images => &MacIcon::PHOTO,
            Self::Videos => &MacIcon::FILM,
            Self::Audio => &MacIcon::MUSIC_NOTE,
            Self::Archives => &MacIcon::ARCHIVE_BOX,
            Self::Apps => &MacIcon::APP_GRID,
        }
    }
}

/// Semantic kind of a parsed visual search filter token capsule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SearchTokenKind {
    Extension,
    Size,
    DateModified,
    Content,
    Category,
    Path,
    Regex,
    Custom,
}

/// Single parsed visual search filter token displayed as a removable capsule (`×`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchFilterToken {
    /// Stable identifier used when removing this token.
    pub id: String,
    /// Semantic token category for icon & tooltip presentation.
    pub kind: SearchTokenKind,
    /// Concise user-facing display label (e.g. `"ext:pdf"`, `"> 10 MB"`).
    pub label: String,
    /// Raw query fragment to strip from the search box when removed.
    pub raw_fragment: String,
}

/// One-click graphical quick-filter presets inserted into the query DSL.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QuickFilterPreset {
    PdfOnly,
    LargeOver10Mb,
    ModifiedThisWeek,
    SearchContent,
    FoldersOnly,
}

impl QuickFilterPreset {
    /// Canonical display order inside the quick-filter dropdown strip.
    pub const ALL: [Self; 5] = [
        Self::PdfOnly,
        Self::LargeOver10Mb,
        Self::ModifiedThisWeek,
        Self::SearchContent,
        Self::FoldersOnly,
    ];

    /// Query DSL snippet inserted when the user clicks this preset.
    #[must_use]
    pub const fn dsl_snippet(self) -> &'static str {
        match self {
            Self::PdfOnly => "ext:pdf",
            Self::LargeOver10Mb => "size:>10mb",
            Self::ModifiedThisWeek => "dm:thisweek",
            Self::SearchContent => "content:",
            Self::FoldersOnly => "folder:",
        }
    }

    /// Stable element key suffix for this preset chip.
    #[must_use]
    pub const fn key_suffix(self) -> &'static str {
        match self {
            Self::PdfOnly => "pdf",
            Self::LargeOver10Mb => "size-10mb",
            Self::ModifiedThisWeek => "dm-week",
            Self::SearchContent => "content",
            Self::FoldersOnly => "folders",
        }
    }

    /// Localized label for this preset chip.
    #[must_use]
    pub const fn label(self, s: &FilesStrings) -> &'static str {
        match self {
            Self::PdfOnly => s.search_filter_pdf,
            Self::LargeOver10Mb => s.search_filter_large_10mb,
            Self::ModifiedThisWeek => s.search_filter_this_week,
            Self::SearchContent => s.search_filter_content,
            Self::FoldersOnly => s.search_filter_folders,
        }
    }
}

/// Pure, state-decoupled rendering properties for [`build_search_bar`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilesSearchBarProps<'a> {
    pub scope: SearchScope,
    pub category: SearchCategoryFilter,
    pub tokens: &'a [SearchFilterToken],
    pub use_regex: bool,
    pub match_case: bool,
    pub is_similar_fallback: bool,
    pub is_streaming: bool,
    pub filter_menu_open: bool,
    pub can_save_smart_folder: bool,
}

/// Semantic user interaction events emitted by [`build_search_bar`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilesSearchBarEvent {
    SetScope(SearchScope),
    SetCategory(SearchCategoryFilter),
    ToggleRegex,
    ToggleMatchCase,
    ToggleFilterMenu,
    InsertQuickFilter(String),
    RemoveToken(String),
    SaveSmartFolder,
}

/// Builds the complete macOS Liquid Glass search scope & filter extension bar.
///
/// Intended to be mounted directly beneath the command bar whenever search is active or the
/// search input is non-empty. All state updates are routed cleanly via `on_event`.
pub fn build_search_bar<S, F>(
    props: &FilesSearchBarProps<'_>,
    locale: UiLocale,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, FilesSearchBarEvent) + Clone + 'static,
{
    let s = files_strings(locale);
    let hairline = theme.hairline_dip();

    let mut container = col()
        .key("nanofiles-search-bar")
        .role("region")
        .label(s.search_placeholder)
        .w_full()
        .fill(colors.search_bar_bg)
        .child(build_primary_scope_row(props, s, theme, colors, on_event.clone()));

    if props.filter_menu_open {
        container = container.child(build_quick_filter_strip(s, theme, colors, on_event.clone()));
    }

    container = container.child(build_category_and_tokens_row(
        props,
        s,
        theme,
        colors,
        on_event,
    ));

    if props.is_similar_fallback {
        container = container.child(build_similar_fallback_banner(locale, theme, colors));
    }

    container.child(
        el().w_full()
            .h(hairline)
            .fill(colors.hairline)
            .a11y_hidden(),
    )
}

/// Builds the lightweight amber Liquid Glass "similar results fallback" status banner (`SR-P1-03`).
pub fn build_similar_fallback_banner(
    locale: UiLocale,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let s = files_strings(locale);
    let hairline = theme.hairline_dip();
    row()
        .key("nanofiles-search-similar-banner")
        .role("status")
        .label(s.search_similar_banner)
        .w_full()
        .px(12.0)
        .py(5.0)
        .gap(6.0)
        .center_y()
        .fill(colors.search_similar_bg)
        .border(hairline, colors.search_similar_border)
        .child(
            icon(&MacIcon::SPARKLES, 12.5)
                .color(colors.search_similar_fg)
                .a11y_hidden(),
        )
        .child(
            text(s.search_similar_banner)
                .font(TextStyle::new(11.5, 520.0))
                .color(colors.search_similar_fg)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
}

fn build_primary_scope_row<S, F>(
    props: &FilesSearchBarProps<'_>,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, FilesSearchBarEvent) + Clone + 'static,
{
    let palette = theme.palette();
    let scope_pills = build_scope_segmented(props.scope, s, theme, colors, on_event.clone());

    let mut controls = row()
        .key("nanofiles-search-primary-row")
        .w_full()
        .h(34.0)
        .px(12.0)
        .gap(6.0)
        .center_y()
        .child(scope_pills)
        .child(spacer());

    if props.is_streaming {
        controls = controls.child(
            row()
                .key("nanofiles-search-streaming-pill")
                .h(22.0)
                .px(8.0)
                .gap(4.0)
                .radius(11.0)
                .center_y()
                .fill(colors.status_pill_bg)
                .child(
                    icon(&MacIcon::REFRESH, 10.5)
                        .color(theme.accent_color())
                        .a11y_hidden(),
                )
                .child(
                    text(s.search_streaming_hint)
                        .font(TextStyle::new(10.5, 520.0))
                        .color(palette.label_secondary),
                ),
        );
    }

    let regex_cb = on_event.clone();
    let case_cb = on_event.clone();
    let filter_cb = on_event.clone();

    controls
        .child(build_option_toggle(
            "nanofiles-search-opt-regex",
            &MacIcon::REGEX,
            s.search_opt_regex,
            props.use_regex,
            theme,
            colors,
            move |st: &mut S| regex_cb(st, FilesSearchBarEvent::ToggleRegex),
        ))
        .child(build_option_toggle(
            "nanofiles-search-opt-case",
            &MacIcon::CASE_SENSITIVE,
            s.search_opt_case,
            props.match_case,
            theme,
            colors,
            move |st: &mut S| case_cb(st, FilesSearchBarEvent::ToggleMatchCase),
        ))
        .child(build_quick_filter_trigger(
            props.filter_menu_open,
            s,
            theme,
            colors,
            move |st: &mut S| filter_cb(st, FilesSearchBarEvent::ToggleFilterMenu),
        ))
        .child(build_save_smart_folder_button(
            props.can_save_smart_folder,
            s,
            theme,
            colors,
            on_event,
        ))
}

fn build_scope_segmented<S, F>(
    active_scope: SearchScope,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, FilesSearchBarEvent) + Clone + 'static,
{
    let palette = theme.palette();
    let mut track = row()
        .key("nanofiles-search-scope-group")
        .role("tablist")
        .label(s.search_placeholder)
        .h(24.0)
        .padding(2.0)
        .gap(2.0)
        .radius(8.0)
        .continuous_corners()
        .center_y()
        .fill(colors.search_scope_track_bg)
        .no_window_drag();

    for scope in SearchScope::ALL {
        let selected = scope == active_scope;
        let label = scope.label(s);
        let cb = on_event.clone();
        let seg = row()
            .key(format!("nanofiles-search-scope-{}", scope.key_suffix()))
            .role("tab")
            .label(label)
            .help(label)
            .h(20.0)
            .px(8.0)
            .radius(6.0)
            .continuous_corners()
            .center()
            .fill(if selected {
                colors.search_scope_active_bg
            } else {
                Color::TRANSPARENT
            })
            .hover(if selected {
                colors.search_scope_active_bg
            } else {
                colors.search_option_hover_bg
            })
            .hit()
            .no_window_drag()
            .on_press(move |st: &mut S| cb(st, FilesSearchBarEvent::SetScope(scope)))
            .child(
                text(label)
                    .font(TextStyle::new(11.5, if selected { 600.0 } else { 480.0 }))
                    .color(if selected {
                        colors.search_scope_active_fg
                    } else {
                        palette.label_secondary
                    }),
            );
        track = track.child(seg);
    }

    track
}

fn build_option_toggle<S>(
    key: &'static str,
    glyph: &'static Icon,
    label: &'static str,
    active: bool,
    theme: &MacTheme,
    colors: &FilesColors,
    on_press: impl Fn(&mut S) + 'static,
) -> El
where
    S: 'static,
{
    let palette = theme.palette();
    let hairline = theme.hairline_dip();
    let fg = if active {
        colors.search_option_active_fg
    } else {
        palette.label_secondary
    };

    row()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .size(26.0, 22.0)
        .radius(6.0)
        .continuous_corners()
        .center()
        .fill(if active {
            colors.search_option_active_bg
        } else {
            colors.search_option_bg
        })
        .border(
            hairline,
            if active {
                colors.search_option_active_border
            } else {
                colors.search_chip_border
            },
        )
        .hover(if active {
            colors.search_option_active_bg
        } else {
            colors.search_option_hover_bg
        })
        .hit()
        .no_window_drag()
        .on_press(on_press)
        .child(icon(glyph, 12.5).color(fg).a11y_hidden())
}

fn build_quick_filter_trigger<S>(
    open: bool,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_press: impl Fn(&mut S) + 'static,
) -> El
where
    S: 'static,
{
    let palette = theme.palette();
    let hairline = theme.hairline_dip();
    let fg = if open {
        colors.search_option_active_fg
    } else {
        palette.label_primary
    };

    row()
        .key("nanofiles-search-filter-trigger")
        .role("button")
        .label(s.search_quick_filter)
        .help(s.search_quick_filter)
        .h(22.0)
        .px(8.0)
        .gap(4.0)
        .radius(6.0)
        .continuous_corners()
        .center_y()
        .fill(if open {
            colors.search_option_active_bg
        } else {
            colors.search_option_bg
        })
        .border(
            hairline,
            if open {
                colors.search_option_active_border
            } else {
                colors.search_chip_border
            },
        )
        .hover(if open {
            colors.search_option_active_bg
        } else {
            colors.search_option_hover_bg
        })
        .hit()
        .no_window_drag()
        .on_press(on_press)
        .child(icon(&MacIcon::FILTER_FUNNEL, 11.5).color(fg).a11y_hidden())
        .child(
            text(s.search_quick_filter)
                .font(TextStyle::new(11.5, if open { 600.0 } else { 500.0 }))
                .color(fg),
        )
        .child(icon(&MacIcon::CHEVRON_DOWN, 8.5).color(fg).a11y_hidden())
}

fn build_save_smart_folder_button<S, F>(
    enabled: bool,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, FilesSearchBarEvent) + Clone + 'static,
{
    let palette = theme.palette();
    let hairline = theme.hairline_dip();
    let fg = if enabled {
        theme.accent_color()
    } else {
        palette.label_tertiary
    };

    let btn = row()
        .key("nanofiles-search-save-smart-folder")
        .role("button")
        .label(s.smart_folder_save)
        .help(s.smart_folder_save)
        .h(22.0)
        .px(8.0)
        .gap(4.0)
        .radius(6.0)
        .continuous_corners()
        .center_y()
        .fill(colors.search_option_bg)
        .border(hairline, colors.search_chip_border)
        .no_window_drag()
        .child(icon(&MacIcon::STAR, 11.5).color(fg).a11y_hidden())
        .child(
            text(s.smart_folder_save)
                .font(TextStyle::new(11.0, 520.0))
                .color(fg),
        );

    if enabled {
        btn.hover(colors.search_option_hover_bg)
            .hit()
            .on_press(move |st: &mut S| on_event(st, FilesSearchBarEvent::SaveSmartFolder))
    } else {
        btn.opacity(0.42).inert()
    }
}

fn build_quick_filter_strip<S, F>(
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, FilesSearchBarEvent) + Clone + 'static,
{
    let palette = theme.palette();
    let hairline = theme.hairline_dip();
    let mut strip = row()
        .key("nanofiles-search-quick-filter-menu")
        .role("menu")
        .label(s.search_quick_filter)
        .w_full()
        .px(12.0)
        .py(5.0)
        .gap(6.0)
        .wrap()
        .center_y()
        .fill(colors.search_scope_track_bg)
        .border(hairline, colors.hairline);

    for preset in QuickFilterPreset::ALL {
        let label = preset.label(s);
        let snippet = preset.dsl_snippet();
        let cb = on_event.clone();
        strip = strip.child(
            row()
                .key(format!("nanofiles-search-qf-{}", preset.key_suffix()))
                .role("menuitem")
                .label(label)
                .help(snippet)
                .h(22.0)
                .px(8.0)
                .gap(5.0)
                .radius(6.0)
                .continuous_corners()
                .center_y()
                .fill(colors.search_chip_bg)
                .border(hairline, colors.search_chip_border)
                .hover(colors.search_chip_hover_bg)
                .hit()
                .no_window_drag()
                .on_press(move |st: &mut S| {
                    cb(st, FilesSearchBarEvent::InsertQuickFilter(snippet.to_owned()));
                })
                .child(
                    text(label)
                        .font(TextStyle::new(11.0, 540.0))
                        .color(palette.label_primary),
                )
                .child(
                    text(snippet)
                        .font(TextStyle::new(10.5, 460.0))
                        .color(colors.search_token_fg),
                ),
        );
    }

    strip
}

fn build_category_and_tokens_row<S, F>(
    props: &FilesSearchBarProps<'_>,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, FilesSearchBarEvent) + Clone + 'static,
{
    let palette = theme.palette();
    let hairline = theme.hairline_dip();

    let mut chips = row()
        .key("nanofiles-search-category-row")
        .role("tablist")
        .label(s.filters)
        .w_full()
        .px(12.0)
        .py(5.0)
        .gap(5.0)
        .wrap()
        .center_y();

    for cat in SearchCategoryFilter::ALL {
        let active = cat == props.category;
        let label = cat.label(s);
        let fg = if active {
            colors.search_chip_active_fg
        } else {
            palette.label_primary
        };
        let cb = on_event.clone();
        chips = chips.child(
            row()
                .key(format!("nanofiles-search-cat-{}", cat.key_suffix()))
                .role("tab")
                .label(label)
                .help(label)
                .h(22.0)
                .px(8.0)
                .gap(4.0)
                .radius(11.0)
                .center_y()
                .fill(if active {
                    colors.search_chip_active_bg
                } else {
                    colors.search_chip_bg
                })
                .border(
                    hairline,
                    if active {
                        colors.search_chip_active_border
                    } else {
                        colors.search_chip_border
                    },
                )
                .hover(if active {
                    colors.search_chip_active_bg
                } else {
                    colors.search_chip_hover_bg
                })
                .hit()
                .no_window_drag()
                .on_press(move |st: &mut S| cb(st, FilesSearchBarEvent::SetCategory(cat)))
                .child(icon(cat.icon(), 11.0).color(fg).a11y_hidden())
                .child(
                    text(label)
                        .font(TextStyle::new(11.0, if active { 600.0 } else { 480.0 }))
                        .color(fg),
                ),
        );
    }

    if props.tokens.is_empty() {
        return chips;
    }

    let mut token_row = row()
        .key("nanofiles-search-tokens-row")
        .w_full()
        .px(12.0)
        .pb(6.0)
        .gap(5.0)
        .wrap()
        .center_y();

    for (idx, token) in props.tokens.iter().enumerate() {
        token_row = token_row.child(build_token_pill(
            idx,
            token,
            s,
            theme,
            colors,
            on_event.clone(),
        ));
    }

    col()
        .key("nanofiles-search-cat-and-tokens")
        .w_full()
        .child(chips)
        .child(token_row)
}

fn build_token_pill<S, F>(
    idx: usize,
    token: &SearchFilterToken,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, FilesSearchBarEvent) + Clone + 'static,
{
    let hairline = theme.hairline_dip();
    let token_id = token.id.clone();
    let remove_label = format!("{} {}", s.search_token_remove, token.label);

    row()
        .key(format!("nanofiles-search-token-{idx}-{}", token.id))
        .h(22.0)
        .pl(8.0)
        .pr(4.0)
        .gap(4.0)
        .radius(11.0)
        .center_y()
        .fill(colors.search_token_bg)
        .border(hairline, colors.search_token_border)
        .no_window_drag()
        .child(
            text(&token.label)
                .font(TextStyle::new(11.0, 560.0))
                .color(colors.search_token_fg),
        )
        .child(
            el().key(format!("nanofiles-search-token-rm-{idx}-{}", token.id))
                .role("button")
                .label(remove_label)
                .help(s.search_token_remove)
                .size(16.0, 16.0)
                .radius(8.0)
                .center()
                .hover(colors.search_token_close_hover_bg)
                .hit()
                .no_window_drag()
                .on_press(move |st: &mut S| {
                    on_event(st, FilesSearchBarEvent::RemoveToken(token_id.clone()));
                })
                .child(
                    icon(&MacIcon::XMARK, 9.5)
                        .color(colors.search_token_fg)
                        .a11y_hidden(),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_ui::colors::files_colors;

    #[test]
    fn quick_filter_presets_emit_expected_dsl_snippets() {
        assert_eq!(QuickFilterPreset::PdfOnly.dsl_snippet(), "ext:pdf");
        assert_eq!(QuickFilterPreset::LargeOver10Mb.dsl_snippet(), "size:>10mb");
        assert_eq!(
            QuickFilterPreset::ModifiedThisWeek.dsl_snippet(),
            "dm:thisweek"
        );
        assert_eq!(QuickFilterPreset::SearchContent.dsl_snippet(), "content:");
        assert_eq!(QuickFilterPreset::FoldersOnly.dsl_snippet(), "folder:");
    }

    #[test]
    fn search_bar_builds_across_light_dark_and_reduce_transparency() {
        let tokens = vec![
            SearchFilterToken {
                id: "tok-ext".to_owned(),
                kind: SearchTokenKind::Extension,
                label: "ext:pdf".to_owned(),
                raw_fragment: "ext:pdf".to_owned(),
            },
            SearchFilterToken {
                id: "tok-size".to_owned(),
                kind: SearchTokenKind::Size,
                label: "> 10 MB".to_owned(),
                raw_fragment: "size:>10mb".to_owned(),
            },
        ];
        let props = FilesSearchBarProps {
            scope: SearchScope::ThisPc,
            category: SearchCategoryFilter::Documents,
            tokens: &tokens,
            use_regex: true,
            match_case: false,
            is_similar_fallback: true,
            is_streaming: true,
            filter_menu_open: true,
            can_save_smart_folder: true,
        };

        for (dark, rt) in [(false, false), (true, false), (false, true), (true, true)] {
            let theme = MacTheme {
                dark,
                reduce_transparency: rt,
                ..Default::default()
            };
            let colors = files_colors(dark, rt);
            let _tree = build_search_bar(
                &props,
                UiLocale::ZhCn,
                &theme,
                &colors,
                |_st: &mut (), _ev| {},
            );
        }
    }
}
