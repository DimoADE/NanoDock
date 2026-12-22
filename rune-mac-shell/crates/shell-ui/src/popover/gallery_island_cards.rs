//! Visual categorized NanoIsland component gallery cards inside `gallery_window`, aligned 1:1
//! with the 7 real built-in NanoIsland pages.
#![forbid(unsafe_code)]

use std::time::Duration;

use macos_kit::{MacTheme, icons::MacIcon};
use rune::{Color, El, ScrollFade, ScrollSpec, TextStyle, Tx, col, el, icon, row, spacer, text};

use crate::{
    UiLocale,
    colors::{fg_primary, fg_secondary, island_rgb_color},
};

use super::{
    gallery_island_catalog::{
        CatalogPreviewKind, IslandCatalogCard, IslandCatalogCategory, filter_catalog_cards,
        is_builtin_page_enabled, is_catalog_card_enabled, move_catalog_card, toggle_builtin_page,
        toggle_catalog_card,
    },
    gallery_island_preview::render_right_preview_pane,
    gallery_window::Gallery,
    gallery_window_nav::gallery_misty_backdrop,
};

const CARD_GAP: f32 = 12.0;
const CARD_H: f32 = 160.0;

fn loc<'a>(locale: UiLocale, zh_cn: &'a str, zh_hant: &'a str, en: &'a str) -> &'a str {
    match locale {
        UiLocale::EnUs => en,
        UiLocale::ZhTw | UiLocale::ZhHk => zh_hant,
        UiLocale::ZhCn => zh_cn,
    }
}

fn mini_capsule_colors(dark: bool, reduced: bool) -> (Color, Color, Color) {
    let bg = match (dark, reduced) {
        (true, true) => Color::BLACK.alpha(0.92),
        (true, false) => Color::BLACK.alpha(0.74),
        (false, true) => Color::WHITE.alpha(0.96),
        (false, false) => Color::WHITE.alpha(0.86),
    };
    let ink = fg_primary(dark);
    let sub = fg_secondary(dark);
    (bg, ink, sub)
}

pub(super) fn catalog_accent_color(rgb: [u8; 3], dark: bool) -> Color {
    if dark {
        return island_rgb_color(rgb, 1.0);
    }
    let [r, g, b] = rgb;
    // Clamp bright yellow/amber (e.g. OTP [255, 214, 10]) to WCAG AA amber-brown on light surfaces.
    if r >= 220 && g >= 170 && b <= 40 {
        return island_rgb_color([154, 96, 0], 1.0);
    }
    let lin = |c: u8| (f32::from(c) / 255.0).powf(2.2);
    let luma = 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
    if luma > 0.22 {
        let scale = (0.16 / luma).powf(1.0 / 2.2);
        let adj = [
            (f32::from(r) * scale).round().clamp(0.0, 255.0) as u8,
            (f32::from(g) * scale).round().clamp(0.0, 255.0) as u8,
            (f32::from(b) * scale).round().clamp(0.0, 255.0) as u8,
        ];
        return island_rgb_color(adj, 1.0);
    }
    island_rgb_color(rgb, 1.0)
}

fn mini_progress_bar(accent: Color, track: Color, fill_ratio: f32) -> El {
    let pct = fill_ratio.clamp(0.08, 1.0);
    let mut bar = row()
        .w_full()
        .h(4.0)
        .radius(2.0)
        .clip_rounded(2.0)
        .fill(track);
    if pct >= 0.999 {
        bar = bar.child(el().h_full().grow(1.0).radius(2.0).fill(accent));
    } else {
        bar = bar
            .child(el().h_full().grow(pct).radius(2.0).fill(accent))
            .child(el().h_full().grow(1.0 - pct));
    }
    bar
}

fn mini_icon_two_line(
    ic: &'static rune::Icon,
    accent: Color,
    title: impl Into<String>,
    sub_text: impl Into<String>,
    ink: Color,
    sub: Color,
) -> El {
    row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(icon(ic, 15.0).color(accent))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(title.into()).font(TextStyle::new(11.0, 620.0)).color(ink).truncate())
                .child(text(sub_text.into()).font(TextStyle::new(9.5, 500.0)).color(sub).truncate()),
        )
}

