//! Liquid Glass Properties & Streaming Hash Verification modal overlay (`OP-P2-01`).

use macos_kit::MacTheme;
use macos_kit::controls::{ButtonRole, MacButton, MacProgressBar, ProgressBarSize};
use macos_kit::icons::MacIcon;
use macos_kit::materials::{
    ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass_with_spec,
};
use macos_kit::tokens::{ControlSize, GlassTier, MacTextStyleExt, MacTypography};
use rune::{
    Color, El, Family, Icon, Key, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, icon,
    row, spacer, text, text_input,
};

use shell_ui::UiLocale;
use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

/// Default modal width in DIPs for the Properties & Hash window.
pub const PROPERTIES_MODAL_WIDTH_DIP: f32 = 520.0;

const MODAL_RADIUS_DIP: f32 = 16.0;
const CARD_RADIUS_DIP: f32 = 10.0;
const LABEL_WIDTH_DIP: f32 = 104.0;

/// Kind of selection inspected by [`PropertiesModalView`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PropertiesTargetKind {
    #[default]
    File,
    Folder,
    Multiple,
}

impl PropertiesTargetKind {
    const fn icon(self) -> &'static Icon {
        match self {
            Self::File => &MacIcon::DOC,
            Self::Folder => &MacIcon::FOLDER,
            Self::Multiple => &MacIcon::APP_GRID,
        }
    }
}

/// Supported streaming cryptographic hash algorithms in the Properties modal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PropertiesHashAlgorithm {
    #[default]
    Sha256,
    Blake3,
    Md5,
}

impl PropertiesHashAlgorithm {
    /// Canonical left-to-right display order for algorithm tabs.
    pub const ALL: [Self; 3] = [Self::Sha256, Self::Blake3, Self::Md5];

    /// Display title for the algorithm tab.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sha256 => "SHA-256",
            Self::Blake3 => "BLAKE3",
            Self::Md5 => "MD5",
        }
    }

    /// Stable key suffix for the algorithm tab.
    #[must_use]
    pub const fn key_suffix(self) -> &'static str {
        match self {
            Self::Sha256 => "sha256",
            Self::Blake3 => "blake3",
            Self::Md5 => "md5",
        }
    }
}

/// Outcome of comparing a computed digest with a user-supplied expected hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HashCompareResult {
    Matched,
    Mismatched,
}

/// Standard Windows file attribute flags shown as pills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PropertiesAttributes {
    pub read_only: bool,
    pub hidden: bool,
    pub system: bool,
}

/// Streaming hash verification state inside [`PropertiesModalView`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PropertiesHashView {
    pub algorithm: PropertiesHashAlgorithm,
    pub computing: bool,
    pub progress: f32,
    pub digest: Option<String>,
    pub expected_hash: String,
    pub copied_feedback: bool,
    pub error: Option<String>,
}

/// Self-contained view model for [`build_properties_overlay`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PropertiesModalView {
    pub visible: bool,
    pub target_kind: PropertiesTargetKind,
    pub display_name: String,
    pub kind_label: String,
    pub location: String,
    pub file_count: usize,
    pub folder_count: usize,
    pub total_size_label: String,
    pub size_on_disk_label: String,
    pub link_target: Option<String>,
    pub created_label: String,
    pub modified_label: String,
    pub accessed_label: String,
    pub attributes: PropertiesAttributes,
    pub is_online_only: bool,
    pub hash: PropertiesHashView,
}

/// Semantic user interaction events emitted by [`build_properties_overlay`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PropertiesModalEvent {
    Close,
    SelectHashAlgorithm(PropertiesHashAlgorithm),
    StartHash,
    CancelHash,
    CopyHash(String),
    ExpectedHashChanged(String),
    PasteExpectedHash,
    ClearExpectedHash,
    OpenSystemAdvanced,
}

/// Binding for mounting an editable `rune::text_input` inside [`build_properties_overlay_with_input`].
pub struct PropertiesExpectedHashInput<'a, S> {
    pub edit: &'a TextEdit,
    pub lens: fn(&mut S) -> &mut TextEdit,
}

struct PropertiesShellCtx<'a> {
    props: &'a PropertiesModalView,
    win_w: f32,
    win_h: f32,
    theme: &'a MacTheme,
    colors: &'a FilesColors,
    strings: &'a FilesStrings,
}

