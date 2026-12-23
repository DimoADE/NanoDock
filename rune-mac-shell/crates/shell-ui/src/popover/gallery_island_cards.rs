//! Left-hand 1:1 configuration workbench for all 14 real NanoIsland v3 pages inside
//! `gallery_window`: root overview/ordering list + per-island dedicated settings panels.
#![forbid(unsafe_code)]

use std::time::Duration;

use macos_kit::{MacTheme, icons::MacIcon};
use rune::{Color, El, ScrollFade, ScrollSpec, TextStyle, Tx, col, el, icon, row, spacer, text};

use crate::colors::{fg_primary, fg_secondary};

use super::{
    gallery_island::GalleryIslandAction,
    gallery_island_catalog::{
        IslandCatalogCategory, is_builtin_page_enabled, move_builtin_page,
        normalized_builtin_page_order, toggle_builtin_page,
    },
    gallery_island_forms::{
        ChoiceChipsSpec, catalog_accent_color, config_choice_chips, config_info_card,
        config_section_card, config_switch_row, loc, render_ai_quota_config_sections,
        render_calendar_config_sections, render_mail_config_sections,
    },
    gallery_island_preview::render_right_preview_pane,
    gallery_window::Gallery,
};

fn order_icon_btn(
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
            .size(22.0, 22.0)
            .radius(7.0)
            .center()
            .role("button")
            .label(label)
            .fill(fg.alpha(if dark { 0.08 } else { 0.06 }))
            .hover(fg.alpha(0.16))
            .hit()
            .on_press(on_press)
            .child(icon(glyph, 10.0).color(fg))
    } else {
        el().key(key)
            .size(22.0, 22.0)
            .radius(7.0)
            .center()
            .child(icon(glyph, 10.0).color(sub.alpha(0.32)))
    }
}

fn render_overview_island_row(
    s: &Gallery,
    cat: IslandCatalogCategory,
    index: usize,
    total: usize,
    theme: &MacTheme,
) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = theme.accent_color();
    let cat_accent = catalog_accent_color(cat.accent_rgb(), s.dark);
    let page_id = cat.page_id();
    let slug = cat.key_slug();
    let enabled = is_builtin_page_enabled(&s.island_studio.settings, page_id);
    let locale = s.locale;

    let open_btn = row()
        .key(format!("island-overview-open-{slug}"))
        .grow(1.0)
        .min_w(0.0)
        .gap(9.0)
        .center_y()
        .py(4.0)
        .px(4.0)
        .radius(9.0)
        .role("button")
        .label(cat.label(locale))
        .hover(fg.alpha(0.08))
        .hit()
        .on_press(move |g: &mut Gallery, tx: &mut Tx| {
            g.select_island_category(Some(cat));
            tx.wake_after(Duration::ZERO);
        })
        .child(
            text(format!("{:02}", index + 1))
                .font(TextStyle::new(10.0, 620.0).features("'tnum' 1"))
                .color(sub),
        )
        .child(
            el().size(28.0, 28.0)
                .radius(8.0)
                .center()
                .fill(cat_accent.alpha(if enabled { 0.16 } else { 0.08 }))
                .child(icon(cat.icon(), 14.0).color(if enabled { cat_accent } else { sub })),
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.5)
                .child(
                    text(cat.label(locale))
                        .font(TextStyle::new(12.0, 600.0))
                        .color(if enabled { fg } else { sub })
                        .truncate(),
                )
                .child(
                    text(cat.description(locale))
                        .font(TextStyle::new(10.0, 450.0))
                        .color(sub)
                        .truncate(),
                ),
        )
        .child(icon(&MacIcon::CHEVRON_RIGHT, 10.0).color(sub.alpha(0.75)));

    let toggle_lbl = if enabled {
        loc(locale, "已开启", "已開啟", "On")
    } else {
        loc(locale, "已关闭", "已關閉", "Off")
    };
    let switch_pill = el()
        .key(format!("island-overview-toggle-{slug}"))
        .h(22.0)
        .px(8.0)
        .radius(11.0)
        .center()
        .role("switch")
        .label(format!("{} {}", cat.label(locale), toggle_lbl))
        .fill(if enabled { accent } else { fg.alpha(if s.dark { 0.14 } else { 0.10 }) })
        .hover(if enabled { accent.alpha(0.86) } else { fg.alpha(0.20) })
        .hit()
        .on_press(move |g: &mut Gallery| {
            toggle_builtin_page(&mut g.island_studio.settings, page_id);
            g.island_studio.emit_update();
        })
        .child(
            text(toggle_lbl)
                .font(TextStyle::new(10.0, 620.0))
                .color(if enabled { Color::WHITE } else { fg }),
        );

    row()
        .key(format!("island-overview-row-{slug}"))
        .w_full()
        .px(8.0)
        .py(5.0)
        .gap(5.0)
        .radius(12.0)
        .fill(fg.alpha(if s.dark { 0.05 } else { 0.04 }))
        .center_y()
        .child(open_btn)
        .child(order_icon_btn(
            format!("island-overview-up-{slug}"),
            &MacIcon::CHEVRON_UP,
            loc(locale, "上移轮播顺序", "上移輪播順序", "Move up"),
            index > 0,
            s.dark,
            move |g| {
                if move_builtin_page(&mut g.island_studio.settings, page_id, -1) {
                    g.island_studio.emit_update();
                }
            },
        ))
        .child(order_icon_btn(
            format!("island-overview-down-{slug}"),
            &MacIcon::CHEVRON_DOWN,
            loc(locale, "下移轮播顺序", "下移輪播順序", "Move down"),
            index + 1 < total,
            s.dark,
            move |g| {
                if move_builtin_page(&mut g.island_studio.settings, page_id, 1) {
                    g.island_studio.emit_update();
                }
            },
        ))
        .child(switch_pill)
}