fn mini_metric_bar(
    ic: &'static rune::Icon,
    accent: Color,
    title: impl Into<String>,
    badge: &str,
    ratio: f32,
    ink: Color,
    track: Color,
) -> El {
    col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(icon(ic, 13.0).color(accent))
                .child(text(title.into()).font(TextStyle::new(10.5, 600.0)).color(ink).truncate())
                .child(spacer())
                .child(
                    text(badge)
                        .font(TextStyle::new(10.5, 660.0).features("'tnum' 1"))
                        .color(accent),
                ),
        )
        .child(mini_progress_bar(accent, track, ratio))
}

fn mini_music_preview(card: &IslandCatalogCard, accent: Color, ink: Color, track: Color) -> El {
    col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(icon(card.icon, 14.0).color(accent))
                .child(text("Midnight City").font(TextStyle::new(11.0, 620.0)).color(ink).truncate())
                .child(spacer())
                .child(
                    row()
                        .gap(2.0)
                        .center_y()
                        .child(el().w(2.5).h(7.0).radius(1.25).fill(accent))
                        .child(el().w(2.5).h(12.0).radius(1.25).fill(accent))
                        .child(el().w(2.5).h(9.0).radius(1.25).fill(accent)),
                ),
        )
        .child(mini_progress_bar(accent, track, 0.54))
}

fn mini_schedule_preview(
    card: &IslandCatalogCard,
    accent: Color,
    ink: Color,
    sub: Color,
    track: Color,
    locale: UiLocale,
) -> El {
    col()
        .w_full()
        .gap(5.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(el().w(3.0).h(14.0).radius(1.5).fill(accent))
                .child(text(card.title(locale)).font(TextStyle::new(11.0, 620.0)).color(ink).truncate())
                .child(spacer())
                .child(
                    text(card.sample_badge_localized(locale))
                        .font(TextStyle::new(10.0, 620.0).features("'tnum' 1"))
                        .color(accent),
                ),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(el().w(3.0).h(10.0).radius(1.5).fill(track))
                .child(
                    text(loc(locale, "同步日程与任务", "同步日程與任務", "Live sync"))
                        .font(TextStyle::new(9.5, 480.0))
                        .color(sub)
                        .truncate(),
                ),
        )
}

