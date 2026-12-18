use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, TextStyle, col, el, icon, row, text};

use crate::colors::{fg_muted, fg_primary, fg_secondary, popover_separator};
use crate::i18n::I18nStrings;

use super::super::icons::CC_CHEVRON_RIGHT_ICON;
use super::super::model::{ControlCenterState, PopoverSimpleCallback, PopoverState};

struct ScreenshotActionSpec {
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    accent: bool,
    chevron: bool,
    get_cb: fn(&PopoverState) -> Option<PopoverSimpleCallback>,
}

#[derive(Clone, Copy)]
struct ScreenshotSheetStyle {
    primary: Color,
    secondary: Color,
    muted: Color,
    item_card_bg: Color,
    hover_bg: Color,
    medallion_blue: Color,
    medallion_off: Color,
}

fn render_action_row(spec: ScreenshotActionSpec, style: ScreenshotSheetStyle) -> El {
    let get_cb = spec.get_cb;
    let icon_bg = if spec.accent {
        style.medallion_blue
    } else {
        style.medallion_off
    };
    let icon_fg = if spec.accent {
        Color::WHITE.alpha(0.98)
    } else {
        style.secondary
    };
    let mut item = row()
        .key(spec.key)
        .role("button")
        .label(spec.label)
        .w_full()
        .h(38.0)
        .px(8.0)
        .gap(9.0)
        .center_y()
        .radius(10.0)
        .continuous_corners()
        .fill(style.item_card_bg)
        .hover(style.hover_bg)
        .hit()
        .on_press(move |state: &mut PopoverState| {
            if let Some(dismiss) = &state.callbacks.on_dismiss {
                dismiss();
            }
            if let Some(cb) = get_cb(state) {
                cb();
            }
        })
        .child(
            el().size(24.0, 24.0)
                .center()
                .radius(12.0)
                .fill(icon_bg)
                .child(icon(spec.glyph, 13.0).color(icon_fg)),
        )
        .child(
            text(spec.label)
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .font(TextStyle::new(12.0, if spec.accent { 620.0 } else { 540.0 }))
                .color(style.primary),
        );
    if spec.chevron {
        item = item.child(icon(&CC_CHEVRON_RIGHT_ICON, 11.5).color(style.muted));
    }
    item
}

pub(in crate::popover) fn build_screenshot_sheet_content(
    cc: &ControlCenterState,
    dark: bool,
    item_card_bg: Color,
    hover_bg: Color,
    medallion_blue: Color,
    medallion_off: Color,
) -> El {
    let strings: &I18nStrings = cc.locale.strings();
    let style = ScreenshotSheetStyle {
        primary: fg_primary(dark),
        secondary: fg_secondary(dark),
        muted: fg_muted(dark),
        item_card_bg,
        hover_bg,
        medallion_blue,
        medallion_off,
    };

    let capture_actions = [
        ScreenshotActionSpec {
            key: "cc-shot-opt-region",
            label: strings.cc_shot_capture,
            glyph: &MacIcon::OCR_TEXT_VIEWFINDER,
            accent: true,
            chevron: false,
            get_cb: |st| {
                st.callbacks
                    .on_shot_region
                    .clone()
                    .or_else(|| st.callbacks.on_fullscreen_capture.clone())
            },
        },
        ScreenshotActionSpec {
            key: "cc-shot-opt-pin-clipboard",
            label: strings.cc_shot_pin_clipboard,
            glyph: &MacIcon::PIN,
            accent: false,
            chevron: false,
            get_cb: |st| st.callbacks.on_shot_pin_clipboard.clone(),
        },
        ScreenshotActionSpec {
            key: "cc-shot-opt-toggle-pins",
            label: strings.cc_shot_toggle_pins,
            glyph: &MacIcon::EYE,
            accent: false,
            chevron: false,
            get_cb: |st| st.callbacks.on_shot_toggle_pins.clone(),
        },
        ScreenshotActionSpec {
            key: "cc-shot-opt-history",
            label: strings.cc_shot_history,
            glyph: &MacIcon::HISTORY_CLOCK,
            accent: false,
            chevron: true,
            get_cb: |st| st.callbacks.on_shot_open_history.clone(),
        },
    ];

    let settings_action = ScreenshotActionSpec {
        key: "cc-shot-opt-settings",
        label: strings.cc_shot_settings,
        glyph: &MacIcon::GEAR,
        accent: false,
        chevron: true,
        get_cb: |st| st.callbacks.on_shot_open_settings.clone(),
    };

    let mut list = col().key("cc-shot-sheet-body").w_full().gap(5.0).py(2.0);
    for spec in capture_actions {
        list = list.child(render_action_row(spec, style));
    }
    list.child(
        el().w_full()
            .h(1.0)
            .my(2.0)
            .fill(popover_separator(dark)),
    )
    .child(render_action_row(settings_action, style))
}
