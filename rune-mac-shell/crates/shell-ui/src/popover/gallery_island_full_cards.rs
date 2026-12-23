//! Full-cards showcase for all currently enabled NanoIsland components inside `gallery_window`.
//! Renders the real interactive island card (`crate::island::render_island_full_card`) beneath a
//! sleek minimal control strip with zero redundant outer double-boxing.
#![forbid(unsafe_code)]

use std::time::Duration;

use macos_kit::{MacTheme, icons::MacIcon};
use rune::{El, ScrollFade, ScrollSpec, TextStyle, Tx, col, el, icon, row, spacer, text};

use crate::{
    UiLocale,
    colors::{fg_primary, fg_secondary, island_rgb_color},
    island::{IslandPluginCard, NanoIslandState, render_island_full_card},
};

use super::{
    gallery_island::{GalleryIslandSettings, build_full_card_island_state},
    gallery_island_cards::catalog_accent_color,
    gallery_island_catalog::{
        IslandCatalogCategory, is_builtin_page_enabled, normalized_builtin_page_order,
        toggle_builtin_page,
    },
    gallery_window::Gallery,
};

fn loc<'a>(locale: UiLocale, zh_cn: &'a str, zh_hant: &'a str, en: &'a str) -> &'a str {
    match locale {
        UiLocale::EnUs => en,
        UiLocale::ZhTw | UiLocale::ZhHk => zh_hant,
        UiLocale::ZhCn => zh_cn,
    }
}

/// Moves `page_id` to swap directly with the adjacent enabled page in `settings.page_order`
/// so a single click visibly moves the card even when intermediate pages are disabled.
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

fn move_mounted_plugin(settings: &mut GalleryIslandSettings, plugin_id: &str, delta: isize) -> bool {
    let Some(pos) = settings
        .mounted_plugins
        .iter()
        .position(|id| id.eq_ignore_ascii_case(plugin_id))
    else {
        return false;
    };
    let target = pos as isize + delta;
    if target < 0 || (target as usize) >= settings.mounted_plugins.len() {
        return false;
    }
    settings.mounted_plugins.swap(pos, target as usize);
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
    let pid_static = cat.default_preview_page();
    let is_active_preview =
        s.island_studio.preview_expanded && s.island_studio.active_preview_page_id() == page_id;

    let expand_lbl = loc(
        s.locale,
        "在上方预览中展开",
        "在上方預覽中展開",
        "Preview Above",
    );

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
            row()
                .key(format!("island-full-card-expand-{slug}"))
                .h(20.0)
                .px(7.0)
                .gap(3.5)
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
                .child(icon(&MacIcon::CHEVRON_UP, 9.0).color(if is_active_preview {
                    accent
                } else {
                    sub
                }))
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
            loc(s.locale, "停用此组件", "停用此組件", "Disable component"),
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
    order_info: (usize, usize, usize),
    card_w: f32,
    theme: &MacTheme,
) -> El {
    let (order_num, plugin_idx, plugin_total) = order_info;
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = theme.accent_color();
    let plugin_accent = island_rgb_color(card.accent_rgb, 1.0);
    let widget_id = card.widget_id.clone();
    let id_expand = widget_id.clone();
    let id_up = widget_id.clone();
    let id_down = widget_id.clone();
    let id_rm = widget_id.clone();
    let is_active_preview =
        s.island_studio.preview_expanded && s.island_studio.active_preview_page_id() == widget_id;
    let expand_lbl = loc(
        s.locale,
        "在上方预览中展开",
        "在上方預覽中展開",
        "Preview Above",
    );

    let control_strip = row()
        .key(format!("island-full-card-plugin-bar-{widget_id}"))
        .w_full()
        .px(2.0)
        .gap(5.0)
        .center_y()
        .child(
            text(format!("#{order_num}"))
                .font(TextStyle::new(10.0, 640.0).features("'tnum' 1"))
                .color(if is_active_preview { accent } else { sub }),
        )
        .child(el().size(7.0, 7.0).radius(3.5).fill(plugin_accent))
        .child(
            text(card.title.clone())
                .font(TextStyle::new(11.5, if is_active_preview { 660.0 } else { 600.0 }))
                .color(if is_active_preview { accent } else { fg })
                .truncate(),
        )
        .child(spacer())
        .child(
            row()
                .key(format!("island-full-card-plugin-expand-{widget_id}"))
                .h(20.0)
                .px(7.0)
                .gap(3.5)
                .radius(10.0)
                .center()
                .role("button")
                .label(expand_lbl)
                .fill(fg.alpha(if s.dark { 0.08 } else { 0.06 }))
                .hover(accent.alpha(0.22))
                .hit()
                .on_press(move |g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio.select_preview_page(&id_expand, None);
                    tx.wake_after(Duration::ZERO);
                })
                .child(icon(&MacIcon::CHEVRON_UP, 9.0).color(sub))
                .child(text(expand_lbl).font(TextStyle::new(9.5, 580.0)).color(fg)),
        )
        .child(strip_icon_btn(
            format!("island-full-card-plugin-up-{widget_id}"),
            &MacIcon::CHEVRON_UP,
            loc(s.locale, "上移插件", "上移外掛", "Move widget up"),
            plugin_idx > 0,
            s.dark,
            move |g: &mut Gallery| {
                if move_mounted_plugin(&mut g.island_studio.settings, &id_up, -1) {
                    g.island_studio.emit_update();
                }
            },
        ))
        .child(strip_icon_btn(
            format!("island-full-card-plugin-down-{widget_id}"),
            &MacIcon::CHEVRON_DOWN,
            loc(s.locale, "下移插件", "下移外掛", "Move widget down"),
            plugin_idx + 1 < plugin_total,
            s.dark,
            move |g: &mut Gallery| {
                if move_mounted_plugin(&mut g.island_studio.settings, &id_down, 1) {
                    g.island_studio.emit_update();
                }
            },
        ))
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
        ));

    col()
        .key(format!("island-full-card-plugin-entry-{widget_id}"))
        .w(card_w)
        .gap(5.0)
        .child(control_strip)
        .child(
            el().key(format!("island-full-card-plugin-view-{widget_id}"))
                .w(card_w)
                .inert()
                .child(render_island_full_card(card_state, &widget_id, card_w)),
        )
}

/// Renders the scrollable **"当前已启用组件的完整卡片"** showcase beneath the live NanoIsland
/// preview stage, displaying the real full card for every active built-in page and mounted plugin.
pub(super) fn render_full_cards_section(s: &Gallery, stage_w: f32, theme: &MacTheme) -> El {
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
                "当前已启用组件的完整卡片",
                "目前啟用組件的完整卡片",
                "Active Component Full Cards",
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

    let plugin_total = plugin_cards.len();
    for (p_idx, plugin) in plugin_cards.iter().enumerate() {
        list = list.child(render_plugin_full_card_entry(
            s,
            &card_state,
            plugin,
            (builtin_total + p_idx + 1, p_idx, plugin_total),
            card_w,
            theme,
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
                        "暂未启用灵动岛组件",
                        "尚未啟用靈動島組件",
                        "No Active NanoIsland Cards",
                    ))
                    .font(TextStyle::new(12.5, 600.0))
                    .color(fg),
                )
                .child(
                    text(loc(
                        s.locale,
                        "请在左侧分类组件库点击 + 添加要展示的组件",
                        "請在左側分類組件庫點擊 + 新增要展示的組件",
                        "Click + in the left component catalog to add cards",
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
