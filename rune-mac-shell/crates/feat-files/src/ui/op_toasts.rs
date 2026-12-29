//! Non-blocking operation error/info toasts (with locking-process pills), UAC elevation
//! continuation prompt, and Access-Denied ACL takeover empty banner (`OP-P0-02`, `OP-P1-04`,
//! `OP-P2-04`).

use macos_kit::MacTheme;
use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::icons::MacIcon;
use macos_kit::materials::{
    ShadowElevation, apply_elevation_shadow_level, apply_liquid_glass_with_spec,
};
use macos_kit::tokens::{ControlSize, GlassTier, MacTextStyleExt};
use rune::{Color, El, Icon, TextStyle, col, el, icon, row, spacer, text};

use shell_ui::UiLocale;
use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::{FilesStrings, files_strings};

/// Maximum number of stacked toasts rendered simultaneously at the bottom-right corner.
pub const OP_TOAST_MAX_VISIBLE: usize = 4;

/// Fixed toast card width in DIPs.
pub const OP_TOAST_WIDTH_DIP: f32 = 348.0;

const OP_TOAST_RADIUS_DIP: f32 = 12.0;
const OP_TOAST_MARGIN_RIGHT_DIP: f32 = 16.0;
const OP_TOAST_MARGIN_BOTTOM_DIP: f32 = 42.0;

/// Visual category of an operation toast card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum OpToastKind {
    #[default]
    Info,
    Error,
    LockingProcess,
}

/// Process holding a lock on a target file (`Restart Manager` / handle inspection result).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockingProcessInfo {
    pub name: String,
    pub pid: u32,
}

impl LockingProcessInfo {
    /// Formats a clean display pill string (`xxx.exe (PID 1234)`).
    #[must_use]
    pub fn format_badge(&self) -> String {
        format!("{} (PID {})", self.name, self.pid)
    }
}

/// Single toast entry displayed by [`build_op_toast_stack`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpToastItem {
    pub id: u64,
    pub kind: OpToastKind,
    pub title: String,
    pub detail: Option<String>,
    pub locking_processes: Vec<LockingProcessInfo>,
    pub can_retry: bool,
}

/// User actions emitted by [`build_op_toast_stack`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpToastEvent {
    Dismiss(u64),
    Retry(u64),
}

/// View model for the UAC elevation continuation banner (`OP-P1-04`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UacContinuationView {
    pub visible: bool,
    pub pending_items: usize,
    pub summary: Option<String>,
    pub elevating: bool,
}

/// User actions emitted by [`build_uac_continuation_banner`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UacContinuationEvent {
    ContinueAsAdmin,
    Dismiss,
}

/// View model for the Access-Denied ACL takeover empty-state banner (`OP-P2-04`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AclTakeoverBannerView {
    pub visible: bool,
    pub target_path: String,
    pub taking_over: bool,
    pub error: Option<String>,
}

/// User actions emitted by [`build_acl_takeover_banner`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AclTakeoverEvent {
    GrantAccess,
    RetryOpen,
}

/// Builds a non-blocking bottom-right Liquid Glass stack of operation toasts.
pub fn build_op_toast_stack<S, F>(
    toasts: &[OpToastItem],
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
    locale: UiLocale,
    on_event: F,
) -> Option<El>
where
    S: 'static,
    F: Fn(&mut S, OpToastEvent) + Clone + 'static,
{
    if toasts.is_empty() {
        return None;
    }

    let s = files_strings(locale);
    let visible = visible_toast_slice(toasts);
    let card_w = OP_TOAST_WIDTH_DIP.min((win_w - 24.0).max(240.0));
    let est_h = estimate_stack_height(visible);
    let x = (win_w - card_w - OP_TOAST_MARGIN_RIGHT_DIP).max(12.0);
    let y = (win_h - est_h - OP_TOAST_MARGIN_BOTTOM_DIP).max(12.0);

    let mut stack = col().key("nanofiles-op-toast-stack").w(card_w).gap(8.0);
    for item in visible {
        stack = stack.child(build_single_toast_card(item, card_w, s, theme, colors, on_event.clone()));
    }
    Some(el().key("nanofiles-op-toast-anchor").absolute(x, y).child(stack))
}

