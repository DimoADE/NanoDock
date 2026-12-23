//! Real interactive NanoIsland live preview stage (Compact + IM side-wing, Expanded with
//! live page flip & subtabs, Liquid Bridge detach preview) and strict 0-FPS `gallery_poll` driver
//! for `gallery_window`. Bottom full-cards showcase lives in `gallery_island_full_cards`.
#![forbid(unsafe_code)]

use std::time::Duration;

use macos_kit::{MacTheme, icons::MacIcon};
use rune::{Color, El, TextStyle, Tx, col, el, icon, row, spacer, text};

use crate::{
    UiLocale,
    colors::{fg_primary, fg_secondary},
    island::{
        ISLAND_PAGE_AI, ISLAND_PAGE_DAILY, ISLAND_PAGE_DEVICES, ISLAND_PAGE_MAIL,
        ISLAND_PAGE_MEDIA, ISLAND_PAGE_MESSAGES, ISLAND_PAGE_PERFORMANCE, ISLAND_PAGE_SHELF_CLIP,
        IslandDockMode, IslandShapeStyle, copy::island_v2_page_title, nano_island_view,
    },
    settings_window::Label,
};

use super::{
    gallery_island::{
        GalleryIslandAction, GalleryIslandPreviewMode, build_preview_island_state,
    },
    gallery_island_cards::catalog_accent_color,
    gallery_island_catalog::IslandCatalogCategory,
    gallery_island_full_cards::render_full_cards_section,
    gallery_window::Gallery,
    gallery_window_nav::gallery_misty_backdrop,
};

const COMPACT_STAGE_H: f32 = 78.0;
const EXPANDED_STAGE_H: f32 = 242.0;
const BRIDGE_STAGE_H: f32 = 152.0;

fn loc<'a>(locale: UiLocale, zh_cn: &'a str, zh_hant: &'a str, en: &'a str) -> &'a str {
    match locale {
        UiLocale::EnUs => en,
        UiLocale::ZhTw | UiLocale::ZhHk => zh_hant,
        UiLocale::ZhCn => zh_cn,
    }
}

/// Strict zero-FPS Rune poll driver for [`Gallery`], stepping live NanoIsland preview springs
/// (expand/collapse, Liquid Bridge separation) and Media waveform animation only while active.
pub fn gallery_poll(s: &mut Gallery, now: f64, tx: &mut Tx) -> bool {
    let studio = &mut s.island_studio;
    studio.preview_poll_seen = true;
    if !studio.active {
        studio.preview_last_poll_now = None;
        return false;
    }

    let dt = match studio.preview_last_poll_now {
        Some(prev) if now > prev => (now - prev).clamp(0.0, 1.0 / 30.0) as f32,
        _ => 0.0,
    };
    studio.preview_last_poll_now = Some(now);

    let mut changed = false;
    let mut needs_fast_frame = false;

    if studio.preview_expand_spring.is_animating() {
        let prev = studio.preview_expand_spring.value();
        studio.preview_expand_spring.step(dt);
        changed |= (studio.preview_expand_spring.value() - prev).abs() > 1e-4;
        needs_fast_frame |= studio.preview_expand_spring.is_animating();
    }
    if studio.preview_bridge_spring.is_animating() {
        let prev = studio.preview_bridge_spring.value();
        studio.preview_bridge_spring.step(dt);
        changed |= (studio.preview_bridge_spring.value() - prev).abs() > 1e-4;
        needs_fast_frame |= studio.preview_bridge_spring.is_animating();
    }

    let active_page = studio.active_preview_page_id();
    let media_waveform_active = studio.preview_media_playing
        && studio.preview_mode == GalleryIslandPreviewMode::Expanded
        && active_page == ISLAND_PAGE_MEDIA;

    if needs_fast_frame {
        if media_waveform_active {
            studio.preview_waveform_phase =
                (studio.preview_waveform_phase + dt * std::f32::consts::TAU * 1.4)
                    % std::f32::consts::TAU;
        }
        tx.wake_after(Duration::from_millis(16));
        return true;
    }

    if media_waveform_active {
        let phase_dt = if dt > 0.0 { dt } else { 1.0 / 30.0 };
        studio.preview_waveform_phase =
            (studio.preview_waveform_phase + phase_dt * std::f32::consts::TAU * 1.4)
                % std::f32::consts::TAU;
        tx.wake_after(Duration::from_millis(33));
        return true;
    }

    studio.preview_last_poll_now = None;
    changed
}