/// Normalizes a hex digest string by stripping whitespace, hyphens, colons, and an optional
/// `0x`/`0X` prefix, then lowercasing ASCII characters.
#[must_use]
pub fn normalize_hash_hex(raw: &str) -> String {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    stripped
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != ':')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Compares `computed` and `expected` hex digests after normalization.
///
/// Returns `None` if either string normalizes to empty.
#[must_use]
pub fn compare_hash_hex(computed: &str, expected: &str) -> Option<HashCompareResult> {
    let left = normalize_hash_hex(computed);
    let right = normalize_hash_hex(expected);
    if left.is_empty() || right.is_empty() {
        return None;
    }
    Some(if left == right { HashCompareResult::Matched } else { HashCompareResult::Mismatched })
}

/// Builds the centered Liquid Glass Properties & Hash Verification modal overlay.
pub fn build_properties_overlay<S, F>(
    props: &PropertiesModalView,
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
    locale: UiLocale,
    on_event: F,
) -> Option<El>
where
    S: 'static,
    F: Fn(&mut S, PropertiesModalEvent) + Clone + 'static,
{
    if !props.visible {
        return None;
    }
    let s = files_strings(locale);
    let expected = build_static_expected_well(&props.hash.expected_hash, s, theme, colors, on_event.clone());
    let ctx = PropertiesShellCtx { props, win_w, win_h, theme, colors, strings: s };
    Some(build_properties_modal_shell(&ctx, expected, on_event))
}

/// Builds the centered Liquid Glass Properties & Hash modal with an editable `rune::text_input`
/// for pasting or typing the expected hash digest.
pub fn build_properties_overlay_with_input<S, F>(
    props: &PropertiesModalView,
    win_size: (f32, f32),
    theme: &MacTheme,
    colors: &FilesColors,
    locale: UiLocale,
    input: PropertiesExpectedHashInput<'_, S>,
    on_event: F,
) -> Option<El>
where
    S: 'static,
    F: Fn(&mut S, PropertiesModalEvent) + Clone + 'static,
{
    if !props.visible {
        return None;
    }
    let s = files_strings(locale);
    let expected = build_live_expected_well(input.edit, s, theme, colors, input.lens, on_event.clone());
    let ctx = PropertiesShellCtx {
        props,
        win_w: win_size.0,
        win_h: win_size.1,
        theme,
        colors,
        strings: s,
    };
    Some(build_properties_modal_shell(&ctx, expected, on_event))
}

fn build_properties_modal_shell<S, F>(
    ctx: &PropertiesShellCtx<'_>,
    expected_hash_row: El,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, PropertiesModalEvent) + Clone + 'static,
{
    let (props, theme, colors, s) = (ctx.props, ctx.theme, ctx.colors, ctx.strings);
    let hairline = theme.hairline_dip();
    let modal_w = PROPERTIES_MODAL_WIDTH_DIP.min((ctx.win_w - 32.0).max(320.0));
    let body_max_h = (ctx.win_h - 176.0).clamp(200.0, 520.0);

    let scroll_body = col()
        .key("nanofiles-props-body-scroll")
        .w_full().max_h(body_max_h).px(16.0).py(12.0).gap(10.0)
        .scroll(ScrollSpec::default())
        .child(build_general_card(props, s, theme, colors))
        .child(build_timestamps_and_attrs_card(props, s, theme, colors))
        .child(build_hash_card(props, s, theme, colors, expected_hash_row, on_event.clone()));

    let card = col()
        .key("nanofiles-props-card")
        .role("dialog").label(s.props_title)
        .w(modal_w).radius(MODAL_RADIUS_DIP).continuous_corners().clip_rounded(MODAL_RADIUS_DIP)
        .border(1.0, colors.quick_look_border)
        .hit().no_window_drag().on_press(|_: &mut S| {})
        .child(build_props_header(props, s, theme, colors, on_event.clone()))
        .child(el().w_full().h(hairline).fill(colors.hairline).a11y_hidden())
        .child(scroll_body)
        .child(el().w_full().h(hairline).fill(colors.hairline).a11y_hidden())
        .child(build_props_footer(s, theme, on_event.clone()));

    let styled = if theme.reduce_transparency {
        card.fill(colors.quick_look_surface_bg)
    } else {
        apply_liquid_glass_with_spec(card, theme, GlassTier::MediumLarge, MODAL_RADIUS_DIP, None, 1.0)
    };
    let elevated = apply_elevation_shadow_level(styled, theme, ShadowElevation::Popover);

    col()
        .key("nanofiles-props-scrim")
        .w_full().h_full().fill(colors.modal_scrim).center()
        .hit().no_window_drag()
        .on_background_press(move |st: &mut S, tx: &mut Tx| {
            on_event(st, PropertiesModalEvent::Close);
            tx.focus("nanofiles-root", false);
        })
        .child(elevated)
}

