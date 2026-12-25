//! Sidebar navigation and bounded preview-cache helpers for [`super::gallery_window::Gallery`].

use std::collections::HashSet;

use macos_kit::{MacTheme, chrome::MacSidebarItem, icons::MacIcon};
use macos_optical::{MacosOpticalElExt, ProgressiveBlurSpec};
use rune::{Color, Cx, El, HelpLook, Icon, Live, ScrollFade, ScrollSpec, Shadow, Side, TextStyle, col, el};
use shell_widget_ir::{SfSymbol, WidgetCategory};

use crate::{
    UiLocale,
    colors::{gallery_preview_stage_rim, gallery_preview_stage_shadow},
    settings_window::Label,
    widget_renderer::icon_for_sf_symbol,
};

use super::gallery_island::is_gallery_island_registered;
use super::gallery_island_catalog::IslandCatalogCategory;
use super::gallery_window::{Gallery, SIDEBAR_TOP_INSET, SIDEBAR_W};

const MAX_CACHED_PREVIEW_TREES: usize = 64;
const MAX_CACHED_LIVE_TREES: usize = 64;

impl Gallery {
    /// Bounds cached preview widget trees (`trees` and `live_trees`) to prevent unbounded memory
    /// growth while preserving entries currently referenced by the active draft.
    pub fn bound_preview_caches(&mut self) {
        if self.trees.len() > MAX_CACHED_PREVIEW_TREES {
            let mut keep = HashSet::new();
            for it in self.draft.desktop.iter().chain(&self.draft.accessories) {
                keep.insert((it.widget.as_str(), it.size));
            }
            let excess = self.trees.len().saturating_sub(MAX_CACHED_PREVIEW_TREES);
            let evict: Vec<_> = self
                .trees
                .keys()
                .filter(|(w, sz)| !keep.contains(&(w.as_str(), *sz)))
                .take(excess)
                .cloned()
                .collect();
            for key in evict {
                self.trees.remove(&key);
            }
        }
        if self.live_trees.len() > MAX_CACHED_LIVE_TREES {
            let mut keep = HashSet::new();
            for it in &self.draft.desktop {
                if let Some(id) = it.existing {
                    keep.insert((false, id));
                }
            }
            for it in &self.draft.accessories {
                if let Some(id) = it.existing {
                    keep.insert((true, id));
                }
            }
            let excess = self.live_trees.len().saturating_sub(MAX_CACHED_LIVE_TREES);
            let evict: Vec<_> = self
                .live_trees
                .keys()
                .filter(|k| !keep.contains(*k))
                .take(excess)
                .copied()
                .collect();
            for key in evict {
                self.live_trees.remove(&key);
            }
        }
    }
}

/// Outer inset and rounded container framing the right-hand preview pane with the same calm
/// clean surface fill across Original Card, Liquid Glass, and NanoIsland modes.
pub(super) fn gallery_preview_stage_shell(
    preview_w: f32,
    body_h: f32,
    dark: bool,
    reduced: bool,
    plain_fill: Color,
    wheel_scroll_key: Option<String>,
    children: Vec<El>,
) -> El {
    const INSET_T: f32 = 14.0;
    const INSET_R: f32 = 14.0;
    const INSET_B: f32 = 14.0;
    const STAGE_RADIUS: f32 = 22.0;

    let stage_w = (preview_w - INSET_R).max(1.0);
    let stage_h = (body_h - INSET_T - INSET_B).max(1.0);
    let mut stage = col()
        .key("gallery-preview-pane")
        .w(stage_w)
        .h(stage_h)
        .min_h(0.)
        .padding(16.)
        .gap(14.)
        .radius(STAGE_RADIUS)
        .continuous_corners()
        .clip_rounded(STAGE_RADIUS)
        .fill(plain_fill)
        .border(1.0, gallery_preview_stage_rim(dark, reduced));
    if let Some(scroll_key) = wheel_scroll_key {
        stage = stage.wheel_scrolls(scroll_key);
    }

    for child in children {
        stage = stage.child(child);
    }

    let mut frame = el().w(stage_w).h(stage_h).radius(STAGE_RADIUS).continuous_corners();
    if !reduced {
        frame = frame.shadow(4.0, 18.0, gallery_preview_stage_shadow(dark));
    }
    let frame = frame.child(stage);

    col()
        .w(preview_w)
        .h(body_h)
        .min_h(0.)
        .pt(INSET_T)
        .pr(INSET_R)
        .pb(INSET_B)
        .child(frame)
}

