//! Expanded interactive NanoIsland card view: module switcher header, rich Media + `.lrc`
//! Lyrics player, Network throughput card, transient System HUD view, and embedded
//! `shell-widget-ir` plugin tree rendering.

use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, KeyEvent, Spring, TextStyle, Tx, col, el, icon, row, text};
use shell_widget_ir::WidgetRenderMode;

use shell_ui::colors::{IslandPalette, island_palette_for_style_tinted, island_rgb_color};
use shell_ui::widget_renderer::{render_widget_tree_localized, resolve_widget_palette};

use super::capsule::{
    hud_kind_icon, island_notch_background_styled_tinted, island_surface_chrome_styled,
    widget_background_for_island_style,
};
use super::copy::{IslandCopy, island_copy, island_v2_page_title};
use super::host_handlers::{island_hover, island_key, island_press, island_wheel};
use super::motion_effects::apply_island_press;
use super::overlays::render_alert_banner;
use super::pages::{
    render_ai_agents_page, render_ai_quota_page, render_calendar_page, render_clipboard_page,
    render_devices_page, render_health_page, render_mail_otp_page, render_media_lyrics_page,
    render_messages_page, render_network_page, render_privacy_page, render_shelf_page,
    render_sys_perf_page, render_todos_page, weather_nodelane,
};
use super::state::{
    ISLAND_DETACHED_H_DIP, ISLAND_DETACHED_RADIUS_DIP, ISLAND_DETACHED_W_DIP, ISLAND_PAGE_AI,
    ISLAND_PAGE_AI_AGENTS, ISLAND_PAGE_AI_QUOTA, ISLAND_PAGE_CALENDAR, ISLAND_PAGE_CLIPBOARD,
    ISLAND_PAGE_DAILY, ISLAND_PAGE_DEVICES, ISLAND_PAGE_HEALTH, ISLAND_PAGE_MAIL,
    ISLAND_PAGE_MEDIA, ISLAND_PAGE_MESSAGES, ISLAND_PAGE_NETWORK, ISLAND_PAGE_PERFORMANCE,
    ISLAND_PAGE_PRIVACY, ISLAND_PAGE_SHELF, ISLAND_PAGE_SHELF_CLIP, ISLAND_PAGE_TODOS,
    IslandDockMode, IslandHudKind, IslandPluginCard, IslandSystemHudActivity, NanoIslandState,
};

