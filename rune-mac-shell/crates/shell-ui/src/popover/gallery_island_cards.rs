//! Visual categorized NanoIsland component gallery and mounted-card organizer inside
//! `gallery_window`, mirroring the Notification Center & Desktop Widgets library workflow.
#![forbid(unsafe_code)]

use macos_kit::{MacTheme, icons::MacIcon};
use rune::{Color, El, ScrollFade, ScrollSpec, TextStyle, col, el, icon, row, spacer, text};
use shell_island_core::IslandResidentKind;

use crate::{
    UiLocale,
    colors::{fg_primary, fg_secondary, island_rgb_color},
    island::{
        ISLAND_PAGE_AI, ISLAND_PAGE_DAILY, ISLAND_PAGE_DEVICES, ISLAND_PAGE_MAIL,
        ISLAND_PAGE_MEDIA, ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_SHELF_CLIP,
        IslandDockMode, IslandPhase, copy::island_v2_page_title, nano_island_view,
    },
    settings_window::Label,
};

use super::{
    gallery_island::{
        GalleryIslandAction, GalleryIslandPreviewMode, build_preview_island_state,
    },
    gallery_island_catalog::{
        CatalogPreviewKind, IslandCatalogCard, IslandCatalogCategory, filter_catalog_cards,
        find_catalog_card, is_catalog_card_enabled, move_catalog_card, toggle_catalog_card,
    },
    gallery_window::{Gallery, PREVIEW_W},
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

fn catalog_accent_color(rgb: [u8; 3], dark: bool) -> Color {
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
    let selected = s.island_studio.preview_page_id.as_deref() == Some(card.preview_page_id);
    let accent = theme.accent_color();
    let card_accent = catalog_accent_color(card.accent_rgb, s.dark);
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let (pill_bg, pill_ink, pill_sub) = mini_capsule_colors(s.dark, s.reduced);

    let stage_w = (card_w - 20.0).max(120.0);
    let stage_h = 92.0;
    let capsule_w = (stage_w - 22.0).clamp(116.0, 176.0);
    let page_id = card.preview_page_id;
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
        .on_press(move |g: &mut Gallery| {
            g.island_studio.preview_page_id = Some(page_id.to_owned());
            g.island_studio.preview_mode = GalleryIslandPreviewMode::Expanded;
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

    let heading_icon = cat.map_or(&MacIcon::ISLAND_PILL, IslandCatalogCategory::icon);
    let heading_text = cat.map_or_else(
        || loc(s.locale, "全部灵动岛组件", "全部靈動島組件", "All NanoIsland Cards"),
        |c| c.label(s.locale),
    );
    let count_text = if s.locale.is_chinese() {
        format!("{} 项", cards.len())
    } else {
        format!("{} cards", cards.len())
    };
    let category_header = row()
        .key("island-catalog-header")
        .w_full()
        .h(22.0)
        .center_y()
        .gap(6.0)
        .child(icon(heading_icon, 13.5).color(theme.accent_color()))
        .child(text(heading_text).font(TextStyle::new(13.5, 620.0)).color(fg))
        .child(text(count_text).font(TextStyle::new(11.5, 500.0)).color(sub));

    let card_w = ((lib_w - 36.0 - CARD_GAP) * 0.5).floor().max(160.0);
    let mut grid = col().w_full().gap(CARD_GAP).pb(20.0);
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
        .px(18.0)
        .pt(14.0)
        .gap(12.0)
        .child(search)
        .child(category_header)
        .child(grid_scroll)
}

fn render_mounted_card_row(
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

    let ctrl_btn = |key: String, ic: &'static rune::Icon, lbl: &'static str, enabled: bool, on_click: fn(&mut Gallery, &'static str)| {
        if enabled {
            el().key(key)
                .size(22.0, 22.0)
                .radius(11.0)
                .center()
                .role("button")
                .label(lbl)
                .hover(fg.alpha(0.12))
                .hit()
                .on_press(move |g: &mut Gallery| on_click(g, card_id))
                .child(icon(ic, 10.5).color(fg))
        } else {
            el().key(key)
                .size(22.0, 22.0)
                .radius(11.0)
                .center()
                .child(icon(ic, 10.5).color(sub.alpha(0.35)))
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
        .px(11.0)
        .py(8.0)
        .gap(8.0)
        .center_y()
        .radius(13.0)
        .continuous_corners()
        .fill(row_bg)
        .child(icon(card.icon, 14.0).color(accent))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .child(
                    text(card.title(s.locale))
                        .font(TextStyle::new(12.5, 580.0))
                        .color(fg)
                        .truncate(),
                )
                .child(
                    text(card.category.label(s.locale))
                        .font(TextStyle::new(10.0, 480.0))
                        .color(sub)
                        .truncate(),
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

fn render_right_live_capsule(s: &Gallery, preview_w: f32) -> El {
    let live_canvas = ((preview_w - 36.0).max(240.0), 66.0);
    let mut compact_state = build_preview_island_state(s, live_canvas);
    // Always force horizontal capsule orientation so vertical dock mode is never squashed into 66px.
    compact_state.config.dock_mode = IslandDockMode::TopFloating;
    compact_state.phase = IslandPhase::Compact;
    compact_state.expand_progress.snap(0.0);
    compact_state.config.scale_percent = 95;
    let mut preview_slots = Vec::with_capacity(3);
    if let Some(page_id) = s.island_studio.preview_page_id.as_deref() {
        let primary_slot = match page_id {
            ISLAND_PAGE_MEDIA => Some(IslandResidentKind::MediaLyric),
            ISLAND_PAGE_DAILY => Some(IslandResidentKind::Focus),
            ISLAND_PAGE_AI => Some(IslandResidentKind::AiQuota),
            ISLAND_PAGE_PERFORMANCE | ISLAND_PAGE_NETWORK => Some(IslandResidentKind::Performance),
            ISLAND_PAGE_DEVICES => Some(IslandResidentKind::Bluetooth),
            ISLAND_PAGE_MAIL | ISLAND_PAGE_SHELF_CLIP => Some(IslandResidentKind::Clock),
            _ => None,
        };
        if let Some(slot) = primary_slot {
            preview_slots.push(slot);
        }
    }
    let candidates = [
        (s.island_studio.settings.show_resident_clock, IslandResidentKind::Clock),
        (s.island_studio.settings.show_media_lyrics, IslandResidentKind::MediaLyric),
        (s.island_studio.settings.enable_ai, IslandResidentKind::AiQuota),
        (s.island_studio.settings.enable_performance, IslandResidentKind::Performance),
    ];
    for (allowed, kind) in candidates {
        if allowed && preview_slots.len() < 3 && !preview_slots.contains(&kind) {
            preview_slots.push(kind);
        }
    }
    if preview_slots.is_empty() {
        preview_slots.push(IslandResidentKind::Clock);
    }
    if compact_state.hub.ai.quotas.len() > 1 {
        compact_state.hub.ai.quotas.truncate(1);
    }
    compact_state.v2.resident_order = preview_slots;
    el().key("island-right-live-capsule")
        .w_full()
        .h(70.0)
        .center()
        .inert()
        .child(nano_island_view(&compact_state))
}

fn render_preview_selection_badge(s: &Gallery, accent: Color, fg: Color) -> Option<El> {
    let page_id = s.island_studio.preview_page_id.as_deref()?;
    let title = island_v2_page_title(page_id, s.locale);
    let prefix = loc(s.locale, "正在预览", "正在預覽", "Previewing");
    Some(
        row()
            .key("island-preview-selection-badge")
            .w_full()
            .px(10.0)
            .py(5.0)
            .gap(6.0)
            .radius(9.0)
            .fill(accent.alpha(if s.dark { 0.16 } else { 0.11 }))
            .center_y()
            .child(el().size(6.0, 6.0).radius(3.0).fill(accent))
            .child(
                text(format!("{prefix} · {title}"))
                    .font(TextStyle::new(11.0, 580.0))
                    .color(fg)
                    .truncate()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            ),
    )
}

fn render_right_preview_pane(s: &Gallery, preview_w: f32, body_h: f32, theme: &MacTheme) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = theme.accent_color();
    let mounted_ids = &s.island_studio.settings.enabled_catalog_cards;
    let enabled = s.island_studio.settings.enabled;

    let toggle_lbl = if enabled {
        loc(s.locale, "已启用", "已啟用", "Enabled")
    } else {
        loc(s.locale, "未启用", "未啟用", "Off")
    };
    let (tog_bg, tog_hover, tog_ink) = if enabled {
        (accent, accent.alpha(0.86), Color::WHITE)
    } else {
        (fg.alpha(0.09), fg.alpha(0.16), fg)
    };

    let header = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            text(Label::NanoIslandGroup.text(s.locale))
                .font(TextStyle::new(15.0, 650.0))
                .color(fg),
        )
        .child(
            text(mounted_ids.len().to_string())
                .font(TextStyle::new(12.0, 540.0).features("'tnum' 1"))
                .color(sub),
        )
        .child(spacer())
        .child(
            row()
                .key("island-quick-enable-pill")
                .h(24.0)
                .px(10.0)
                .radius(12.0)
                .center()
                .role("switch")
                .label(toggle_lbl)
                .fill(tog_bg)
                .hover(tog_hover)
                .hit()
                .on_press(|g: &mut Gallery| {
                    g.island_studio.settings.enabled = !g.island_studio.settings.enabled;
                    g.island_studio.emit_update();
                })
                .child(text(toggle_lbl).font(TextStyle::new(11.0, 600.0)).color(tog_ink)),
        );

    let live_capsule = render_right_live_capsule(s, preview_w);

    let mounted_cards: Vec<&'static IslandCatalogCard> = mounted_ids
        .iter()
        .filter_map(|id| find_catalog_card(id))
        .collect();
    let total = mounted_cards.len();
    let mut mounted_list = col().w_full().gap(8.0).pb(16.0);
    for (idx, card) in mounted_cards.into_iter().enumerate() {
        mounted_list = mounted_list.child(render_mounted_card_row(s, card, idx, total, theme));
    }
    if total == 0 {
        mounted_list = mounted_list.child(
            col()
                .w_full()
                .h(120.0)
                .center()
                .child(
                    text(loc(
                        s.locale,
                        "点击左侧 + 添加灵动岛组件",
                        "點擊左側 + 新增靈動島組件",
                        "Click + on the left to add cards",
                    ))
                    .font(TextStyle::new(12.0, 480.0))
                    .color(sub),
                ),
        );
    }

    let mounted_scroll = col()
        .key("island-mounted-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::feather(14.0))
        .child(mounted_list);

    let section_lbl = loc(s.locale, "已挂载组件", "已掛載組件", "Active Cards");
    let mut pane = col()
        .key("gallery-island-preview-pane")
        .w(preview_w)
        .h(body_h)
        .min_h(0.0)
        .padding(18.0)
        .gap(12.0)
        .clip_rounded(0.0)
        .child(gallery_misty_backdrop(preview_w, body_h, s.dark, s.reduced, 0))
        .child(header)
        .child(live_capsule);
    if let Some(badge) = render_preview_selection_badge(s, accent, fg) {
        pane = pane.child(badge);
    }
    pane
        .child(
            row()
                .w_full()
                .center_y()
                .child(text(section_lbl).font(TextStyle::new(11.5, 600.0)).color(sub))
                .child(spacer())
                .child(
                    row()
                        .key("island-open-appearance-link")
                        .h(22.0)
                        .px(8.0)
                        .radius(8.0)
                        .center()
                        .gap(4.0)
                        .role("button")
                        .label(loc(s.locale, "外观设置…", "外觀設定…", "Appearance…"))
                        .hover(fg.alpha(0.09))
                        .hit()
                        .on_press(|g: &mut Gallery| {
                            g.island_studio
                                .emit_action(GalleryIslandAction::OpenIslandSettings);
                        })
                        .child(icon(&MacIcon::SLIDERS_HORIZONTAL, 11.0).color(accent))
                        .child(
                            text(loc(s.locale, "外观设置…", "外觀設定…", "Appearance…"))
                                .font(TextStyle::new(11.0, 560.0))
                                .color(accent),
                        ),
                ),
        )
        .child(mounted_scroll)
}

/// Renders the categorized NanoIsland visual component library workspace (catalog grid + live
/// compact capsule & mounted card organizer).
pub(super) fn render_island_catalog_workspace(
    s: &Gallery,
    pane_w: f32,
    body_h: f32,
    theme: &MacTheme,
) -> El {
    let preview_w = PREVIEW_W.min(pane_w * 0.45).max(280.0);
    let lib_w = (pane_w - preview_w).max(240.0);
    row()
        .key("gallery-island-catalog-workspace")
        .w(pane_w)
        .h(body_h)
        .min_h(0.0)
        .child(render_catalog_grid_pane(s, lib_w, body_h, theme))
        .child(render_right_preview_pane(s, preview_w, body_h, theme))
}
