//! Unified Control Center-style Liquid Glass Input Method (IME) switcher floating sheet.
//!
//! Displays installed Windows TSF/HKL input sources, active CJK conversion modes
//! (Native/EN, Full/Half-width, Native/ASCII punctuation), one-click switching, and
//! Windows language settings entry.

use rune::{Color, El, ScrollFade, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};

use crate::colors::{
    accent_blue_for, apply_popover_dual_hairline_bezel_with_accessibility, cc_medallion_blue,
    cc_medallion_inactive, fg_muted, fg_primary, fg_secondary, popover_card_border,
    popover_card_fill_accessible, popover_hover_fill, popover_separator,
};
use crate::i18n::UiLocale;
use crate::tokens::{
    CC_FLOATING_SHEET_HEADER_CIRCLE_DIP, CC_FLOATING_SHEET_RADIUS_DIP, CC_FLOATING_SHEET_WIDTH_DIP,
    CONTROL_CENTER_WIDTH_DIP,
};

use super::icons::{CC_CHECKMARK_ICON, CC_CHEVRON_RIGHT_ICON};
use super::model::PopoverState;

/// Canonical popover width (DIPs), matched to Control Center & NetworkMenu sheets (`320.0`).
pub const IME_POPOVER_WIDTH_DIP: f32 = CONTROL_CENTER_WIDTH_DIP;

const IME_PROFILE_ROW_H_DIP: f32 = 44.0;
const IME_PROFILE_ROW_GAP_DIP: f32 = 5.0;
const IME_MAX_VISIBLE_PROFILES: usize = 5;
const IME_MODE_STRIP_H_DIP: f32 = 30.0;

/// Canonical action IDs emitted through [`super::PopoverCallbacks::on_menu_action`].
pub const IME_ACTION_TOGGLE_NATIVE: &str = "ime:toggle_native";
pub const IME_ACTION_TOGGLE_FULLSHAPE: &str = "ime:toggle_fullshape";
pub const IME_ACTION_TOGGLE_PUNCTUATION: &str = "ime:toggle_punctuation";
pub const IME_ACTION_CYCLE_NEXT: &str = "ime:cycle_next";
pub const IME_ACTION_OPEN_SETTINGS: &str = "ime:open_settings";
pub const IME_ACTION_SELECT_PREFIX: &str = "ime:select:";

/// Single installed Windows input method or keyboard layout displayed in [`ImePopoverState`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImeProfileViewItem {
    pub id: String,
    pub name: String,
    pub language_label: String,
    pub short_code: String,
    pub is_active: bool,
    pub is_ime: bool,
}

/// Live state snapshot rendered inside [`super::PopoverContent::Ime`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImePopoverState {
    pub locale: UiLocale,
    pub glass_tinted: bool,
    pub capsule_label: String,
    pub active_profile_name: String,
    pub active_language_label: String,
    pub is_cjk_ime: bool,
    pub native_mode: bool,
    pub full_shape: bool,
    pub native_punctuation: bool,
    pub profiles: Vec<ImeProfileViewItem>,
}

impl Default for ImePopoverState {
    fn default() -> Self {
        Self {
            locale: UiLocale::default(),
            glass_tinted: false,
            capsule_label: "EN".to_string(),
            active_profile_name: "English (US)".to_string(),
            active_language_label: "English (US)".to_string(),
            is_cjk_ime: false,
            native_mode: false,
            full_shape: false,
            native_punctuation: false,
            profiles: Vec::new(),
        }
    }
}

/// Computes exact logical height (DIPs) for [`ImePopoverState`] with zero vertical clipping.
pub fn compute_ime_popover_height_dip(ime: &ImePopoverState) -> f32 {
    let visible_rows = ime.profiles.len().clamp(1, IME_MAX_VISIBLE_PROFILES);
    let list_h = visible_rows as f32 * IME_PROFILE_ROW_H_DIP
        + visible_rows.saturating_sub(1) as f32 * IME_PROFILE_ROW_GAP_DIP;
    let mode_extra = if ime.is_cjk_ime {
        IME_MODE_STRIP_H_DIP + 8.0
    } else {
        0.0
    };
    // Outer inset (14) + inner padding (20) + header (36) + sep (1) + mode_extra
    // + section header (16) + list_h + footer sep (1) + footer (30) + gaps (5 * 8 = 40) + 4
    let base = 162.0 + mode_extra + list_h;
    base.clamp(210.0, 440.0)
}

#[inline]
fn item_card_bg(dark: bool, reduce_transparency: bool) -> Color {
    if dark {
        Color::WHITE.alpha(if reduce_transparency { 0.10 } else { 0.075 })
    } else {
        Color::BLACK.alpha(if reduce_transparency { 0.07 } else { 0.045 })
    }
}