fn header_action_button(
    s: &NanoIslandState,
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    palette: &IslandPalette,
    on_press: fn(&mut NanoIslandState, &mut Tx),
) -> El {
    let btn = el()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .size(24.0, 24.0)
        .radius(8.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(island_press(on_press))
        .child(icon(glyph, 13.5).color(palette.text_secondary));
    apply_island_press(btn, s)
}

pub(crate) fn builtin_page_accent(page_id: &str, palette: &IslandPalette) -> Option<Color> {
    Some(match page_id {
        ISLAND_PAGE_MEDIA | "media" => palette.accent_media,
        ISLAND_PAGE_CALENDAR | ISLAND_PAGE_DAILY => palette.accent_daily,
        ISLAND_PAGE_TODOS => palette.accent_im,
        ISLAND_PAGE_HEALTH => palette.accent_health,
        ISLAND_PAGE_SHELF | ISLAND_PAGE_CLIPBOARD | ISLAND_PAGE_SHELF_CLIP => palette.accent_hud,
        ISLAND_PAGE_MAIL => palette.accent_mail,
        ISLAND_PAGE_AI_QUOTA | ISLAND_PAGE_AI_AGENTS | ISLAND_PAGE_AI => palette.accent_ai,
        ISLAND_PAGE_PERFORMANCE | ISLAND_PAGE_NETWORK | "network" => palette.accent_network_down,
        ISLAND_PAGE_DEVICES => palette.accent_hud,
        ISLAND_PAGE_MESSAGES => palette.accent_im,
        ISLAND_PAGE_PRIVACY => palette.accent_privacy_cam,
        _ => return None,
    })
}

pub(crate) fn page_meta(
    s: &NanoIslandState,
    page_id: &str,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
) -> (String, Color) {
    if let Some(accent) = builtin_page_accent(page_id, palette) {
        return (island_v2_page_title(page_id, s.locale).to_owned(), accent);
    }
    if let Some(card) = s.mounted_cards.iter().find(|c| c.widget_id == page_id) {
        return (card.title.clone(), island_rgb_color(card.accent_rgb, 0.95));
    }
    (copy.media_tab.to_owned(), palette.accent_media)
}

fn handle_nav_zone_wheel(state: &mut NanoIslandState, ev: &rune::WheelEvent, tx: &mut Tx) -> bool {
    let delta = if ev.dx.abs() > ev.dy.abs() { ev.dx } else { ev.dy };
    if state.handle_wheel_page_flip(delta, tx.clock()) {
        tx.wake_after(std::time::Duration::ZERO);
        true
    } else {
        false
    }
}

fn page_arrow_button(
    s: &NanoIslandState,
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    palette: &IslandPalette,
    delta: isize,
) -> El {
    let btn = el()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .size(20.0, 44.0)
        .radius(8.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_wheel_handler(island_wheel(|state, ev, tx| {
            handle_nav_zone_wheel(state, &ev, tx)
        }))
        .on_press(island_press(move |state, tx| {
            if state.step_page(delta) {
                tx.wake_after(std::time::Duration::ZERO);
            }
        }))
        .child(icon(glyph, 12.0).color(palette.text_muted));
    apply_island_press(btn, s)
}

fn render_pagination_dots(
    s: &NanoIslandState,
    pages: &[String],
    active_idx: usize,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
) -> El {
    let mut dots = row()
        .key("island-pagination-dots")
        .w_full()
        .h(14.0)
        .gap(5.0)
        .center()
        .hit()
        .on_wheel_handler(island_wheel(|state, ev, tx| {
            handle_nav_zone_wheel(state, &ev, tx)
        }));

    for (idx, page_id) in pages.iter().enumerate() {
        let active = idx == active_idx;
        let (title, accent) = page_meta(s, page_id, palette, copy);
        let dot_w = if s.reduce_motion {
            if active { 14.0 } else { 5.0 }
        } else {
            s.fx.pagination_dots.width_for(idx, active)
        };
        let dot_fill = if active {
            accent
        } else {
            palette.text_muted.alpha(0.48)
        };
        let pill = el()
            .key(format!("island-page-dot-{idx}"))
            .role("tab")
            .label(title.clone())
            .help(title)
            .size(dot_w + 6.0, 14.0)
            .radius(7.0)
            .hover(palette.pill_button_bg)
            .center()
            .hit()
            .on_press(island_press(move |state, tx| {
                if state.select_page_by_index(idx) {
                    tx.wake_after(std::time::Duration::ZERO);
                }
            }))
            .child(
                el().size(dot_w, 5.0)
                    .radius(2.5)
                    .fill(dot_fill)
                    .motion(Spring::NONE),
            );
        dots = dots.child(apply_island_press(pill, s));
    }

    dots
}

fn render_title_badge(
    key: &'static str,
    title: String,
    dot_color: Color,
    palette: &IslandPalette,
    opacity: f32,
) -> El {
    row()
        .key(key)
        .gap(6.0)
        .center_y()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .opacity(opacity.clamp(0.0, 1.0))
        .motion(Spring::NONE)
        .child(el().size(6.0, 6.0).radius(3.0).fill(dot_color))
        .child(
            text(title)
                .font(TextStyle::new(11.5, 650.0))
                .color(palette.text_primary)
                .truncate()
                .motion(Spring::NONE),
        )
}

fn render_expanded_title_badge(
    s: &NanoIslandState,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
    active_page: &str,
) -> El {
    let (title, dot_color) = page_meta(s, active_page, palette, copy);
    if !s.reduce_motion
        && s.fx.page_turn.is_active()
        && let Some(prev_page) = s.fx.page_turn.from_page.as_deref()
        && prev_page != active_page
    {
        let out_a = s.fx.page_turn.outgoing_title_opacity();
        let in_a = s.fx.page_turn.incoming_title_opacity();
        if out_a > 0.01 && in_a <= 0.01 {
            let (old_title, old_dot) = page_meta(s, prev_page, palette, copy);
            return render_title_badge(
                "island-expanded-active-badge",
                old_title,
                old_dot,
                palette,
                out_a,
            );
        }
        return render_title_badge(
            "island-expanded-active-badge",
            title,
            dot_color,
            palette,
            in_a,
        );
    }
    render_title_badge(
        "island-expanded-active-badge",
        title,
        dot_color,
        palette,
        1.0,
    )
}

fn render_expanded_header_actions(
    s: &NanoIslandState,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
) -> El {
    let pin_tip = if s.keep_expanded {
        copy.unpin_module
    } else {
        copy.keep_expanded
    };
    let pin_btn = apply_island_press(
        el().key("island-action-keep-expanded")
            .role("button")
            .label(copy.keep_expanded)
            .help(pin_tip)
            .size(24.0, 24.0)
            .radius(8.0)
            .fill(if s.keep_expanded {
                palette.chip_active_bg
            } else {
                Color::TRANSPARENT
            })
            .hover(palette.pill_button_bg)
            .center()
            .hit()
            .on_press(island_press(|state, tx| {
                state.dispatch_hub_action(shell_island_core::IslandAction::ToggleKeepExpanded);
                tx.wake_after(std::time::Duration::ZERO);
            }))
            .child(icon(&MacIcon::PIN_TACK, 13.0).color(if s.keep_expanded {
                palette.accent_hud
            } else {
                palette.text_secondary
            })),
        s,
    );

    let workshop_btn = apply_island_press(
        el().key("island-action-workshop")
            .role("button")
            .label(copy.widget_workshop)
            .help(copy.widget_workshop)
            .size(24.0, 24.0)
            .radius(8.0)
            .hover(palette.pill_button_bg)
            .center()
            .hit()
            .on_press(rune::TxHandler::from_erased(|mut sa, _| {
                if let Some(state) = sa.reborrow().cast::<NanoIslandState>() {
                    if let Some(cb) = &state.callbacks.on_open_workshop {
                        cb();
                    }
                } else if let Some(g) = sa.cast::<shell_ui::popover::gallery_window::Gallery>() {
                    g.select_workshop();
                }
            }))
            .child(icon(&MacIcon::STORE_BAG, 13.5).color(palette.text_secondary)),
        s,
    );

    let settings_btn = apply_island_press(
        el().key("island-action-settings")
            .role("button")
            .label(copy.island_settings)
            .help(copy.island_settings)
            .size(24.0, 24.0)
            .radius(8.0)
            .hover(palette.pill_button_bg)
            .center()
            .hit()
            .on_press(rune::TxHandler::from_erased(|mut sa, _| {
                if let Some(state) = sa.reborrow().cast::<NanoIslandState>() {
                    if let Some(cb) = &state.callbacks.on_open_settings {
                        cb();
                    }
                } else if let Some(g) = sa.cast::<shell_ui::popover::gallery_window::Gallery>()
                    && let Some(cb) = &g.island_studio.on_action
                {
                    cb(shell_ui::popover::gallery_island::GalleryIslandAction::OpenIslandSettings);
                }
            }))
            .child(icon(&MacIcon::GEAR, 13.5).color(palette.text_secondary)),
        s,
    );

    row()
        .key("island-expanded-actions")
        .gap(4.0)
        .center_y()
        .child(pin_btn)
        .child(header_action_button(
            s,
            "island-action-detach",
            copy.detach_module,
            &MacIcon::DETACH_FLOAT,
            palette,
            |state, tx| {
                let widget_id = state.active_page_id();
                if let Some(cb) = &state.callbacks.on_request_detach_module {
                    cb(widget_id);
                } else {
                    let main_rect = state.current_capsule_rect_dip(
                        state.canvas_size_dip.0,
                        state.canvas_size_dip.1,
                    );
                    let scale = state.effective_scale();
                    let det_size = (ISLAND_DETACHED_W_DIP * scale, ISLAND_DETACHED_H_DIP * scale);
                    let target_xy = match state.config.dock_mode {
                        IslandDockMode::BottomEdge => [
                            main_rect[0] + (main_rect[2] - det_size.0) * 0.5,
                            (main_rect[1] - 96.0 - det_size.1).max(4.0),
                        ],
                        IslandDockMode::LeftVertical => [
                            main_rect[0] + main_rect[2] + 96.0,
                            main_rect[1] + (main_rect[3] - det_size.1) * 0.5,
                        ],
                        IslandDockMode::RightVertical => [
                            (main_rect[0] - 96.0 - det_size.0).max(4.0),
                            main_rect[1] + (main_rect[3] - det_size.1) * 0.5,
                        ],
                        IslandDockMode::TopMenubarFusion | IslandDockMode::TopFloating => [
                            main_rect[0] + (main_rect[2] - det_size.0) * 0.5,
                            main_rect[1] + main_rect[3] + 96.0,
                        ],
                    };
                    state.start_animated_detach(widget_id, main_rect, target_xy, det_size);
                }
                tx.wake_after(std::time::Duration::ZERO);
            },
        ))
        .child(workshop_btn)
        .child(settings_btn)
        .child(header_action_button(
            s,
            "island-action-collapse",
            copy.collapse_island,
            &MacIcon::CHEVRON_UP,
            palette,
            |state, tx| {
                state.collapse();
                tx.wake_after(std::time::Duration::ZERO);
            },
        ))
}

fn render_expanded_header(
    s: &NanoIslandState,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
    active_page: &str,
) -> El {
    row()
        .key("island-expanded-header")
        .w_full()
        .gap(6.0)
        .center_y()
        .hit()
        .on_wheel_handler(island_wheel(|state, ev, tx| {
            handle_nav_zone_wheel(state, &ev, tx)
        }))
        .child(render_expanded_title_badge(s, palette, copy, active_page))
        .child(render_expanded_header_actions(s, palette, copy))
}

fn hud_kind_label(kind: IslandHudKind, copy: &'static IslandCopy) -> &'static str {
    match kind {
        IslandHudKind::Volume => copy.hud_volume,
        IslandHudKind::Brightness => copy.hud_brightness,
        IslandHudKind::BluetoothBattery => copy.hud_bluetooth,
        IslandHudKind::DriveInserted => copy.hud_drive,
        IslandHudKind::ScreenshotSaved => copy.hud_screenshot,
        IslandHudKind::ToastAlert => copy.hud_alert,
    }
}

fn render_hud_body(
    hud: &IslandSystemHudActivity,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
    inner_w: f32,
) -> El {
    let title = if hud.title.trim().is_empty() {
        hud_kind_label(hud.kind, copy)
    } else {
        hud.title.as_str()
    };
    let mut body = col()
        .key("island-expanded-hud-body")
        .w_full()
        .grow(1.0)
        .gap(10.0)
        .center_y()
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(
                    el().size(38.0, 38.0)
                        .radius(19.0)
                        .fill(palette.accent_hud.alpha(0.20))
                        .center()
                        .child(icon(hud_kind_icon(hud.kind), 18.0).color(palette.accent_hud)),
                )
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(title)
                                .font(TextStyle::new(13.5, 650.0))
                                .color(palette.text_primary)
                                .truncate(),
                        )
                        .child(
                            text(hud.detail.clone())
                                .font(TextStyle::new(11.5, 480.0))
                                .color(palette.text_secondary)
                                .truncate(),
                        ),
                ),
        );

    if let Some(level) = hud.level_01 {
        let clamped = level.clamp(0.0, 1.0);
        let pct = format!("{}%", (clamped * 100.0).round() as u32);
        let bar_w = (inner_w - 44.0).max(80.0);
        body = body.child(
            row()
                .key("island-hud-meter")
                .w_full()
                .gap(8.0)
                .center_y()
                .child(
                    el().size(bar_w, 6.0)
                        .radius(3.0)
                        .fill(palette.progress_track)
                        .child(
                            el().size(bar_w * clamped, 6.0)
                                .radius(3.0)
                                .fill(palette.accent_hud),
                        ),
                )
                .child(
                    text(pct)
                        .font(TextStyle::new(11.0, 620.0).features("'tnum' 1"))
                        .color(palette.text_primary),
                ),
        );
    }

    body
}

