//! Rich Multi-Format Quick Look Stages, EXIF Info Strip, Media Playback HUD, and Interactive
//! Bottom Action Bar (`QL-P0-03`, `QL-P1-01..04`, `QL-P2-01`, `QL-P2-03`).

use macos_kit::MacTheme;
use macos_kit::controls::{MacButton, MacProgressBar, ProgressBarSize};
use macos_kit::icons::MacIcon;
use macos_kit::materials::{
    ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass_with_spec,
};
use macos_kit::tokens::{ControlSize, GlassTier, MacTextStyleExt, MacTypography};
use rune::{
    Color, El, Icon, Pixels, ScrollSpec, SurfaceFit, TextStyle, Tx, col, el, icon, row, spacer,
    text,
};

use shell_ui::UiLocale;
use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

/// Minimum interactive image zoom multiplier.
pub const QL_MIN_ZOOM: f32 = 0.1;
/// Maximum interactive image zoom multiplier.
pub const QL_MAX_ZOOM: f32 = 8.0;

const QL_STAGE_RADIUS_DIP: f32 = 14.0;
const QL_ACTION_BAR_HEIGHT_DIP: f32 = 44.0;
const QL_ACTION_BAR_RADIUS_DIP: f32 = 22.0;
const QL_MEDIA_SEEK_DELTA_MS: i64 = 5_000;

/// Semantic syntax highlighting token category for Quick Look code previews.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum QlSyntaxTokenKind { Plain, Keyword, String, Comment, Number, Type, Function }

/// Single syntax-highlighted span within a line of source code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QlHighlightedSpan { pub text: String, pub kind: QlSyntaxTokenKind }

/// Single line of syntax-highlighted source code with its 1-based line number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QlHighlightedLine { pub line_no: usize, pub spans: Vec<QlHighlightedSpan> }

/// Structured Markdown block rendered by [`build_markdown_stage`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QlMarkdownBlock {
    Heading { level: u8, text: String },
    Paragraph(String),
    Blockquote(String),
    CodeBlock { language: Option<String>, code: String },
    ListItem { ordered: bool, index: usize, text: String },
    Table { headers: Vec<String>, rows: Vec<Vec<String>> },
    ThematicBreak,
}

/// Single spreadsheet tab inside [`QlOfficeDoc::Xlsx`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QlOfficeSheet { pub name: String, pub rows: Vec<Vec<String>> }

/// Single presentation slide card inside [`QlOfficeDoc::Pptx`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QlOfficeSlide { pub index: usize, pub title: String, pub body_lines: Vec<String> }

/// Structured Office document preview payload (`DOCX` / `XLSX` / `PPTX`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QlOfficeDoc {
    Docx { paragraphs: Vec<String> },
    Xlsx { sheets: Vec<QlOfficeSheet>, active_sheet: usize },
    Pptx { slides: Vec<QlOfficeSlide> },
}

/// Active PDF page raster and pagination state for [`build_pdf_stage`].
#[derive(Clone, Debug)]
pub struct QlPdfState {
    pub page_index: usize,
    pub total_pages: usize,
    pub pixels: Option<Pixels>,
    pub width: u32,
    pub height: u32,
}

/// Single 16-byte row in the hexadecimal inspector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QlHexLine { pub offset: u64, pub bytes: Vec<u8>, pub ascii: String }

/// Hexadecimal dump payload rendered by [`build_hex_stage`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QlHexView { pub total_bytes: u64, pub offset: u64, pub lines: Vec<QlHexLine>, pub truncated: bool }

/// Compact camera & optical EXIF summary strip rendered by [`build_exif_info_strip`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QlExifStrip {
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub settings_line: Option<String>,
    pub dimensions: Option<String>,
}

/// Video & audio playback state rendered by [`build_video_audio_stage`].
#[derive(Clone, Debug)]
pub struct QlVideoPlayerState {
    pub is_video: bool,
    pub playing: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub volume: f32,
    pub muted: bool,
    pub fullscreen: bool,
    pub frame_pixels: Option<Pixels>,
    pub frame_w: u32,
    pub frame_h: u32,
    pub title: String,
}

/// Interactive image viewport transform (zoom `0.1..=8.0`, pan, rotation `0/90/180/270`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QlImageTransform {
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub rotation_deg: i16,
    pub fit_mode: bool,
}

impl Default for QlImageTransform {
    fn default() -> Self {
        Self { zoom: 1.0, pan_x: 0.0, pan_y: 0.0, rotation_deg: 0, fit_mode: true }
    }
}

impl QlImageTransform {
    /// Clamps a zoom multiplier to `0.1..=8.0`.
    #[must_use]
    pub fn clamp_zoom(zoom: f32) -> f32 {
        if !zoom.is_finite() { 1.0 } else { zoom.clamp(QL_MIN_ZOOM, QL_MAX_ZOOM) }
    }

    /// Zooms in by 25% and exits fit-to-window mode.
    pub fn zoom_in(&mut self) {
        self.zoom = Self::clamp_zoom(self.zoom * 1.25);
        self.fit_mode = false;
    }

    /// Zooms out by 25% and exits fit-to-window mode.
    pub fn zoom_out(&mut self) {
        self.zoom = Self::clamp_zoom(self.zoom / 1.25);
        self.fit_mode = false;
    }

    /// Resets zoom & pan to fit the viewport cleanly.
    pub fn set_fit(&mut self) {
        *self = Self { rotation_deg: self.rotation_deg, fit_mode: true, ..Self::default() };
    }

    /// Switches to 1:1 actual pixel scale centered in the viewport.
    pub fn set_actual_size(&mut self) {
        *self = Self { rotation_deg: self.rotation_deg, fit_mode: false, ..Self::default() };
    }

    /// Rotates counter-clockwise by 90 degrees (`0 -> 270 -> 180 -> 90 -> 0`).
    pub fn rotate_left(&mut self) { self.rotation_deg = (self.rotation_deg - 90).rem_euclid(360); }

    /// Rotates clockwise by 90 degrees (`0 -> 90 -> 180 -> 270 -> 0`).
    pub fn rotate_right(&mut self) { self.rotation_deg = (self.rotation_deg + 90).rem_euclid(360); }

    /// Returns the rounded zoom percentage (`10..=800`).
    #[must_use]
    pub fn zoom_percent(self) -> u32 { (Self::clamp_zoom(self.zoom) * 100.0).round() as u32 }
}

