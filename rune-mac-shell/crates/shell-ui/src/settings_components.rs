//! Settings -> "组件管理" (`PAGE_COMPONENTS`) presentation, 4-locale first-run copy,
//! spacious single-column component rows (no icons, no enabled counter), and locked-menu banner.

use macos_kit::MacTheme;
use macos_kit::containers::{MacFormRow, MacGroupedForm};
use macos_kit::controls::MacSwitch;
use macos_kit::icons::MacIcon;
use rune::{Color, El, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};

use crate::UiLocale;
use crate::onboarding::OnboardingComponent;

use super::{Change, SettingsState};

pub(super) fn locked_prompt_text(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => "请先选择启用的组件并点击 保存并启用",
        UiLocale::ZhTw | UiLocale::ZhHk => "請先選擇啟用的組件並點擊 儲存並啟用",
        UiLocale::EnUs => "Please select the components to enable and click Save & Enable",
    }
}

pub(super) fn first_run_title(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => "请选择你想开启的功能",
        UiLocale::ZhTw | UiLocale::ZhHk => "請選擇你想開啟的功能",
        UiLocale::EnUs => "Choose the features you want to enable",
    }
}

pub(super) fn first_run_subtitle(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => "默认全部启用，关闭则停用，右下角按钮保存",
        UiLocale::ZhTw | UiLocale::ZhHk => "預設全部啟用，關閉則停用，右下角按鈕儲存",
        UiLocale::EnUs => "All enabled by default. Turn off to disable, then save at the bottom right.",
    }
}

fn overview_subtitle(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => "按需开启或停用 NanoDock 核心组件与内置工具，修改后点击右下角保存生效。",
        UiLocale::ZhTw | UiLocale::ZhHk => "按需開啟或停用 NanoDock 核心組件與內建工具，修改後點擊右下角儲存生效。",
        UiLocale::EnUs => "Enable or disable NanoDock core modules and built-in tools, then click Save & Enable.",
    }
}

pub(super) fn save_and_enable_text(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => "保存并启用",
        UiLocale::ZhTw | UiLocale::ZhHk => "儲存並啟用",
        UiLocale::EnUs => "Save & Enable",
    }
}

fn saved_feedback_text(locale: UiLocale) -> &'static str {
    match locale {
        UiLocale::ZhCn => "已保存并启用所选组件",
        UiLocale::ZhTw | UiLocale::ZhHk => "已儲存並啟用所選組件",
        UiLocale::EnUs => "Component settings saved and applied",
    }
}

fn build_component_row_card(
    comp: OnboardingComponent,
    enabled: bool,
    locale: UiLocale,
    theme: &MacTheme,
) -> El {
    let pal = theme.palette();
    let card_bg = if theme.reduce_transparency {
        if theme.dark {
            if enabled {
                Color::p3(0.17, 0.17, 0.19)
            } else {
                Color::p3(0.135, 0.135, 0.15)
            }
        } else if enabled {
            Color::p3(0.99, 0.99, 1.0)
        } else {
            Color::p3(0.94, 0.94, 0.95)
        }
    } else if theme.dark {
        Color::WHITE.alpha(if enabled { 0.064 } else { 0.034 })
    } else {
        Color::BLACK.alpha(if enabled { 0.030 } else { 0.017 })
    };

    let card_border = if theme.reduce_transparency {
        if theme.dark {
            Color::WHITE.alpha(if enabled { 0.18 } else { 0.10 })
        } else {
            Color::BLACK.alpha(if enabled { 0.14 } else { 0.08 })
        }
    } else if theme.dark {
        Color::WHITE.alpha(if enabled { 0.105 } else { 0.055 })
    } else {
        Color::BLACK.alpha(if enabled { 0.072 } else { 0.042 })
    };

    let title_color = if enabled {
        pal.label_primary
    } else {
        pal.label_secondary
    };
    let brand_color = pal.label_tertiary;
    let desc_color = if enabled {
        pal.label_secondary
    } else {
        pal.label_tertiary
    };

    let switch_el = MacSwitch::new(enabled)
        .key(format!("settings-component-switch-{}", comp.key_slug()))
        .label(format!("{} - {}", comp.brand_name(), comp.subtitle(locale)))
        .hide_label()
        .on_toggle(move |st: &mut SettingsState| {
            st.component_draft.toggle(comp);
            st.components_saved_feedback = false;
        })
        .build(theme);

    let title_line = row()
        .gap(8.)
        .center_y()
        .child(
            text(comp.subtitle(locale))
                .font(TextStyle::new(14., 620.))
                .color(title_color),
        )
        .child(
            text(comp.brand_name())
                .font(TextStyle::new(12., 500.))
                .color(brand_color),
        );

    let text_col = col()
        .grow(1.0)
        .shrink()
        .min_w(0.)
        .gap(5.)
        .child(title_line)
        .child(
            text(comp.description(locale))
                .font(TextStyle::new(12., 440.))
                .color(desc_color)
                .wrap()
                .w_full()
                .min_w(0.),
        );

    row()
        .key(format!("settings-component-row-{}", comp.key_slug()))
        .w_full()
        .px(18.)
        .py(15.)
        .gap(16.)
        .center_y()
        .radius(13.)
        .continuous_corners()
        .fill(card_bg)
        .border(theme.hairline_dip(), card_border)
        .child(text_col)
        .child(switch_el)
}