fn render_live_island_stage(s: &Gallery, stage_w: f32, theme: &MacTheme) -> El {
    let studio = &s.island_studio;
    let expand_t = studio.preview_expand_spring.value().clamp(0.0, 1.0);
    let stage_h = match studio.preview_mode {
        GalleryIslandPreviewMode::LiquidBridge => BRIDGE_STAGE_H,
        _ => COMPACT_STAGE_H + (EXPANDED_STAGE_H - COMPACT_STAGE_H) * expand_t,
    };
    let mut preview_state = build_preview_island_state(s, (stage_w, stage_h));
    preview_state.config.dock_mode = IslandDockMode::TopFloating;

    let shape = IslandShapeStyle::from_pref(studio.settings.shape_style);
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = theme.accent_color();
    let toggle_lbl = if studio.preview_mode == GalleryIslandPreviewMode::Expanded {
        loc(s.locale, "点击收起为紧凑胶囊", "點擊收合為精簡膠囊", "Click to collapse")
    } else {
        loc(s.locale, "点击展开灵动岛卡片", "點擊展開靈動島卡片", "Click to expand")
    };

    let mut stage = el()
        .key("island-right-live-capsule")
        .w(stage_w)
        .h(stage_h)
        .radius(16.0)
        .continuous_corners()
        .clip_rounded(16.0)
        .border(1.0, fg.alpha(if s.dark { 0.12 } else { 0.10 }))
        .child(gallery_misty_backdrop(stage_w, stage_h, s.dark, s.reduced, 5));

    // Subtle simulated desktop topbar strip for Floating Capsule mode; EdgeNotch stays flush at y=0.
    if !shape.is_edge_notch() {
        stage = stage.child(
            el().absolute(0.0, 0.0)
                .w(stage_w)
                .h(20.0)
                .fill(fg.alpha(if s.dark { 0.05 } else { 0.04 }))
                .inert(),
        );
    }

    stage = stage
        .child(
            el().key("island-preview-stage-toggle")
                .absolute(0.0, 0.0)
                .size(stage_w, stage_h)
                .role("button")
                .label(toggle_lbl)
                .hit()
                .on_press(|g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio.toggle_preview_expand();
                    tx.wake_after(Duration::ZERO);
                }),
        )
        .child(
            el().absolute(0.0, 0.0)
                .size(stage_w, stage_h)
                .inert()
                .child(nano_island_view(&preview_state)),
        );

    // Interactive IM side-wing hit target aligned with the compact right-hand IM capsule.
    if studio.preview_mode == GalleryIslandPreviewMode::Compact
        && expand_t <= 0.1
        && studio.settings.show_im_side_wing
        && studio.settings.enable_messages
    {
        let main_rect = preview_state.current_capsule_rect_dip(stage_w, stage_h);
        let wing_h = main_rect[3].max(28.0);
        let wing_w = 36.0_f32;
        let wing_x = (main_rect[0] + main_rect[2] + 6.0).min((stage_w - wing_w - 6.0).max(8.0));
        let wing_y = main_rect[1];
        stage = stage.child(
            el().key("island-preview-im-side-wing")
                .absolute(wing_x, wing_y)
                .size(wing_w, wing_h)
                .radius(wing_h * 0.5)
                .role("button")
                .label(loc(
                    s.locale,
                    "点击侧翼展开消息与隐私",
                    "點擊側翼展開訊息與隱私",
                    "Open Messages from side-wing",
                ))
                .hover(accent.alpha(0.18))
                .hit()
                .on_press(|g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio.open_messages_from_side_wing();
                    tx.wake_after(Duration::ZERO);
                }),
        );
    }

    // Subtle bottom hint inviting click-to-expand while compact.
    if studio.preview_mode == GalleryIslandPreviewMode::Compact && expand_t <= 0.1 {
        stage = stage.child(
            row()
                .key("island-preview-compact-hint")
                .absolute(0.0, stage_h - 21.0)
                .w(stage_w)
                .h(18.0)
                .center()
                .inert()
                .child(text(toggle_lbl).font(TextStyle::new(10.0, 520.0)).color(sub)),
        );
    }

    // Floating left/right arrows overlaid on Expanded card edges for instant page flipping.
    if studio.preview_mode == GalleryIslandPreviewMode::Expanded && expand_t > 0.6 {
        let arrow_y = ((stage_h - 40.0) * 0.5).max(8.0);
        let btn_bg = theme.window_bg().alpha(if s.dark { 0.52 } else { 0.70 });
        stage = stage
            .child(
                el().key("island-preview-stage-prev")
                    .absolute(6.0, arrow_y)
                    .size(22.0, 40.0)
                    .radius(11.0)
                    .center()
                    .role("button")
                    .label(loc(s.locale, "上一页", "上一頁", "Previous page"))
                    .fill(btn_bg)
                    .hover(accent.alpha(0.24))
                    .hit()
                    .on_press(|g: &mut Gallery, tx: &mut Tx| {
                        g.island_studio.step_preview_page(-1);
                        tx.wake_after(Duration::ZERO);
                    })
                    .child(icon(&MacIcon::CHEVRON_LEFT, 11.0).color(fg)),
            )
            .child(
                el().key("island-preview-stage-next")
                    .absolute((stage_w - 28.0).max(6.0), arrow_y)
                    .size(22.0, 40.0)
                    .radius(11.0)
                    .center()
                    .role("button")
                    .label(loc(s.locale, "下一页", "下一頁", "Next page"))
                    .fill(btn_bg)
                    .hover(accent.alpha(0.24))
                    .hit()
                    .on_press(|g: &mut Gallery, tx: &mut Tx| {
                        g.island_studio.step_preview_page(1);
                        tx.wake_after(Duration::ZERO);
                    })
                    .child(icon(&MacIcon::CHEVRON_RIGHT, 11.0).color(fg)),
            );
    }
    stage
}