fn render_overview_left_pane(s: &Gallery, lib_w: f32, body_h: f32, theme: &MacTheme) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = theme.accent_color();
    let locale = s.locale;
    let order = normalized_builtin_page_order(&s.island_studio.settings);
    let enabled_count = s.island_studio.active_enabled_pages().len();

    let header = row()
        .key("island-overview-header")
        .w_full()
        .center_y()
        .gap(8.0)
        .child(icon(&MacIcon::ISLAND_PILL, 15.0).color(accent))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(1.5)
                .child(
                    text(loc(locale, "全部 14 岛概览与排序", "全部 14 島概覽與排序", "All 14 NanoIslands"))
                        .font(TextStyle::new(14.0, 650.0))
                        .color(fg),
                )
                .child(
                    text(if locale.is_chinese() {
                        format!("已启用 {enabled_count}/14 个真实岛 · 点击任意一项进入专属配置")
                    } else {
                        format!("{enabled_count}/14 islands active · Click any island to configure")
                    })
                    .font(TextStyle::new(10.5, 480.0))
                    .color(sub)
                    .truncate(),
                ),
        );

    let mut list = col().w_full().gap(6.0).pb(12.0);
    let total = order.len();
    for (idx, page_id) in order.iter().enumerate() {
        if let Some(cat) = IslandCatalogCategory::from_page_id(page_id) {
            list = list.child(render_overview_island_row(s, cat, idx, total, theme));
        }
    }

    let scroll = col()
        .key("island-overview-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::feather(14.0))
        .child(list);

    let settings_lbl = loc(locale, "打开灵动岛设置…", "開啟靈動島設定…", "Island Settings…");
    let workshop_lbl = loc(locale, "打开小组件工坊…", "開啟小工具工坊…", "Widget Workshop…");
    let footer = row()
        .key("island-overview-footer")
        .w_full()
        .gap(8.0)
        .pb(12.0)
        .child(
            row()
                .key("island-overview-open-settings")
                .grow(1.0)
                .h(30.0)
                .px(10.0)
                .gap(5.0)
                .radius(9.0)
                .center()
                .role("button")
                .label(settings_lbl)
                .fill(fg.alpha(if s.dark { 0.08 } else { 0.06 }))
                .hover(fg.alpha(0.15))
                .hit()
                .on_press(|g: &mut Gallery| {
                    g.island_studio
                        .emit_action(GalleryIslandAction::OpenIslandSettings);
                })
                .child(icon(&MacIcon::SLIDERS_HORIZONTAL, 11.5).color(accent))
                .child(text(settings_lbl).font(TextStyle::new(11.0, 560.0)).color(fg)),
        )
        .child(
            row()
                .key("island-overview-open-workshop")
                .grow(1.0)
                .h(30.0)
                .px(10.0)
                .gap(5.0)
                .radius(9.0)
                .center()
                .role("button")
                .label(workshop_lbl)
                .fill(fg.alpha(if s.dark { 0.08 } else { 0.06 }))
                .hover(fg.alpha(0.15))
                .hit()
                .on_press(|g: &mut Gallery| {
                    g.island_studio
                        .emit_action(GalleryIslandAction::OpenIslandWorkshop);
                })
                .child(icon(&MacIcon::SPARKLES, 11.5).color(accent))
                .child(text(workshop_lbl).font(TextStyle::new(11.0, 560.0)).color(fg)),
        );

    col()
        .key("gallery-island-overview-pane")
        .w(lib_w)
        .h(body_h)
        .min_h(0.0)
        .px(16.0)
        .pt(12.0)
        .gap(10.0)
        .child(header)
        .child(scroll)
        .child(footer)
}