fn category_icon(category: WidgetCategory) -> &'static Icon {
    match category {
        WidgetCategory::Clock => icon_for_sf_symbol(SfSymbol::Clock),
        WidgetCategory::Weather => icon_for_sf_symbol(SfSymbol::CloudSun),
        WidgetCategory::Productivity => icon_for_sf_symbol(SfSymbol::CheckCircle),
        WidgetCategory::System => icon_for_sf_symbol(SfSymbol::Cpu),
        WidgetCategory::Media => icon_for_sf_symbol(SfSymbol::MusicNote),
        WidgetCategory::Finance => icon_for_sf_symbol(SfSymbol::ChartLineUp),
        WidgetCategory::Photos => icon_for_sf_symbol(SfSymbol::Photo),
        WidgetCategory::Utilities => icon_for_sf_symbol(SfSymbol::Wrench),
    }
}

fn build_sidebar_group(s: &Gallery, mut list: El, nc: bool, theme: &MacTheme) -> El {
    let (key, label, root_icon, expanded) = if nc {
        (
            "gallery-nc",
            Label::Notifications.text(s.locale),
            &MacIcon::BELL,
            s.nc_expanded,
        )
    } else {
        (
            "gallery-desktop",
            s.desktop_label(),
            icon_for_sf_symbol(SfSymbol::Layers),
            s.desktop_expanded,
        )
    };
    let cats = s.categories_for(nc);
    let mut root_item = MacSidebarItem::new(key, label)
        .icon(root_icon)
        .selected(
            !s.workshop.active
                && !s.island_studio.active
                && s.notifications == nc
                && s.category.is_none(),
        )
        .on_select(move |g: &mut Gallery| g.select(nc, None));
    if !cats.is_empty() {
        root_item = root_item
            .expanded(expanded)
            .on_toggle_expand(move |g: &mut Gallery, _| {
                if nc {
                    g.nc_expanded = !g.nc_expanded;
                } else {
                    g.desktop_expanded = !g.desktop_expanded;
                }
            });
    }
    list = list.child(root_item.build(theme));
    if expanded {
        let prefix = if nc { "gallery-nc" } else { "gallery-desktop" };
        for category in cats {
            let item = MacSidebarItem::new(
                format!("{prefix}-{category:?}"),
                s.category_name(category),
            )
            .icon(category_icon(category))
            .depth(1)
            .selected(
                !s.workshop.active
                    && !s.island_studio.active
                    && s.notifications == nc
                    && s.category == Some(category),
            )
            .on_select(move |g: &mut Gallery| g.select(nc, Some(category)));
            list = list.child(item.build(theme));
        }
    }
    list
}

fn build_island_sidebar_group(s: &Gallery, mut list: El, theme: &MacTheme) -> El {
    let expanded = s.island_studio.sidebar_expanded;
    let root_item = MacSidebarItem::new("gallery-island", Label::NanoIslandGroup.text(s.locale))
        .icon(&MacIcon::ISLAND_PILL)
        .selected(s.island_studio.active && s.island_studio.selected_category.is_none())
        .expanded(expanded)
        .on_select(|g: &mut Gallery| g.select_island_category(None))
        .on_toggle_expand(|g: &mut Gallery, _| {
            g.island_studio.sidebar_expanded = !g.island_studio.sidebar_expanded;
        });
    list = list.child(root_item.build(theme));
    if expanded {
        for cat in IslandCatalogCategory::ALL {
            let item = MacSidebarItem::new(
                format!("gallery-island-cat-{}", cat.key_slug()),
                cat.label(s.locale),
            )
            .icon(cat.icon())
            .depth(1)
            .selected(s.island_studio.active && s.island_studio.selected_category == Some(cat))
            .on_select(move |g: &mut Gallery| g.select_island_category(Some(cat)));
            list = list.child(item.build(theme));
        }
    }
    list
}