fn render_plugin_body(
    s: &NanoIslandState,
    card: &IslandPluginCard,
    palette: &IslandPalette,
) -> El {
    if let Some(tree) = card.tree_expanded.as_ref().or(card.tree_compact.as_ref()) {
        if card.widget_id == "weather_air"
            && let Some(nw) = weather_nodelane::extract_nodelane_weather(tree)
        {
            return weather_nodelane::render_nodelane_weather_body(s, &nw);
        }
        let (widget_bg, surface_dark) =
            widget_background_for_island_style(s.config.style_mode, s.effective_dark());
        let widget_palette = resolve_widget_palette(
            &widget_bg,
            WidgetRenderMode::FullColor,
            surface_dark,
            s.reduce_transparency,
            false,
            false,
        );
        let instance_id = s
            .plugin_instance_ids
            .get(&card.widget_id.to_ascii_lowercase())
            .copied()
            .unwrap_or_else(|| stable_widget_instance_id(&card.widget_id));
        return el()
            .key(format!("island-plugin-tree-{}", card.widget_id))
            .w_full()
            .grow(1.0)
            .child(render_widget_tree_localized(
                instance_id,
                tree,
                &widget_palette,
                surface_dark,
                s.locale,
                s.callbacks.on_widget_action.clone(),
            ));
    }

    let accent = island_rgb_color(card.accent_rgb, 0.95);
    col()
        .key(format!("island-plugin-fallback-{}", card.widget_id))
        .w_full()
        .grow(1.0)
        .padding(10.0)
        .gap(6.0)
        .radius(14.0)
        .continuous_corners()
        .fill(palette.pill_button_bg)
        .child(
            row()
                .gap(6.0)
                .center_y()
                .child(el().size(8.0, 8.0).radius(4.0).fill(accent))
                .child(
                    text(card.title.clone())
                        .font(TextStyle::new(13.0, 640.0))
                        .color(palette.text_primary),
                ),
        )
        .child(
            text(card.summary.clone())
                .font(TextStyle::new(12.0, 480.0))
                .color(palette.text_secondary),
        )
}

