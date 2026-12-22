//! Expanded interactive NanoIsland card view: module switcher header, rich Media + `.lrc`
//! Lyrics player, Network throughput card, transient System HUD view, and embedded
//! `shell-widget-ir` plugin tree rendering.

use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, Spring, TextStyle, Tx, col, el, icon, row, spacer, text};
use shell_widget_ir::{WidgetBackground, WidgetRenderMode};

use crate::colors::{IslandPalette, island_rgb_color};
use crate::motion::SPRING_ISLAND_EXPAND;
use crate::widget_renderer::{render_widget_tree_localized, resolve_widget_palette};

use super::capsule::{hud_kind_icon, island_surface_chrome};
use super::copy::{IslandCopy, island_copy};
use super::expanded_media::render_media_body;
use super::state::{
    IslandHudKind, IslandNetworkActivity, IslandPluginCard, IslandSystemHudActivity,
    NanoIslandState, format_network_rate,
};

const TAB_MEDIA: &str = "__media__";
const TAB_NETWORK: &str = "__network__";

fn header_action_button(
    key: &'static str,
    label: &'static str,
    glyph: &'static Icon,
    palette: &IslandPalette,
    on_press: fn(&mut NanoIslandState, &mut Tx),
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .size(24.0, 24.0)
        .radius(12.0)
        .fill(palette.pill_button_bg)
        .hover(palette.pill_button_hover)
        .center()
        .hit()
        .on_press(on_press)
        .child(icon(glyph, 12.5).color(palette.text_primary))
}

fn tab_pill(
    key: String,
    label: String,
    active: bool,
    dot_color: Option<Color>,
    palette: &IslandPalette,
    target_tab: Option<String>,
) -> El {
    let mut pill = row()
        .key(key)
        .role("tab")
        .label(label.clone())
        .h(24.0)
        .px(8.0)
        .gap(5.0)
        .radius(12.0)
        .fill(if active {
            palette.pill_button_hover
        } else {
            palette.pill_button_bg
        })
        .hover(palette.pill_button_hover)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState| {
            state.active_tab_widget_id = target_tab.clone();
        });

    if let Some(dot) = dot_color {
        pill = pill.child(el().size(6.0, 6.0).radius(3.0).fill(dot));
    }
    pill.child(
        text(label)
            .font(TextStyle::new(11.0, if active { 640.0 } else { 520.0 }))
            .color(if active {
                palette.text_primary
            } else {
                palette.text_secondary
            })
            .truncate()
            .motion(Spring::NONE),
    )
}

fn render_expanded_header(
    s: &NanoIslandState,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
    active_tab: &str,
) -> El {
    let mut tabs = row()
        .key("island-expanded-tabs")
        .gap(4.0)
        .center_y()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(tab_pill(
            "island-tab-media".to_owned(),
            copy.media_tab.to_owned(),
            active_tab == TAB_MEDIA,
            Some(palette.accent_media),
            palette,
            Some(TAB_MEDIA.to_owned()),
        ));

    if s.config.show_network_speed {
        tabs = tabs.child(tab_pill(
            "island-tab-network".to_owned(),
            copy.network_tab.to_owned(),
            active_tab == TAB_NETWORK,
            Some(palette.accent_network_down),
            palette,
            Some(TAB_NETWORK.to_owned()),
        ));
    }

    for card in s.mounted_cards.iter().take(2) {
        let id = card.widget_id.clone();
        tabs = tabs.child(tab_pill(
            format!("island-tab-plugin-{}", card.widget_id),
            card.title.clone(),
            active_tab == id,
            Some(island_rgb_color(card.accent_rgb, 0.95)),
            palette,
            Some(id),
        ));
    }

    let actions = row()
        .key("island-expanded-actions")
        .gap(4.0)
        .center_y()
        .child(header_action_button(
            "island-action-detach",
            copy.detach_module,
            &MacIcon::DETACH_FLOAT,
            palette,
            |state, tx| {
                let widget_id = state
                    .active_tab_widget_id
                    .clone()
                    .or_else(|| state.mounted_cards.first().map(|c| c.widget_id.clone()))
                    .unwrap_or_else(|| "media".to_owned());
                let rect = state.current_capsule_rect_dip(
                    state.canvas_size_dip.0,
                    state.canvas_size_dip.1,
                );
                state.begin_detach_drag(widget_id, rect);
                tx.wake_after(std::time::Duration::ZERO);
            },
        ))
        .child(header_action_button(
            "island-action-workshop",
            copy.widget_workshop,
            &MacIcon::STORE_BAG,
            palette,
            |state, _| {
                if let Some(cb) = &state.callbacks.on_open_workshop {
                    cb();
                }
            },
        ))
        .child(header_action_button(
            "island-action-settings",
            copy.island_settings,
            &MacIcon::GEAR,
            palette,
            |state, _| {
                if let Some(cb) = &state.callbacks.on_open_settings {
                    cb();
                }
            },
        ))
        .child(header_action_button(
            "island-action-collapse",
            copy.collapse_island,
            &MacIcon::CHEVRON_UP,
            palette,
            |state, tx| {
                state.collapse();
                tx.wake_after(std::time::Duration::ZERO);
            },
        ));

    row()
        .key("island-expanded-header")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(tabs)
        .child(actions)
}