/// Interactive user actions emitted by the rich Quick Look stages and bottom action bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QlRichAction {
    PrevItem, NextItem, ZoomIn, ZoomOut, ZoomFit, ZoomActual, RotateLeft, RotateRight,
    OpenDefault, CopyPath, CopyContent, ToggleHexMode, LoadMoreTextLines,
    PdfPrevPage, PdfNextPage, OfficeSelectSheet(usize),
    MediaTogglePlay, MediaSeekDelta(i64), MediaToggleMute, MediaToggleFullscreen, Close,
}

/// Shared viewport & theme context passed to every rich Quick Look stage builder.
#[derive(Clone, Copy)]
pub struct QlStageCtx<'a> {
    pub win_w: f32,
    pub win_h: f32,
    pub theme: &'a MacTheme,
    pub colors: &'a FilesColors,
    pub locale: UiLocale,
}

/// Configuration for the bottom glass interactive Quick Look action bar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QlActionBarConfig {
    pub title: String,
    pub meta: String,
    pub show_image_controls: bool,
    pub show_hex_toggle: bool,
    pub hex_mode_active: bool,
    pub show_copy_content: bool,
    pub show_svg_badge: bool,
    pub zoom_percent: u32,
    pub can_prev: bool,
    pub can_next: bool,
}

struct PillBtnSpec {
    key: &'static str, glyph: &'static Icon, label: &'static str,
    disabled: bool, active: bool, action: QlRichAction,
}

const fn pill_btn(
    key: &'static str, glyph: &'static Icon, label: &'static str,
    disabled: bool, active: bool, action: QlRichAction,
) -> PillBtnSpec {
    PillBtnSpec { key, glyph, label, disabled, active, action }
}

/// Formats a media timestamp in milliseconds into `MM:SS` (or `H:MM:SS` when `>= 1h`).
#[must_use]
pub fn format_media_timestamp(ms: u64) -> String {
    let total_secs = ms / 1_000;
    let (hours, mins, secs) = (total_secs / 3_600, (total_secs % 3_600) / 60, total_secs % 60);
    if hours > 0 { format!("{hours}:{mins:02}:{secs:02}") } else { format!("{mins:02}:{secs:02}") }
}

/// Formats up to 16 bytes into a fixed-width spaced hexadecimal column (`8 + 8` grouping).
#[must_use]
pub fn format_hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(49);
    for idx in 0..16 {
        if idx == 8 {
            out.push(' ');
        }
        if idx < bytes.len() {
            out.push_str(&format!("{:02X}", bytes[idx]));
        } else {
            out.push_str("  ");
        }
        if idx < 15 {
            out.push(' ');
        }
    }
    out
}

fn syntax_token_color(kind: QlSyntaxTokenKind, theme: &MacTheme, colors: &FilesColors) -> Color {
    match kind {
        QlSyntaxTokenKind::Plain => theme.palette().label_primary,
        QlSyntaxTokenKind::Keyword => colors.syntax_keyword,
        QlSyntaxTokenKind::String => colors.syntax_string,
        QlSyntaxTokenKind::Comment => colors.syntax_comment,
        QlSyntaxTokenKind::Number => colors.syntax_number,
        QlSyntaxTokenKind::Type => colors.syntax_type,
        QlSyntaxTokenKind::Function => colors.syntax_func,
    }
}

fn stage_box_dimensions(ctx: &QlStageCtx<'_>) -> (f32, f32) {
    let box_w = (ctx.win_w * 0.74).clamp(440.0, 860.0).min((ctx.win_w - 40.0).max(280.0));
    let box_h = ((ctx.win_h - 130.0) * 0.76).clamp(240.0, 560.0);
    (box_w, box_h)
}

fn stage_card(key: &'static str, pad: f32, gap: f32, ctx: &QlStageCtx<'_>) -> El {
    let (box_w, box_h) = stage_box_dimensions(ctx);
    col()
        .key(key).size(box_w, box_h).padding(pad).gap(gap)
        .radius(QL_STAGE_RADIUS_DIP).continuous_corners().clip_rounded(QL_STAGE_RADIUS_DIP)
        .border(1.0, ctx.colors.quick_look_border)
}

fn apply_stage_glass_shell(node: El, radius: f32, theme: &MacTheme, colors: &FilesColors) -> El {
    let styled = if theme.reduce_transparency {
        node.fill(colors.quick_look_surface_bg)
    } else {
        apply_liquid_glass_with_spec(node, theme, GlassTier::MediumLarge, radius, None, 1.0)
    };
    apply_elevation_shadow_level(styled, theme, ShadowElevation::WindowActive)
}