pub(crate) fn stable_widget_instance_id(widget_id: &str) -> u64 {
    widget_id.bytes().fold(0x9E37_79B9_7F4A_7C15_u64, |acc, b| {
        acc.wrapping_mul(0x0100_0000_01B3).wrapping_add(u64::from(b))
    })
}

/// Renders the interactive body content for `page_id` covering all 14 dedicated v3 pages,
/// legacy v2 combined page IDs (routed by their legacy subtab), and mounted plugin cards.
pub(crate) fn render_page_body(
    s: &NanoIslandState,
    page_id: &str,
    palette: &IslandPalette,
    _inner_w: f32,
) -> El {
    match page_id {
        ISLAND_PAGE_MEDIA | "media" => render_media_lyrics_page(s, palette),
        ISLAND_PAGE_CALENDAR => render_calendar_page(s, palette),
        ISLAND_PAGE_TODOS => render_todos_page(s, palette),
        ISLAND_PAGE_HEALTH => render_health_page(s, palette),
        ISLAND_PAGE_SHELF => render_shelf_page(s, palette),
        ISLAND_PAGE_CLIPBOARD => render_clipboard_page(s, palette),
        ISLAND_PAGE_MAIL => render_mail_otp_page(s, palette),
        ISLAND_PAGE_AI_QUOTA => render_ai_quota_page(s, palette),
        ISLAND_PAGE_AI_AGENTS => render_ai_agents_page(s, palette),
        ISLAND_PAGE_PERFORMANCE => render_sys_perf_page(s, palette),
        ISLAND_PAGE_DEVICES => render_devices_page(s, palette),
        ISLAND_PAGE_NETWORK | "network" => render_network_page(s, palette),
        ISLAND_PAGE_MESSAGES => render_messages_page(s, palette),
        ISLAND_PAGE_PRIVACY => render_privacy_page(s, palette),
        ISLAND_PAGE_DAILY => match s.hub.daily.active_subtab {
            1 => render_todos_page(s, palette),
            2 => render_health_page(s, palette),
            _ => render_calendar_page(s, palette),
        },
        ISLAND_PAGE_SHELF_CLIP => match s.hub.shelf.active_tab {
            shell_island_core::ShelfSubTab::Clipboard => render_clipboard_page(s, palette),
            shell_island_core::ShelfSubTab::Shelf => render_shelf_page(s, palette),
        },
        ISLAND_PAGE_AI => match s.hub.ai.active_subtab {
            1 => render_ai_agents_page(s, palette),
            _ => render_ai_quota_page(s, palette),
        },
        other => {
            if let Some(card) = s.mounted_cards.iter().find(|c| c.widget_id == other) {
                render_plugin_body(s, card, palette)
            } else {
                render_media_lyrics_page(s, palette)
            }
        }
    }
}