fn render_mini_preview_body(
    card: &IslandCatalogCard,
    accent: Color,
    ink: Color,
    sub: Color,
    locale: UiLocale,
) -> El {
    let track = ink.alpha(0.14);
    let badge = card.sample_badge_localized(locale);
    match card.preview_kind {
        CatalogPreviewKind::Music => mini_music_preview(card, accent, ink, track),
        CatalogPreviewKind::Pomodoro | CatalogPreviewKind::Alarm => {
            mini_icon_two_line(card.icon, accent, badge, card.title(locale), ink, sub)
        }
        CatalogPreviewKind::Calendar => row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(
                col()
                    .items_center()
                    .child(text("12").font(TextStyle::new(9.0, 620.0)).color(accent))
                    .child(text("22").font(TextStyle::new(15.5, 700.0).features("'tnum' 1")).color(ink)),
            )
            .child(el().w(1.0).h(24.0).fill(track))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(badge).font(TextStyle::new(11.0, 620.0)).color(ink))
                    .child(
                        text(loc(locale, "冬月十三", "冬月十三", "Solstice"))
                            .font(TextStyle::new(9.5, 480.0))
                            .color(sub),
                    ),
            ),
        CatalogPreviewKind::Weather => mini_icon_two_line(
            card.icon,
            accent,
            badge,
            loc(locale, "空气优 · 24", "空氣優 · 24", "AQI 24"),
            ink,
            sub,
        ),
        CatalogPreviewKind::ImBadge => row()
            .w_full()
            .center_y()
            .gap(8.0)
            .child(icon(card.icon, 15.0).color(accent))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(card.title(locale)).font(TextStyle::new(11.0, 620.0)).color(ink).truncate())
                    .child(
                        text(loc(locale, "新消息提醒", "新訊息提醒", "New alert"))
                            .font(TextStyle::new(9.5, 480.0))
                            .color(sub),
                    ),
            )
            .child(
                el().h(18.0)
                    .px(6.0)
                    .radius(9.0)
                    .center()
                    .fill(accent)
                    .child(
                        text(badge)
                            .font(TextStyle::new(10.0, 680.0).features("'tnum' 1"))
                            .color(Color::WHITE),
                    ),
            ),
        CatalogPreviewKind::ScheduleTimeline
        | CatalogPreviewKind::TodoChecklist
        | CatalogPreviewKind::TaskIntegration => {
            mini_schedule_preview(card, accent, ink, sub, track, locale)
        }
        CatalogPreviewKind::AiQuotaBar | CatalogPreviewKind::AiTokenUsage => {
            mini_metric_bar(card.icon, accent, card.title(locale), badge, 0.76, ink, track)
        }
        CatalogPreviewKind::AiAgentPulse => row()
            .w_full()
            .center_y()
            .gap(7.0)
            .child(el().size(7.0, 7.0).radius(3.5).fill(accent))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(card.title(locale)).font(TextStyle::new(10.5, 620.0)).color(ink).truncate())
                    .child(text(badge).font(TextStyle::new(9.5, 600.0)).color(accent)),
            ),
        CatalogPreviewKind::DropShelf
        | CatalogPreviewKind::ClipboardList
        | CatalogPreviewKind::BluetoothPill
        | CatalogPreviewKind::WifiSignal => {
            mini_icon_two_line(card.icon, accent, card.title(locale), badge, ink, sub)
        }
        CatalogPreviewKind::HardwareBars => {
            mini_metric_bar(card.icon, accent, "CPU 22% · GPU 31%", badge, 0.34, ink, track)
        }
        CatalogPreviewKind::SliderMeter => {
            mini_metric_bar(card.icon, accent, card.title(locale), badge, 0.68, ink, track)
        }
        CatalogPreviewKind::MailInbox => {
            mini_icon_two_line(card.icon, accent, badge, "IMAP IDLE", ink, sub)
        }
        CatalogPreviewKind::OtpCode => col()
            .w_full()
            .gap(3.0)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(5.0)
                    .child(icon(card.icon, 12.0).color(accent))
                    .child(text("OTP").font(TextStyle::new(9.5, 640.0)).color(sub)),
            )
            .child(
                text(badge)
                    .font(TextStyle::new(16.0, 740.0).features("'tnum' 1"))
                    .color(accent),
            ),
    }
}

fn render_catalog_card(
    s: &Gallery,
    card: &'static IslandCatalogCard,
    index: usize,
    card_w: f32,
    theme: &MacTheme,
) -> El {
    let enabled = is_catalog_card_enabled(&s.island_studio.settings, card.id);
    let selected = s.island_studio.active_preview_page_id() == card.preview_page_id;
    let accent = theme.accent_color();
    let card_accent = catalog_accent_color(card.accent_rgb, s.dark);
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let (pill_bg, pill_ink, pill_sub) = mini_capsule_colors(s.dark, s.reduced);

    let stage_w = (card_w - 20.0).max(120.0);
    let stage_h = 92.0;
    let capsule_w = (stage_w - 22.0).clamp(112.0, 176.0);
    let page_id = card.preview_page_id;
    let subtab = card.preview_subtab;
    let card_id = card.id;

    let specimen = el()
        .w(capsule_w)
        .px(11.0)
        .py(9.0)
        .radius(14.0)
        .continuous_corners()
        .fill(pill_bg)
        .child(render_mini_preview_body(
            card,
            card_accent,
            pill_ink,
            pill_sub,
            s.locale,
        ));

    let preview_stage = el()
        .key(format!("island-card-stage-{card_id}"))
        .w_full()
        .h(stage_h)
        .radius(11.0)
        .continuous_corners()
        .clip_rounded(11.0)
        .center()
        .role("button")
        .label(card.title(s.locale))
        .hit()
        .on_press(move |g: &mut Gallery, tx: &mut Tx| {
            g.island_studio.select_preview_page(page_id, subtab);
            tx.wake_after(Duration::ZERO);
        })
        .child(gallery_misty_backdrop(stage_w, stage_h, s.dark, s.reduced, index + 3))
        .child(specimen);

    let action_label = if enabled {
        loc(s.locale, "从灵动岛移除", "從靈動島移除", "Remove from NanoIsland")
    } else {
        loc(s.locale, "添加到灵动岛", "新增至靈動島", "Add to NanoIsland")
    };
    let (btn_bg, btn_hover, btn_icon, btn_ink) = if enabled {
        (accent, accent.alpha(0.84), &MacIcon::CHECKMARK, Color::WHITE)
    } else {
        (accent.alpha(0.14), accent.alpha(0.24), &MacIcon::PLUS, accent)
    };

    let footer = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text(card.title(s.locale))
                        .font(TextStyle::new(12.5, 580.0))
                        .color(fg)
                        .truncate(),
                )
                .child(
                    text(card.subtitle(s.locale))
                        .font(TextStyle::new(10.5, 450.0))
                        .color(sub)
                        .truncate(),
                ),
        )
        .child(
            el().key(format!("island-card-toggle-{card_id}"))
                .size(26.0, 26.0)
                .radius(13.0)
                .center()
                .role("button")
                .label(action_label)
                .fill(btn_bg)
                .hover(btn_hover)
                .hit()
                .on_press(move |g: &mut Gallery| {
                    toggle_catalog_card(&mut g.island_studio.settings, card_id);
                    g.island_studio.emit_update();
                })
                .child(icon(btn_icon, 12.5).color(btn_ink)),
        );

    let card_el = col()
        .key(format!("island-card-{card_id}"))
        .w(card_w)
        .h(CARD_H)
        .padding(10.0)
        .gap(8.0)
        .radius(15.0)
        .continuous_corners()
        .fill(if selected {
            accent.alpha(if s.dark { 0.12 } else { 0.08 })
        } else {
            fg.alpha(if s.dark { 0.055 } else { 0.045 })
        })
        .child(preview_stage)
        .child(footer);
    if selected {
        card_el.border(1.25, accent.alpha(0.75))
    } else {
        card_el
    }
}