/// Builds the inline/floating UAC elevation continuation banner (`OP-P1-04`).
pub fn build_uac_continuation_banner<S, F>(
    prompt: &UacContinuationView,
    theme: &MacTheme,
    colors: &FilesColors,
    locale: UiLocale,
    on_event: F,
) -> Option<El>
where
    S: 'static,
    F: Fn(&mut S, UacContinuationEvent) + Clone + 'static,
{
    if !prompt.visible {
        return None;
    }

    let s = files_strings(locale);
    let palette = theme.palette();
    let (cont_cb, dismiss_cb) = (on_event.clone(), on_event);
    let desc_text = prompt
        .summary
        .as_deref()
        .filter(|m| !m.trim().is_empty())
        .unwrap_or(s.uac_continue_desc);

    let mut header_row = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(text(s.uac_continue_title).font(TextStyle::new(12.5, 620.0)).color(colors.acl_banner_fg));
    if prompt.pending_items > 0 {
        header_row = header_row.child(
            row()
                .key("nanofiles-uac-count-badge")
                .h(18.0)
                .px(7.0)
                .radius(9.0)
                .center()
                .fill(colors.acl_banner_border)
                .child(
                    text(format!("{} {}", prompt.pending_items, s.items_unit))
                        .font(TextStyle::new(10.5, 620.0).tabular_nums())
                        .color(colors.acl_banner_fg),
                ),
        );
    }

    let action_label = if prompt.elevating { s.uac_elevating } else { s.uac_continue_btn };
    Some(
        row()
            .key("nanofiles-uac-banner")
            .role("status")
            .label(s.uac_continue_title)
            .w_full()
            .px(14.0)
            .py(10.0)
            .gap(12.0)
            .radius(12.0)
            .continuous_corners()
            .center_y()
            .fill(colors.acl_banner_bg)
            .border(theme.hairline_dip(), colors.acl_banner_border)
            .child(
                row()
                    .size(30.0, 30.0)
                    .radius(8.0)
                    .center()
                    .fill(colors.acl_banner_border)
                    .child(icon(&MacIcon::KEY_VAULT, 15.0).color(colors.acl_banner_fg).a11y_hidden()),
            )
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(header_row)
                    .child(text(desc_text).font(TextStyle::new(11.5, 450.0)).color(palette.label_secondary).truncate()),
            )
            .child(
                MacButton::new(action_label)
                    .key("nanofiles-uac-continue-btn")
                    .size(ControlSize::Small)
                    .role(ButtonRole::Prominent)
                    .icon(&MacIcon::SHIELD_CHECK)
                    .disabled(prompt.elevating)
                    .on_press(move |st: &mut S| cont_cb(st, UacContinuationEvent::ContinueAsAdmin))
                    .build(theme),
            )
            .child(
                el().key("nanofiles-uac-dismiss-btn")
                    .role("button")
                    .label(s.toast_dismiss)
                    .help(s.toast_dismiss)
                    .size(22.0, 22.0)
                    .radius(11.0)
                    .center()
                    .hover(colors.row_hover_bg)
                    .hit()
                    .no_window_drag()
                    .on_press(move |st: &mut S| dismiss_cb(st, UacContinuationEvent::Dismiss))
                    .child(icon(&MacIcon::XMARK, 10.5).color(palette.label_secondary).a11y_hidden()),
            ),
    )
}