fn build_props_header<S, F>(
    props: &PropertiesModalView,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, PropertiesModalEvent) + Clone + 'static,
{
    let palette = theme.palette();
    let title = if props.display_name.is_empty() { s.props_title } else { props.display_name.as_str() };
    let icon_color = match props.target_kind {
        PropertiesTargetKind::Folder => colors.icon_folder,
        PropertiesTargetKind::File => colors.icon_document,
        PropertiesTargetKind::Multiple => theme.accent_color(),
    };

    let mut title_col = col().grow(1.0).shrink().min_w(0.0).gap(2.0).child(
        text(title).font(TextStyle::new(14.0, 620.0)).color(palette.label_primary).truncate(),
    );
    if let Some(badge) = format_item_count_badge(props, s) {
        title_col = title_col.child(
            row().gap(6.0).center_y().child(
                row().key("nanofiles-props-count-badge").h(18.0).px(7.0).radius(9.0).center()
                    .fill(colors.status_pill_bg)
                    .child(text(badge).font(TextStyle::new(10.5, 560.0).tabular_nums()).color(theme.accent_color())),
            ),
        );
    }

    let close_btn = el()
        .key("nanofiles-props-close-x")
        .role("button").label(s.dlg_close).help(s.dlg_close)
        .size(24.0, 24.0).radius(12.0).center().hover(colors.row_hover_bg)
        .hit().no_window_drag()
        .on_press(move |st: &mut S, tx: &mut Tx| {
            on_event(st, PropertiesModalEvent::Close);
            tx.focus("nanofiles-root", false);
        })
        .child(icon(&MacIcon::XMARK, 11.0).color(palette.label_secondary).a11y_hidden());

    row()
        .key("nanofiles-props-header")
        .w_full().px(16.0).py(12.0).gap(10.0).center_y()
        .child(
            row().size(34.0, 34.0).radius(9.0).continuous_corners().center()
                .fill(colors.props_card_bg).border(theme.hairline_dip(), colors.props_card_border)
                .child(icon(props.target_kind.icon(), 18.0).color(icon_color).a11y_hidden()),
        )
        .child(title_col)
        .child(close_btn)
}

fn format_item_count_badge(props: &PropertiesModalView, s: &FilesStrings) -> Option<String> {
    let total = props.file_count.saturating_add(props.folder_count);
    if total == 0 || (props.target_kind == PropertiesTargetKind::File && total <= 1) {
        return None;
    }
    Some(format!(
        "{}: {} {} · {} {}",
        s.props_items_summary,
        props.file_count,
        s.props_files_noun,
        props.folder_count,
        s.props_folders_noun
    ))
}

fn build_general_card(
    props: &PropertiesModalView,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let mut card = section_card("nanofiles-props-general", s.props_general, theme, colors)
        .child(meta_row(s.ql_kind, &props.kind_label, false, theme))
        .child(meta_row(s.props_location, &props.location, false, theme))
        .child(meta_row(s.props_size, &props.total_size_label, true, theme))
        .child(meta_row(s.props_size_on_disk, &props.size_on_disk_label, true, theme));
    if let Some(target) = &props.link_target
        && !target.is_empty()
    {
        card = card.child(meta_row(s.props_link_target, target, false, theme));
    }
    card
}

fn build_timestamps_and_attrs_card(
    props: &PropertiesModalView,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let mut pills = row().gap(6.0).wrap().center_y();
    for (label, enabled) in [
        (s.props_attr_readonly, props.attributes.read_only),
        (s.props_attr_hidden, props.attributes.hidden),
        (s.props_attr_system, props.attributes.system),
    ] {
        pills = pills.child(build_attr_pill(label, enabled, theme, colors));
    }

    section_card("nanofiles-props-timestamps", s.props_attributes, theme, colors)
        .child(meta_row(s.props_created, &props.created_label, true, theme))
        .child(meta_row(s.props_modified, &props.modified_label, true, theme))
        .child(meta_row(s.props_accessed, &props.accessed_label, true, theme))
        .child(
            row().w_full().pt(2.0).gap(10.0).center_y()
                .child(text(s.props_attributes).w(LABEL_WIDTH_DIP).font(TextStyle::new(11.5, 500.0)).color(theme.palette().label_secondary))
                .child(pills),
        )
}