fn localized(locale: UiLocale, zh_cn: &'static str, zh_tw: &'static str, en: &'static str) -> &'static str {
    match locale {
        UiLocale::ZhCn => zh_cn,
        UiLocale::ZhTw | UiLocale::ZhHk => zh_tw,
        UiLocale::EnUs => en,
    }
}

fn emit_ime_action(state: &mut PopoverState, action_id: &str) {
    state
        .callbacks
        .emit_action(crate::popover::PopoverAction::MenuAction(
            action_id.to_string(),
        ));
}

fn render_header(ime: &ImePopoverState, dark: bool, reduce_transparency: bool) -> El {
    let title_str = localized(ime.locale, "输入法", "輸入法", "Input Method");
    let switch_str = localized(ime.locale, "切换", "切換", "Next");
    let active_badge = if ime.capsule_label.trim().is_empty() {
        "EN"
    } else {
        ime.capsule_label.as_str()
    };
    let active_accent = ime.native_mode || !ime.is_cjk_ime;
    let medallion_bg = if ime.native_mode {
        cc_medallion_blue()
    } else {
        cc_medallion_inactive(dark)
    };
    let medallion_fg = if ime.native_mode {
        Color::WHITE.alpha(0.98)
    } else {
        fg_primary(dark)
    };

    let medallion = el()
        .key("ime-master-toggle")
        .role("button")
        .label(localized(
            ime.locale,
            "切换中英文模式",
            "切換中英文模式",
            "Toggle native/Latin mode",
        ))
        .size(
            CC_FLOATING_SHEET_HEADER_CIRCLE_DIP,
            CC_FLOATING_SHEET_HEADER_CIRCLE_DIP,
        )
        .radius(CC_FLOATING_SHEET_HEADER_CIRCLE_DIP * 0.5)
        .center()
        .fill(medallion_bg)
        .border(
            1.0,
            Color::WHITE.alpha(if active_accent { 0.22 } else { 0.10 }),
        )
        .hover(if ime.native_mode {
            cc_medallion_blue().alpha(0.88)
        } else {
            popover_hover_fill(dark)
        })
        .hit()
        .on_press(|state: &mut PopoverState| {
            emit_ime_action(state, IME_ACTION_TOGGLE_NATIVE);
        })
        .child(
            text(active_badge)
                .font(TextStyle::new(14.0, 700.0))
                .color(medallion_fg),
        );

    let subtitle = if ime.active_profile_name.trim().is_empty() {
        ime.active_language_label.as_str()
    } else {
        ime.active_profile_name.as_str()
    };

    let mut header = row()
        .key("ime-header")
        .w_full()
        .h(CC_FLOATING_SHEET_HEADER_CIRCLE_DIP)
        .gap(10.0)
        .center_y()
        .child(medallion)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(title_str)
                        .key("ime-header-title")
                        .font(TextStyle::new(14.5, 660.0))
                        .color(fg_primary(dark))
                        .truncate(),
                )
                .child(
                    text(subtitle)
                        .key("ime-header-subtitle")
                        .font(TextStyle::new(11.0, 480.0))
                        .color(fg_muted(dark))
                        .truncate(),
                ),
        );

    if ime.profiles.len() > 1 {
        header = header.child(
            row()
                .key("ime-cycle-next")
                .role("button")
                .label(switch_str)
                .h(26.0)
                .px(8.0)
                .gap(3.0)
                .center_y()
                .radius(13.0)
                .fill(item_card_bg(dark, reduce_transparency))
                .hover(popover_hover_fill(dark))
                .hit()
                .on_press(|state: &mut PopoverState| {
                    emit_ime_action(state, IME_ACTION_CYCLE_NEXT);
                })
                .child(
                    text(switch_str)
                        .font(TextStyle::new(11.0, 560.0))
                        .color(fg_secondary(dark)),
                )
                .child(icon(&CC_CHEVRON_RIGHT_ICON, 9.0).color(fg_muted(dark))),
        );
    }

    header
}

fn render_mode_pill(
    key: &'static str,
    label: &'static str,
    active: bool,
    action: &'static str,
    dark: bool,
    reduce_transparency: bool,
) -> El {
    let bg = if active {
        cc_medallion_blue()
    } else {
        item_card_bg(dark, reduce_transparency)
    };
    let hover = if active {
        cc_medallion_blue().alpha(0.88)
    } else {
        popover_hover_fill(dark)
    };
    let border = if active {
        Color::WHITE.alpha(0.22)
    } else {
        popover_card_border(dark)
    };
    let fg = if active {
        Color::WHITE.alpha(0.98)
    } else {
        fg_secondary(dark)
    };

    row()
        .key(key)
        .role("button")
        .label(label)
        .grow(1.0)
        .h(IME_MODE_STRIP_H_DIP)
        .px(6.0)
        .center()
        .radius(10.0)
        .continuous_corners()
        .fill(bg)
        .border(0.75, border)
        .hover(hover)
        .hit()
        .on_press(move |state: &mut PopoverState| {
            emit_ime_action(state, action);
        })
        .child(
            text(label)
                .font(TextStyle::new(11.5, 600.0))
                .color(fg)
                .truncate(),
        )
}

