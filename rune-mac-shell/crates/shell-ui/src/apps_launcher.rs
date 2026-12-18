//! macOS 26-style frosted-glass floating Apps Launcher (`apps_launcher_view`) built purely with
//! declarative Rune primitives: immediate search bar, 8 category filter chips (`All` + 7
//! categories), Recently Launched row (`<= 6`), virtualized scrollable 6-column application grid,
//! keyboard arrow/`Enter`/`Escape` navigation, mouse-wheel scrolling, right-click "Pin to Dock" /
//! "Unpin from Dock" in-window menu, and mandatory `Reduce Motion` compliance (`<= 80 ms` pure
//! opacity fade or instant snap).

use rune::{Cx, El, Key, KeyEvent, Spring, Tx, col, el};

use crate::colors::{
    FloatingElevation, GlassMaterialVariant, apply_floating_elevation_shadow,
    apply_popover_dual_hairline_bezel_with_accessibility, fg_muted, fg_primary, fg_secondary,
    popover_card_border, popover_card_fill, popover_hover_fill, popover_separator,
};
pub use crate::tokens::{
    APPS_LAUNCHER_CHIPS_HEIGHT_DIP, APPS_LAUNCHER_CORNER_RADIUS_DIP, APPS_LAUNCHER_GRID_COLUMNS,
    APPS_LAUNCHER_HEIGHT_DIP, APPS_LAUNCHER_INNER_RADIUS_DIP, APPS_LAUNCHER_MAX_RECENT,
    APPS_LAUNCHER_PADDING_DIP, APPS_LAUNCHER_RECENT_SECTION_HEIGHT_DIP,
    APPS_LAUNCHER_SCROLLBAR_GUTTER_DIP, APPS_LAUNCHER_SEARCH_HEIGHT_DIP,
    APPS_LAUNCHER_SECTION_HEADER_HEIGHT_DIP, APPS_LAUNCHER_TILE_GAP_DIP,
    APPS_LAUNCHER_TILE_HEIGHT_DIP, APPS_LAUNCHER_TILE_ICON_SIZE_DIP, APPS_LAUNCHER_TILE_WIDTH_DIP,
    APPS_LAUNCHER_WIDTH_DIP, POPOVER_SHADOW_MARGIN_DIP, POPOVER_SOFT_CLIP_BOTTOM_DIP,
    POPOVER_SOFT_CLIP_EDGE_DIP, START_MENU_FOOTER_HEIGHT_DIP,
};

#[path = "apps_launcher_sections/floating_grid.rs"]
mod floating_grid;
#[path = "apps_launcher_sections/footer.rs"]
mod footer;
#[path = "apps_launcher_sections/menus.rs"]
pub(crate) mod menus;
#[path = "apps_launcher_sections/model.rs"]
mod model;
#[path = "apps_launcher_sections/scrollbar.rs"]
mod scrollbar;
#[path = "apps_launcher_sections/sections.rs"]
mod sections;
#[path = "apps_launcher_sections/state.rs"]
mod state;

pub use model::{
    AppsLauncherCallbacks, AppsLauncherCategory, AppsLauncherItem, AppsLauncherPinCallback,
    AppsLauncherProgressCallback, AppsLauncherQueryCallback, AppsLauncherRenameCallback,
    AppsLauncherSimpleCallback, AppsLauncherStringCallback, AppsLauncherSyncQueryCallback,
    AppsLauncherToolbarCallback, AppsLauncherVisibleStartCallback, LauncherSortMode,
    LauncherToolbarAction, StartMenuAction, StartMenuActionCallback,
};
pub use state::AppsLauncherState;

#[cfg(test)]
use scrollbar::scrollbar_thumb_rect_for;
use scrollbar::build_scrollbar_track;
use sections::{
    LauncherThemeCtx, build_category_chips_row, build_grid_scroll_viewport,
    build_grid_section_header, build_recent_section, build_search_bar, build_tile_context_menu,
    reveal_selected_row,
};

const APPS_LAUNCHER_SCROLL_KEY: &str = "apps-launcher-grid-scroll";

mod palette {
    use rune::Color;

    use crate::colors::srgb_rgba;

    #[inline]
    pub(super) fn chip_inactive_bg(dark: bool) -> Color {
        if dark {
            Color::WHITE.alpha(0.08)
        } else {
            srgb_rgba(0, 0, 0, 0.06)
        }
    }
}