fn build_pill_icon_btn<S, F>(spec: PillBtnSpec, ctx: &QlStageCtx<'_>, on_action: F) -> El
where
    S: 'static,
    F: Fn(&mut S, QlRichAction) + Clone + 'static,
{
    let palette = ctx.theme.palette();
    let fg = if spec.disabled {
        palette.label_quaternary
    } else if spec.active {
        ctx.theme.accent_color()
    } else {
        palette.label_primary
    };
    let action = spec.action;
    let base = el()
        .key(spec.key).role("button").label(spec.label).help(spec.label)
        .size(26.0, 26.0).radius(13.0).center()
        .fill(if spec.active { ctx.colors.status_pill_bg } else { Color::TRANSPARENT })
        .child(icon(spec.glyph, 12.0).color(fg).a11y_hidden());
    if spec.disabled {
        base
    } else {
        base.hover(ctx.colors.row_hover_bg).hit().no_window_drag()
            .on_press(move |st: &mut S, tx: &mut Tx| {
                on_action(st, action);
                if action == QlRichAction::Close {
                    tx.focus("nanofiles-root", false);
                }
            })
    }
}

/// Builds the syntax-highlighted monospace code stage with a line-number gutter, language &
/// encoding pill bar, and a "Load more lines" action button when `has_more` is true.
pub fn build_highlighted_code_stage<S, F>(
    lines: &[QlHighlightedLine],
    language: &str,
    encoding: &str,
    has_more: bool,
    ctx: &QlStageCtx<'_>,
    on_action: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, QlRichAction) + Clone + 'static,
{
    let s = files_strings(ctx.locale);
    let palette = ctx.theme.palette();

    let mut header = row().w_full().gap(8.0).center_y();
    if !language.is_empty() {
        header = header.child(
            row().h(20.0).px(8.0).radius(10.0).center().fill(ctx.colors.status_pill_bg)
                .child(text(language.to_uppercase()).font(TextStyle::new(10.0, 640.0)).color(ctx.theme.accent_color())),
        );
    }
    if !encoding.is_empty() {
        header = header.child(
            row().h(20.0).px(8.0).radius(10.0).center().fill(ctx.colors.input_well_bg)
                .child(text(encoding).font(TextStyle::new(10.0, 520.0)).color(palette.label_secondary)),
        );
    }
    header = header.child(spacer());
    if has_more {
        header = header.child(text(s.ql_truncated_notice).font(TextStyle::new(10.5, 460.0)).color(palette.label_tertiary));
    }

    let mut code_rows = col().w_full().gap(2.0);
    for (idx, line) in lines.iter().enumerate() {
        let mut line_spans = row().grow(1.0).shrink().min_w(0.0);
        if line.spans.is_empty() {
            line_spans = line_spans.child(text(" ").font(MacTypography::mono(12.0, 17.0)));
        } else {
            for span in &line.spans {
                let fg = syntax_token_color(span.kind, ctx.theme, ctx.colors);
                line_spans = line_spans.child(text(&span.text).font(MacTypography::mono(12.0, 17.0)).color(fg));
            }
        }
        code_rows = code_rows.child(
            row().key(format!("nanofiles-ql-code-line-{idx}")).w_full().gap(12.0)
                .child(text(format!("{:>4}", line.line_no)).w(36.0).font(MacTypography::mono(11.5, 17.0).tabular_nums()).color(ctx.colors.syntax_line_num))
                .child(line_spans),
        );
    }
    if has_more {
        code_rows = code_rows.child(
            row().w_full().pt(10.0).center().child(
                MacButton::new(s.ql_load_more_lines).key("nanofiles-ql-code-load-more").size(ControlSize::Small)
                    .on_press(move |st: &mut S| on_action(st, QlRichAction::LoadMoreTextLines))
                    .build(ctx.theme),
            ),
        );
    }

    let body = stage_card("nanofiles-ql-code-stage", 14.0, 10.0, ctx)
        .child(header)
        .child(
            col().key("nanofiles-ql-code-scroll").w_full().grow(1.0).min_h(0.0)
                .padding(12.0).radius(10.0).fill(ctx.colors.quick_look_code_bg)
                .scroll(ScrollSpec::default()).child(code_rows),
        );
    apply_stage_glass_shell(body, QL_STAGE_RADIUS_DIP, ctx.theme, ctx.colors)
}

/// Builds the rich structured Markdown preview stage (headings, paragraphs, accent blockquotes,
/// fenced code cards, lists, striped tables, and horizontal dividers).
#[must_use]
pub fn build_markdown_stage(blocks: &[QlMarkdownBlock], ctx: &QlStageCtx<'_>) -> El {
    let mut doc = col().w_full().gap(10.0);
    for (idx, block) in blocks.iter().enumerate() {
        doc = doc.child(build_markdown_block(idx, block, ctx));
    }
    let body = stage_card("nanofiles-ql-markdown-stage", 18.0, 0.0, ctx)
        .child(col().key("nanofiles-ql-markdown-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(doc));
    apply_stage_glass_shell(body, QL_STAGE_RADIUS_DIP, ctx.theme, ctx.colors)
}

fn build_markdown_block(idx: usize, block: &QlMarkdownBlock, ctx: &QlStageCtx<'_>) -> El {
    let palette = ctx.theme.palette();
    match block {
        QlMarkdownBlock::Heading { level, text: heading } => {
            let (sz, wt) = match level { 1 => (20.0, 700.0), 2 => (16.5, 660.0), 3 => (14.5, 620.0), _ => (13.0, 600.0) };
            text(heading).key(format!("nanofiles-ql-md-h-{idx}")).font(TextStyle::new(sz, wt)).color(palette.label_primary)
        }
        QlMarkdownBlock::Paragraph(body) => {
            text(body).key(format!("nanofiles-ql-md-p-{idx}")).font(TextStyle::new(13.0, 440.0)).color(palette.label_primary)
        }
        QlMarkdownBlock::Blockquote(quote) => row()
            .key(format!("nanofiles-ql-md-q-{idx}")).w_full().gap(10.0).py(4.0)
            .child(el().w(3.0).h_full().min_h(20.0).radius(1.5).fill(ctx.colors.md_quote_border).a11y_hidden())
            .child(text(quote).font(TextStyle::new(12.5, 450.0)).color(palette.label_secondary).grow(1.0).shrink()),
        QlMarkdownBlock::CodeBlock { language, code } => {
            let mut card = col().key(format!("nanofiles-ql-md-code-{idx}")).w_full().padding(10.0).gap(6.0)
                .radius(8.0).fill(ctx.colors.md_code_bg).border(ctx.theme.hairline_dip(), ctx.colors.hairline);
            if let Some(lang) = language
                && !lang.is_empty()
            {
                card = card.child(text(lang.to_uppercase()).font(TextStyle::new(9.5, 620.0)).color(ctx.theme.accent_color()));
            }
            card.child(text(code).font(MacTypography::mono(11.5, 16.5)).color(palette.label_primary))
        }
        QlMarkdownBlock::ListItem { ordered, index, text: item } => {
            let bullet = if *ordered { format!("{index}.") } else { "•".to_owned() };
            row().key(format!("nanofiles-ql-md-li-{idx}")).w_full().pl(8.0).gap(8.0)
                .child(text(bullet).font(TextStyle::new(12.5, 600.0)).color(ctx.theme.accent_color()))
                .child(text(item).font(TextStyle::new(12.5, 440.0)).color(palette.label_primary).grow(1.0).shrink())
        }
        QlMarkdownBlock::Table { headers, rows } => build_markdown_table(idx, headers, rows, ctx),
        QlMarkdownBlock::ThematicBreak => el().key(format!("nanofiles-ql-md-hr-{idx}")).w_full().h(ctx.theme.hairline_dip()).fill(ctx.colors.hairline).a11y_hidden(),
    }
}

fn build_markdown_table(idx: usize, headers: &[String], rows: &[Vec<String>], ctx: &QlStageCtx<'_>) -> El {
    let palette = ctx.theme.palette();
    let mut table = col().key(format!("nanofiles-ql-md-tbl-{idx}")).w_full().radius(8.0).clip_rounded(8.0)
        .border(ctx.theme.hairline_dip(), ctx.colors.hairline);
    if !headers.is_empty() {
        let mut hdr = row().w_full().px(8.0).py(6.0).gap(8.0).fill(ctx.colors.header_bg);
        for h in headers {
            hdr = hdr.child(text(h).font(TextStyle::new(11.5, 620.0)).color(palette.label_primary).truncate().grow(1.0).shrink());
        }
        table = table.child(hdr);
    }
    for (r_idx, cells) in rows.iter().enumerate() {
        let mut r = row().w_full().px(8.0).py(5.0).gap(8.0)
            .fill(if r_idx % 2 == 1 { ctx.colors.row_zebra_bg } else { Color::TRANSPARENT });
        for cell in cells {
            r = r.child(text(cell).font(TextStyle::new(11.5, 440.0)).color(palette.label_primary).truncate().grow(1.0).shrink());
        }
        table = table.child(r);
    }
    table
}

/// Builds the interactive PDF page stage with a crisp page surface, Prev/Next page buttons, and
/// a `Page X / Y` indicator pill.
pub fn build_pdf_stage<S, F>(pdf: &QlPdfState, ctx: &QlStageCtx<'_>, on_action: F) -> El
where
    S: 'static,
    F: Fn(&mut S, QlRichAction) + Clone + 'static,
{
    let s = files_strings(ctx.locale);
    let palette = ctx.theme.palette();
    let (box_w, box_h) = stage_box_dimensions(ctx);
    let (surface_w, surface_h) = ((box_w - 32.0).max(200.0), (box_h - 68.0).max(160.0));
    let (page_w, page_h) = if pdf.width > 0 && pdf.height > 0 {
        let scale = (surface_w / pdf.width as f32).min(surface_h / pdf.height as f32).min(1.0);
        ((pdf.width as f32 * scale).max(140.0), (pdf.height as f32 * scale).max(160.0))
    } else {
        (surface_w.min(460.0), surface_h)
    };

    let page_surface = if let Some(px) = &pdf.pixels {
        el().key("nanofiles-ql-pdf-surface").size(page_w, page_h).radius(8.0)
            .continuous_corners().clip_rounded(8.0).pixels_fit(px, SurfaceFit::Fit)
    } else {
        col().key("nanofiles-ql-pdf-placeholder").size(page_w, page_h).radius(8.0)
            .fill(ctx.colors.skeleton_bg).center().gap(8.0)
            .child(icon(&MacIcon::DOC, 40.0).color(ctx.colors.icon_pdf).a11y_hidden())
            .child(text(s.inspector_loading).font(TextStyle::new(12.0, 480.0)).color(palette.label_secondary))
    };

    let total = pdf.total_pages.max(1);
    let current = (pdf.page_index + 1).min(total);
    let prev = build_pill_icon_btn(
        pill_btn("nanofiles-ql-pdf-prev", &MacIcon::CHEVRON_LEFT, s.ql_pdf_prev_page, pdf.page_index == 0, false, QlRichAction::PdfPrevPage),
        ctx, on_action.clone(),
    );
    let next = build_pill_icon_btn(
        pill_btn("nanofiles-ql-pdf-next", &MacIcon::CHEVRON_RIGHT, s.ql_pdf_next_page, pdf.page_index + 1 >= total, false, QlRichAction::PdfNextPage),
        ctx, on_action,
    );
    let pager = row()
        .key("nanofiles-ql-pdf-pager").h(30.0).px(8.0).gap(8.0).radius(15.0).center_y()
        .fill(ctx.colors.input_well_bg).child(prev)
        .child(text(format!("{} {current} / {total}", s.ql_pdf_page)).font(TextStyle::new(11.5, 580.0).tabular_nums()).color(palette.label_primary))
        .child(next);

    let body = stage_card("nanofiles-ql-pdf-stage", 14.0, 10.0, ctx)
        .items_center()
        .child(el().w_full().grow(1.0).min_h(0.0).center().child(page_surface))
        .child(pager);
    apply_stage_glass_shell(body, QL_STAGE_RADIUS_DIP, ctx.theme, ctx.colors)
}

/// Builds the structured Office document preview stage (`DOCX` reading cards, `XLSX` sheet tabs +
/// striped scrollable grid, and `PPTX` slide deck cards).
pub fn build_office_stage<S, F>(doc: &QlOfficeDoc, ctx: &QlStageCtx<'_>, on_action: F) -> El
where
    S: 'static,
    F: Fn(&mut S, QlRichAction) + Clone + 'static,
{
    let s = files_strings(ctx.locale);
    let content = match doc {
        QlOfficeDoc::Docx { paragraphs } => build_docx_content(paragraphs, ctx),
        QlOfficeDoc::Xlsx { sheets, active_sheet } => build_xlsx_content(sheets, *active_sheet, s, ctx, on_action),
        QlOfficeDoc::Pptx { slides } => build_pptx_content(slides, s, ctx),
    };
    let body = stage_card("nanofiles-ql-office-stage", 16.0, 10.0, ctx).child(content);
    apply_stage_glass_shell(body, QL_STAGE_RADIUS_DIP, ctx.theme, ctx.colors)
}

fn build_docx_content(paragraphs: &[String], ctx: &QlStageCtx<'_>) -> El {
    let palette = ctx.theme.palette();
    let mut stack = col().w_full().gap(8.0);
    for (idx, para) in paragraphs.iter().enumerate() {
        stack = stack.child(
            col().key(format!("nanofiles-ql-docx-p-{idx}")).w_full().px(12.0).py(8.0).radius(8.0)
                .fill(ctx.colors.props_card_bg)
                .child(text(para).font(TextStyle::new(13.0, 440.0)).color(palette.label_primary)),
        );
    }
    col().key("nanofiles-ql-docx-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(stack)
}

fn build_xlsx_content<S, F>(
    sheets: &[QlOfficeSheet],
    active_sheet: usize,
    s: &FilesStrings,
    ctx: &QlStageCtx<'_>,
    on_action: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, QlRichAction) + Clone + 'static,
{
    let palette = ctx.theme.palette();
    let mut tabs = row().key("nanofiles-ql-xlsx-tabs").role("tablist").label(s.ql_office_sheet).w_full().gap(6.0).center_y();
    let safe_active = active_sheet.min(sheets.len().saturating_sub(1));

    for (idx, sheet) in sheets.iter().enumerate() {
        let selected = idx == safe_active;
        let cb = on_action.clone();
        let tab_label = if sheet.name.is_empty() { format!("{} {}", s.ql_office_sheet, idx + 1) } else { sheet.name.clone() };
        tabs = tabs.child(
            row().key(format!("nanofiles-ql-xlsx-tab-{idx}")).role("button").label(tab_label.clone())
                .h(24.0).px(10.0).radius(7.0).center()
                .fill(if selected { ctx.colors.search_scope_active_bg } else { ctx.colors.search_option_bg })
                .hover(if selected { ctx.colors.search_scope_active_bg } else { ctx.colors.search_option_hover_bg })
                .hit().no_window_drag()
                .on_press(move |st: &mut S| cb(st, QlRichAction::OfficeSelectSheet(idx)))
                .child(
                    text(tab_label).font(TextStyle::new(11.0, if selected { 620.0 } else { 480.0 }))
                        .color(if selected { ctx.colors.search_scope_active_fg } else { palette.label_secondary }),
                ),
        );
    }

    let mut grid = col().w_full().gap(2.0);
    if let Some(sheet) = sheets.get(safe_active) {
        for (r_idx, cells) in sheet.rows.iter().enumerate() {
            let is_hdr = r_idx == 0;
            let fill = if is_hdr { ctx.colors.header_bg } else if r_idx % 2 == 1 { ctx.colors.row_zebra_bg } else { Color::TRANSPARENT };
            let mut r = row().key(format!("nanofiles-ql-xlsx-row-{r_idx}")).w_full().px(8.0).py(5.0).gap(8.0).radius(5.0).fill(fill);
            for cell in cells {
                r = r.child(text(cell).font(TextStyle::new(11.5, if is_hdr { 620.0 } else { 440.0 }).tabular_nums()).color(palette.label_primary).truncate().grow(1.0).shrink());
            }
            grid = grid.child(r);
        }
    }
    col().w_full().grow(1.0).min_h(0.0).gap(8.0).child(tabs)
        .child(col().key("nanofiles-ql-xlsx-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(grid))
}

fn build_pptx_content(slides: &[QlOfficeSlide], s: &FilesStrings, ctx: &QlStageCtx<'_>) -> El {
    let palette = ctx.theme.palette();
    let mut deck = col().w_full().gap(10.0);
    for slide in slides {
        let mut card = col()
            .key(format!("nanofiles-ql-pptx-slide-{}", slide.index)).w_full().padding(14.0).gap(6.0)
            .radius(10.0).continuous_corners().fill(ctx.colors.props_card_bg)
            .border(ctx.theme.hairline_dip(), ctx.colors.props_card_border)
            .child(
                row().w_full().gap(8.0).center_y()
                    .child(
                        row().h(18.0).px(7.0).radius(9.0).center().fill(ctx.colors.status_pill_bg)
                            .child(text(format!("{} {}", s.ql_office_slide, slide.index)).font(TextStyle::new(10.0, 620.0).tabular_nums()).color(ctx.theme.accent_color())),
                    )
                    .child(text(&slide.title).font(TextStyle::new(13.5, 620.0)).color(palette.label_primary).truncate().grow(1.0).shrink()),
            );
        for line in &slide.body_lines {
            card = card.child(text(line).font(TextStyle::new(12.0, 440.0)).color(palette.label_secondary));
        }
        deck = deck.child(card);
    }
    col().key("nanofiles-ql-pptx-scroll").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(deck)
}

/// Builds the 16-byte-per-row hexadecimal / ASCII monospace binary inspector stage.
#[must_use]
pub fn build_hex_stage(hex: &QlHexView, ctx: &QlStageCtx<'_>) -> El {
    let s = files_strings(ctx.locale);
    let palette = ctx.theme.palette();

    let mut header = row().w_full().gap(8.0).center_y()
        .child(text(s.ql_hex_title).font(TextStyle::new(12.0, 620.0)).color(palette.label_primary))
        .child(spacer())
        .child(text(format!("0x{:08X} · {} B", hex.offset, hex.total_bytes)).font(MacTypography::mono(11.0, 15.0).tabular_nums()).color(palette.label_secondary));
    if hex.truncated {
        header = header.child(text(s.ql_truncated_notice).font(TextStyle::new(10.5, 460.0)).color(palette.label_tertiary));
    }

    let mut rows = col().w_full().gap(2.0);
    for (idx, line) in hex.lines.iter().enumerate() {
        rows = rows.child(
            row().key(format!("nanofiles-ql-hex-row-{idx}")).w_full().px(6.0).py(2.0).gap(14.0).radius(4.0)
                .fill(if idx % 2 == 1 { ctx.colors.row_zebra_bg } else { Color::TRANSPARENT })
                .child(text(format!("{:08X}", line.offset)).w(68.0).font(MacTypography::mono(11.5, 16.0).tabular_nums()).color(ctx.colors.hex_offset_fg))
                .child(text(format_hex_bytes(&line.bytes)).font(MacTypography::mono(11.5, 16.0).tabular_nums()).color(palette.label_primary).grow(1.0).shrink())
                .child(text(&line.ascii).w(128.0).font(MacTypography::mono(11.5, 16.0)).color(ctx.colors.hex_ascii_fg)),
        );
    }

    let body = stage_card("nanofiles-ql-hex-stage", 14.0, 10.0, ctx)
        .child(header)
        .child(
            col().key("nanofiles-ql-hex-scroll").w_full().grow(1.0).min_h(0.0).padding(10.0).radius(10.0)
                .fill(ctx.colors.quick_look_code_bg).scroll(ScrollSpec::default()).child(rows),
        );
    apply_stage_glass_shell(body, QL_STAGE_RADIUS_DIP, ctx.theme, ctx.colors)
}

/// Builds the video (16:9 frame) or audio (album card) playback stage paired with a Liquid Glass
/// floating transport HUD (`Play/Pause`, `-5s/+5s`, progress bar, `MM:SS / MM:SS`, `Mute`,
/// `Fullscreen`).
pub fn build_video_audio_stage<S, F>(player: &QlVideoPlayerState, ctx: &QlStageCtx<'_>, on_action: F) -> El
where
    S: 'static,
    F: Fn(&mut S, QlRichAction) + Clone + 'static,
{
    let s = files_strings(ctx.locale);
    let palette = ctx.theme.palette();
    let (stage_w, stage_h) = if player.is_video && player.fullscreen {
        (
            (ctx.win_w * 0.92).max(320.0),
            ((ctx.win_h - 90.0) * 0.92).max(220.0),
        )
    } else {
        let max_w = (ctx.win_w * 0.74).clamp(380.0, 840.0).min((ctx.win_w - 40.0).max(280.0));
        let h = if player.is_video {
            (max_w * 9.0 / 16.0).min((ctx.win_h - 150.0).max(200.0))
        } else {
            260.0
        };
        (max_w, h)
    };

    let media_surface = if player.is_video {
        if let Some(px) = &player.frame_pixels {
            el().key("nanofiles-ql-video-frame").w_full().h_full().pixels_fit(px, SurfaceFit::Fit)
        } else {
            col().key("nanofiles-ql-video-placeholder").w_full().h_full().fill(ctx.colors.skeleton_bg).center().gap(8.0)
                .child(icon(&MacIcon::FILM, 44.0).color(ctx.colors.icon_video).a11y_hidden())
                .child(text(&player.title).font(TextStyle::new(13.0, 560.0)).color(palette.label_primary).truncate())
        }
    } else {
        col().key("nanofiles-ql-audio-card").w_full().h_full().padding(20.0).center().gap(10.0)
            .child(
                row().size(72.0, 72.0).radius(18.0).continuous_corners().center().fill(ctx.colors.status_pill_bg)
                    .child(icon(&MacIcon::MUSIC_NOTE, 34.0).color(ctx.colors.icon_audio).a11y_hidden()),
            )
            .child(text(&player.title).font(TextStyle::new(14.5, 620.0)).color(palette.label_primary).truncate())
            .child(text(s.media_audio_only).font(TextStyle::new(11.5, 460.0)).color(palette.label_secondary))
    };

    let hud = build_media_transport_hud(player, s, ctx, on_action).pin(Some(14.0), None, Some(14.0), Some(14.0));
    let frame = el()
        .key("nanofiles-ql-media-stage").size(stage_w, stage_h)
        .radius(QL_STAGE_RADIUS_DIP).continuous_corners().clip_rounded(QL_STAGE_RADIUS_DIP)
        .border(1.0, ctx.colors.quick_look_border).child(media_surface).child(hud);
    apply_stage_glass_shell(frame, QL_STAGE_RADIUS_DIP, ctx.theme, ctx.colors)
}

fn build_media_transport_hud<S, F>(
    player: &QlVideoPlayerState,
    s: &FilesStrings,
    ctx: &QlStageCtx<'_>,
    on_action: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, QlRichAction) + Clone + 'static,
{
    let progress = if player.duration_ms > 0 { Some((player.position_ms as f32 / player.duration_ms as f32).clamp(0.0, 1.0)) } else { Some(0.0) };
    let time_label = format!("{} / {}", format_media_timestamp(player.position_ms), format_media_timestamp(player.duration_ms));
    let (play_ic, play_lbl) = if player.playing { (&MacIcon::PAUSE, s.media_pause) } else { (&MacIcon::PLAY, s.media_play) };
    let (mute_ic, mute_lbl) = if player.muted { (&MacIcon::SPEAKER_SLASH, s.media_unmute) } else { (&MacIcon::SPEAKER_WAVE, s.media_mute) };
    let fs_ic = if player.fullscreen { &MacIcon::MERGE_BACK } else { &MacIcon::DETACH_FLOAT };

    let hud = row()
        .key("nanofiles-ql-media-hud").h(40.0).px(10.0).gap(8.0)
        .radius(12.0).continuous_corners().clip_rounded(12.0)
        .border(ctx.theme.hairline_dip(), ctx.colors.quick_look_border).center_y()
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-media-back", &MacIcon::BACKWARD_FILL, s.media_seek_back, false, false, QlRichAction::MediaSeekDelta(-QL_MEDIA_SEEK_DELTA_MS)), ctx, on_action.clone()))
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-media-play", play_ic, play_lbl, false, player.playing, QlRichAction::MediaTogglePlay), ctx, on_action.clone()))
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-media-fwd", &MacIcon::FORWARD_FILL, s.media_seek_forward, false, false, QlRichAction::MediaSeekDelta(QL_MEDIA_SEEK_DELTA_MS)), ctx, on_action.clone()))
        .child(el().grow(1.0).shrink().min_w(60.0).child(MacProgressBar::new(progress).key("nanofiles-ql-media-progress").bar_size(ProgressBarSize::Small).width(None).show_percentage(false).build(ctx.theme)))
        .child(text(time_label).font(TextStyle::new(11.0, 540.0).tabular_nums()).color(ctx.theme.palette().label_primary))
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-media-mute", mute_ic, mute_lbl, false, player.muted, QlRichAction::MediaToggleMute), ctx, on_action.clone()))
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-media-fullscreen", fs_ic, s.media_fullscreen, !player.is_video, player.fullscreen, QlRichAction::MediaToggleFullscreen), ctx, on_action));

    let styled = if ctx.theme.reduce_transparency {
        hud.fill(ctx.colors.media_hud_bg)
    } else {
        apply_liquid_glass_with_spec(hud, ctx.theme, GlassTier::Small, 12.0, None, 1.0)
    };
    apply_elevation_shadow_level(styled, ctx.theme, ShadowElevation::Popover)
}

/// Builds a compact pill strip summarizing camera, lens, optical settings, and pixel dimensions.
/// Returns `None` when all EXIF fields are absent or blank.
#[must_use]
pub fn build_exif_info_strip(exif: &QlExifStrip, ctx: &QlStageCtx<'_>) -> Option<El> {
    let s = files_strings(ctx.locale);
    let pairs = [
        (s.ql_exif_camera, exif.camera.as_deref()),
        (s.ql_exif_lens, exif.lens.as_deref()),
        (s.ql_exif_iso, exif.settings_line.as_deref()),
        (s.ql_dimensions, exif.dimensions.as_deref()),
    ];
    let active: Vec<(&str, &str)> = pairs
        .into_iter()
        .filter_map(|(k, v)| v.map(str::trim).filter(|t| !t.is_empty()).map(|t| (k, t)))
        .collect();
    if active.is_empty() {
        return None;
    }

    let palette = ctx.theme.palette();
    let mut strip = row().key("nanofiles-ql-exif-strip").gap(6.0).wrap().center_y();
    for (idx, (k, v)) in active.into_iter().enumerate() {
        strip = strip.child(
            row().key(format!("nanofiles-ql-exif-pill-{idx}")).h(22.0).px(8.0).gap(5.0).radius(11.0).center_y()
                .fill(ctx.colors.quick_look_pill_bg).border(ctx.theme.hairline_dip(), ctx.colors.quick_look_border)
                .child(text(k).font(TextStyle::new(10.0, 600.0)).color(palette.label_tertiary))
                .child(text(v).font(TextStyle::new(10.5, 520.0).tabular_nums()).color(palette.label_primary)),
        );
    }
    Some(strip)
}

/// Builds the interactive Liquid Glass bottom Quick Look action bar with item navigation
/// (`Prev/Next`), image transform controls (`Zoom -/+/Fit/1:1`, `Rotate L/R`), `Copy Path`,
/// optional `Copy Content`, `Hex/Rich` toggle, `Open in Default App`, and `Close`.
pub fn build_quick_look_action_bar<S, F>(
    config: &QlActionBarConfig,
    ctx: &QlStageCtx<'_>,
    on_action: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, QlRichAction) + Clone + 'static,
{
    let s = files_strings(ctx.locale);
    let palette = ctx.theme.palette();
    let bar_w = (ctx.win_w * 0.76).clamp(560.0, 860.0).min((ctx.win_w - 28.0).max(320.0));
    let title = if config.title.is_empty() { s.ql_title } else { config.title.as_str() };

    let mut bar = row()
        .key("nanofiles-ql-rich-action-bar").role("toolbar").label(s.ql_title)
        .w(bar_w).h(QL_ACTION_BAR_HEIGHT_DIP).px(12.0).gap(6.0)
        .radius(QL_ACTION_BAR_RADIUS_DIP).continuous_corners().clip_rounded(QL_ACTION_BAR_RADIUS_DIP)
        .border(1.0, ctx.colors.quick_look_border).center_y()
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-prev-item", &MacIcon::CHEVRON_LEFT, s.ql_prev_item, !config.can_prev, false, QlRichAction::PrevItem), ctx, on_action.clone()))
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-next-item", &MacIcon::CHEVRON_RIGHT, s.ql_next_item, !config.can_next, false, QlRichAction::NextItem), ctx, on_action.clone()))
        .child(text(title).font(TextStyle::new(12.5, 620.0)).color(palette.label_primary).truncate().shrink());

    if config.show_svg_badge {
        bar = bar.child(
            row().key("nanofiles-ql-svg-badge").h(18.0).px(6.0).radius(9.0).center().fill(ctx.colors.status_pill_bg)
                .child(text(s.ql_svg_badge).font(TextStyle::new(9.5, 620.0)).color(ctx.theme.accent_color())),
        );
    }
    if !config.meta.is_empty() {
        bar = bar.child(text(&config.meta).font(TextStyle::new(11.0, 460.0)).color(palette.label_secondary).truncate().shrink());
    }
    bar = bar.child(spacer());

    if config.show_image_controls {
        bar = append_image_controls(bar, config.zoom_percent, s, ctx, on_action.clone());
    }
    if config.show_hex_toggle {
        let label = if config.hex_mode_active { s.ql_rich_mode } else { s.ql_hex_mode };
        let hex_cb = on_action.clone();
        bar = bar.child(
            row().key("nanofiles-ql-hex-toggle").role("button").label(label).help(label)
                .h(24.0).px(8.0).radius(12.0).center()
                .fill(if config.hex_mode_active { ctx.colors.status_pill_bg } else { ctx.colors.input_well_bg })
                .hover(ctx.colors.row_hover_bg).hit().no_window_drag()
                .on_press(move |st: &mut S| hex_cb(st, QlRichAction::ToggleHexMode))
                .child(text(label).font(TextStyle::new(10.5, 580.0)).color(if config.hex_mode_active { ctx.theme.accent_color() } else { palette.label_primary })),
        );
    }
    if config.show_copy_content {
        bar = bar.child(build_pill_icon_btn(pill_btn("nanofiles-ql-copy-content", &MacIcon::DOC, s.ql_copy_content, false, false, QlRichAction::CopyContent), ctx, on_action.clone()));
    }

    bar = bar
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-copy-path", &MacIcon::COPY_DOC, s.ql_copy_path, false, false, QlRichAction::CopyPath), ctx, on_action.clone()))
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-open-default", &MacIcon::ARROW_UP_RIGHT, s.ql_open_default, false, false, QlRichAction::OpenDefault), ctx, on_action.clone()))
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-close", &MacIcon::XMARK, s.dlg_close, false, false, QlRichAction::Close), ctx, on_action));

    let styled = if ctx.theme.reduce_transparency {
        bar.fill(ctx.colors.quick_look_pill_bg)
    } else {
        apply_liquid_glass_with_spec(bar, ctx.theme, GlassTier::MediumLarge, QL_ACTION_BAR_RADIUS_DIP, None, 1.0)
    };
    apply_elevation_shadow_level(styled, ctx.theme, ShadowElevation::Popover)
}

fn append_image_controls<S, F>(bar: El, zoom_percent: u32, s: &FilesStrings, ctx: &QlStageCtx<'_>, on_action: F) -> El
where
    S: 'static,
    F: Fn(&mut S, QlRichAction) + Clone + 'static,
{
    let actual_cb = on_action.clone();
    bar.child(build_pill_icon_btn(pill_btn("nanofiles-ql-zoom-out", &MacIcon::MINUS, s.ql_zoom_out, false, false, QlRichAction::ZoomOut), ctx, on_action.clone()))
        .child(
            row().key("nanofiles-ql-zoom-actual").role("button").label(s.ql_zoom_actual).help(s.ql_zoom_actual)
                .h(22.0).px(6.0).radius(6.0).center().hover(ctx.colors.row_hover_bg).hit().no_window_drag()
                .on_press(move |st: &mut S| actual_cb(st, QlRichAction::ZoomActual))
                .child(text(format!("{}%", zoom_percent.max(10))).font(TextStyle::new(10.5, 600.0).tabular_nums()).color(ctx.theme.palette().label_primary)),
        )
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-zoom-in", &MacIcon::PLUS, s.ql_zoom_in, false, false, QlRichAction::ZoomIn), ctx, on_action.clone()))
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-zoom-fit", &MacIcon::FOLD_COLLAPSE, s.ql_zoom_fit, false, false, QlRichAction::ZoomFit), ctx, on_action.clone()))
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-rotate-left", &MacIcon::ARROW_COUNTERCLOCKWISE, s.ql_rotate_left, false, false, QlRichAction::RotateLeft), ctx, on_action.clone()))
        .child(build_pill_icon_btn(pill_btn("nanofiles-ql-rotate-right", &MacIcon::ROTATE_CW, s.ql_rotate_right, false, false, QlRichAction::RotateRight), ctx, on_action))
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_ui::colors::files_colors;

    #[test]
    fn image_transform_clamps_zoom_and_wraps_rotation() {
        let mut t = QlImageTransform::default();
        assert!(t.fit_mode);
        for _ in 0..30 { t.zoom_in(); }
        assert!((t.zoom - QL_MAX_ZOOM).abs() < 1e-4 && !t.fit_mode);
        for _ in 0..50 { t.zoom_out(); }
        assert!((t.zoom - QL_MIN_ZOOM).abs() < 1e-4);
        t.set_actual_size();
        assert_eq!(t.zoom_percent(), 100);
        t.rotate_left();
        assert_eq!(t.rotation_deg, 270);
        t.rotate_right();
        assert_eq!(t.rotation_deg, 0);
        t.rotate_right();
        assert_eq!(t.rotation_deg, 90);
        t.set_fit();
        assert!(t.fit_mode);
    }

    #[test]
    fn timestamp_and_hex_formatters_produce_expected_output() {
        assert_eq!(format_media_timestamp(0), "00:00");
        assert_eq!(format_media_timestamp(65_000), "01:05");
        assert_eq!(format_media_timestamp(3_661_000), "1:01:01");
        let hex = format_hex_bytes(&[0x4D, 0x5A, 0x90, 0x00]);
        assert!(hex.starts_with("4D 5A 90 00") && hex.len() == 48);
    }

    #[test]
    fn all_rich_stages_and_action_bar_build_across_light_dark_and_rt() {
        let code = vec![QlHighlightedLine {
            line_no: 1,
            spans: vec![
                QlHighlightedSpan { text: "fn ".to_owned(), kind: QlSyntaxTokenKind::Keyword },
                QlHighlightedSpan { text: "main".to_owned(), kind: QlSyntaxTokenKind::Function },
                QlHighlightedSpan { text: "() {}".to_owned(), kind: QlSyntaxTokenKind::Plain },
            ],
        }];
        let md = vec![
            QlMarkdownBlock::Heading { level: 1, text: "NanoFiles".to_owned() },
            QlMarkdownBlock::Paragraph("Fast preview".to_owned()),
            QlMarkdownBlock::Blockquote("Liquid Glass".to_owned()),
            QlMarkdownBlock::CodeBlock { language: Some("rust".to_owned()), code: "let x = 1;".to_owned() },
            QlMarkdownBlock::ListItem { ordered: false, index: 1, text: "Item".to_owned() },
            QlMarkdownBlock::Table { headers: vec!["A".to_owned()], rows: vec![vec!["1".to_owned()]] },
            QlMarkdownBlock::ThematicBreak,
        ];
        let pdf = QlPdfState { page_index: 0, total_pages: 4, pixels: None, width: 612, height: 792 };
        let xlsx = QlOfficeDoc::Xlsx { sheets: vec![QlOfficeSheet { name: "Summary".to_owned(), rows: vec![vec!["Col".to_owned()], vec!["42".to_owned()]] }], active_sheet: 0 };
        let docx = QlOfficeDoc::Docx { paragraphs: vec!["Hello".to_owned()] };
        let pptx = QlOfficeDoc::Pptx { slides: vec![QlOfficeSlide { index: 1, title: "Intro".to_owned(), body_lines: vec!["Point".to_owned()] }] };
        let hex = QlHexView { total_bytes: 128, offset: 0, lines: vec![QlHexLine { offset: 0, bytes: vec![0x89, 0x50, 0x4E, 0x47], ascii: ".PNG".to_owned() }], truncated: true };
        let video = QlVideoPlayerState {
            is_video: true, playing: true, position_ms: 12_000, duration_ms: 90_000, volume: 0.8,
            muted: false, fullscreen: false, frame_pixels: Some(Pixels::from_rgba(4, 4, vec![128; 64])),
            frame_w: 1920, frame_h: 1080, title: "clip.mp4".to_owned(),
        };
        let exif = QlExifStrip { camera: Some("Sony A7IV".to_owned()), lens: Some("35mm f/1.4".to_owned()), settings_line: Some("f/2.0 · 1/250s · ISO 100".to_owned()), dimensions: Some("7008 × 4672".to_owned()) };
        let bar_cfg = QlActionBarConfig { title: "photo.svg".to_owned(), meta: "SVG · 24 KB".to_owned(), show_image_controls: true, show_hex_toggle: true, hex_mode_active: false, show_copy_content: true, show_svg_badge: true, zoom_percent: 125, can_prev: true, can_next: true };

        for (dark, rt) in [(false, false), (true, false), (false, true), (true, true)] {
            let th = MacTheme { dark, reduce_transparency: rt, ..Default::default() };
            let cols = files_colors(dark, rt);
            let ctx = QlStageCtx { win_w: 1120.0, win_h: 760.0, theme: &th, colors: &cols, locale: UiLocale::ZhCn };
            let _ = build_highlighted_code_stage(&code, "rust", "UTF-8", true, &ctx, |_: &mut (), _| {});
            let _ = build_markdown_stage(&md, &ctx);
            let _ = build_pdf_stage(&pdf, &ctx, |_: &mut (), _| {});
            let _ = build_office_stage(&xlsx, &ctx, |_: &mut (), _| {});
            let _ = build_office_stage(&docx, &ctx, |_: &mut (), _| {});
            let _ = build_office_stage(&pptx, &ctx, |_: &mut (), _| {});
            let _ = build_hex_stage(&hex, &ctx);
            let _ = build_video_audio_stage(&video, &ctx, |_: &mut (), _| {});
            let mut fs_video = video.clone();
            fs_video.fullscreen = true;
            let _ = build_video_audio_stage(&fs_video, &ctx, |_: &mut (), _| {});
            assert!(build_exif_info_strip(&exif, &ctx).is_some());
            assert!(build_exif_info_strip(&QlExifStrip::default(), &ctx).is_none());
            let _ = build_quick_look_action_bar(&bar_cfg, &ctx, |_: &mut (), _| {});
        }
    }
}