/// Builds the Access-Denied empty-state card with an elevated ACL takeover action (`OP-P2-04`).
pub fn build_acl_takeover_banner<S, F>(
    acl: &AclTakeoverBannerView,
    theme: &MacTheme,
    colors: &FilesColors,
    locale: UiLocale,
    on_event: F,
) -> Option<El>
where
    S: 'static,
    F: Fn(&mut S, AclTakeoverEvent) + Clone + 'static,
{
    if !acl.visible {
        return None;
    }

    let s = files_strings(locale);
    let palette = theme.palette();
    let hairline = theme.hairline_dip();
    let (grant_cb, retry_cb) = (on_event.clone(), on_event);
    let action_label = if acl.taking_over { s.acl_takeover_busy } else { s.acl_takeover_btn };

    let mut card = col()
        .key("nanofiles-acl-takeover-card")
        .role("region")
        .label(s.acl_denied_title)
        .w(420.0)
        .padding(20.0)
        .gap(10.0)
        .radius(14.0)
        .continuous_corners()
        .center()
        .fill(colors.acl_banner_bg)
        .border(hairline, colors.acl_banner_border)
        .child(
            row()
                .size(40.0, 40.0)
                .radius(12.0)
                .continuous_corners()
                .center()
                .fill(colors.acl_banner_border)
                .child(icon(&MacIcon::SHIELD_PRIVACY, 20.0).color(colors.acl_banner_fg).a11y_hidden()),
        )
        .child(text(s.acl_denied_title).font(TextStyle::new(14.5, 620.0)).color(palette.label_primary))
        .child(text(s.acl_denied_desc).font(TextStyle::new(12.0, 440.0)).color(palette.label_secondary));

    if !acl.target_path.is_empty() {
        card = card.child(
            row()
                .w_full()
                .px(10.0)
                .py(6.0)
                .radius(7.0)
                .center()
                .fill(colors.props_card_bg)
                .border(hairline, colors.props_card_border)
                .child(text(&acl.target_path).font(TextStyle::new(11.0, 480.0)).color(palette.label_secondary).truncate()),
        );
    }
    if let Some(err) = &acl.error
        && !err.is_empty()
    {
        card = card.child(text(err).font(TextStyle::new(11.0, 520.0)).color(colors.toast_error_fg).truncate());
    }

    let buttons = row()
        .pt(4.0)
        .gap(8.0)
        .center()
        .child(
            MacButton::new(action_label)
                .key("nanofiles-acl-takeover-btn")
                .size(ControlSize::Small)
                .role(ButtonRole::Prominent)
                .icon(&MacIcon::LOCK)
                .disabled(acl.taking_over)
                .on_press(move |st: &mut S| grant_cb(st, AclTakeoverEvent::GrantAccess))
                .build(theme),
        )
        .child(
            MacButton::new(s.err_retry_btn)
                .key("nanofiles-acl-retry-btn")
                .size(ControlSize::Small)
                .icon(&MacIcon::REFRESH)
                .disabled(acl.taking_over)
                .on_press(move |st: &mut S| retry_cb(st, AclTakeoverEvent::RetryOpen))
                .build(theme),
        );

    let elevated = apply_elevation_shadow_level(card.child(buttons), theme, ShadowElevation::Popover);
    Some(col().key("nanofiles-acl-takeover-host").w_full().grow(1.0).padding(24.0).center().child(elevated))
}

fn visible_toast_slice(toasts: &[OpToastItem]) -> &[OpToastItem] {
    let start = toasts.len().saturating_sub(OP_TOAST_MAX_VISIBLE);
    &toasts[start..]
}

fn estimate_stack_height(items: &[OpToastItem]) -> f32 {
    let mut h = 0.0f32;
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            h += 8.0;
        }
        let mut card_h = 56.0;
        if item.detail.as_deref().is_some_and(|d| !d.is_empty()) {
            card_h += 18.0;
        }
        if !item.locking_processes.is_empty() {
            card_h += 38.0;
        }
        if item.can_retry {
            card_h += 28.0;
        }
        h += card_h;
    }
    h
}