#[inline]
pub(super) fn scrollbar_thumb_tint_spring(reduce_motion: bool) -> Spring {
    if reduce_motion {
        Spring::new(0.01, 0.0)
    } else {
        Spring::new(0.14, 0.0)
    }
}

fn build_launcher_card(s: &AppsLauncherState, clipped_content: El, dark: bool, scale: f32) -> El {
    let margin = s.shadow_margin_dip.max(0.0);
    let material = crate::surface_material::SurfaceMaterial::popover(
        GlassMaterialVariant::Regular,
        s.surface_style,
        dark,
        s.reduce_transparency,
    )
    .with_dpi_scale(scale);
    let is_liquid_glass = material.is_liquid_glass();
    let mut card_shell = material.apply(
        col()
            .key(format!("apps-launcher-card-{}", s.open_generation))
            .radius(APPS_LAUNCHER_CORNER_RADIUS_DIP)
            .continuous_corners(),
    );
    card_shell = if margin > 0.0 {
        apply_floating_elevation_shadow(
            card_shell.size(APPS_LAUNCHER_WIDTH_DIP, APPS_LAUNCHER_HEIGHT_DIP),
            FloatingElevation::Panel,
            dark,
        )
    } else {
        card_shell.w_full().h_full()
    };

    let framed = if is_liquid_glass {
        card_shell
    } else {
        apply_popover_dual_hairline_bezel_with_accessibility(
            card_shell,
            scale,
            dark,
            s.reduce_transparency,
        )
    };
    framed
        .origin(0.5, 0.0)
        .live_scale(&s.enter_scale)
        .live_opacity(&s.enter_opacity)
        .on_mount(|state: &mut AppsLauncherState, tx: &mut Tx| {
            if !state.open_anim.settled {
                tx.wake_after(std::time::Duration::ZERO);
            }
        })
        .child(clipped_content)
}

fn wrap_launcher_root(card: El, margin: f32) -> El {
    let root = el()
        .key("apps-launcher-root")
        .w_full()
        .h_full()
        .focusable(true)
        .no_focus_ring()
        .on_key_preview(
            |state: &mut AppsLauncherState, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                Key::Escape => {
                    if state.renaming_app.is_some() {
                        state.cancel_rename_dialog();
                    } else if state.power_menu_open
                        || state.context_menu_app_id.is_some()
                        || state.toolbar_menu_open
                    {
                        state.dismiss_tile_context_menu();
                    } else if state.floating_folder.is_some() {
                        if let Some(fi) = state.floating_folder {
                            let name = state.floating_folder_title.text.clone();
                            state.apply_floating_edit(crate::apps_launcher_classic::Edit::Rename {
                                folder: fi,
                                name,
                            });
                        }
                        state.floating_folder = None;
                        state.query.focused = true;
                    } else if state.editing {
                        state.editing = false;
                    } else if let Some(cb) = &state.callbacks.on_dismiss {
                        cb();
                    }
                    true
                }
                Key::Left if !state.query.focused => {
                    state.move_left();
                    reveal_selected_row(state, tx);
                    true
                }
                Key::Right if !state.query.focused => {
                    state.move_right();
                    reveal_selected_row(state, tx);
                    true
                }
                Key::Up if !state.query.focused => {
                    state.move_up();
                    reveal_selected_row(state, tx);
                    true
                }
                Key::Down if !state.query.focused => {
                    state.move_down();
                    reveal_selected_row(state, tx);
                    true
                }
                Key::Enter if !state.query.focused => {
                    state.activate_selected();
                    true
                }
                _ => false,
            },
        );

    if margin > 0.0 {
        let outer_pad = 1.0_f32.min(margin);
        let inner_pad = (margin - outer_pad).max(0.0);
        let shadow_clip = el()
            .key("apps-launcher-shadow-clip")
            .w_full()
            .h_full()
            .clip_fade(
                POPOVER_SOFT_CLIP_EDGE_DIP,
                POPOVER_SOFT_CLIP_EDGE_DIP,
                POPOVER_SOFT_CLIP_EDGE_DIP,
                POPOVER_SOFT_CLIP_BOTTOM_DIP,
            )
            .padding(inner_pad)
            .child(card);
        root.padding(outer_pad).child(shadow_clip)
    } else {
        root.child(card)
    }
}