fn render_network_body(
    net: Option<IslandNetworkActivity>,
    palette: &IslandPalette,
    copy: &'static IslandCopy,
) -> El {
    let data = net.unwrap_or_default();
    let down_card = col()
        .key("island-net-down-card")
        .grow(1.0)
        .padding(10.0)
        .gap(4.0)
        .radius(14.0)
        .continuous_corners()
        .fill(palette.pill_button_bg)
        .child(
            text(copy.network_download)
                .font(TextStyle::new(11.0, 520.0))
                .color(palette.text_muted),
        )
        .child(
            text(format_network_rate(data.down_kbps))
                .font(TextStyle::new(16.0, 680.0).features("'tnum' 1"))
                .color(palette.accent_network_down),
        );

    let up_card = col()
        .key("island-net-up-card")
        .grow(1.0)
        .padding(10.0)
        .gap(4.0)
        .radius(14.0)
        .continuous_corners()
        .fill(palette.pill_button_bg)
        .child(
            text(copy.network_upload)
                .font(TextStyle::new(11.0, 520.0))
                .color(palette.text_muted),
        )
        .child(
            text(format_network_rate(data.up_kbps))
                .font(TextStyle::new(16.0, 680.0).features("'tnum' 1"))
                .color(palette.accent_network_up),
        );

    col()
        .key("island-expanded-network-body")
        .w_full()
        .grow(1.0)
        .gap(10.0)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .center_y()
                .child(icon(&MacIcon::SPEED_ARROW_UP_DOWN, 14.0).color(palette.accent_network_down))
                .child(
                    text(copy.network_tab)
                        .font(TextStyle::new(12.5, 620.0))
                        .color(palette.text_primary),
                )
                .child(spacer()),
        )
        .child(row().w_full().gap(10.0).child(down_card).child(up_card))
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
        let dark_effective = s.dark_mode || s.config.style_mode.is_obsidian();
        let widget_palette = resolve_widget_palette(
            &WidgetBackground::SystemGlass,
            WidgetRenderMode::FullColor,
            dark_effective,
            s.reduce_transparency,
            false,
            false,
        );
        return el()
            .key(format!("island-plugin-tree-{}", card.widget_id))
            .w_full()
            .grow(1.0)
            .child(render_widget_tree_localized(
                stable_widget_instance_id(&card.widget_id),
                tree,
                &widget_palette,
                dark_effective,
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

/// Renders the expanded interactive NanoIsland card.
pub fn render_expanded_card(
    s: &NanoIslandState,
    palette: &IslandPalette,
    rect: [f32; 4],
) -> El {
    let copy = island_copy(s.locale);
    let [x, y, w, h] = rect;
    let inner_w = (w - 28.0).max(120.0);
    let active_tab = s.active_tab_widget_id.as_deref().unwrap_or(TAB_MEDIA);

    let body = if let Some(hud) = &s.system_hud
        && s.config.show_system_hud
        && s.active_tab_widget_id.is_none()
    {
        render_hud_body(hud, palette, copy, inner_w)
    } else if active_tab == TAB_NETWORK {
        render_network_body(s.network, palette, copy)
    } else if let Some(card) = s.mounted_cards.iter().find(|c| c.widget_id == active_tab) {
        render_plugin_body(s, card, palette)
    } else {
        render_media_body(s, s.media.as_ref(), palette, copy, inner_w)
    };

    let content = col()
        .key("island-expanded-content")
        .w_full()
        .h_full()
        .padding(14.0)
        .gap(10.0)
        .child(render_expanded_header(s, palette, copy, active_tab))
        .child(body);

    let base = el()
        .key("island-expanded-card")
        .absolute(x, y)
        .size(w, h)
        .motion(if s.reduce_motion {
            Spring::NONE
        } else {
            SPRING_ISLAND_EXPAND
        })
        .hit()
        .on_hover_change(|state: &mut NanoIslandState, inside: bool, tx: &mut Tx| {
            if inside {
                state.on_pointer_enter();
            } else {
                state.on_pointer_leave();
            }
            tx.wake_after(std::time::Duration::ZERO);
        })
        .child(content);

    island_surface_chrome(
        base,
        s.config.style_mode,
        s.dark_mode,
        s.reduce_transparency,
        24.0,
        palette,
    )
}