/// Renders a complete, self-contained full-card NanoIsland module (header dot + title + full
/// interactive `render_page_body` wrapped in matching island surface chrome with `24 DIP` radius).
///
/// Reused directly by the Widget Library full-cards gallery and detached card previews.
pub fn render_island_full_card(s: &NanoIslandState, page_id: &str, card_w: f32) -> El {
    let copy = island_copy(s.locale);
    let dark = s.effective_dark();
    let palette = island_palette_for_style_tinted(
        dark,
        s.config.style_mode,
        s.reduce_transparency,
        s.hub.album_accent_rgb,
    );
    let w = if card_w.is_finite() {
        card_w.max(200.0)
    } else {
        ISLAND_DETACHED_W_DIP
    };

    if let Some(nw) = weather_nodelane::active_nodelane_weather(s, page_id) {
        let shell = el()
            .key(format!("island-full-card-{page_id}"))
            .size(w, ISLAND_DETACHED_H_DIP)
            .clip_rounded(ISLAND_DETACHED_RADIUS_DIP)
            .motion(Spring::NONE)
            .child(weather_nodelane::render_nodelane_weather_backdrop(
                &nw,
                s.reduce_transparency,
            ))
            .child(
                col()
                    .key(format!("island-full-card-inner-{page_id}"))
                    .w_full()
                    .h_full()
                    .px(16.0)
                    .py(14.0)
                    .motion(Spring::NONE)
                    .child(weather_nodelane::render_nodelane_weather_body(s, &nw)),
            );
        return island_surface_chrome_styled(
            shell,
            s.config.style_mode,
            true,
            s.reduce_transparency,
            s.glass_tinted,
            Some(s.blur_percent),
            s.low_cost_igpu,
            ISLAND_DETACHED_RADIUS_DIP,
            &palette,
        );
    }

    let inner_w = (w - 28.0).max(160.0);
    let (title, dot_color) = page_meta(s, page_id, &palette, copy);

    let header = row()
        .key(format!("island-full-card-header-{page_id}"))
        .w_full()
        .gap(6.0)
        .center_y()
        .child(el().size(6.0, 6.0).radius(3.0).fill(dot_color))
        .child(
            text(title)
                .font(TextStyle::new(11.5, 650.0))
                .color(palette.text_primary)
                .truncate()
                .motion(Spring::NONE),
        );

    let content = col()
        .key(format!("island-full-card-inner-{page_id}"))
        .w_full()
        .h_full()
        .px(14.0)
        .py(12.0)
        .gap(8.0)
        .child(header)
        .child(render_page_body(s, page_id, &palette, inner_w));

    let shell = el()
        .key(format!("island-full-card-{page_id}"))
        .size(w, ISLAND_DETACHED_H_DIP)
        .clip_rounded(ISLAND_DETACHED_RADIUS_DIP)
        .motion(Spring::NONE)
        .child(content);

    island_surface_chrome_styled(
        shell,
        s.config.style_mode,
        dark,
        s.reduce_transparency,
        s.glass_tinted,
        Some(s.blur_percent),
        s.low_cost_igpu,
        ISLAND_DETACHED_RADIUS_DIP,
        &palette,
    )
}