fn render_mode_strip(ime: &ImePopoverState, dark: bool, reduce_transparency: bool) -> El {
    let native_label = if ime.native_mode {
        localized(ime.locale, "中文模式", "中文模式", "Native")
    } else {
        localized(ime.locale, "英文模式", "英文模式", "English")
    };
    let shape_label = if ime.full_shape {
        localized(ime.locale, "全角", "全形", "Full-width")
    } else {
        localized(ime.locale, "半角", "半形", "Half-width")
    };
    let punct_label = if ime.native_punctuation {
        localized(ime.locale, "中文标点", "中文標點", "CJK Punct")
    } else {
        localized(ime.locale, "英文标点", "英文標點", "ASCII Punct")
    };

    row()
        .key("ime-mode-strip")
        .w_full()
        .h(IME_MODE_STRIP_H_DIP)
        .gap(6.0)
        .child(render_mode_pill(
            "ime-mode-native",
            native_label,
            ime.native_mode,
            IME_ACTION_TOGGLE_NATIVE,
            dark,
            reduce_transparency,
        ))
        .child(render_mode_pill(
            "ime-mode-fullshape",
            shape_label,
            ime.full_shape,
            IME_ACTION_TOGGLE_FULLSHAPE,
            dark,
            reduce_transparency,
        ))
        .child(render_mode_pill(
            "ime-mode-punct",
            punct_label,
            ime.native_punctuation,
            IME_ACTION_TOGGLE_PUNCTUATION,
            dark,
            reduce_transparency,
        ))
}

fn render_profile_row(
    idx: usize,
    profile: &ImeProfileViewItem,
    dark: bool,
    reduce_transparency: bool,
) -> El {
    let row_bg = if profile.is_active {
        accent_blue_for(dark).alpha(if reduce_transparency { 0.24 } else { 0.16 })
    } else {
        item_card_bg(dark, reduce_transparency)
    };
    let row_border = if profile.is_active {
        accent_blue_for(dark).alpha(0.42)
    } else {
        popover_card_border(dark)
    };
    let badge_bg = if profile.is_active {
        cc_medallion_blue()
    } else {
        cc_medallion_inactive(dark)
    };
    let badge_fg = if profile.is_active {
        Color::WHITE.alpha(0.98)
    } else {
        fg_secondary(dark)
    };

    let show_sub = !profile.language_label.is_empty()
        && !profile
            .language_label
            .eq_ignore_ascii_case(profile.name.trim());
    let mut text_col = col().grow(1.0).min_w(0.0).gap(1.5).child(
        text(profile.name.as_str())
            .font(TextStyle::new(12.5, if profile.is_active { 620.0 } else { 520.0 }))
            .color(fg_primary(dark))
            .truncate(),
    );
    if show_sub {
        text_col = text_col.child(
            text(profile.language_label.as_str())
                .font(TextStyle::new(10.5, 480.0))
                .color(fg_muted(dark))
                .truncate(),
        );
    }

    let action_id = format!("{IME_ACTION_SELECT_PREFIX}{}", profile.id);
    let mut item_row = row()
        .key(format!("ime-profile-{idx}"))
        .role("button")
        .label(profile.name.clone())
        .w_full()
        .h(IME_PROFILE_ROW_H_DIP)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(12.0)
        .continuous_corners()
        .fill(row_bg)
        .border(0.75, row_border)
        .hover(popover_hover_fill(dark))
        .hit()
        .on_press(move |state: &mut PopoverState| {
            emit_ime_action(state, &action_id);
        })
        .child(
            el().size(28.0, 28.0)
                .radius(8.0)
                .continuous_corners()
                .center()
                .fill(badge_bg)
                .child(
                    text(profile.short_code.as_str())
                        .font(TextStyle::new(11.5, 680.0))
                        .color(badge_fg),
                ),
        )
        .child(text_col);

    if profile.is_active {
        item_row = item_row.child(icon(&CC_CHECKMARK_ICON, 13.0).color(accent_blue_for(dark)));
    }
    item_row
}