/// Declarative Rune view for the macOS 26-style frosted-glass floating Apps Launcher window.
pub fn apps_launcher_view(s: &AppsLauncherState, cx: &mut Cx<AppsLauncherState>) -> El {
    let dark = s.dark;
    let scale = cx.env().scale.max(0.5);
    let ctx = LauncherThemeCtx {
        dark,
        scale,
        reduce_transparency: s.reduce_transparency,
        icon_tiles: s.icon_tiles,
        strings: s.locale.strings(),
        primary: fg_primary(dark),
        secondary: fg_secondary(dark),
        muted: fg_muted(dark),
        hover_bg: popover_hover_fill(dark),
        sep: popover_separator(dark),
        card_well: popover_card_fill(dark),
        card_border: popover_card_border(dark),
    };

    let search_bar = || build_search_bar(s, &ctx);
    let chips_row = build_category_chips_row(s, &ctx);

    // Assemble card interior vertically (`min_h(0.0)` allows the scroll viewport below to bound).
    let mut inner = col()
        .key("apps-launcher-inner")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(APPS_LAUNCHER_PADDING_DIP)
        .gap(8.0);
    if !s.search_bottom { inner=inner.child(search_bar()); }
    inner=inner.child(chips_row);

    // 3. Optional Recently Launched row (up to 6 recent launches when query is empty & `All` selected).
    if s.should_show_recent_row() {
        inner = inner.child(build_recent_section(s, &ctx));
    }

    // 4. Main application grid section header + editable tile grid or virtualized fallback.
    let use_editable_grid = s.query.text.trim().is_empty()
        && s.selected_category == AppsLauncherCategory::All
        && !s.floating_tiles.is_empty();
    let visible = s.visible_apps();
    let section_header = build_grid_section_header(
        s,
        if use_editable_grid {
            s.floating_tiles.len()
        } else {
            visible.len()
        },
        &ctx,
    );
    let grid_container = if use_editable_grid {
        el().key("apps-launcher-grid-viewport")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(floating_grid::build_floating_editable_grid(s, &ctx))
    } else {
        let scroll_viewport = build_grid_scroll_viewport(s, &visible, &ctx);
        let scrollbar_track = build_scrollbar_track(s);
        el().key("apps-launcher-grid-viewport")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(scroll_viewport)
            .child(scrollbar_track)
    };

    inner = inner.child(section_header).child(grid_container);
    if s.search_bottom {
        inner = inner.child(search_bar());
    }
    inner = inner.child(footer::build_start_menu_footer(s, &ctx));

    // 5. Wrap card content + optional folder modal, toolbar `⋮` menu, power menu, context menu, and rename dialog.
    let mut clipped_content = el()
        .key("apps-launcher-card-clip")
        .w_full()
        .h_full()
        .radius(APPS_LAUNCHER_CORNER_RADIUS_DIP)
        .clip_rounded(APPS_LAUNCHER_CORNER_RADIUS_DIP)
        .child(inner);

    if let Some(folder_overlay) = floating_grid::build_floating_folder_overlay(s, &ctx) {
        clipped_content = clipped_content.child(folder_overlay);
    }
    if s.toolbar_menu_open {
        let anchor_y = if s.search_bottom {
            APPS_LAUNCHER_HEIGHT_DIP
                - APPS_LAUNCHER_PADDING_DIP
                - START_MENU_FOOTER_HEIGHT_DIP
                - 8.0
                - APPS_LAUNCHER_SEARCH_HEIGHT_DIP
                - 6.0
        } else {
            APPS_LAUNCHER_PADDING_DIP + APPS_LAUNCHER_SEARCH_HEIGHT_DIP + 4.0
        };
        clipped_content = clipped_content.child(menus::build_toolbar_dropdown_menu(
            s,
            [APPS_LAUNCHER_WIDTH_DIP - APPS_LAUNCHER_PADDING_DIP, anchor_y],
            (APPS_LAUNCHER_WIDTH_DIP, APPS_LAUNCHER_HEIGHT_DIP),
            scale,
        ));
    }
    if s.power_menu_open {
        clipped_content = clipped_content.child(footer::build_power_dropdown_menu(s, &ctx));
    }
    if let Some(ref target_id) = s.context_menu_app_id {
        clipped_content = clipped_content.child(build_tile_context_menu(s, target_id, &ctx));
    }
    if let Some(modal) = menus::build_rename_modal(
        s,
        (APPS_LAUNCHER_WIDTH_DIP, APPS_LAUNCHER_HEIGHT_DIP),
        scale,
    ) {
        clipped_content = clipped_content.child(modal);
    }

    let card = build_launcher_card(s, clipped_content, dark, scale);
    wrap_launcher_root(card, s.shadow_margin_dip.max(0.0))
}

#[cfg(test)]
mod tests;
