//! 32pt horizontal category filter chip strip (`All`, `Folder`, `Document`, `Picture`, `Video`,
//! `Audio`, `Archive`, `Application`) with icons, match-count badges, and `Alt+1..8` tooltips.

use macos_kit::MacTheme;
use rune::{El, TextStyle, col, el, icon, row, text};

use shell_ui::colors::SearchColors;

use super::model::{
    NANOSEARCH_FILTER_BAR_HEIGHT_DIP, NanoSearchCallbacks, NanoSearchCategory,
};
use super::state::{NanoSearchState, format_thousands};
use super::strings::search_strings;

const CHIP_HEIGHT_DIP: f32 = 22.0;
const CHIP_RADIUS_DIP: f32 = 11.0;

/// Builds the 32pt category filter capsule strip beneath the top search bar.
pub(crate) fn build_filter_chips_bar(
    state: &NanoSearchState,
    callbacks: &NanoSearchCallbacks,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let s = search_strings(state.locale);
    let mut strip = row()
        .key("nanosearch-filter-chips-bar")
        .role("tablist")
        .w_full()
        .h(NANOSEARCH_FILTER_BAR_HEIGHT_DIP)
        .px(14.0)
        .gap(6.0)
        .center_y()
        .fill(colors.chip_bar_bg);

    for cat in NanoSearchCategory::ALL {
        let idx = cat.index();
        let active = state.category == cat;
        let label = s.category_label(cat);
        let count = state.category_counts[idx];
        strip = strip.child(build_category_chip(
            cat, label, count, active, callbacks, theme, colors,
        ));
    }

    col()
        .key("nanosearch-filter-chips-wrap")
        .w_full()
        .child(strip)
        .child(
            el().w_full()
                .h(theme.hairline_dip())
                .fill(colors.hairline)
                .a11y_hidden(),
        )
}

#[allow(clippy::too_many_arguments)]
fn build_category_chip(
    cat: NanoSearchCategory,
    label: &'static str,
    count: Option<usize>,
    active: bool,
    callbacks: &NanoSearchCallbacks,
    theme: &MacTheme,
    colors: &SearchColors,
) -> El {
    let palette = theme.palette();
    let on_change = callbacks.on_category_change.clone();
    let hotkey = cat.index() + 1;
    let tooltip = format!("{label} (Alt+{hotkey})");

    let fg = if active {
        colors.chip_active_fg
    } else {
        palette.label_secondary
    };
    let border_color = if active {
        colors.chip_active_border
    } else {
        colors.chip_border
    };
    let border_w = if active || theme.reduce_transparency {
        1.0
    } else {
        theme.hairline_dip()
    };

    let mut chip = row()
        .key(format!("nanosearch-cat-chip-{}", cat.index()))
        .role("tab")
        .label(label)
        .help(tooltip)
        .h(CHIP_HEIGHT_DIP)
        .px(9.0)
        .gap(5.0)
        .radius(CHIP_RADIUS_DIP)
        .continuous_corners()
        .center_y()
        .fill(if active {
            colors.chip_active_bg
        } else {
            colors.chip_bg
        })
        .border(border_w, border_color)
        .hover(if active {
            colors.chip_active_bg
        } else {
            colors.chip_hover_bg
        })
        .hit()
        .no_window_drag()
        .on_press(move |st: &mut NanoSearchState| {
            st.dismiss_popups();
            st.category = cat;
            st.scroll_offset = 0.0;
            if let Some(cb) = &on_change {
                cb(cat);
            }
        })
        .child(icon(cat.icon(), 11.5).color(fg).a11y_hidden())
        .child(
            text(label)
                .font(TextStyle::new(11.5, if active { 600.0 } else { 480.0 }))
                .color(fg),
        );

    if let Some(n) = count {
        chip = chip.child(
            row()
                .h(15.0)
                .px(5.0)
                .radius(7.5)
                .center()
                .fill(if active {
                    colors.chip_badge_active_bg
                } else {
                    colors.chip_badge_bg
                })
                .child(
                    text(format_badge_count(n))
                        .font(TextStyle::new(10.0, 560.0))
                        .color(if active {
                            colors.chip_active_fg
                        } else {
                            palette.label_tertiary
                        }),
                ),
        );
    }

    chip
}

fn format_badge_count(n: usize) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 10_000 {
        format!("{}k", n / 1_000)
    } else {
        format_thousands(n)
    }
}