fn build_attr_pill(label: &str, active: bool, theme: &MacTheme, colors: &FilesColors) -> El {
    let palette = theme.palette();
    row()
        .h(20.0).px(8.0).radius(10.0).center()
        .fill(if active { colors.status_pill_bg } else { colors.input_well_bg })
        .border(theme.hairline_dip(), if active { colors.search_option_active_border } else { colors.props_card_border })
        .child(
            text(label)
                .font(TextStyle::new(10.5, if active { 600.0 } else { 460.0 }))
                .color(if active { theme.accent_color() } else { palette.label_tertiary }),
        )
}

fn build_hash_card<S, F>(
    props: &PropertiesModalView,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    expected_hash_row: El,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, PropertiesModalEvent) + Clone + 'static,
{
    let hash = &props.hash;
    let mut card = section_card("nanofiles-props-hash", s.props_hash_title, theme, colors).child(
        row().w_full().gap(8.0).center_y()
            .child(build_hash_algo_tabs(hash.algorithm, s, theme, colors, on_event.clone()))
            .child(spacer())
            .child(build_hash_action_button(props, s, theme, on_event.clone())),
    );

    if props.is_online_only {
        card = card.child(build_online_only_notice(s, theme, colors));
    }
    if hash.computing {
        let progress = hash.progress.is_finite().then_some(hash.progress.clamp(0.0, 1.0));
        card = card.child(
            MacProgressBar::new(progress)
                .key("nanofiles-props-hash-progress")
                .bar_size(ProgressBarSize::Small).width(None).show_percentage(true)
                .build(theme),
        );
    }
    if let Some(err) = &hash.error
        && !err.is_empty()
    {
        card = card.child(
            row().w_full().px(8.0).py(6.0).radius(7.0).gap(6.0).center_y().fill(colors.hash_mismatch_bg)
                .child(icon(&MacIcon::EXCLAMATION_TRIANGLE, 12.0).color(colors.hash_mismatch_fg).a11y_hidden())
                .child(text(err).font(TextStyle::new(11.0, 500.0)).color(colors.hash_mismatch_fg).truncate().grow(1.0).shrink()),
        );
    }
    if let Some(digest) = &hash.digest
        && !digest.is_empty()
    {
        card = card.child(build_digest_display_row(digest, hash.copied_feedback, s, theme, colors, on_event));
    } else if !hash.computing && !props.is_online_only {
        card = card.child(text(s.props_hash_compute).font(TextStyle::new(11.0, 440.0)).color(theme.palette().label_tertiary));
    }

    let badge = hash
        .digest
        .as_deref()
        .and_then(|d| compare_hash_hex(d, &hash.expected_hash))
        .map(|res| build_hash_compare_badge(res, s, colors));

    card = card.child(expected_hash_row);
    if let Some(b) = badge {
        card = card.child(b);
    }
    card
}

fn build_hash_algo_tabs<S, F>(
    active: PropertiesHashAlgorithm,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, PropertiesModalEvent) + Clone + 'static,
{
    let palette = theme.palette();
    let mut track = row()
        .key("nanofiles-props-hash-algos")
        .role("tablist").label(s.props_hash_title)
        .h(24.0).padding(2.0).gap(2.0).radius(8.0).continuous_corners().center_y()
        .fill(colors.search_scope_track_bg);

    for algo in PropertiesHashAlgorithm::ALL {
        let selected = algo == active;
        let cb = on_event.clone();
        track = track.child(
            row()
                .key(format!("nanofiles-props-algo-{}", algo.key_suffix()))
                .role("tab").label(algo.label())
                .h(20.0).px(8.0).radius(6.0).continuous_corners().center()
                .fill(if selected { colors.search_scope_active_bg } else { Color::TRANSPARENT })
                .hover(if selected { colors.search_scope_active_bg } else { colors.search_option_hover_bg })
                .hit().no_window_drag()
                .on_press(move |st: &mut S| cb(st, PropertiesModalEvent::SelectHashAlgorithm(algo)))
                .child(
                    text(algo.label())
                        .font(TextStyle::new(11.0, if selected { 600.0 } else { 480.0 }))
                        .color(if selected { colors.search_scope_active_fg } else { palette.label_secondary }),
                ),
        );
    }
    track
}

