//! Real NanoIsland full-card preview helper for the right-hand preview pane inside
//! `gallery_window`: renders either the focused 1:1 island card (when an island is selected)
//! or the active enabled islands showcase (when the root 14-island overview is selected).
#![forbid(unsafe_code)]

use std::time::Duration;

use macos_kit::{MacTheme, icons::MacIcon};
use rune::{El, ScrollFade, ScrollSpec, TextStyle, Tx, col, el, icon, row, spacer, text};

use crate::{
    colors::{fg_primary, fg_secondary, island_rgb_color},
    island::{IslandPluginCard, NanoIslandState, render_island_full_card},
};

use super::{
    gallery_island::{GalleryIslandSettings, build_full_card_island_state},
    gallery_island_catalog::{
        IslandCatalogCategory, is_builtin_page_enabled, normalized_builtin_page_order,
        toggle_builtin_page,
    },
    gallery_island_forms::{catalog_accent_color, loc},
    gallery_window::Gallery,
};

fn move_enabled_builtin_page(
    settings: &mut GalleryIslandSettings,
    page_id: &str,
    delta: isize,
) -> bool {
    let mut order = normalized_builtin_page_order(settings);
    let enabled_positions: Vec<usize> = order
        .iter()
        .enumerate()
        .filter(|(_, id)| is_builtin_page_enabled(settings, id))
        .map(|(i, _)| i)
        .collect();
    let Some(en_idx) = enabled_positions.iter().position(|&pos| order[pos] == page_id) else {
        return false;
    };
    let target_en = en_idx as isize + delta;
    if target_en < 0 || (target_en as usize) >= enabled_positions.len() {
        return false;
    }
    order.swap(enabled_positions[en_idx], enabled_positions[target_en as usize]);
    settings.page_order = order;
    true
}

fn strip_icon_btn(
    key: String,
    glyph: &'static rune::Icon,
    label: &'static str,
    enabled: bool,
    dark: bool,
    on_press: impl Fn(&mut Gallery) + 'static,
) -> El {
    let fg = fg_primary(dark);
    let sub = fg_secondary(dark);
    if enabled {
        el().key(key)
            .size(21.0, 21.0)
            .radius(10.5)
            .center()
            .role("button")
            .label(label)
            .hover(fg.alpha(0.13))
            .hit()
            .on_press(on_press)
            .child(icon(glyph, 10.0).color(fg))
    } else {
        el().key(key)
            .size(21.0, 21.0)
            .radius(10.5)
            .center()
            .child(icon(glyph, 10.0).color(sub.alpha(0.32)))
    }
}

fn render_focused_single_card(
    s: &Gallery,
    cat: IslandCatalogCategory,
    stage_w: f32,
    theme: &MacTheme,
) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = theme.accent_color();
    let page_accent = catalog_accent_color(cat.accent_rgb(), s.dark);
    let card_w = stage_w.max(320.0);
    let card_state = build_full_card_island_state(s, card_w);
    let page_id = cat.page_id();
    let slug = cat.key_slug();
    let enabled = is_builtin_page_enabled(&s.island_studio.settings, page_id);
    let status_lbl = if enabled {
        loc(s.locale, "实时展开卡片预览", "即時展開卡片預覽", "Live Expanded Card Preview")
    } else {
        loc(s.locale, "已关闭（预览模式）", "已關閉（預覽模式）", "Disabled (Preview Only)")
    };

    let header = row()
        .key(format!("island-focused-card-header-{slug}"))
        .w_full()
        .center_y()
        .gap(6.0)
        .child(icon(cat.icon(), 12.5).color(page_accent))
        .child(
            text(cat.label(s.locale))
                .font(TextStyle::new(12.0, 640.0))
                .color(fg),
        )
        .child(spacer())
        .child(
            text(status_lbl)
                .font(TextStyle::new(10.5, 520.0))
                .color(if enabled { accent } else { sub }),
        );

    let scroll = col()
        .key(format!("island-focused-card-scroll-{slug}"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::feather(12.0))
        .child(
            col()
                .w(card_w)
                .pb(16.0)
                .child(
                    el().key(format!("island-full-card-view-{slug}"))
                        .w(card_w)
                        .inert()
                        .child(render_island_full_card(&card_state, page_id, card_w)),
                ),
        );

    col()
        .key("island-full-cards-section")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(header)
        .child(scroll)
}