fn render_stage_toolbar(s: &Gallery, theme: &MacTheme) -> El {
    let studio = &s.island_studio;
    let fg = fg_primary(s.dark);
    let accent = theme.accent_color();
    let is_compact = studio.preview_mode == GalleryIslandPreviewMode::Compact;
    let is_expanded = studio.preview_mode == GalleryIslandPreviewMode::Expanded;
    let is_bridge = studio.preview_mode == GalleryIslandPreviewMode::LiquidBridge;

    let mode_pill = |key: &'static str, lbl: &'static str, active: bool, target: GalleryIslandPreviewMode| {
        el().key(key)
            .h(22.0)
            .px(8.5)
            .radius(11.0)
            .center()
            .role("button")
            .label(lbl)
            .fill(if active {
                accent
            } else {
                fg.alpha(if s.dark { 0.08 } else { 0.06 })
            })
            .hover(if active { accent.alpha(0.86) } else { fg.alpha(0.15) })
            .hit()
            .on_press(move |g: &mut Gallery, tx: &mut Tx| {
                g.island_studio.set_preview_mode(target);
                tx.wake_after(Duration::ZERO);
            })
            .child(
                text(lbl)
                    .font(TextStyle::new(10.5, if active { 620.0 } else { 520.0 }))
                    .color(if active { Color::WHITE } else { fg }),
            )
    };

    let bridge_lbl = loc(s.locale, "液桥分离预览", "液橋分離預覽", "Liquid Bridge");
    let bridge_btn = el()
        .key("island-preview-bridge-toggle")
        .h(22.0)
        .px(8.5)
        .radius(11.0)
        .center()
        .role("button")
        .label(bridge_lbl)
        .fill(if is_bridge {
            accent
        } else {
            fg.alpha(if s.dark { 0.08 } else { 0.06 })
        })
        .hover(if is_bridge { accent.alpha(0.86) } else { fg.alpha(0.15) })
        .hit()
        .on_press(|g: &mut Gallery, tx: &mut Tx| {
            g.island_studio.toggle_preview_bridge_demo();
            tx.wake_after(Duration::ZERO);
        })
        .child(
            text(bridge_lbl)
                .font(TextStyle::new(10.5, if is_bridge { 620.0 } else { 520.0 }))
                .color(if is_bridge { Color::WHITE } else { fg }),
        );

    let mut bar = row()
        .key("island-preview-toolbar")
        .w_full()
        .center_y()
        .gap(5.0)
        .child(mode_pill(
            "island-preview-mode-compact",
            loc(s.locale, "紧凑", "精簡", "Compact"),
            is_compact,
            GalleryIslandPreviewMode::Compact,
        ))
        .child(mode_pill(
            "island-preview-mode-expanded",
            loc(s.locale, "展开", "展開", "Expanded"),
            is_expanded,
            GalleryIslandPreviewMode::Expanded,
        ))
        .child(bridge_btn)
        .child(spacer());

    if is_expanded {
        let step_btn = |key: &'static str, lbl: &'static str, ic: &'static rune::Icon, delta: isize| {
            el().key(key)
                .size(22.0, 22.0)
                .radius(11.0)
                .center()
                .role("button")
                .label(lbl)
                .fill(fg.alpha(0.08))
                .hover(accent.alpha(0.20))
                .hit()
                .on_press(move |g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio.step_preview_page(delta);
                    tx.wake_after(Duration::ZERO);
                })
                .child(icon(ic, 10.5).color(fg))
        };
        bar = bar
            .child(step_btn(
                "island-preview-page-prev",
                loc(s.locale, "上一页", "上一頁", "Previous page"),
                &MacIcon::CHEVRON_LEFT,
                -1,
            ))
            .child(step_btn(
                "island-preview-page-next",
                loc(s.locale, "下一页", "下一頁", "Next page"),
                &MacIcon::CHEVRON_RIGHT,
                1,
            ));
    }
    bar
}