fn build_hash_action_button<S, F>(
    props: &PropertiesModalView,
    s: &FilesStrings,
    theme: &MacTheme,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, PropertiesModalEvent) + Clone + 'static,
{
    if props.hash.computing {
        MacButton::new(s.props_hash_cancel)
            .key("nanofiles-props-hash-cancel")
            .size(ControlSize::Small).role(ButtonRole::Destructive)
            .on_press(move |st: &mut S| on_event(st, PropertiesModalEvent::CancelHash))
            .build(theme)
    } else {
        MacButton::new(s.props_hash_compute)
            .key("nanofiles-props-hash-compute")
            .size(ControlSize::Small).role(ButtonRole::Prominent)
            .icon(&MacIcon::SHIELD_CHECK).disabled(props.is_online_only)
            .on_press(move |st: &mut S| on_event(st, PropertiesModalEvent::StartHash))
            .build(theme)
    }
}

fn build_online_only_notice(s: &FilesStrings, theme: &MacTheme, colors: &FilesColors) -> El {
    row()
        .key("nanofiles-props-online-only")
        .role("status").label(s.props_online_only_note)
        .w_full().px(10.0).py(7.0).gap(8.0).radius(8.0).center_y()
        .fill(colors.acl_banner_bg).border(theme.hairline_dip(), colors.acl_banner_border)
        .child(icon(&MacIcon::CLOUD, 13.0).color(colors.acl_banner_fg).a11y_hidden())
        .child(text(s.props_online_only_note).font(TextStyle::new(11.0, 500.0)).color(colors.acl_banner_fg).grow(1.0).shrink())
}

fn build_digest_display_row<S, F>(
    digest: &str,
    copied: bool,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, PropertiesModalEvent) + Clone + 'static,
{
    let palette = theme.palette();
    let digest_owned = digest.to_owned();
    let copy_label = if copied { s.props_hash_copied } else { s.props_hash_copy };
    let copy_fg = if copied { colors.hash_match_fg } else { palette.label_primary };
    let copy_icon = if copied { &MacIcon::CHECKMARK } else { &MacIcon::DOC };

    row()
        .key("nanofiles-props-digest-box")
        .w_full().px(10.0).py(7.0).gap(8.0).radius(8.0).center_y()
        .fill(colors.quick_look_code_bg).border(theme.hairline_dip(), colors.props_card_border)
        .child(text(digest).font(MacTypography::mono(11.5, 16.0)).color(palette.label_primary).truncate().grow(1.0).shrink())
        .child(
            row()
                .key("nanofiles-props-digest-copy")
                .role("button").label(copy_label).help(s.props_hash_copy)
                .h(22.0).px(8.0).gap(4.0).radius(6.0).center()
                .fill(colors.search_option_bg).hover(colors.search_option_hover_bg)
                .hit().no_window_drag()
                .on_press(move |st: &mut S| on_event(st, PropertiesModalEvent::CopyHash(digest_owned.clone())))
                .child(icon(copy_icon, 10.5).color(copy_fg).a11y_hidden())
                .child(text(copy_label).font(TextStyle::new(10.5, 560.0)).color(copy_fg)),
        )
}

fn build_static_expected_well<S, F>(
    expected: &str,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, PropertiesModalEvent) + Clone + 'static,
{
    let palette = theme.palette();
    let (paste_cb, clear_cb) = (on_event.clone(), on_event);
    let has_value = !expected.trim().is_empty();

    let mut well = row()
        .key("nanofiles-props-expected-well")
        .role("button").label(s.props_hash_compare_placeholder)
        .w_full().h(28.0).px(10.0).gap(6.0).radius(7.0).continuous_corners().center_y()
        .fill(colors.input_well_bg).border(theme.hairline_dip(), colors.input_well_border)
        .hover(colors.row_hover_bg).hit().no_window_drag()
        .on_press(move |st: &mut S| paste_cb(st, PropertiesModalEvent::PasteExpectedHash))
        .child(
            text(if has_value { expected } else { s.props_hash_compare_placeholder })
                .font(if has_value { TextStyle::new(11.5, 460.0).family(Family::SystemMono) } else { TextStyle::new(11.5, 430.0) })
                .color(if has_value { palette.label_primary } else { palette.label_tertiary })
                .truncate().grow(1.0).shrink(),
        );

    if has_value {
        well = well.child(
            el().key("nanofiles-props-expected-clear")
                .role("button").label(s.clear_filter)
                .size(18.0, 18.0).radius(9.0).center().hover(colors.search_option_hover_bg)
                .hit().no_window_drag()
                .on_press(move |st: &mut S| clear_cb(st, PropertiesModalEvent::ClearExpectedHash))
                .child(icon(&MacIcon::XMARK, 9.5).color(palette.label_secondary).a11y_hidden()),
        );
    }
    well
}