fn toast_visual_tokens(kind: OpToastKind, colors: &FilesColors) -> (Color, Color, Color, &'static Icon) {
    match kind {
        OpToastKind::Error => (
            colors.toast_error_bg,
            colors.toast_error_border,
            colors.toast_error_fg,
            &MacIcon::EXCLAMATION_TRIANGLE,
        ),
        OpToastKind::LockingProcess => (
            colors.toast_error_bg,
            colors.toast_error_border,
            colors.toast_error_fg,
            &MacIcon::LOCK,
        ),
        OpToastKind::Info => (
            colors.toast_info_bg,
            colors.toast_info_border,
            colors.toast_info_fg,
            &MacIcon::INFO_CIRCLE,
        ),
    }
}

fn build_single_toast_card<S, F>(
    item: &OpToastItem,
    card_w: f32,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    on_event: F,
) -> El
where
    S: 'static,
    F: Fn(&mut S, OpToastEvent) + Clone + 'static,
{
    let palette = theme.palette();
    let (bg, border, accent_fg, glyph) = toast_visual_tokens(item.kind, colors);
    let id = item.id;
    let (dismiss_cb, retry_cb) = (on_event.clone(), on_event);

    let close_btn = el()
        .key(format!("nanofiles-toast-close-{id}"))
        .role("button")
        .label(s.toast_dismiss)
        .help(s.toast_dismiss)
        .size(20.0, 20.0)
        .radius(10.0)
        .center()
        .hover(colors.row_hover_bg)
        .hit()
        .no_window_drag()
        .on_press(move |st: &mut S| dismiss_cb(st, OpToastEvent::Dismiss(id)))
        .child(icon(&MacIcon::XMARK, 9.5).color(palette.label_secondary).a11y_hidden());

    let mut inner = col().w_full().padding(12.0).gap(6.0).child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(icon(glyph, 14.0).color(accent_fg).a11y_hidden())
            .child(text(&item.title).font(TextStyle::new(12.5, 600.0)).color(accent_fg).truncate().grow(1.0).shrink())
            .child(close_btn),
    );
    if let Some(detail) = &item.detail
        && !detail.is_empty()
    {
        inner = inner.child(text(detail).font(TextStyle::new(11.5, 440.0)).color(palette.label_secondary));
    }
    if !item.locking_processes.is_empty() {
        inner = inner.child(build_locking_process_section(id, &item.locking_processes, s, theme, colors));
    }
    if item.can_retry {
        inner = inner.child(
            row()
                .w_full()
                .pt(2.0)
                .gap(8.0)
                .center_y()
                .child(spacer())
                .child(
                    MacButton::new(s.err_retry_btn)
                        .key(format!("nanofiles-toast-retry-{id}"))
                        .size(ControlSize::Small)
                        .icon(&MacIcon::REFRESH)
                        .on_press(move |st: &mut S| retry_cb(st, OpToastEvent::Retry(id)))
                        .build(theme),
                ),
        );
    }

    let card = col()
        .key(format!("nanofiles-toast-{id}"))
        .role("status")
        .label(item.title.clone())
        .w(card_w)
        .radius(OP_TOAST_RADIUS_DIP)
        .continuous_corners()
        .clip_rounded(OP_TOAST_RADIUS_DIP)
        .border(1.0, border)
        .hit()
        .no_window_drag()
        .on_press(|_: &mut S| {})
        .child(if theme.reduce_transparency { inner.fill(bg) } else { inner.fill(bg.alpha(0.32)) });

    let styled = if theme.reduce_transparency {
        card.fill(bg)
    } else {
        apply_liquid_glass_with_spec(card, theme, GlassTier::MediumLarge, OP_TOAST_RADIUS_DIP, None, 1.0)
    };
    apply_elevation_shadow_level(styled, theme, ShadowElevation::Popover)
}