pub(super) fn gallery_navigation(s: &Gallery, theme: &MacTheme) -> El {
    use macos_kit::tokens::glass::SCROLL_EDGE_SOFT_FEATHER_DIP;

    let mut list = col()
        .key("gallery-sidebar-list")
        .role("list")
        .focus_group()
        .w_full()
        .px(14.)
        .pt(SIDEBAR_TOP_INSET)
        .pb(20.)
        .gap(2.);
    list = build_sidebar_group(s, list, false, theme);
    list = list.child(el().h(10.));
    list = build_sidebar_group(s, list, true, theme);
    list = list.child(el().h(10.));
    let ws_label = match s.locale {
        UiLocale::ZhCn => "创意工坊",
        UiLocale::ZhTw | UiLocale::ZhHk => "創意工坊",
        UiLocale::EnUs => "Workshop",
    };
    list = list.child(
        MacSidebarItem::new("gallery-workshop", ws_label)
            .icon(icon_for_sf_symbol(SfSymbol::Sparkles))
            .selected(s.workshop.active && !s.island_studio.active)
            .on_select(|g: &mut Gallery| g.select_workshop())
            .build(theme),
    );
    if is_gallery_island_registered() || s.island_studio.active {
        list = list.child(el().h(10.));
        list = build_island_sidebar_group(s, list, theme);
    }

    let stops = if theme.reduce_transparency {
        [(0.72, 0.), (0.82, 0.04), (0.90, 0.62)]
    } else {
        [(0.30, 0.), (0.70, 0.18), (0.86, 0.56)]
    };
    let fade = ScrollFade::strength(SIDEBAR_TOP_INSET)
        .stops(&stops)
        .with_end(ScrollFade::feather(SCROLL_EDGE_SOFT_FEATHER_DIP));
    let mut scroll = col()
        .key("gallery-sidebar-scroll")
        .w_full()
        .h_full()
        .min_h(0.)
        .scroll(ScrollSpec::default())
        .scroll_margin(SIDEBAR_TOP_INSET)
        .scroll_fade(fade)
        .child(list);

    let header = el()
        .key("gallery-sidebar-header")
        .absolute(0., 0.)
        .w_full()
        .h(SIDEBAR_TOP_INSET)
        .window_drag()
        .wheel_passes_below();

    let mut panel = el()
        .key("gallery-sidebar-panel")
        .w_full()
        .h_full()
        .min_h(0.)
        .fill(theme.window_bg());
    if !theme.reduce_transparency {
        let opacity = Live::new(0.);
        let blur = el()
            .pin(Some(10.), Some(0.), Some(10.), None)
            .h(SIDEBAR_TOP_INSET)
            .live_opacity(&opacity)
            .progressive_blur(ProgressiveBlurSpec {
                axis_end_frac: [0.5, 0.3],
                end_sigma: 7.,
                screen_alpha: 0.,
                ..Default::default()
            })
            .a11y_hidden();
        scroll = scroll.on_scroll_offset(move |pos| {
            opacity.snap((pos.offset[1] / 14.).clamp(0., 1.));
        });
        panel = panel.child(scroll).child(blur);
    } else {
        panel = panel.child(scroll);
    }
    let panel = panel.child(header);
    let sidebar = el()
        .key("gallery-sidebar")
        .w(SIDEBAR_W)
        .h_full()
        .min_h(0.);
    if s.tiled_sidebar {
        return sidebar.child(crate::win_controls::settings_tiled_sidebar_surface(
            panel, theme, true,
        ));
    }
    let island = crate::win_controls::settings_floating_sidebar_surface(panel, theme, 14.);
    sidebar.padding(8.).child(island)
}

/// Configures the macOS-style hover tooltip look for Widget Gallery & embedded NanoIsland preview.
pub(super) fn configure_gallery_help_look(cx: &mut Cx<Gallery>, theme: &MacTheme) {
    let tip_ink = if theme.dark { Color::WHITE } else { Color::BLACK };
    cx.help_look(
        HelpLook::system(theme.dark)
            .fill(theme.window_bg())
            .ink(theme.palette().label_primary)
            .font(TextStyle::new(11.5, 510.0))
            .padding(8.0, 4.0)
            .ring(theme.hairline_dip(), tip_ink.alpha(0.18))
            .radius(6.0)
            .side(Side::Bottom)
            .arrow(0.0)
            .gap(5.0)
            .delay(0.32)
            .skip_delay(0.35)
            .shadows([Shadow::core_animation(
                0.0,
                2.0,
                5.0,
                Color::BLACK.alpha(0.14),
            )]),
    );
}