fn render_page_jump_strip(s: &Gallery) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let enabled_pages = s.island_studio.enabled_preview_pages();
    let active_page = s.island_studio.active_preview_page_id();

    let mut pills = row()
        .key("island-preview-page-strip")
        .w_full()
        .gap(3.0)
        .center();
    for page_id in &enabled_pages {
        let Some(cat) = IslandCatalogCategory::from_page_id(page_id) else {
            continue;
        };
        let selected = page_id == &active_page;
        let pill_accent = catalog_accent_color(cat.accent_rgb(), s.dark);
        let target_id = cat.default_preview_page();
        pills = pills.child(
            el().key(format!("island-preview-page-pill-{}", cat.key_slug()))
                .h(20.0)
                .px(6.0)
                .radius(10.0)
                .center()
                .role("tab")
                .label(cat.label(s.locale))
                .fill(if selected {
                    pill_accent
                } else {
                    fg.alpha(if s.dark { 0.08 } else { 0.06 })
                })
                .hover(if selected {
                    pill_accent.alpha(0.88)
                } else {
                    fg.alpha(0.14)
                })
                .hit()
                .on_press(move |g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio.select_preview_page(target_id, None);
                    tx.wake_after(Duration::ZERO);
                })
                .child(
                    text(cat.short_label(s.locale))
                        .font(TextStyle::new(9.5, if selected { 640.0 } else { 520.0 }))
                        .color(if selected { Color::WHITE } else { sub }),
                ),
        );
    }
    pills
}

fn render_bridge_gap_bar(s: &Gallery, theme: &MacTheme) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = theme.accent_color();
    let cur_gap = s.island_studio.bridge_gap_dip.round() as i32;
    let presets: [(&'static str, f32); 4] = [
        (loc(s.locale, "紧贴", "緊貼", "Close"), 10.0),
        (loc(s.locale, "拉丝", "拉絲", "Bridge"), 24.0),
        (loc(s.locale, "临界", "臨界", "Stretch"), 54.0),
        (loc(s.locale, "分离", "分離", "Split"), 84.0),
    ];

    let mut bar = row()
        .key("island-preview-bridge-bar")
        .w_full()
        .px(8.0)
        .py(4.0)
        .gap(5.0)
        .radius(10.0)
        .fill(fg.alpha(if s.dark { 0.06 } else { 0.05 }))
        .center_y()
        .child(
            text(format!(
                "{} {cur_gap}",
                loc(s.locale, "液桥距离", "液橋距離", "Bridge Gap"),
            ))
            .font(TextStyle::new(10.5, 580.0).features("'tnum' 1"))
            .color(sub),
        )
        .child(spacer());

    for (idx, (lbl, gap)) in presets.into_iter().enumerate() {
        let active = (s.island_studio.bridge_gap_dip - gap).abs() < 6.0;
        bar = bar.child(
            el().key(format!("island-bridge-preset-{idx}"))
                .h(20.0)
                .px(7.0)
                .radius(10.0)
                .center()
                .role("button")
                .label(lbl)
                .fill(if active { accent } else { fg.alpha(0.08) })
                .hover(if active { accent.alpha(0.86) } else { fg.alpha(0.15) })
                .hit()
                .on_press(move |g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio.set_preview_bridge_gap(gap);
                    tx.wake_after(Duration::ZERO);
                })
                .child(
                    text(lbl)
                        .font(TextStyle::new(10.0, if active { 620.0 } else { 500.0 }))
                        .color(if active { Color::WHITE } else { fg }),
                ),
        );
    }
    bar
}