fn render_island_header_card(s: &Gallery, cat: IslandCatalogCategory, theme: &MacTheme) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = theme.accent_color();
    let cat_accent = catalog_accent_color(cat.accent_rgb(), s.dark);
    let page_id = cat.page_id();
    let slug = cat.key_slug();
    let enabled = is_builtin_page_enabled(&s.island_studio.settings, page_id);
    let locale = s.locale;
    let order = normalized_builtin_page_order(&s.island_studio.settings);
    let pos = order.iter().position(|p| p == page_id).unwrap_or(0);
    let total = order.len();

    let toggle_lbl = if enabled {
        loc(locale, "已启用", "已啟用", "Enabled")
    } else {
        loc(locale, "已关闭", "已關閉", "Disabled")
    };

    col()
        .key(format!("island-config-header-{slug}"))
        .w_full()
        .padding(12.0)
        .gap(8.0)
        .radius(13.0)
        .continuous_corners()
        .fill(cat_accent.alpha(if s.dark { 0.14 } else { 0.09 }))
        .border(0.75, cat_accent.alpha(0.30))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(9.0)
                .child(
                    el().size(32.0, 32.0)
                        .radius(9.0)
                        .center()
                        .fill(cat_accent.alpha(0.20))
                        .child(icon(cat.icon(), 16.0).color(cat_accent)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(cat.label(locale))
                                .font(TextStyle::new(14.0, 660.0))
                                .color(fg)
                                .truncate(),
                        )
                        .child(
                            text(cat.description(locale))
                                .font(TextStyle::new(10.5, 480.0))
                                .color(sub)
                                .truncate(),
                        ),
                )
                .child(
                    el().key(format!("island-config-enable-{slug}"))
                        .h(24.0)
                        .px(10.0)
                        .radius(12.0)
                        .center()
                        .role("switch")
                        .label(format!("{} {}", cat.label(locale), toggle_lbl))
                        .fill(if enabled { accent } else { fg.alpha(0.14) })
                        .hover(if enabled { accent.alpha(0.86) } else { fg.alpha(0.22) })
                        .hit()
                        .on_press(move |g: &mut Gallery| {
                            toggle_builtin_page(&mut g.island_studio.settings, page_id);
                            g.island_studio.emit_update();
                        })
                        .child(
                            text(toggle_lbl)
                                .font(TextStyle::new(10.5, 620.0))
                                .color(if enabled { Color::WHITE } else { fg }),
                        ),
                ),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(
                    text(if locale.is_chinese() {
                        format!("轮播顺序：第 {} / {total} 位", pos + 1)
                    } else {
                        format!("Carousel Order: #{} / {total}", pos + 1)
                    })
                    .font(TextStyle::new(10.5, 540.0).features("'tnum' 1"))
                    .color(sub),
                )
                .child(spacer())
                .child(order_icon_btn(
                    format!("island-config-order-up-{slug}"),
                    &MacIcon::CHEVRON_UP,
                    loc(locale, "轮播前移", "輪播前移", "Move earlier"),
                    pos > 0,
                    s.dark,
                    move |g| {
                        if move_builtin_page(&mut g.island_studio.settings, page_id, -1) {
                            g.island_studio.emit_update();
                        }
                    },
                ))
                .child(order_icon_btn(
                    format!("island-config-order-down-{slug}"),
                    &MacIcon::CHEVRON_DOWN,
                    loc(locale, "轮播后移", "輪播後移", "Move later"),
                    pos + 1 < total,
                    s.dark,
                    move |g| {
                        if move_builtin_page(&mut g.island_studio.settings, page_id, 1) {
                            g.island_studio.emit_update();
                        }
                    },
                )),
        )
}

fn render_media_offset_row(s: &Gallery, accent: Color) -> El {
    let fg = fg_primary(s.dark);
    let locale = s.locale;
    let offset_ms = s.island_studio.settings.media_lyric_offset_ms;
    let offset_text = if offset_ms > 0 { format!("+{offset_ms} ms") } else { format!("{offset_ms} ms") };
    let step_btn = |key: &'static str, lbl: &'static str, a11y: &'static str, delta: Option<i32>| {
        el().key(key)
            .h(24.0).px(9.0).radius(7.5).center().role("button").label(a11y)
            .fill(fg.alpha(if s.dark { 0.09 } else { 0.07 })).hover(accent.alpha(0.22)).hit()
            .on_press(move |g: &mut Gallery| {
                let next = match delta {
                    Some(d) => (g.island_studio.settings.media_lyric_offset_ms + d).clamp(-5000, 5000),
                    None => 0,
                };
                g.island_studio.settings.media_lyric_offset_ms = next;
                g.island_studio.emit_update();
            })
            .child(text(lbl).font(TextStyle::new(10.5, 600.0)).color(fg))
    };
    row()
        .key("island-media-offset-row").w_full().center_y().gap(6.0)
        .child(
            col().grow(1.0).min_w(0.0).gap(1.5)
                .child(text(loc(locale, "歌词时间偏移", "歌詞時間偏移", "Lyric Timing Offset")).font(TextStyle::new(11.5, 560.0)).color(fg))
                .child(text(offset_text).font(TextStyle::new(10.5, 620.0).features("'tnum' 1")).color(accent)),
        )
        .child(step_btn("island-media-offset-minus", "-0.5s", loc(locale, "歌词提前 0.5 秒", "歌詞提前 0.5 秒", "Shift lyrics -0.5s"), Some(-500)))
        .child(step_btn("island-media-offset-reset", loc(locale, "归零", "歸零", "Reset"), loc(locale, "歌词偏移归零", "歌詞偏移歸零", "Reset lyric offset"), None))
        .child(step_btn("island-media-offset-plus", "+0.5s", loc(locale, "歌词延后 0.5 秒", "歌詞延後 0.5 秒", "Shift lyrics +0.5s"), Some(500)))
}