fn render_all_pages_quick_bar(s: &Gallery, theme: &MacTheme) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let active_page = s.island_studio.active_preview_page_id();

    let mut chips = row().key("island-catalog-page-chips").w_full().gap(6.0).wrap();
    for cat in IslandCatalogCategory::ALL {
        let page_id = cat.default_preview_page();
        let selected = active_page == page_id;
        let enabled = is_builtin_page_enabled(&s.island_studio.settings, page_id);
        let page_accent = catalog_accent_color(cat.accent_rgb(), s.dark);
        let fill = if selected {
            page_accent.alpha(if s.dark { 0.24 } else { 0.16 })
        } else {
            fg.alpha(if s.dark { 0.06 } else { 0.05 })
        };
        let mut chip = row()
            .key(format!("island-catalog-page-chip-{}", cat.key_slug()))
            .h(26.0)
            .px(8.5)
            .gap(5.0)
            .radius(13.0)
            .center_y()
            .role("button")
            .label(cat.label(s.locale))
            .fill(fill)
            .hover(page_accent.alpha(0.22))
            .hit()
            .on_press(move |g: &mut Gallery, tx: &mut Tx| {
                g.select_island_category(Some(cat));
                tx.wake_after(Duration::ZERO);
            })
            .child(icon(cat.icon(), 12.0).color(if enabled { page_accent } else { sub }))
            .child(
                text(cat.label(s.locale))
                    .font(TextStyle::new(11.0, if selected { 620.0 } else { 520.0 }))
                    .color(if enabled { fg } else { sub }),
            );
        if selected {
            chip = chip.border(1.0, page_accent.alpha(0.65));
        }
        chips = chips.child(chip);
    }
    let _ = theme;
    chips
}