fn build_live_expected_well<S, L, F>(
    expected_edit: &TextEdit,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    edit_lens: L,
    on_event: F,
) -> El
where
    S: 'static,
    L: for<'a> Fn(&'a mut S) -> &'a mut TextEdit + Copy + 'static,
    F: Fn(&mut S, PropertiesModalEvent) + Clone + 'static,
{
    let palette = theme.palette();
    let (on_change, on_key) = (on_event.clone(), on_event);

    row()
        .key("nanofiles-props-expected-input-well")
        .w_full().h(28.0).px(10.0).radius(7.0).continuous_corners().center_y()
        .fill(colors.input_well_bg).border(theme.hairline_dip(), colors.input_well_border)
        .child(
            text_input(expected_edit, TextStyle::new(11.5, 450.0).family(Family::SystemMono))
                .key("nanofiles-props-expected-input").label(s.props_hash_compare_placeholder)
                .single_line().grow(1.0).shrink()
                .color(palette.label_primary)
                .placeholder(s.props_hash_compare_placeholder, palette.label_tertiary)
                .on_edit(edit_lens)
                .on_input_change(move |st: &mut S, _tx: &mut Tx| {
                    let next = edit_lens(st).text.clone();
                    on_change(st, PropertiesModalEvent::ExpectedHashChanged(next));
                })
                .on_input_key(move |st: &mut S, ev: &KeyEvent, tx: &mut Tx| {
                    if ev.key == Key::Escape {
                        on_key(st, PropertiesModalEvent::Close);
                        tx.focus("nanofiles-root", false);
                        true
                    } else {
                        false
                    }
                }),
        )
}

fn build_hash_compare_badge(result: HashCompareResult, s: &FilesStrings, colors: &FilesColors) -> El {
    let (bg, fg, glyph, label) = match result {
        HashCompareResult::Matched => (colors.hash_match_bg, colors.hash_match_fg, &MacIcon::CHECKMARK_CIRCLE, s.props_hash_matched),
        HashCompareResult::Mismatched => (colors.hash_mismatch_bg, colors.hash_mismatch_fg, &MacIcon::EXCLAMATION_TRIANGLE, s.props_hash_mismatched),
    };
    row()
        .key("nanofiles-props-hash-verify-badge")
        .role("status").label(label)
        .h(24.0).px(10.0).gap(6.0).radius(8.0).center_y().fill(bg)
        .child(icon(glyph, 12.5).color(fg).a11y_hidden())
        .child(text(label).font(TextStyle::new(11.5, 620.0)).color(fg))
}

fn build_props_footer<S, F>(s: &FilesStrings, theme: &MacTheme, on_event: F) -> El
where
    S: 'static,
    F: Fn(&mut S, PropertiesModalEvent) + Clone + 'static,
{
    let (adv_cb, close_cb) = (on_event.clone(), on_event);
    row()
        .key("nanofiles-props-footer")
        .w_full().px(16.0).py(10.0).gap(8.0).center_y()
        .child(
            MacButton::new(s.props_open_system_advanced)
                .key("nanofiles-props-sys-adv").size(ControlSize::Small).icon(&MacIcon::GEAR)
                .on_press(move |st: &mut S| adv_cb(st, PropertiesModalEvent::OpenSystemAdvanced))
                .build(theme),
        )
        .child(spacer())
        .child(
            MacButton::new(s.dlg_close)
                .key("nanofiles-props-close-btn").size(ControlSize::Small)
                .role(ButtonRole::Prominent).cancel_button(true)
                .on_press_tx(move |st: &mut S, tx: &mut Tx| {
                    close_cb(st, PropertiesModalEvent::Close);
                    tx.focus("nanofiles-root", false);
                })
                .build(theme),
        )
}