fn render_media_lyrics_card(s: &Gallery, accent: Color) -> El {
    let cfg = &s.island_studio.settings;
    let locale = s.locale;
    let font_sizes: [(&'static str, u32); 4] = [
        (loc(locale, "小 11", "小 11", "Small 11"), 11),
        (loc(locale, "标准 12", "標準 12", "Std 12"), 12),
        (loc(locale, "大 14", "大 14", "Large 14"), 14),
        (loc(locale, "特大 16", "特大 16", "XL 16"), 16),
    ];
    config_section_card(
        "island-media-lyrics-card",
        loc(locale, "歌词显示与同步", "歌詞顯示與同步", "Lyrics & Sync"),
        s.dark,
        vec![
            config_switch_row(
                "island-media-show-lyrics".into(),
                loc(locale, "展开态显示分栏歌词", "展開態顯示分欄歌詞", "Show Split Lyrics Panel"),
                Some(loc(locale, "右侧展示多行滚动同步歌词", "右側展示多行捲動同步歌詞", "Multi-line synced lyrics beside playback controls")),
                cfg.show_media_lyrics, s.dark, accent,
                |g| { g.island_studio.settings.show_media_lyrics = !g.island_studio.settings.show_media_lyrics; g.island_studio.emit_update(); },
            ),
            config_switch_row(
                "island-media-island-lyrics".into(),
                loc(locale, "收起态岛上单行歌词", "收合態島上單行歌詞", "Compact Single-Line Island Lyrics"),
                Some(loc(locale, "播放时在紧凑胶囊滚动显示当前歌词", "播放時於精簡膠囊捲動顯示目前歌詞", "Scroll active lyric line inside compact pill")),
                cfg.resident_lyric_takeover, s.dark, accent,
                |g| { g.island_studio.settings.resident_lyric_takeover = !g.island_studio.settings.resident_lyric_takeover; g.island_studio.emit_update(); },
            ),
            config_choice_chips(
                ChoiceChipsSpec { key_prefix: "island-media-font-size", title: loc(locale, "歌词字号", "歌詞字號", "Lyric Font Size"), options: &font_sizes, current: cfg.media_lyric_font_size, per_row: 4 },
                s.dark, accent, |g, sz| { g.island_studio.settings.media_lyric_font_size = sz; g.island_studio.emit_update(); },
            ),
            render_media_offset_row(s, accent),
            config_switch_row(
                "island-media-online-lyrics".into(),
                loc(locale, "在线歌词自动补全", "線上歌詞自動補全", "Online Lyrics Lookup"),
                Some(loc(locale, "无本地 .lrc 时自动检索网易云 / QQ / LRCLIB", "無本機 .lrc 時自動檢索網易雲 / QQ / LRCLIB", "Fetch synced lyrics online when local .lrc is missing")),
                cfg.media_online_lyrics, s.dark, accent,
                |g| { g.island_studio.settings.media_online_lyrics = !g.island_studio.settings.media_online_lyrics; g.island_studio.emit_update(); },
            ),
        ],
    )
}

fn render_media_config_sections(s: &Gallery, theme: &MacTheme) -> Vec<El> {
    let cfg = &s.island_studio.settings;
    let accent = theme.accent_color();
    let sub = fg_secondary(s.dark);
    let locale = s.locale;
    let sources: [(&'static str, u32); 7] = [
        (loc(locale, "全部", "全部", "All"), 0),
        (loc(locale, "仅音乐软件", "僅音樂軟體", "Music Only"), 1),
        (loc(locale, "网易云", "網易雲", "NetEase"), 2),
        (loc(locale, "QQ音乐", "QQ音樂", "QQ Music"), 3),
        (loc(locale, "酷狗", "酷狗", "Kugou"), 4),
        (loc(locale, "汽水", "汽水", "Soda"), 5),
        ("Spotify/Apple", 6),
    ];
    vec![
        config_section_card(
            "island-media-source-card",
            loc(locale, "媒体源与常驻胶囊", "媒體來源與常駐膠囊", "Media Source & Resident Slot"),
            s.dark,
            vec![
                config_choice_chips(
                    ChoiceChipsSpec { key_prefix: "island-media-source", title: loc(locale, "允许接管的媒体源", "允許接管的媒體來源", "Media Source Filter"), options: &sources, current: cfg.media_source_mode, per_row: 4 },
                    s.dark, accent, |g, mode| { g.island_studio.settings.media_source_mode = mode; g.island_studio.emit_update(); },
                ),
                config_switch_row(
                    "island-media-resident-wave".into(),
                    loc(locale, "常驻音乐波形槽", "常駐音樂波形槽", "Resident Music Waveform"),
                    None, cfg.show_resident_music_wave, s.dark, accent,
                    |g| { g.island_studio.settings.show_resident_music_wave = !g.island_studio.settings.show_resident_music_wave; g.island_studio.emit_update(); },
                ),
            ],
        ),
        render_media_lyrics_card(s, accent),
        row().w_full().px(4.0).child(
            text(loc(locale, "提示：左侧调整字号、偏移、歌词与单行模式将实时反映在右侧预览。", "提示：左側調整字號、偏移、歌詞與單行模式將即時反映於右側預覽。", "Tip: Font size, offset, and lyric switches update the live preview immediately."))
                .font(TextStyle::new(10.0, 460.0)).color(sub),
        ),
    ]
}

fn render_health_config_sections(s: &Gallery, theme: &MacTheme) -> Vec<El> {
    let cfg = &s.island_studio.settings;
    let accent = theme.accent_color();
    let locale = s.locale;
    let goals: [(&'static str, u32); 4] = [
        ("1500 ml", 1500), ("2000 ml", 2000), ("2500 ml", 2500), ("3000 ml", 3000),
    ];
    let cups: [(&'static str, u32); 3] = [("200 ml", 200), ("250 ml", 250), ("350 ml", 350)];
    let sed_opts: [(&'static str, u32); 3] = [
        (loc(locale, "30 分钟", "30 分鐘", "30 min"), 30),
        (loc(locale, "45 分钟", "45 分鐘", "45 min"), 45),
        (loc(locale, "60 分钟", "60 分鐘", "60 min"), 60),
    ];
    let eye_opts: [(&'static str, u32); 3] = [
        (loc(locale, "20 分钟", "20 分鐘", "20 min"), 20),
        (loc(locale, "30 分钟", "30 分鐘", "30 min"), 30),
        (loc(locale, "45 分钟", "45 分鐘", "45 min"), 45),
    ];
    vec![
        config_section_card(
            "island-health-water-card",
            loc(locale, "饮水目标与单杯水量", "飲水目標與單杯水量", "Hydration Targets"),
            s.dark,
            vec![
                config_choice_chips(ChoiceChipsSpec { key_prefix: "island-health-goal", title: loc(locale, "每日饮水目标", "每日飲水目標", "Daily Water Goal"), options: &goals, current: cfg.health_water_goal_ml, per_row: 4 }, s.dark, accent, |g, v| {
                    g.island_studio.settings.health_water_goal_ml = v;
                    g.island_studio.emit_update();
                }),
                config_choice_chips(ChoiceChipsSpec { key_prefix: "island-health-cup", title: loc(locale, "单杯水量", "單杯水量", "Cup Increment"), options: &cups, current: cfg.health_water_cup_ml, per_row: 3 }, s.dark, accent, |g, v| {
                    g.island_studio.settings.health_water_cup_ml = v;
                    g.island_studio.emit_update();
                }),
            ],
        ),
        config_section_card(
            "island-health-intervals-card",
            loc(locale, "久坐与护眼节奏", "久坐與護眼節奏", "Break & Eye-Care Intervals"),
            s.dark,
            vec![
                config_choice_chips(ChoiceChipsSpec { key_prefix: "island-health-sedentary", title: loc(locale, "久坐提醒间隔", "久坐提醒間隔", "Sedentary Interval"), options: &sed_opts, current: cfg.health_sedentary_mins, per_row: 3 }, s.dark, accent, |g, v| {
                    g.island_studio.settings.health_sedentary_mins = v;
                    g.island_studio.emit_update();
                }),
                config_choice_chips(ChoiceChipsSpec { key_prefix: "island-health-eyecare", title: loc(locale, "护眼提醒间隔", "護眼提醒間隔", "Eye-Care Interval"), options: &eye_opts, current: cfg.health_eye_care_mins, per_row: 3 }, s.dark, accent, |g, v| {
                    g.island_studio.settings.health_eye_care_mins = v;
                    g.island_studio.emit_update();
                }),
            ],
        ),
    ]
}

fn render_messages_config_sections(s: &Gallery, theme: &MacTheme) -> Vec<El> {
    let cfg = &s.island_studio.settings;
    let accent = theme.accent_color();
    let locale = s.locale;
    vec![
        config_section_card(
            "island-im-display-card",
            loc(locale, "消息显示与侧翼联动", "訊息顯示與側翼聯動", "Alerts & Side-Wing"),
            s.dark,
            vec![
                config_switch_row(
                    "island-im-side-wing".into(),
                    loc(locale, "未读消息外部侧翼胶囊", "未讀訊息外部側翼膠囊", "External IM Unread Side-Wing"),
                    Some(loc(locale, "收起态旁独立展示未读角标，点击直达消息岛", "收合態旁獨立展示未讀角標，點擊直達訊息島", "Standalone badge pill beside compact capsule")),
                    cfg.show_im_side_wing,
                    s.dark,
                    accent,
                    |g| {
                        g.island_studio.settings.show_im_side_wing = !g.island_studio.settings.show_im_side_wing;
                        g.island_studio.emit_update();
                    },
                ),
                config_switch_row(
                    "island-im-show-preview".into(),
                    loc(locale, "卡片与通知显示正文预览", "卡片與通知顯示正文預覽", "Show Message Preview Text"),
                    Some(loc(locale, "关闭时仅展示应用与未读数，保护聊天隐私", "關閉時僅展示應用與未讀數，保護聊天隱私", "Hide message text for privacy when off")),
                    cfg.im_show_preview,
                    s.dark,
                    accent,
                    |g| {
                        g.island_studio.settings.im_show_preview = !g.island_studio.settings.im_show_preview;
                        g.island_studio.emit_update();
                    },
                ),
            ],
        ),
        config_section_card(
            "island-im-clients-card",
            loc(locale, "分客户端监控开关", "分客戶端監控開關", "Monitored IM Clients"),
            s.dark,
            vec![
                config_switch_row("island-im-wechat".into(), loc(locale, "微信（支持多开）", "微信（支援多開）", "WeChat (Multi-Instance)"), None, cfg.im_enable_wechat, s.dark, accent, |g| {
                    g.island_studio.settings.im_enable_wechat = !g.island_studio.settings.im_enable_wechat;
                    g.island_studio.emit_update();
                }),
                config_switch_row("island-im-qq".into(), "QQ", None, cfg.im_enable_qq, s.dark, accent, |g| {
                    g.island_studio.settings.im_enable_qq = !g.island_studio.settings.im_enable_qq;
                    g.island_studio.emit_update();
                }),
                config_switch_row("island-im-wecom".into(), loc(locale, "企业微信", "企業微信", "WeCom"), None, cfg.im_enable_wecom, s.dark, accent, |g| {
                    g.island_studio.settings.im_enable_wecom = !g.island_studio.settings.im_enable_wecom;
                    g.island_studio.emit_update();
                }),
                config_switch_row("island-im-feishu".into(), loc(locale, "飞书", "飛書", "Feishu"), None, cfg.im_enable_feishu, s.dark, accent, |g| {
                    g.island_studio.settings.im_enable_feishu = !g.island_studio.settings.im_enable_feishu;
                    g.island_studio.emit_update();
                }),
                config_switch_row("island-im-dingtalk".into(), loc(locale, "钉钉", "釘釘", "DingTalk"), None, cfg.im_enable_dingtalk, s.dark, accent, |g| {
                    g.island_studio.settings.im_enable_dingtalk = !g.island_studio.settings.im_enable_dingtalk;
                    g.island_studio.emit_update();
                }),
            ],
        ),
    ]
}

fn render_simple_island_sections(s: &Gallery, cat: IslandCatalogCategory, theme: &MacTheme) -> Vec<El> {
    let cfg = &s.island_studio.settings;
    let accent = theme.accent_color();
    let cat_accent = catalog_accent_color(cat.accent_rgb(), s.dark);
    let locale = s.locale;
    match cat {
        IslandCatalogCategory::Todos => vec![
            config_section_card("island-todos-config-card", loc(locale, "常驻专注槽", "常駐專注槽", "Resident Focus Slot"), s.dark, vec![
                config_switch_row("island-todos-resident-focus".into(), loc(locale, "常驻栏显示专注倒计时", "常駐列顯示專注倒數", "Show Focus Timer on Resident Bar"), None, cfg.show_resident_focus, s.dark, accent, |g| {
                    g.island_studio.settings.show_resident_focus = !g.island_studio.settings.show_resident_focus;
                    g.island_studio.emit_update();
                }),
            ]),
            config_info_card("island-todos-info", &MacIcon::CHECKMARK_CIRCLE, cat_accent, loc(locale, "快捷待办与重复规则", "快速待辦與重複規則", "Quick Capture & Repeat Rules"), loc(locale, "在待办岛内可直接键入新事项并按回车添加，支持原始/提醒排序与专注勿扰联动。", "於待辦島內可直接輸入新事項並按 Enter 新增，支援原始/提醒排序與專注勿擾聯動。", "Type new todos directly inside the island card with manual/reminder sorting and Focus DND."), s.dark),
        ],
        IslandCatalogCategory::Shelf => vec![
            config_section_card("island-shelf-config-card", loc(locale, "常驻实况活动", "常駐即時活動", "Resident Live Activity"), s.dark, vec![
                config_switch_row("island-shelf-resident-la".into(), loc(locale, "常驻栏显示打包/传输实况进度", "常駐列顯示封存/傳輸即時進度", "Show Live Activity Ring on Resident Bar"), None, cfg.show_resident_live_activity, s.dark, accent, |g| {
                    g.island_studio.settings.show_resident_live_activity = !g.island_studio.settings.show_resident_live_activity;
                    g.island_studio.emit_update();
                }),
            ]),
            config_info_card("island-shelf-info", &MacIcon::SHELF_TRAY, cat_accent, loc(locale, "拖放暂存与一键打包", "拖放暫存與一鍵封存", "Drag-Drop Staging & Archive"), loc(locale, "将文件拖至顶部灵动岛即可暂存；支持单击打开、NanoFiles 定位、ZIP 打包与图片 OCR/贴图。", "將檔案拖至頂部靈動島即可暫存；支援單擊開啟、NanoFiles 定位、ZIP 封存與圖片 OCR/貼圖。", "Drop files onto the island to stage them, reveal in NanoFiles, archive to ZIP, or OCR images."), s.dark),
        ],
        IslandCatalogCategory::Clipboard => vec![
            config_info_card("island-clip-info", &MacIcon::CLIPBOARD_TEXT, cat_accent, loc(locale, "富文本 / 图片 / 文件历史捕获", "富文字 / 圖片 / 檔案歷史擷取", "Text, Image & File Capture"), loc(locale, "自动记录最近复制的文本、CF_DIB 截图与 CF_HDROP 文件列表，支持置顶固定、图片还原复制、OCR 与密码管理器自动跳过。", "自動記錄近期複製的文字、CF_DIB 截圖與 CF_HDROP 檔案清單，支援釘選固定、圖片還原複製、OCR 與密碼管理器自動略過。", "Captures copied text, CF_DIB screenshots, and CF_HDROP file lists with pinning, OCR, and password-manager exclusion."), s.dark),
        ],
        IslandCatalogCategory::AiAgents => vec![
            config_section_card("island-agents-config-card", loc(locale, "常驻实况状态", "常駐即時狀態", "Resident Agent Pulse"), s.dark, vec![
                config_switch_row("island-agents-resident-la".into(), loc(locale, "常驻栏显示 Agent 运行脉冲", "常駐列顯示 Agent 執行脈衝", "Show Agent Pulse on Resident Bar"), None, cfg.show_resident_live_activity, s.dark, accent, |g| {
                    g.island_studio.settings.show_resident_live_activity = !g.island_studio.settings.show_resident_live_activity;
                    g.island_studio.emit_update();
                }),
            ]),
            config_info_card("island-agents-info", &MacIcon::TERMINAL, cat_accent, loc(locale, "本地编码 Agent 自动探测", "本機編碼 Agent 自動偵測", "Automatic Local Agent Detection"), loc(locale, "自动探测本机运行中的 Claude Code、Codex CLI、Antigravity、Cursor 与 Windsurf 会话，实时感知思考/待审批/完工状态并一键切窗。", "自動偵測本機執行中的 Claude Code、Codex CLI、Antigravity、Cursor 與 Windsurf 工作階段，即時感知狀態並一鍵切窗。", "Automatically monitors local Claude Code, Codex CLI, Antigravity, Cursor, and Windsurf sessions with one-click window focus."), s.dark),
        ],
        IslandCatalogCategory::Performance => vec![
            config_section_card("island-perf-config-card", loc(locale, "常驻性能槽", "常駐效能槽", "Resident Telemetry"), s.dark, vec![
                config_switch_row("island-perf-resident-switch".into(), loc(locale, "常驻栏显示性能与网速槽", "常駐列顯示效能與網速槽", "Show Performance Slot on Resident Bar"), None, cfg.show_resident_performance, s.dark, accent, |g| {
                    g.island_studio.settings.show_resident_performance = !g.island_studio.settings.show_resident_performance;
                    g.island_studio.emit_update();
                }),
            ]),
            config_info_card("island-perf-info", &MacIcon::CPU_PERF, cat_accent, loc(locale, "硬件遥测与开发端口释放", "硬體遙測與開發埠釋放", "Hardware Telemetry & Dev Ports"), loc(locale, "与 NanoMonitor 共享零重复采样数据，提供 CPU/GPU/内存/磁盘液位与本地监听端口一键释放。", "與 NanoMonitor 共享零重複採樣資料，提供 CPU/GPU/記憶體/磁碟液位與本機監聽埠一鍵釋放。", "Shares zero-overhead NanoMonitor telemetry with CPU/GPU/RAM/Disk gauges and one-click dev port release."), s.dark),
        ],
        IslandCatalogCategory::Devices => {
            let thresholds: [(&'static str, u32); 4] = [("10%", 10), ("15%", 15), ("20%", 20), ("30%", 30)];
            vec![config_section_card("island-devices-config-card", loc(locale, "无线外设与低电量预警", "無線周邊與低電量預警", "Wireless & Low-Battery Alert"), s.dark, vec![
                config_switch_row("island-devices-resident-bt".into(), loc(locale, "常驻栏显示蓝牙电量槽", "常駐列顯示藍牙電量槽", "Show Bluetooth Battery on Resident Bar"), None, cfg.show_resident_bluetooth, s.dark, accent, |g| {
                    g.island_studio.settings.show_resident_bluetooth = !g.island_studio.settings.show_resident_bluetooth;
                    g.island_studio.emit_update();
                }),
                config_choice_chips(ChoiceChipsSpec { key_prefix: "island-devices-threshold", title: loc(locale, "低电量预警阈值", "低電量預警門檻", "Low-Battery Alert Threshold"), options: &thresholds, current: cfg.wireless_low_battery_threshold, per_row: 4 }, s.dark, accent, |g, pct| {
                    g.island_studio.settings.wireless_low_battery_threshold = pct;
                    g.island_studio.emit_update();
                }),
            ])]
        }
        IslandCatalogCategory::Network => vec![
            config_section_card("island-network-config-card", loc(locale, "网速与代理显示", "網速與代理顯示", "Throughput & Proxy Display"), s.dark, vec![
                config_switch_row("island-network-speed-switch".into(), loc(locale, "显示实时上下行网速", "顯示即時上下行網速", "Show Live Network Speed"), None, cfg.show_network_speed, s.dark, accent, |g| {
                    g.island_studio.settings.show_network_speed = !g.island_studio.settings.show_network_speed;
                    g.island_studio.emit_update();
                }),
                config_switch_row("island-network-resident-perf".into(), loc(locale, "常驻栏显示性能与网速槽", "常駐列顯示效能與網速槽", "Show Network Speed on Resident Bar"), None, cfg.show_resident_performance, s.dark, accent, |g| {
                    g.island_studio.settings.show_resident_performance = !g.island_studio.settings.show_resident_performance;
                    g.island_studio.emit_update();
                }),
            ]),
        ],
        IslandCatalogCategory::Privacy => vec![
            config_section_card("island-privacy-config-card", loc(locale, "隐私与屏幕保护", "隱私與螢幕保護", "Privacy & Display Protection"), s.dark, vec![
                config_switch_row("island-privacy-exclude-capture".into(), loc(locale, "防截屏 / 录屏隐藏灵动岛", "防截圖 / 錄影隱藏靈動島", "Hide Island from Screen Capture"), Some(loc(locale, "开启后录屏与共享屏幕将自动隐藏岛体", "開啟後錄影與分享螢幕將自動隱藏島體", "Excludes island surface from screenshots and screen shares")), cfg.exclude_from_capture, s.dark, accent, |g| {
                    g.island_studio.settings.exclude_from_capture = !g.island_studio.settings.exclude_from_capture;
                    g.island_studio.emit_update();
                }),
                config_switch_row("island-privacy-oled-shift".into(), loc(locale, "OLED 防烧屏像素微移", "OLED 防烙印像素微移", "OLED Anti-Burn-In Pixel Shift"), Some(loc(locale, "周期性微幅平移岛体保护 OLED 面板", "週期性微幅平移島體保護 OLED 面板", "Subtly shifts island pixels over time to protect OLED displays")), cfg.oled_pixel_shift, s.dark, accent, |g| {
                    g.island_studio.settings.oled_pixel_shift = !g.island_studio.settings.oled_pixel_shift;
                    g.island_studio.emit_update();
                }),
            ]),
        ],
        _ => Vec::new(),
    }
}

fn render_island_config_left_pane(
    s: &Gallery,
    cat: IslandCatalogCategory,
    lib_w: f32,
    body_h: f32,
    theme: &MacTheme,
) -> El {
    let sections = match cat {
        IslandCatalogCategory::Media => render_media_config_sections(s, theme),
        IslandCatalogCategory::Mail => render_mail_config_sections(s, theme),
        IslandCatalogCategory::Calendar => render_calendar_config_sections(s, theme),
        IslandCatalogCategory::AiQuota => render_ai_quota_config_sections(s, theme),
        IslandCatalogCategory::Health => render_health_config_sections(s, theme),
        IslandCatalogCategory::Messages => render_messages_config_sections(s, theme),
        _ => render_simple_island_sections(s, cat, theme),
    };

    let mut content = col().w_full().gap(10.0).pb(20.0);
    for section in sections {
        content = content.child(section);
    }

    let scroll = col()
        .key(format!("island-config-scroll-{}", cat.key_slug()))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::feather(14.0))
        .child(content);

    col()
        .key(format!("gallery-island-config-pane-{}", cat.key_slug()))
        .w(lib_w)
        .h(body_h)
        .min_h(0.0)
        .px(16.0)
        .pt(12.0)
        .gap(10.0)
        .child(render_island_header_card(s, cat, theme))
        .child(scroll)
}

/// Renders the two-column NanoIsland 1:1 workbench: left dedicated configuration (or 14-island
/// overview & ordering when root is selected) + right real-time interactive NanoIsland preview.
pub(super) fn render_island_catalog_workspace(
    s: &Gallery,
    pane_w: f32,
    body_h: f32,
    theme: &MacTheme,
) -> El {
    let preview_w = 452.0_f32.min(pane_w * 0.49).max(376.0);
    let lib_w = (pane_w - preview_w).max(260.0);
    let left_pane = match s.island_studio.selected_category {
        Some(cat) => render_island_config_left_pane(s, cat, lib_w, body_h, theme),
        None => render_overview_left_pane(s, lib_w, body_h, theme),
    };
    row()
        .key("gallery-island-catalog-workspace")
        .w(pane_w)
        .h(body_h)
        .min_h(0.0)
        .child(left_pane)
        .child(render_right_preview_pane(s, preview_w, body_h, theme))
}