/// Builds the expanded interactive NanoIsland card inner layout (without outer shell chrome)
/// for unified crossfade composition in [`super::bridge_layer::nano_island_view`].
pub(crate) fn render_expanded_inner(s: &NanoIslandState, palette: &IslandPalette, w: f32) -> El {
    let copy = island_copy(s.locale);
    let pages = s.available_page_ids();
    let multi_page = pages.len() > 1;
    let active_idx = s.active_page_index();
    let active_page = s.active_page_id();
    let active_weather = weather_nodelane::active_nodelane_weather(s, &active_page);
    let dark_weather_pal = active_weather.as_ref().map(|_| {
        island_palette_for_style_tinted(
            true,
            s.config.style_mode,
            s.reduce_transparency,
            s.hub.album_accent_rgb,
        )
    });
    let eff_palette = dark_weather_pal.as_ref().unwrap_or(palette);
    let side_arrow_w = if multi_page { 44.0 } else { 0.0 };
    let inner_w = (w - 28.0 - side_arrow_w).max(120.0);

    let body = if !s.file_drag_hovering
        && let Some(hud) = &s.system_hud
        && s.config.show_system_hud
    {
        render_hud_body(hud, eff_palette, copy, inner_w)
    } else if !s.reduce_motion
        && s.fx.page_turn.is_active()
        && let Some(prev_page) = s.fx.page_turn.from_page.as_deref()
        && prev_page != active_page
    {
        let old_a = s.fx.page_turn.outgoing_opacity();
        let new_a = s.fx.page_turn.incoming_opacity();
        let in_dx = s.fx.page_turn.incoming_offset();
        let out_dx = s.fx.page_turn.from_offset;
        let mut stage = el()
            .key("island-page-turn-stage")
            .w_full()
            .h_full()
            .grow(1.0)
            .min_h(0.0)
            .clip_x()
            .motion(Spring::NONE);
        if old_a > 0.01 {
            stage = stage.child(
                el().key("island-page-turn-outgoing")
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .offset(out_dx, 0.0)
                    .opacity(old_a)
                    .motion(Spring::NONE)
                    .inert()
                    .child(render_page_body(s, prev_page, eff_palette, inner_w)),
            );
        }
        let mut incoming = el()
            .key("island-page-turn-incoming")
            .w_full()
            .h_full()
            .offset(in_dx, 0.0)
            .opacity(new_a)
            .motion(Spring::NONE)
            .child(render_page_body(s, &active_page, eff_palette, inner_w));
        if s.fx.page_turn.elapsed < 0.11 {
            incoming = incoming.inert();
        }
        stage.child(incoming)
    } else {
        render_page_body(s, &active_page, eff_palette, inner_w)
    };

    let body_row = if multi_page {
        row()
            .key("island-expanded-carousel-row")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(4.0)
            .center_y()
            .motion(Spring::NONE)
            .child(page_arrow_button(
                s,
                "island-page-prev",
                copy.prev_page,
                &MacIcon::CHEVRON_LEFT,
                eff_palette,
                -1,
            ))
            .child(
                el().grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .min_h(0.0)
                    .h_full()
                    .child(body),
            )
            .child(page_arrow_button(
                s,
                "island-page-next",
                copy.next_page,
                &MacIcon::CHEVRON_RIGHT,
                eff_palette,
                1,
            ))
    } else {
        body
    };

    let mut content = col()
        .key("island-expanded-content")
        .w_full()
        .h_full()
        .px(if multi_page { 10.0 } else { 14.0 })
        .py(12.0)
        .gap(if active_weather.is_some() { 4.0 } else { 8.0 })
        .motion(Spring::NONE)
        .child(render_expanded_header(s, eff_palette, copy, &active_page));

    if let Some(alert) = &s.hub.active_alert
        && !matches!(
            alert.kind,
            shell_island_core::IslandAlertKind::AiAgentDone
                | shell_island_core::IslandAlertKind::AiAgentApproval
                | shell_island_core::IslandAlertKind::HealthReminder
        )
    {
        content = content.child(render_alert_banner(s, alert, eff_palette));
    }

    content = content.child(body_row);

    if multi_page {
        content = content.child(render_pagination_dots(
            s,
            &pages,
            active_idx,
            eff_palette,
            copy,
        ));
    }

    if let Some(nw) = active_weather {
        return el()
            .key("island-expanded-weather-stage")
            .w_full()
            .h_full()
            .motion(Spring::NONE)
            .child(weather_nodelane::render_nodelane_weather_backdrop(
                &nw,
                s.reduce_transparency,
            ))
            .child(content);
    }

    content
}