fn render_builtin_full_card_entry(
    s: &Gallery,
    card_state: &NanoIslandState,
    page_id: &str,
    pos: (usize, usize),
    card_w: f32,
    theme: &MacTheme,
) -> Option<El> {
    let (index, total) = pos;
    let cat = IslandCatalogCategory::from_page_id(page_id)?;
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = theme.accent_color();
    let page_accent = catalog_accent_color(cat.accent_rgb(), s.dark);
    let slug = cat.key_slug();
    let pid_static = cat.page_id();
    let is_active_preview =
        s.island_studio.preview_expanded && s.island_studio.active_preview_page_id() == page_id;
    let expand_lbl = loc(s.locale, "上方展开", "上方展開", "Preview");
    let config_lbl = loc(s.locale, "配置", "設定", "Configure");

    let control_strip = row()
        .key(format!("island-full-card-bar-{slug}"))
        .w_full()
        .px(2.0)
        .gap(5.0)
        .center_y()
        .child(
            text(format!("#{}", index + 1))
                .font(TextStyle::new(10.0, 640.0).features("'tnum' 1"))
                .color(if is_active_preview { accent } else { sub }),
        )
        .child(icon(cat.icon(), 12.0).color(page_accent))
        .child(
            text(cat.label(s.locale))
                .font(TextStyle::new(11.5, if is_active_preview { 660.0 } else { 600.0 }))
                .color(if is_active_preview { accent } else { fg })
                .truncate(),
        )
        .child(spacer())
        .child(
            el().key(format!("island-full-card-config-{slug}"))
                .h(20.0)
                .px(7.0)
                .radius(10.0)
                .center()
                .role("button")
                .label(format!("{} {}", config_lbl, cat.label(s.locale)))
                .fill(page_accent.alpha(if s.dark { 0.20 } else { 0.14 }))
                .hover(page_accent.alpha(0.28))
                .hit()
                .on_press(move |g: &mut Gallery, tx: &mut Tx| {
                    g.select_island_category(Some(cat));
                    tx.wake_after(Duration::ZERO);
                })
                .child(text(config_lbl).font(TextStyle::new(9.5, 600.0)).color(page_accent)),
        )
        .child(
            row()
                .key(format!("island-full-card-expand-{slug}"))
                .h(20.0)
                .px(7.0)
                .gap(3.0)
                .radius(10.0)
                .center()
                .role("button")
                .label(expand_lbl)
                .fill(if is_active_preview {
                    accent.alpha(if s.dark { 0.24 } else { 0.16 })
                } else {
                    fg.alpha(if s.dark { 0.08 } else { 0.06 })
                })
                .hover(accent.alpha(0.22))
                .hit()
                .on_press(move |g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio.select_preview_page(pid_static, None);
                    tx.wake_after(Duration::ZERO);
                })
                .child(icon(&MacIcon::CHEVRON_UP, 9.0).color(if is_active_preview { accent } else { sub }))
                .child(
                    text(expand_lbl)
                        .font(TextStyle::new(9.5, 580.0))
                        .color(if is_active_preview { accent } else { fg }),
                ),
        )
        .child(strip_icon_btn(
            format!("island-page-order-up-{slug}"),
            &MacIcon::CHEVRON_UP,
            loc(s.locale, "上移页面", "上移頁面", "Move page up"),
            index > 0,
            s.dark,
            move |g: &mut Gallery| {
                if move_enabled_builtin_page(&mut g.island_studio.settings, pid_static, -1) {
                    g.island_studio.emit_update();
                }
            },
        ))
        .child(strip_icon_btn(
            format!("island-page-order-down-{slug}"),
            &MacIcon::CHEVRON_DOWN,
            loc(s.locale, "下移页面", "下移頁面", "Move page down"),
            index + 1 < total,
            s.dark,
            move |g: &mut Gallery| {
                if move_enabled_builtin_page(&mut g.island_studio.settings, pid_static, 1) {
                    g.island_studio.emit_update();
                }
            },
        ))
        .child(strip_icon_btn(
            format!("island-full-card-remove-{slug}"),
            &MacIcon::XMARK,
            loc(s.locale, "停用此岛", "停用此島", "Disable island"),
            true,
            s.dark,
            move |g: &mut Gallery| {
                toggle_builtin_page(&mut g.island_studio.settings, pid_static);
                g.island_studio.emit_update();
            },
        ));

    Some(
        col()
            .key(format!("island-full-card-entry-{slug}"))
            .w(card_w)
            .gap(5.0)
            .child(control_strip)
            .child(
                el().key(format!("island-full-card-view-{slug}"))
                    .w(card_w)
                    .inert()
                    .child(render_island_full_card(card_state, page_id, card_w)),
            ),
    )
}