fn section_card(key: &'static str, title: &str, theme: &MacTheme, colors: &FilesColors) -> El {
    col()
        .key(key).w_full().padding(12.0).gap(6.0).radius(CARD_RADIUS_DIP).continuous_corners()
        .fill(colors.props_card_bg).border(theme.hairline_dip(), colors.props_card_border)
        .child(text(title).font(TextStyle::new(11.5, 620.0)).color(theme.palette().label_secondary))
}

fn meta_row(label: &str, value: &str, tabular: bool, theme: &MacTheme) -> El {
    let palette = theme.palette();
    let style = if tabular { TextStyle::new(12.0, 460.0).tabular_nums() } else { TextStyle::new(12.0, 460.0) };
    row()
        .w_full().gap(10.0).center_y()
        .child(text(label).w(LABEL_WIDTH_DIP).font(TextStyle::new(11.5, 500.0)).color(palette.label_secondary))
        .child(text(value).font(style).color(palette.label_primary).truncate().grow(1.0).shrink())
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_ui::colors::files_colors;

    #[test]
    fn normalize_and_compare_hash_hex_handles_case_spaces_and_prefixes() {
        assert_eq!(normalize_hash_hex("  0xAB-CD:ef 12  "), "abcdef12");
        assert_eq!(compare_hash_hex("e3b0c44298fc1c14", "0xE3B0 C442-98FC:1C14"), Some(HashCompareResult::Matched));
        assert_eq!(compare_hash_hex("e3b0c44298fc1c14", "deadbeef"), Some(HashCompareResult::Mismatched));
        assert_eq!(compare_hash_hex("e3b0c442", "   "), None);
        assert_eq!(compare_hash_hex("", "e3b0c442"), None);
    }

    #[test]
    fn properties_overlay_builds_across_themes_and_states() {
        let hidden = PropertiesModalView::default();
        let light = MacTheme::default();
        let light_colors = files_colors(false, false);
        assert!(build_properties_overlay(&hidden, 1080.0, 720.0, &light, &light_colors, UiLocale::EnUs, |_: &mut (), _| {}).is_none());

        let mut props = PropertiesModalView {
            visible: true,
            target_kind: PropertiesTargetKind::Folder,
            display_name: "NanoDock".to_owned(),
            kind_label: "Folder".to_owned(),
            location: "C:\\Projects".to_owned(),
            file_count: 42,
            folder_count: 7,
            total_size_label: "12.4 MB".to_owned(),
            size_on_disk_label: "12.6 MB".to_owned(),
            link_target: Some("D:\\Archive\\NanoDock".to_owned()),
            created_label: "2026-01-01 09:00".to_owned(),
            modified_label: "2026-03-14 18:30".to_owned(),
            accessed_label: "2026-03-15 10:12".to_owned(),
            attributes: PropertiesAttributes { read_only: true, hidden: false, system: false },
            is_online_only: false,
            hash: PropertiesHashView {
                algorithm: PropertiesHashAlgorithm::Sha256,
                computing: false,
                progress: 1.0,
                digest: Some("e3b0c44298fc1c149afbf4c8996fb924".to_owned()),
                expected_hash: "E3B0C44298FC1C149AFBF4C8996FB924".to_owned(),
                copied_feedback: true,
                error: None,
            },
        };

        for (dark, rt) in [(false, false), (true, false), (false, true), (true, true)] {
            let theme = MacTheme { dark, reduce_transparency: rt, ..Default::default() };
            let colors = files_colors(dark, rt);
            assert!(build_properties_overlay(&props, 1120.0, 760.0, &theme, &colors, UiLocale::ZhCn, |_: &mut (), _| {}).is_some());
        }

        props.is_online_only = true;
        props.hash.computing = true;
        props.hash.progress = 0.45;
        let edit = TextEdit::new("deadbeef".to_owned());
        assert!(build_properties_overlay_with_input(
            &props,
            (1120.0, 760.0),
            &light,
            &light_colors,
            UiLocale::EnUs,
            PropertiesExpectedHashInput { edit: &edit, lens: |st: &mut TextEdit| st },
            |_: &mut TextEdit, _| {},
        ).is_some());
    }
}