fn render_profile_list(ime: &ImePopoverState, dark: bool, reduce_transparency: bool) -> El {
    let mut list = col().w_full().gap(IME_PROFILE_ROW_GAP_DIP);
    if ime.profiles.is_empty() {
        let empty = localized(
            ime.locale,
            "未检测到可用输入法",
            "未偵測到可用輸入法",
            "No input sources detected",
        );
        list = list.child(
            row()
                .w_full()
                .h(IME_PROFILE_ROW_H_DIP)
                .px(10.0)
                .center_y()
                .radius(12.0)
                .fill(item_card_bg(dark, reduce_transparency))
                .child(
                    text(empty)
                        .font(TextStyle::new(12.0, 480.0))
                        .color(fg_muted(dark)),
                ),
        );
    } else {
        for (idx, profile) in ime.profiles.iter().enumerate() {
            list = list.child(render_profile_row(idx, profile, dark, reduce_transparency));
        }
    }

    col()
        .key("ime-profile-list")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::feather(14.0))
        .child(list)
}

fn render_footer(locale: UiLocale, dark: bool) -> El {
    let label = localized(
        locale,
        "键盘与输入法设置…",
        "鍵盤與輸入法設定…",
        "Keyboard & Input Settings…",
    );
    col()
        .key("ime-footer-wrap")
        .w_full()
        .gap(6.0)
        .child(el().w_full().h(1.0).fill(popover_separator(dark)))
        .child(
            row()
                .key("ime-settings-footer")
                .role("button")
                .label(label)
                .w_full()
                .h(30.0)
                .px(8.0)
                .center_y()
                .radius(8.0)
                .continuous_corners()
                .hover(popover_hover_fill(dark))
                .hit()
                .on_press(|state: &mut PopoverState| {
                    emit_ime_action(state, IME_ACTION_OPEN_SETTINGS);
                    state
                        .callbacks
                        .emit_action(crate::popover::PopoverAction::Dismiss);
                })
                .child(
                    text(label)
                        .font(TextStyle::new(12.0, 520.0))
                        .color(fg_secondary(dark))
                        .truncate(),
                )
                .child(spacer())
                .child(icon(&CC_CHEVRON_RIGHT_ICON, 12.0).color(fg_muted(dark))),
        )
}

/// Builds the full declarative Rune tree for [`super::PopoverContent::Ime`], matching the
/// Control Center / NetworkMenu / Battery Liquid Glass floating sheet shell.
pub(super) fn ime_popover_body(
    ime: &ImePopoverState,
    dark: bool,
    scale: f32,
    surface_style: crate::surface_material::GlobalSurfaceStyle,
    reduce_transparency: bool,
) -> El {
    let sep_color = popover_separator(dark);
    let card_h = compute_ime_popover_height_dip(ime);
    let sheet_w = CC_FLOATING_SHEET_WIDTH_DIP;
    let sheet_h = card_h - 14.0;
    let target_x = (IME_POPOVER_WIDTH_DIP - sheet_w) * 0.5;
    let sheet_alpha = if reduce_transparency {
        1.0
    } else if ime.glass_tinted {
        0.32
    } else {
        0.22
    };

    let section_label = localized(ime.locale, "输入源", "輸入法", "Input Sources");
    let mut sheet_inner = col()
        .key("popover-ime")
        .w_full()
        .h_full()
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .radius(CC_FLOATING_SHEET_RADIUS_DIP)
        .child(render_header(ime, dark, reduce_transparency))
        .child(el().w_full().h(1.0).fill(sep_color));

    if ime.is_cjk_ime {
        sheet_inner = sheet_inner.child(render_mode_strip(ime, dark, reduce_transparency));
    }

    sheet_inner = sheet_inner
        .child(
            text(section_label)
                .key("ime-section-title")
                .h(16.0)
                .font(TextStyle::new(11.0, 580.0))
                .color(fg_muted(dark)),
        )
        .child(render_profile_list(ime, dark, reduce_transparency))
        .child(render_footer(ime.locale, dark));

    let sheet_style = surface_style.with_tinted(ime.glass_tinted);
    let sheet_fill = if !reduce_transparency && sheet_style.is_liquid_glass() {
        Color::TRANSPARENT
    } else {
        popover_card_fill_accessible(dark, true).alpha(sheet_alpha)
    };
    let sheet_base = col()
        .key("ime-floating-sheet")
        .absolute(target_x, 7.0)
        .size(sheet_w, sheet_h)
        .radius(CC_FLOATING_SHEET_RADIUS_DIP)
        .continuous_corners()
        .fill(sheet_fill);

    let sheet = apply_popover_dual_hairline_bezel_with_accessibility(
        super::control_center::bento_card_frame(
            sheet_base,
            dark,
            false,
            reduce_transparency,
            sheet_style,
        ),
        scale,
        dark,
        reduce_transparency,
    )
    .child(sheet_inner);

    el().key("popover-ime-stage")
        .w_full()
        .h_full()
        .child(sheet)
}