fn render_media_waveform_strip(s: &Gallery, theme: &MacTheme) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = theme.accent_color();
    let playing = s.island_studio.preview_media_playing;
    let play_lbl = if playing {
        loc(s.locale, "波形动画：播放中", "波形動畫：播放中", "Waveform: Live")
    } else {
        loc(s.locale, "波形动画：已暂停", "波形動畫：已暫停", "Waveform: Paused")
    };
    let play_ic = if playing { &MacIcon::PAUSE } else { &MacIcon::PLAY };
    row()
        .key("island-preview-subtab-strip")
        .w_full()
        .px(8.0)
        .py(4.0)
        .gap(6.0)
        .radius(10.0)
        .fill(fg.alpha(if s.dark { 0.06 } else { 0.045 }))
        .center_y()
        .child(
            text(island_v2_page_title(ISLAND_PAGE_MEDIA, s.locale))
                .font(TextStyle::new(10.5, 600.0))
                .color(sub),
        )
        .child(spacer())
        .child(
            row()
                .key("island-preview-media-play-toggle")
                .h(20.0)
                .px(8.0)
                .gap(4.0)
                .radius(10.0)
                .center()
                .role("button")
                .label(play_lbl)
                .fill(if playing { accent } else { fg.alpha(0.09) })
                .hover(if playing { accent.alpha(0.86) } else { fg.alpha(0.16) })
                .hit()
                .on_press(|g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio.preview_media_playing =
                        !g.island_studio.preview_media_playing;
                    tx.wake_after(Duration::ZERO);
                })
                .child(icon(play_ic, 9.5).color(if playing { Color::WHITE } else { fg }))
                .child(
                    text(play_lbl)
                        .font(TextStyle::new(10.0, 580.0))
                        .color(if playing { Color::WHITE } else { fg }),
                ),
        )
}