fn build_locking_process_section(
    toast_id: u64,
    processes: &[LockingProcessInfo],
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let mut pills = row().w_full().gap(5.0).wrap().center_y();
    for (idx, proc_info) in processes.iter().take(6).enumerate() {
        pills = pills.child(
            row()
                .key(format!("nanofiles-toast-{toast_id}-proc-{idx}"))
                .h(20.0)
                .px(7.0)
                .radius(6.0)
                .center()
                .fill(colors.props_card_bg)
                .border(theme.hairline_dip(), colors.toast_error_border)
                .child(text(proc_info.format_badge()).font(TextStyle::new(10.5, 560.0).tabular_nums()).color(palette.label_primary)),
        );
    }
    col()
        .w_full()
        .gap(4.0)
        .child(text(s.inuse_locked_by).font(TextStyle::new(10.5, 540.0)).color(palette.label_tertiary))
        .child(pills)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_ui::colors::files_colors;

    #[test]
    fn locking_process_badge_formats_name_and_pid() {
        let info = LockingProcessInfo { name: "Code.exe".to_owned(), pid: 1234 };
        assert_eq!(info.format_badge(), "Code.exe (PID 1234)");
    }

    #[test]
    fn toast_stack_caps_visible_count_and_renders_all_themes() {
        let light = MacTheme::default();
        let light_colors = files_colors(false, false);
        assert!(build_op_toast_stack(&[], 1000.0, 700.0, &light, &light_colors, UiLocale::EnUs, |_: &mut (), _| {}).is_none());

        let toasts: Vec<OpToastItem> = (1..=6)
            .map(|id| OpToastItem {
                id,
                kind: if id == 6 { OpToastKind::LockingProcess } else if id % 2 == 0 { OpToastKind::Error } else { OpToastKind::Info },
                title: format!("Operation {id}"),
                detail: Some("Access check failed".to_owned()),
                locking_processes: if id == 6 { vec![LockingProcessInfo { name: "notepad.exe".to_owned(), pid: 4242 }] } else { Vec::new() },
                can_retry: id % 2 == 0,
            })
            .collect();
        assert_eq!(visible_toast_slice(&toasts).len(), OP_TOAST_MAX_VISIBLE);

        for (dark, rt) in [(false, false), (true, false), (false, true), (true, true)] {
            let th = MacTheme { dark, reduce_transparency: rt, ..Default::default() };
            let cols = files_colors(dark, rt);
            assert!(build_op_toast_stack(&toasts, 1180.0, 760.0, &th, &cols, UiLocale::ZhCn, |_: &mut (), _| {}).is_some());
        }
    }

    #[test]
    fn uac_and_acl_banners_handle_visibility_and_themes() {
        let light = MacTheme::default();
        let light_colors = files_colors(false, false);
        assert!(build_uac_continuation_banner(&UacContinuationView::default(), &light, &light_colors, UiLocale::EnUs, |_: &mut (), _| {}).is_none());
        assert!(build_acl_takeover_banner(&AclTakeoverBannerView::default(), &light, &light_colors, UiLocale::EnUs, |_: &mut (), _| {}).is_none());

        let uac = UacContinuationView { visible: true, pending_items: 3, summary: None, elevating: false };
        let acl = AclTakeoverBannerView {
            visible: true,
            target_path: "C:\\Windows\\System32\\config".to_owned(),
            taking_over: false,
            error: Some("ERROR_ACCESS_DENIED".to_owned()),
        };
        for (dark, rt) in [(false, false), (true, false), (false, true), (true, true)] {
            let th = MacTheme { dark, reduce_transparency: rt, ..Default::default() };
            let cols = files_colors(dark, rt);
            assert!(build_uac_continuation_banner(&uac, &th, &cols, UiLocale::ZhHk, |_: &mut (), _| {}).is_some());
            assert!(build_acl_takeover_banner(&acl, &th, &cols, UiLocale::EnUs, |_: &mut (), _| {}).is_some());
        }
    }
}