fn render_category_page_header(
    s: &Gallery,
    cat: IslandCatalogCategory,
    count: usize,
    theme: &MacTheme,
) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = theme.accent_color();
    let page_id = cat.default_preview_page();
    let enabled = is_builtin_page_enabled(&s.island_studio.settings, page_id);
    let page_accent = catalog_accent_color(cat.accent_rgb(), s.dark);
    let count_text = if s.locale.is_chinese() {
        format!("{count} 项能力")
    } else {
        format!("{count} modules")
    };
    let toggle_lbl = if enabled {
        loc(s.locale, "页面已开启", "頁面已開啟", "Page On")
    } else {
        loc(s.locale, "页面已关闭", "頁面已關閉", "Page Off")
    };

    row()
        .key("island-catalog-header")
        .w_full()
        .px(10.0)
        .py(7.0)
        .radius(11.0)
        .fill(page_accent.alpha(if s.dark { 0.14 } else { 0.09 }))
        .center_y()
        .gap(7.0)
        .child(icon(cat.icon(), 14.0).color(page_accent))
        .child(
            text(cat.label(s.locale))
                .font(TextStyle::new(13.0, 640.0))
                .color(fg),
        )
        .child(text(count_text).font(TextStyle::new(11.0, 500.0)).color(sub))
        .child(spacer())
        .child(
            el().key(format!("island-catalog-page-switch-{}", cat.key_slug()))
                .h(22.0)
                .px(9.0)
                .radius(11.0)
                .center()
                .role("switch")
                .label(toggle_lbl)
                .fill(if enabled { accent } else { fg.alpha(0.10) })
                .hover(if enabled { accent.alpha(0.86) } else { fg.alpha(0.18) })
                .hit()
                .on_press(move |g: &mut Gallery| {
                    toggle_builtin_page(&mut g.island_studio.settings, page_id);
                    g.island_studio.emit_update();
                })
                .child(
                    text(toggle_lbl)
                        .font(TextStyle::new(10.5, 600.0))
                        .color(if enabled { Color::WHITE } else { fg }),
                ),
        )
}

fn render_catalog_grid_pane(s: &Gallery, lib_w: f32, body_h: f32, theme: &MacTheme) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let strings = s.locale.strings();
    let cat = s.island_studio.selected_category;
    let cards = filter_catalog_cards(cat, &s.query.text, s.locale);

    let search = row()
        .w_full()
        .h(34.0)
        .gap(8.0)
        .px(12.0)
        .center_y()
        .radius(11.0)
        .fill(fg.alpha(0.07))
        .child(icon(&MacIcon::SEARCH, 15.0).color(sub))
        .child(
            rune::text_input(&s.query, TextStyle::new(13.0, 440.0))
                .key("island-library-query")
                .single_line()
                .grow(1.0)
                .label(strings.widget_gallery_search)
                .color(fg)
                .placeholder(strings.widget_gallery_search, sub)
                .on_edit(|g: &mut Gallery| &mut g.query),
        );

    let category_header = match cat {
        Some(c) => render_category_page_header(s, c, cards.len(), theme),
        None => {
            let count_text = if s.locale.is_chinese() {
                format!("7 个灵动岛页面 · {} 项", cards.len())
            } else {
                format!("7 NanoIsland Pages · {} cards", cards.len())
            };
            row()
                .key("island-catalog-header")
                .w_full()
                .h(22.0)
                .center_y()
                .gap(6.0)
                .child(icon(&MacIcon::ISLAND_PILL, 13.5).color(theme.accent_color()))
                .child(
                    text(loc(
                        s.locale,
                        "全部灵动岛组件",
                        "全部靈動島組件",
                        "All NanoIsland Cards",
                    ))
                    .font(TextStyle::new(13.5, 620.0))
                    .color(fg),
                )
                .child(text(count_text).font(TextStyle::new(11.0, 500.0)).color(sub))
        }
    };

    let card_w = ((lib_w - 32.0 - CARD_GAP) * 0.5).floor().max(152.0);
    let mut grid = col().w_full().gap(CARD_GAP).pb(20.0);
    if cat.is_none() && s.query.text.trim().is_empty() {
        grid = grid.child(render_all_pages_quick_bar(s, theme));
    }
    for (row_idx, chunk) in cards.chunks(2).enumerate() {
        let mut line = row().w_full().gap(CARD_GAP);
        for (col_idx, card) in chunk.iter().enumerate() {
            line = line.child(render_catalog_card(s, card, row_idx * 2 + col_idx, card_w, theme));
        }
        grid = grid.child(line);
    }
    if cards.is_empty() {
        grid = grid.child(
            col()
                .w_full()
                .h(180.0)
                .center()
                .child(text(strings.widget_gallery_empty).color(sub)),
        );
    }

    let grid_scroll = col()
        .key(format!("island-catalog-scroll-{:?}-{}", cat, s.query.text))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::feather(14.0))
        .child(grid);

    col()
        .key("gallery-island-catalog-pane")
        .w(lib_w)
        .h(body_h)
        .min_h(0.0)
        .px(16.0)
        .pt(12.0)
        .gap(10.0)
        .child(search)
        .child(category_header)
        .child(grid_scroll)
}