fn render_subtab_strip(s: &Gallery, theme: &MacTheme) -> Option<El> {
    let studio = &s.island_studio;
    if studio.preview_mode == GalleryIslandPreviewMode::LiquidBridge {
        return Some(render_bridge_gap_bar(s, theme));
    }
    if studio.preview_mode != GalleryIslandPreviewMode::Expanded {
        return None;
    }

    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = theme.accent_color();
    let active_page = studio.active_preview_page_id();

    if active_page == ISLAND_PAGE_MEDIA {
        return Some(render_media_waveform_strip(s, theme));
    }

    let (current_tab, items): (u8, Vec<(&'static str, u8)>) = match active_page.as_str() {
        ISLAND_PAGE_SHELF_CLIP => (
            studio.preview_subtabs.shelf_tab,
            vec![
                (loc(s.locale, "置物架", "暫存架", "Shelf"), 0),
                (loc(s.locale, "剪贴板", "剪貼簿", "Clipboard"), 1),
            ],
        ),
        ISLAND_PAGE_MAIL => (
            studio.preview_subtabs.mail_filter,
            vec![
                (loc(s.locale, "全部", "全部", "All"), 0),
                (loc(s.locale, "未读", "未讀", "Unread"), 1),
                (loc(s.locale, "回收站", "垃圾桶", "Trash"), 2),
            ],
        ),
        ISLAND_PAGE_DAILY => (
            studio.preview_subtabs.daily_tab,
            vec![
                (loc(s.locale, "日历", "月曆", "Calendar"), 0),
                (loc(s.locale, "待办", "待辦", "Todos"), 1),
                (loc(s.locale, "健康", "健康", "Health"), 2),
            ],
        ),
        ISLAND_PAGE_AI => (
            studio.preview_subtabs.ai_tab,
            vec![
                (loc(s.locale, "额度与 Token", "額度與 Token", "Quotas & Tokens"), 0),
                (loc(s.locale, "Agent 看板", "Agent 看板", "Agents"), 1),
            ],
        ),
        ISLAND_PAGE_PERFORMANCE => (
            studio.preview_subtabs.perf_tab,
            vec![
                (loc(s.locale, "硬件总览", "硬體總覽", "Overview"), 0),
                (loc(s.locale, "进程/端口", "程序/連接埠", "Procs/Ports"), 1),
            ],
        ),
        ISLAND_PAGE_DEVICES => (
            studio.preview_subtabs.devices_tab,
            vec![
                (loc(s.locale, "无线外设", "無線裝置", "Wireless"), 0),
                (loc(s.locale, "网络与代理", "網路與代理", "Network & Proxy"), 1),
            ],
        ),
        ISLAND_PAGE_MESSAGES => (
            studio.preview_subtabs.messages_tab,
            vec![
                (loc(s.locale, "消息提醒", "訊息提醒", "Messages"), 0),
                (loc(s.locale, "隐私守护", "隱私守護", "Privacy"), 1),
            ],
        ),
        _ => return None,
    };

    let page_title = island_v2_page_title(&active_page, s.locale);
    let mut strip = row()
        .key("island-preview-subtab-strip")
        .w_full()
        .px(8.0)
        .py(4.0)
        .gap(5.0)
        .radius(10.0)
        .fill(fg.alpha(if s.dark { 0.06 } else { 0.045 }))
        .center_y()
        .child(
            text(page_title)
                .font(TextStyle::new(10.5, 600.0))
                .color(sub)
                .truncate(),
        )
        .child(spacer());

    for (label, tab_idx) in items {
        let active = current_tab == tab_idx;
        let page_owned = active_page.clone();
        strip = strip.child(
            el().key(format!("island-preview-subtab-{tab_idx}"))
                .h(20.0)
                .px(7.5)
                .radius(10.0)
                .center()
                .role("tab")
                .label(label)
                .fill(if active { accent } else { fg.alpha(0.08) })
                .hover(if active { accent.alpha(0.86) } else { fg.alpha(0.15) })
                .hit()
                .on_press(move |g: &mut Gallery, tx: &mut Tx| {
                    g.island_studio
                        .set_active_preview_subtab(&page_owned, tab_idx);
                    tx.wake_after(Duration::ZERO);
                })
                .child(
                    text(label)
                        .font(TextStyle::new(10.0, if active { 620.0 } else { 500.0 }))
                        .color(if active { Color::WHITE } else { fg }),
                ),
        );
    }
    Some(strip)
}

/// Renders the right pane of the NanoIsland Widget Library: real interactive NanoIsland preview
/// stage at top + full cards of all enabled components below.
pub(super) fn render_right_preview_pane(
    s: &Gallery,
    preview_w: f32,
    body_h: f32,
    theme: &MacTheme,
) -> El {
    let fg = fg_primary(s.dark);
    let sub = fg_secondary(s.dark);
    let accent = theme.accent_color();
    let enabled = s.island_studio.settings.enabled;
    let enabled_pages_count = s.island_studio.active_enabled_pages().len();
    let total_pages = IslandCatalogCategory::ALL.len();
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
    let appearance_lbl = loc(s.locale, "外观设置…", "外觀設定…", "Appearance…");

    let header = row()
        .w_full()
        .center_y()
        .gap(6.0)
        .child(
            text(Label::NanoIslandGroup.text(s.locale))
                .font(TextStyle::new(14.5, 650.0))
                .color(fg),
        )
        .child(
            text(format!("{enabled_pages_count}/{total_pages}"))
                .font(TextStyle::new(11.0, 540.0).features("'tnum' 1"))
                .color(sub),
        )
        .child(spacer())
        .child(
            row()
                .key("island-open-appearance-link")
                .h(22.0)
                .px(7.0)
                .radius(8.0)
                .center()
                .gap(4.0)
                .role("button")
                .label(appearance_lbl)
                .hover(fg.alpha(0.09))
                .hit()
                .on_press(|g: &mut Gallery| {
                    g.island_studio
                        .emit_action(GalleryIslandAction::OpenIslandSettings);
                })
                .child(icon(&MacIcon::SLIDERS_HORIZONTAL, 10.5).color(accent))
                .child(
                    text(appearance_lbl)
                        .font(TextStyle::new(10.5, 560.0))
                        .color(accent),
                ),
        )
        .child(
            row()
                .key("island-quick-enable-pill")
                .h(22.0)
                .px(9.0)
                .radius(11.0)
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
                .child(text(toggle_lbl).font(TextStyle::new(10.5, 600.0)).color(tog_ink)),
        );

    let stage_w = (preview_w - 28.0).max(348.0);
    let mut pane = col()
        .key("gallery-island-preview-pane")
        .w(preview_w)
        .h(body_h)
        .min_h(0.0)
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .clip_rounded(0.0)
        .child(gallery_misty_backdrop(preview_w, body_h, s.dark, s.reduced, 0))
        .child(header)
        .child(render_live_island_stage(s, stage_w, theme))
        .child(render_stage_toolbar(s, theme));

    if s.island_studio.preview_mode == GalleryIslandPreviewMode::Expanded {
        pane = pane.child(render_page_jump_strip(s));
    }
    if let Some(subtab_bar) = render_subtab_strip(s, theme) {
        pane = pane.child(subtab_bar);
    }

    pane.child(render_full_cards_section(s, stage_w, theme))
}