/// Renders the expanded interactive NanoIsland card with mouse-wheel paging, left/right
/// borderless chevron arrows, and clickable bottom pagination dots.
pub fn render_expanded_card(
    s: &NanoIslandState,
    palette: &IslandPalette,
    rect: [f32; 4],
) -> El {
    let [x, y, w, h] = rect;
    let content = render_expanded_inner(s, palette, w);

    let base = el()
        .key("island-primary-shell")
        .absolute(x, y)
        .size(w, h)
        .motion(Spring::NONE)
        .hit()
        .on_hover_change_handler(island_hover(|state, inside, tx| {
            if inside {
                state.on_pointer_enter();
            } else if state.phase == super::state::IslandPhase::Expanded {
                state.on_ui_hover_leave();
            }
            tx.wake_after(std::time::Duration::ZERO);
        }))
        .on_wheel_handler(island_wheel(|state, ev, tx| {
            if state.handle_expanded_shell_wheel(ev.dx, ev.dy, ev.mods.shift, tx.clock()) {
                tx.wake_after(std::time::Duration::ZERO);
                true
            } else {
                false
            }
        }))
        .on_key_preview_handler(island_key(|state, ev: &KeyEvent, tx| {
            if state.handle_key_page_nav(&ev.key) {
                tx.wake_after(std::time::Duration::ZERO);
                true
            } else {
                false
            }
        }));

    let dark = s.effective_dark();
    let corner_r = s.capsule_corner_radius_dip(rect);
    let content_opacity = if s.reduce_motion {
        1.0
    } else {
        ((s.expand_progress.value() - 0.25) / 0.35).clamp(0.0, 1.0)
    };
    let clipped_content = el()
        .key("island-expanded-clip")
        .w_full()
        .h_full()
        .clip_rounded(corner_r)
        .opacity(content_opacity)
        .motion(Spring::NONE)
        .child(content);

    if s.is_effective_edge_notch() {
        let active_page = s.active_page_id();
        let notch_fill_override = weather_nodelane::active_nodelane_weather(s, &active_page)
            .map(|nw| {
                weather_nodelane::weather_notch_edge_color(
                    &nw,
                    s.config.dock_mode,
                    s.reduce_transparency,
                )
            });
        return base
            .child(island_notch_background_styled_tinted(
                (w, h),
                corner_r,
                s.config.dock_mode.notch_edge_code(),
                s.config.style_mode,
                dark,
                s.reduce_transparency,
                s.glass_tinted,
                s.blur_percent,
                palette,
                notch_fill_override,
            ))
            .child(clipped_content);
    }

    island_surface_chrome_styled(
        base.child(clipped_content),
        s.config.style_mode,
        dark,
        s.reduce_transparency,
        s.glass_tinted,
        Some(s.blur_percent),
        s.low_cost_igpu,
        corner_r,
        palette,
    )
}