fn render_plugin_full_card_entry(
    s: &Gallery,
    card_state: &NanoIslandState,
    card: &IslandPluginCard,
    order_num: usize,
    card_w: f32,
) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let plugin_accent = island_rgb_color(card.accent_rgb, 1.0);
    let widget_id = card.widget_id.clone();
    let id_rm = widget_id.clone();

    col()
        .key(format!("island-full-card-plugin-entry-{widget_id}"))
        .w(card_w)
        .gap(5.0)
        .child(
            row()
                .key(format!("island-full-card-plugin-bar-{widget_id}"))
                .w_full()
                .px(2.0)
                .gap(5.0)
                .center_y()
                .child(
                    text(format!("#{order_num}"))
                        .font(TextStyle::new(10.0, 640.0).features("'tnum' 1"))
                        .color(sub),
                )
                .child(el().size(7.0, 7.0).radius(3.5).fill(plugin_accent))
                .child(text(card.title.clone()).font(TextStyle::new(11.5, 600.0)).color(fg).truncate())
                .child(spacer())
                .child(strip_icon_btn(
                    format!("island-full-card-plugin-remove-{widget_id}"),
                    &MacIcon::XMARK,
                    loc(s.locale, "移除插件", "移除外掛", "Remove widget"),
                    true,
                    s.dark,
                    move |g: &mut Gallery| {
                        g.island_studio
                            .settings
                            .mounted_plugins
                            .retain(|p| !p.eq_ignore_ascii_case(&id_rm));
                        g.island_studio.emit_update();
                    },
                )),
        )
        .child(
            el().key(format!("island-full-card-plugin-view-{widget_id}"))
                .w(card_w)
                .inert()
                .child(render_island_full_card(card_state, &widget_id, card_w)),
        )
}

/// Renders either the 1:1 focused island full card (when an island is selected) or the scrollable
/// active islands showcase beneath the top live preview stage (when on the root overview).
pub(super) fn render_full_cards_section(s: &Gallery, stage_w: f32, theme: &MacTheme) -> El {
    if let Some(cat) = s.island_studio.selected_category {
        return render_focused_single_card(s, cat, stage_w, theme);
    }

    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let card_w = stage_w.max(320.0);
    let card_state = build_full_card_island_state(s, card_w);
    let enabled_pages = s.island_studio.active_enabled_pages();
    let plugin_cards: Vec<IslandPluginCard> = card_state
        .mounted_cards
        .iter()
        .filter(|c| IslandCatalogCategory::from_page_id(&c.widget_id).is_none())
        .cloned()
        .collect();
    let total_cards = enabled_pages.len() + plugin_cards.len();

    let header = row()
        .key("island-full-cards-header")
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            text(loc(
                s.locale,
                "当前已启用岛的实时卡片",
                "目前啟用島的即時卡片",
                "Active NanoIsland Live Cards",
            ))
            .font(TextStyle::new(12.0, 640.0))
            .color(fg),
        )
        .child(
            text(format!("{total_cards}"))
                .font(TextStyle::new(10.5, 600.0).features("'tnum' 1"))
                .color(sub),
        );

    let mut list = col().w_full().gap(14.0).pb(20.0);
    let builtin_total = enabled_pages.len();
    for (idx, page_id) in enabled_pages.iter().enumerate() {
        if let Some(entry) = render_builtin_full_card_entry(
            s,
            &card_state,
            page_id,
            (idx, builtin_total),
            card_w,
            theme,
        ) {
            list = list.child(entry);
        }
    }
    for (p_idx, plugin) in plugin_cards.iter().enumerate() {
        list = list.child(render_plugin_full_card_entry(
            s,
            &card_state,
            plugin,
            builtin_total + p_idx + 1,
            card_w,
        ));
    }

    if total_cards == 0 {
        list = list.child(
            col()
                .key("island-full-cards-empty")
                .w_full()
                .py(28.0)
                .px(16.0)
                .gap(6.0)
                .center()
                .radius(14.0)
                .fill(fg.alpha(if s.dark { 0.05 } else { 0.04 }))
                .child(icon(&MacIcon::ISLAND_PILL, 20.0).color(sub.alpha(0.65)))
                .child(
                    text(loc(
                        s.locale,
                        "暂未启用灵动岛页面",
                        "尚未啟用靈動島頁面",
                        "No Active NanoIslands",
                    ))
                    .font(TextStyle::new(12.5, 600.0))
                    .color(fg),
                )
                .child(
                    text(loc(
                        s.locale,
                        "请在左侧 14 岛列表中开启需要显示的独立岛",
                        "請在左側 14 島清單中開啟需要顯示的獨立島",
                        "Enable any of the 14 islands in the left panel",
                    ))
                    .font(TextStyle::new(11.0, 480.0))
                    .color(sub),
                ),
        );
    }

    let scroll = col()
        .key("island-full-cards-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::feather(14.0))
        .child(list);

    col()
        .key("island-full-cards-section")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(8.0)
        .child(header)
        .child(scroll)
}