pub(super) fn render_mounted_card_row(
    s: &Gallery,
    card: &'static IslandCatalogCard,
    index: usize,
    total: usize,
    theme: &MacTheme,
) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = catalog_accent_color(card.accent_rgb, s.dark);
    let row_bg = theme.window_bg().alpha(if s.dark { 0.62 } else { 0.76 });
    let card_id = card.id;
    let page_id = card.preview_page_id;
    let subtab = card.preview_subtab;

    let ctrl_btn = |key: String, ic: &'static rune::Icon, lbl: &'static str, enabled: bool, on_click: fn(&mut Gallery, &'static str)| {
        if enabled {
            el().key(key)
                .size(21.0, 21.0)
                .radius(10.5)
                .center()
                .role("button")
                .label(lbl)
                .hover(fg.alpha(0.12))
                .hit()
                .on_press(move |g: &mut Gallery| on_click(g, card_id))
                .child(icon(ic, 10.0).color(fg))
        } else {
            el().key(key)
                .size(21.0, 21.0)
                .radius(10.5)
                .center()
                .child(icon(ic, 10.0).color(sub.alpha(0.35)))
        }
    };

    fn move_up(g: &mut Gallery, id: &'static str) {
        if move_catalog_card(&mut g.island_studio.settings, id, -1) {
            g.island_studio.emit_update();
        }
    }
    fn move_down(g: &mut Gallery, id: &'static str) {
        if move_catalog_card(&mut g.island_studio.settings, id, 1) {
            g.island_studio.emit_update();
        }
    }
    fn remove_card(g: &mut Gallery, id: &'static str) {
        toggle_catalog_card(&mut g.island_studio.settings, id);
        g.island_studio.emit_update();
    }

    row()
        .key(format!("island-mounted-{card_id}"))
        .w_full()
        .px(10.0)
        .py(7.0)
        .gap(7.0)
        .center_y()
        .radius(12.0)
        .continuous_corners()
        .fill(row_bg)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(8.0)
                .center_y()
                .role("button")
                .label(card.title(s.locale))
                .hit()
                .on_press(move |g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio.select_preview_page(page_id, subtab);
                    tx.wake_after(Duration::ZERO);
                })
                .child(icon(card.icon, 13.5).color(accent))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(1.0)
                        .child(
                            text(card.title(s.locale))
                                .font(TextStyle::new(12.0, 580.0))
                                .color(fg)
                                .truncate(),
                        )
                        .child(
                            text(card.category.label(s.locale))
                                .font(TextStyle::new(9.5, 480.0))
                                .color(sub)
                                .truncate(),
                        ),
                ),
        )
        .child(ctrl_btn(
            format!("island-mounted-up-{card_id}"),
            &MacIcon::CHEVRON_UP,
            loc(s.locale, "上移", "上移", "Move up"),
            index > 0,
            move_up,
        ))
        .child(ctrl_btn(
            format!("island-mounted-down-{card_id}"),
            &MacIcon::CHEVRON_DOWN,
            loc(s.locale, "下移", "下移", "Move down"),
            index + 1 < total,
            move_down,
        ))
        .child(ctrl_btn(
            format!("island-mounted-rm-{card_id}"),
            &MacIcon::XMARK,
            loc(s.locale, "移除", "移除", "Remove"),
            true,
            remove_card,
        ))
}

/// Renders the categorized NanoIsland visual component library workspace (catalog grid + real
/// interactive animated NanoIsland preview & 7-page reorderable organizer).
pub(super) fn render_island_catalog_workspace(
    s: &Gallery,
    pane_w: f32,
    body_h: f32,
    theme: &MacTheme,
) -> El {
    let preview_w = 460.0_f32.min(pane_w * 0.50).max(380.0);
    let lib_w = (pane_w - preview_w).max(240.0);
    row()
        .key("gallery-island-catalog-workspace")
        .w(pane_w)
        .h(body_h)
        .min_h(0.0)
        .child(render_catalog_grid_pane(s, lib_w, body_h, theme))
        .child(render_right_preview_pane(s, preview_w, body_h, theme))
}
