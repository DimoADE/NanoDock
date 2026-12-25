//! 26pt bottom index health & telemetry status bar: live green/amber backend indicator, Tier C
//! NTFS upgrade CTA button, matched count & millisecond latency readout, and `[?] Syntax` trigger.

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use rune::{El, TextStyle, col, el, icon, row, spacer, text};

use shell_ui::colors::SearchColors;

use super::model::{NANOSEARCH_STATUS_BAR_HEIGHT_DIP, NanoSearchCallbacks, NanoSearchTier};
use super::state::{NanoSearchState, format_elapsed_ms, format_thousands};
use super::strings::search_strings;

/// Builds the 26pt bottom index status & health bar.
pub(crate) fn build_status_bar(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    let s = search_strings(state.locale);

    let left_group = build_status_left_group(state, callbacks, &s, theme, colors);
    let syntax_trigger = build_syntax_trigger(state, &s, theme, colors);

    let match_summary = if state.is_scanning {
        format!(
            "{} · {} {} {} ({})",
            s.scanning_badge,
            s.matched_prefix,
            format_thousands(state.total_matched),
            s.items_unit,
            format_elapsed_ms(state.elapsed_ms),
        )
    } else {
        format!(
            "{} {} {} ({})",
            s.matched_prefix,
            format_thousands(state.total_matched),
            s.items_unit,
            format_elapsed_ms(state.elapsed_ms),
        )
    };

    let bar = row()
        .key("nanosearch-status-bar")
        .w_full()
        .h(NANOSEARCH_STATUS_BAR_HEIGHT_DIP)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .fill(colors.status_bar_bg)
        .child(left_group)
        .child(spacer())
        .child(
            text(match_summary)
                .font(TextStyle::new(11.0, 480.0))
                .color(palette.label_tertiary),
        )
        .child(
            el().size(theme.hairline_dip(), 12.0)
                .fill(colors.column_divider)
                .a11y_hidden(),
        )
        .child(syntax_trigger);

    col()
        .key("nanosearch-status-wrap")
        .w_full()
        .child(
            el().w_full()
                .h(theme.hairline_dip())
                .fill(colors.hairline)
                .a11y_hidden(),
        )
        .child(bar)
}

fn build_status_left_group(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    s: &super::strings::SearchStrings,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    let (dot_color, is_fast) = if state.is_scanning {
        (colors.status_dot_scanning, state.tier != NanoSearchTier::PortableFallback)
    } else {
        match state.tier {
            NanoSearchTier::NtfsService | NanoSearchTier::DirectUsn => {
                (colors.status_dot_fast, true)
            }
            NanoSearchTier::PortableFallback => (colors.status_dot_portable, false),
        }
    };

    let mode_summary = if state.total_indexed > 0 {
        format!(
            "{} ({} {} · {} {})",
            s.tier_label(state.tier),
            state.volume_count,
            s.volumes_unit,
            format_thousands(state.total_indexed),
            s.items_unit,
        )
    } else {
        s.tier_label(state.tier).to_owned()
    };

    let mut left_group = row()
        .key("nanosearch-status-left")
        .gap(6.0)
        .center_y()
        .shrink()
        .min_w(0.0)
        .child(
            el().size(7.0, 7.0)
                .radius(3.5)
                .fill(dot_color)
                .a11y_hidden(),
        );

    if is_fast {
        left_group = left_group.child(
            icon(&MacIcon::BOLT_CIRCLE, 12.0)
                .color(dot_color)
                .a11y_hidden(),
        );
    }

    left_group = left_group.child(
        text(mode_summary)
            .font(TextStyle::new(11.0, 480.0))
            .color(palette.label_secondary)
            .truncate()
            .shrink(),
    );

    if state.tier == NanoSearchTier::PortableFallback {
        let on_upgrade = callbacks.on_upgrade_service.clone();
        left_group = left_group.child(
            row()
                .key("nanosearch-upgrade-ntfs-btn")
                .role("button")
                .label(s.upgrade_ntfs_cta)
                .h(18.0)
                .px(8.0)
                .gap(4.0)
                .radius(9.0)
                .continuous_corners()
                .center_y()
                .fill(colors.upgrade_pill_bg)
                .border(1.0, colors.upgrade_pill_border)
                .hover(colors.upgrade_pill_hover_bg)
                .hit()
                .no_window_drag()
                .on_press(move |_st: &mut NanoSearchState| {
                    if let Some(cb) = &on_upgrade {
                        cb();
                    }
                })
                .child(
                    icon(&MacIcon::BOLT_CIRCLE, 10.5)
                        .color(colors.upgrade_pill_fg)
                        .a11y_hidden(),
                )
                .child(
                    text(s.upgrade_ntfs_cta)
                        .font(TextStyle::new(10.5, 600.0))
                        .color(colors.upgrade_pill_fg),
                ),
        );
    }
    left_group
}

fn build_syntax_trigger(
    state: &NanoSearchState,
    s: &super::strings::SearchStrings,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    row()
        .key("nanosearch-status-syntax-btn")
        .role("button")
        .label(s.syntax_help)
        .help(s.syntax_help)
        .h(19.0)
        .px(7.0)
        .gap(4.0)
        .radius(6.0)
        .center_y()
        .fill(if state.syntax_popover_open {
            colors.search_option_active_bg
        } else {
            rune::Color::TRANSPARENT
        })
        .hover(colors.row_hover_bg)
        .hit()
        .no_window_drag()
        .on_press(|st: &mut NanoSearchState| {
            st.context_menu_open = false;
            st.syntax_popover_open = !st.syntax_popover_open;
        })
        .child(
            icon(&MacIcon::QUESTION_CIRCLE, 11.5)
                .color(if state.syntax_popover_open {
                    colors.search_option_active_fg
                } else {
                    palette.label_secondary
                })
                .a11y_hidden(),
        )
        .child(
            text(s.syntax_button_short)
                .font(TextStyle::new(11.0, 520.0))
                .color(if state.syntax_popover_open {
                    colors.search_option_active_fg
                } else {
                    palette.label_secondary
                }),
        )
}