fn build_components_header(s: &SettingsState, theme: &MacTheme) -> El {
    let locale = s.data.locale;
    let pal = theme.palette();

    if s.first_run_setup_locked {
        col()
            .key("settings-components-first-run-header")
            .w_full()
            .gap(4.)
            .child(
                text(first_run_title(locale))
                    .font(TextStyle::new(18., 660.))
                    .color(pal.label_primary),
            )
            .child(
                text(first_run_subtitle(locale))
                    .font(TextStyle::new(12.5, 450.))
                    .color(pal.label_secondary)
                    .wrap(),
            )
    } else {
        text(overview_subtitle(locale))
            .key("settings-components-overview")
            .font(TextStyle::new(12.5, 450.))
            .color(pal.label_secondary)
            .wrap()
            .w_full()
            .min_w(0.)
    }
}

fn build_components_footer(s: &SettingsState, theme: &MacTheme) -> El {
    let locale = s.data.locale;
    let pal = theme.palette();
    let accent = theme.accent_color();
    let save_label = save_and_enable_text(locale);
    let save_btn = row()
        .key("settings-components-save")
        .role("button")
        .label(save_label)
        .h(34.)
        .px(18.)
        .center()
        .radius(9.)
        .continuous_corners()
        .fill(accent)
        .border(1.0, Color::WHITE.alpha(0.24))
        .hover(accent.alpha(0.88))
        .hit()
        .on_press(|st: &mut SettingsState| {
            let chosen = st.component_draft;
            st.first_run_setup_locked = false;
            st.lock_notice = None;
            st.components_saved_feedback = true;
            st.data.components = chosen;
            st.data.onboarding_completed = true;
            st.send(Change::SaveComponents(chosen));
        })
        .child(
            text(save_label)
                .font(TextStyle::new(13., 620.))
                .color(Color::WHITE),
        );

    let mut footer = row()
        .key("settings-components-footer")
        .w_full()
        .px(24.)
        .pt(12.)
        .pb(18.)
        .center_y();

    if !s.first_run_setup_locked && s.components_saved_feedback {
        footer = footer.child(
            row()
                .key("settings-components-saved-badge")
                .gap(6.)
                .center_y()
                .child(icon(&MacIcon::CHECKMARK_CIRCLE, 13.).color(accent))
                .child(
                    text(saved_feedback_text(locale))
                        .font(TextStyle::new(12., 520.))
                        .color(pal.label_secondary),
                ),
        );
    }

    footer.child(spacer()).child(save_btn)
}

/// Builds the full Settings content area for `PAGE_COMPONENTS`:
/// - First-run entry only: top-left heading + helper subtitle
/// - Normal mode: concise overview description (no enabled counter)
/// - Optional lock warning when clicking any locked sidebar tab before saving
/// - Spacious single-column component rows (one per row, no icons)
/// - Bottom-right primary "保存并启用" button
pub(super) fn build_components_content(s: &SettingsState, theme: &MacTheme) -> El {
    let locale = s.data.locale;
    let pal = theme.palette();

    let mut content = col()
        .w_full()
        .px(24.)
        .py(20.)
        .gap(14.)
        .child(build_components_header(s, theme));

    if let Some(notice) = &s.lock_notice {
        let warn_tint = Color::p3(0.96, 0.62, 0.08);
        let banner_fill = warn_tint.alpha(if theme.dark { 0.16 } else { 0.12 });
        let banner_border = warn_tint.alpha(if theme.dark { 0.42 } else { 0.36 });
        content = content.child(
            row()
                .key("settings-components-lock-notice")
                .w_full()
                .px(12.)
                .py(9.)
                .gap(8.)
                .center_y()
                .radius(10.)
                .continuous_corners()
                .fill(banner_fill)
                .border(1.0, banner_border)
                .child(icon(&MacIcon::LOCK, 13.).color(warn_tint))
                .child(
                    text(notice.as_str())
                        .font(TextStyle::new(12.5, 580.))
                        .color(pal.label_primary),
                ),
        );
    }

    if let Some(error) = &s.error {
        content = content.child(
            MacGroupedForm::new()
                .key("settings-error")
                .row(MacFormRow::new(super::Label::Failed.text(locale)).subtitle(error.clone()))
                .build(theme),
        );
    }

    let mut list = col().key("settings-components-form").w_full().gap(10.);
    for comp in OnboardingComponent::ALL {
        let enabled = s.component_draft.is_enabled(comp);
        list = list.child(build_component_row_card(comp, enabled, locale, theme));
    }
    content = content.child(list);

    let viewport = col()
        .key("settings-page-components")
        .w_full()
        .grow(1.0)
        .min_h(0.)
        .scroll(ScrollSpec::default())
        .scroll_fade(rune::ScrollFade::feather(14.))
        .child(content);

    col()
        .key("settings-components-root")
        .w_full()
        .h_full()
        .min_h(0.)
        .child(viewport)
        .child(
            el().w_full()
                .h(theme.hairline_dip())
                .fill(crate::colors::popover_separator(theme.dark))
                .a11y_hidden(),
        )
        .child(build_components_footer(s, theme))
}
