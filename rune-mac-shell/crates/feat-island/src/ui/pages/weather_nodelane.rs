//! 1:1 NodeLane Island Weather UI renderer for NanoIsland (`weather_air` plugin card).
//!
//! Parses live telemetry and interactive [`CallbackToken`] handles out of the sandboxed
//! `weather_air.rn` [`WidgetTree`] and renders the full atmospheric sky card:
//! - Multicolor vector weather hero + city/temp/feels-like + Low/High horizontal range slider
//! - 5-row × 7-column hourly matrix (`当地时间 / 天气 / 气温 / 降水概率 / 雨量 mm`) & 6-day matrix
//! - Clickable forecast matrix toggling into the NodeLane daylight arc + 4-metric observations view
//! - Translucent dark pill footer (`↻ HH:MM 更新`, `未来6天 / 逐时预报`, `点按预报看详情`).

use std::collections::HashMap;

use rune::{El, Spring, TextStyle, TxHandler, col, el, icon, row, text};
use shell_ui::colors::{WeatherIslandPalette, WeatherSkyScene, weather_island_palette};
use shell_ui::widget_renderer::icon_for_sf_symbol;
use shell_widget_ir::{CallbackToken, KeyedWidgetNode, SfSymbol, WidgetNode, WidgetTree};

use super::weather_nodelane_art::{
    render_daylight_arc, render_horizontal_temp_range_bar, render_weather_icon,
    render_weather_sky_backdrop,
};
use crate::ui::state::NanoIslandState;

#[derive(Clone, Debug)]
pub(crate) struct WeatherSlotCol {
    pub label: String,
    pub scene: WeatherSkyScene,
    pub is_day: bool,
    pub row2: String,
    pub row3: String,
    pub row4: String,
}

#[derive(Clone, Debug)]
pub(crate) enum WeatherBodyMode {
    Hourly {
        row_labels: [String; 5],
        cols: Vec<WeatherSlotCol>,
    },
    Daily {
        row_labels: [String; 5],
        cols: Vec<WeatherSlotCol>,
    },
    Details {
        solar_progress: Option<f32>,
        solar_items: Box<[(String, String); 4]>,
        obs_items: Box<[(String, String); 4]>,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct NodeLaneWeatherData {
    pub scene: WeatherSkyScene,
    pub is_day: bool,
    pub city: String,
    pub temp: String,
    pub cond: String,
    pub feels: String,
    pub low_label: String,
    pub high_label: String,
    pub low_val: String,
    pub high_val: String,
    pub range_pos_01: f32,
    pub mode: WeatherBodyMode,
    pub refresh_label: String,
    pub refresh_token: Option<CallbackToken>,
    pub mode_label: String,
    pub mode_token: Option<CallbackToken>,
    pub detail_label: String,
    pub detail_token: Option<CallbackToken>,
}

struct ExtractedTree {
    texts: HashMap<String, String>,
    buttons: HashMap<String, (String, CallbackToken)>,
    icon_keys: Vec<String>,
    temp_bars: HashMap<String, (f32, f32, Option<f32>)>,
}

fn collect_tree(node: &KeyedWidgetNode, out: &mut ExtractedTree) {
    match &node.node {
        WidgetNode::Text { value, .. } => {
            out.texts.insert(node.key.clone(), value.clone());
        }
        WidgetNode::Button { label, token, .. } => {
            out.buttons
                .insert(node.key.clone(), (label.clone(), token.clone()));
        }
        WidgetNode::Icon { .. } => {
            out.icon_keys.push(node.key.clone());
        }
        WidgetNode::TempRangeBar {
            low_01,
            high_01,
            current_01,
        } => {
            out.temp_bars
                .insert(node.key.clone(), (*low_01, *high_01, *current_01));
        }
        WidgetNode::Column { children, .. }
        | WidgetNode::Row { children, .. }
        | WidgetNode::ZStack { children } => {
            for c in children {
                collect_tree(c, out);
            }
        }
        WidgetNode::CardSection { child, .. } => collect_tree(child, out),
        _ => {}
    }
}

fn parse_scene_day_from_key(keys: &[String], prefix: &str) -> Option<(WeatherSkyScene, bool)> {
    let matched = keys.iter().find(|k| k.starts_with(prefix))?;
    let rest = matched.strip_prefix(prefix)?;
    let (scene_raw, day_raw) = rest.rsplit_once('_')?;
    Some((WeatherSkyScene::parse(scene_raw), day_raw == "1"))
}

/// Extracts a strongly-typed [`NodeLaneWeatherData`] snapshot from a `weather_air.rn`
/// [`WidgetTree`] (`IslandExpanded`). Returns `None` for loading skeletons or non-weather trees.
pub(crate) fn extract_nodelane_weather(tree: &WidgetTree) -> Option<NodeLaneWeatherData> {
    if tree.skeleton_loading || tree.root.key != "nw_root" {
        return None;
    }
    let mut ex = ExtractedTree {
        texts: HashMap::new(),
        buttons: HashMap::new(),
        icon_keys: Vec::new(),
        temp_bars: HashMap::new(),
    };
    collect_tree(&tree.root, &mut ex);

    let (scene, is_day) =
        parse_scene_day_from_key(&ex.icon_keys, "nw_hero_").unwrap_or((WeatherSkyScene::Rain, true));
    let get = |k: &str| ex.texts.get(k).cloned().unwrap_or_default();

    let range_pos_01 = ex
        .temp_bars
        .get("nw_range_bar")
        .and_then(|(_, _, cur)| *cur)
        .unwrap_or(0.5)
        .clamp(0.0, 1.0);

    let mode = if ex.texts.contains_key("nw_d_sr_v") {
        let solar_progress = ex.temp_bars.get("nw_solar_bar").and_then(|&(sr, ss, now)| {
            let cur = now?;
            if ss > sr {
                Some((cur - sr) / (ss - sr))
            } else {
                None
            }
        });
        WeatherBodyMode::Details {
            solar_progress,
            solar_items: Box::new([
                (get("nw_d_sr_k"), get("nw_d_sr_v")),
                (get("nw_d_dl_k"), get("nw_d_dl_v")),
                (get("nw_d_uv_k"), get("nw_d_uv_v")),
                (get("nw_d_ss_k"), get("nw_d_ss_v")),
            ]),
            obs_items: Box::new([
                (get("nw_d_wd_k"), get("nw_d_wd_v")),
                (get("nw_d_hm_k"), get("nw_d_hm_v")),
                (get("nw_d_vs_k"), get("nw_d_vs_v")),
                (get("nw_d_gs_k"), get("nw_d_gs_v")),
            ]),
        }
    } else if ex.texts.contains_key("nw_d_r0") {
        let mut cols = Vec::with_capacity(6);
        for i in 0..6 {
            let lbl = get(&format!("nw_dt{i}"));
            if lbl.is_empty() {
                break;
            }
            let (sc, day) = parse_scene_day_from_key(&ex.icon_keys, &format!("ndi_{i}_"))
                .unwrap_or((WeatherSkyScene::Cloud, true));
            cols.push(WeatherSlotCol {
                label: lbl,
                scene: sc,
                is_day: day,
                row2: get(&format!("nw_dh{i}")),
                row3: get(&format!("nw_dl{i}")),
                row4: get(&format!("nw_dp{i}")),
            });
        }
        WeatherBodyMode::Daily {
            row_labels: [
                get("nw_d_r0"),
                get("nw_d_r1"),
                get("nw_d_r2"),
                get("nw_d_r3"),
                get("nw_d_r4"),
            ],
            cols,
        }
    } else {
        let mut cols = Vec::with_capacity(6);
        for i in 0..6 {
            let lbl = get(&format!("nw_ht{i}"));
            if lbl.is_empty() {
                break;
            }
            let (sc, day) = parse_scene_day_from_key(&ex.icon_keys, &format!("nhi_{i}_"))
                .unwrap_or((WeatherSkyScene::Rain, true));
            cols.push(WeatherSlotCol {
                label: lbl,
                scene: sc,
                is_day: day,
                row2: get(&format!("nw_hv{i}")),
                row3: get(&format!("nw_hp{i}")),
                row4: get(&format!("nw_hm{i}")),
            });
        }
        WeatherBodyMode::Hourly {
            row_labels: [
                get("nw_h_r0"),
                get("nw_h_r1"),
                get("nw_h_r2"),
                get("nw_h_r3"),
                get("nw_h_r4"),
            ],
            cols,
        }
    };

    let (refresh_label, refresh_token) = ex
        .buttons
        .get("nw_ref")
        .map(|(l, t)| (l.clone(), Some(t.clone())))
        .unwrap_or_default();
    let (mode_label, mode_token) = ex
        .buttons
        .get("nw_mode")
        .map(|(l, t)| (l.clone(), Some(t.clone())))
        .unwrap_or_default();
    let (detail_label, detail_token) = ex
        .buttons
        .get("nw_det_btn")
        .map(|(l, t)| (l.clone(), Some(t.clone())))
        .unwrap_or_default();

    Some(NodeLaneWeatherData {
        scene,
        is_day,
        city: get("nw_city"),
        temp: get("nw_temp"),
        cond: get("nw_cond"),
        feels: get("nw_feels"),
        low_label: get("nw_lo_k"),
        high_label: get("nw_hi_k"),
        low_val: get("nw_lo_v"),
        high_val: get("nw_hi_v"),
        range_pos_01,
        mode,
        refresh_label,
        refresh_token,
        mode_label,
        mode_token,
        detail_label,
        detail_token,
    })
}

/// Returns the active [`NodeLaneWeatherData`] when `page_id == "weather_air"` and its mounted
/// expanded widget tree is ready.
pub(crate) fn active_nodelane_weather(
    s: &NanoIslandState,
    page_id: &str,
) -> Option<NodeLaneWeatherData> {
    if page_id != "weather_air" {
        return None;
    }
    let card = s.mounted_cards.iter().find(|c| c.widget_id == "weather_air")?;
    let tree = card.tree_expanded.as_ref()?;
    extract_nodelane_weather(tree)
}

/// Renders the full-bleed atmospheric sky backdrop layer for an active NodeLane weather card.
pub(crate) fn render_nodelane_weather_backdrop(
    data: &NodeLaneWeatherData,
    reduce_transparency: bool,
) -> El {
    let pal = weather_island_palette(data.scene, data.is_day, reduce_transparency);
    render_weather_sky_backdrop(data.scene, data.is_day, reduce_transparency, &pal)
}

/// Returns the atmospheric sky edge color matching the anchored EdgeNotch cat-ear edge so the
/// concave ears blend seamlessly into the NodeLane weather backdrop with zero seam.
pub(crate) fn weather_notch_edge_color(
    data: &NodeLaneWeatherData,
    dock_mode: crate::ui::state::IslandDockMode,
    reduce_transparency: bool,
) -> rune::Color {
    let pal = weather_island_palette(data.scene, data.is_day, reduce_transparency);
    match dock_mode {
        crate::ui::state::IslandDockMode::BottomEdge => pal.sky_bottom,
        crate::ui::state::IslandDockMode::LeftVertical
        | crate::ui::state::IslandDockMode::RightVertical => rune::Color {
            r: (pal.sky_top.r + pal.sky_bottom.r) * 0.5,
            g: (pal.sky_top.g + pal.sky_bottom.g) * 0.5,
            b: (pal.sky_top.b + pal.sky_bottom.b) * 0.5,
            a: (pal.sky_top.a + pal.sky_bottom.a) * 0.5,
        },
        crate::ui::state::IslandDockMode::TopMenubarFusion
        | crate::ui::state::IslandDockMode::TopFloating => pal.sky_top,
    }
}

fn dispatch_action(s: &NanoIslandState, token: Option<CallbackToken>) -> TxHandler {
    let cb = s.callbacks.on_widget_action.clone();
    TxHandler::any(move |_| {
        if let (Some(handler), Some(tok)) = (&cb, &token) {
            handler(tok.clone());
        }
    })
}

fn render_header(data: &NodeLaneWeatherData, pal: &WeatherIslandPalette) -> El {
    let left = row()
        .key("nw-header-left")
        .gap(10.0)
        .center_y()
        .child(render_weather_icon(
            "nw-hero-icon".to_owned(),
            data.scene,
            data.is_day,
            42.0,
            pal,
        ))
        .child(
            col()
                .gap(1.5)
                .items_start()
                .child(
                    row()
                        .gap(7.0)
                        .center_y()
                        .child(
                            text(data.city.clone())
                                .key("nw-city-text")
                                .font(TextStyle::new(15.0, 620.0))
                                .color(pal.text_primary)
                                .motion(Spring::NONE),
                        )
                        .child(
                            text(data.temp.clone())
                                .key("nw-temp-text")
                                .font(TextStyle::new(22.5, 680.0).features("'tnum' 1"))
                                .color(pal.text_primary)
                                .motion(Spring::NONE),
                        ),
                )
                .child(
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(
                            text(data.cond.clone())
                                .key("nw-cond-text")
                                .font(TextStyle::new(11.5, 500.0))
                                .color(pal.text_secondary)
                                .motion(Spring::NONE),
                        )
                        .child(
                            text(data.feels.clone())
                                .key("nw-feels-text")
                                .font(TextStyle::new(11.5, 500.0).features("'tnum' 1"))
                                .color(pal.ice)
                                .motion(Spring::NONE),
                        ),
                ),
        );

    let range_w = 88.0;
    let right = col()
        .key("nw-header-range")
        .w(range_w)
        .gap(2.0)
        .items_stretch()
        .shrink_by(0.0)
        .child(
            row()
                .w_full()
                .child(
                    text(data.low_label.clone())
                        .font(TextStyle::new(10.0, 560.0))
                        .color(pal.sky_blue)
                        .motion(Spring::NONE),
                )
                .child(el().grow(1.0))
                .child(
                    text(data.high_label.clone())
                        .font(TextStyle::new(10.0, 560.0))
                        .color(pal.gold)
                        .motion(Spring::NONE),
                ),
        )
        .child(
            row()
                .w_full()
                .child(
                    text(data.low_val.clone())
                        .font(TextStyle::new(13.0, 660.0).features("'tnum' 1"))
                        .color(pal.text_primary)
                        .motion(Spring::NONE),
                )
                .child(el().grow(1.0))
                .child(
                    text(data.high_val.clone())
                        .font(TextStyle::new(13.0, 660.0).features("'tnum' 1"))
                        .color(pal.text_primary)
                        .motion(Spring::NONE),
                ),
        )
        .child(render_horizontal_temp_range_bar(
            "nw-temp-range-bar",
            data.range_pos_01,
            range_w,
            pal,
        ));

    row()
        .key("nw-header")
        .w_full()
        .center_y()
        .px(4.0)
        .child(left)
        .child(el().grow(1.0))
        .child(right)
}

fn render_forecast_matrix(
    key: &'static str,
    row_labels: &[String; 5],
    cols: &[WeatherSlotCol],
    daily: bool,
    pal: &WeatherIslandPalette,
) -> El {
    let lbl_w = 54.0;
    let mut r0 = row().w_full().h(15.0).center_y();
    let mut r1 = row().w_full().h(22.0).center_y();
    let mut r2 = row().w_full().h(17.0).center_y();
    let mut r3 = row().w_full().h(17.0).center_y();
    let mut r4 = row().w_full().h(15.0).center_y();

    let lbl_cell = |txt: &str, color: rune::Color| {
        el().w(lbl_w)
            .center()
            .shrink_by(0.0)
            .child(
                text(txt.to_owned())
                    .font(TextStyle::new(10.5, 520.0))
                    .color(color)
                    .motion(Spring::NONE),
            )
    };

    r0 = r0.child(lbl_cell(&row_labels[0], pal.text_muted));
    r1 = r1.child(lbl_cell(&row_labels[1], pal.text_muted));
    r2 = r2.child(lbl_cell(
        &row_labels[2],
        if daily { pal.gold } else { pal.text_muted },
    ));
    r3 = r3.child(lbl_cell(&row_labels[3], pal.sky_blue));
    r4 = r4.child(lbl_cell(&row_labels[4], pal.text_muted));

    let row2_col = if daily { pal.gold } else { pal.text_primary };
    let row3_col = pal.sky_blue;
    let row4_col = pal.text_secondary;

    for (idx, c) in cols.iter().enumerate() {
        r0 = r0.child(
            el().grow(1.0).min_w(0.0).center().child(
                text(c.label.clone())
                    .font(TextStyle::new(10.5, 500.0).features("'tnum' 1"))
                    .color(pal.text_secondary)
                    .motion(Spring::NONE),
            ),
        );
        r1 = r1.child(el().grow(1.0).min_w(0.0).center().child(render_weather_icon(
            format!("{key}-ico-{idx}"),
            c.scene,
            c.is_day,
            20.0,
            pal,
        )));
        r2 = r2.child(
            el().grow(1.0).min_w(0.0).center().child(
                text(c.row2.clone())
                    .font(TextStyle::new(12.0, 660.0).features("'tnum' 1"))
                    .color(row2_col)
                    .motion(Spring::NONE),
            ),
        );
        r3 = r3.child(
            el().grow(1.0).min_w(0.0).center().child(
                text(c.row3.clone())
                    .font(TextStyle::new(11.5, 620.0).features("'tnum' 1"))
                    .color(row3_col)
                    .motion(Spring::NONE),
            ),
        );
        r4 = r4.child(
            el().grow(1.0).min_w(0.0).center().child(
                text(c.row4.clone())
                    .font(TextStyle::new(10.5, 500.0).features("'tnum' 1"))
                    .color(row4_col)
                    .motion(Spring::NONE),
            ),
        );
    }

    col()
        .key(key)
        .w_full()
        .gap(3.0)
        .py(2.0)
        .child(r0)
        .child(r1)
        .child(r2)
        .child(r3)
        .child(r4)
}

fn render_details_body(
    solar_progress: Option<f32>,
    solar_items: &[(String, String); 4],
    obs_items: &[(String, String); 4],
    pal: &WeatherIslandPalette,
) -> El {
    let mut sun_row = row().key("nw-det-sun-row").w_full().center_y();
    for (idx, (k, v)) in solar_items.iter().enumerate() {
        sun_row = sun_row.child(
            col()
                .key(format!("nw-det-sun-{idx}"))
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .items_center()
                .child(
                    text(k.clone())
                        .font(TextStyle::new(10.0, 500.0))
                        .color(pal.text_muted)
                        .motion(Spring::NONE),
                )
                .child(
                    text(v.clone())
                        .font(TextStyle::new(11.5, 640.0).features("'tnum' 1"))
                        .color(pal.text_primary)
                        .motion(Spring::NONE),
                ),
        );
    }

    let mut obs_row = row()
        .key("nw-det-obs-bar")
        .w_full()
        .h(38.0)
        .radius(12.0)
        .continuous_corners()
        .fill(pal.obs_bg)
        .border(0.75, pal.obs_divider)
        .center_y();
    for (idx, (k, v)) in obs_items.iter().enumerate() {
        if idx > 0 {
            obs_row = obs_row.child(el().w(1.0).h(20.0).fill(pal.obs_divider));
        }
        obs_row = obs_row.child(
            col()
                .key(format!("nw-det-obs-{idx}"))
                .grow(1.0)
                .min_w(0.0)
                .gap(1.0)
                .items_center()
                .child(
                    text(k.clone())
                        .font(TextStyle::new(10.0, 500.0))
                        .color(pal.ice)
                        .truncate()
                        .motion(Spring::NONE),
                )
                .child(
                    text(v.clone())
                        .font(TextStyle::new(11.5, 640.0).features("'tnum' 1"))
                        .color(pal.text_primary)
                        .truncate()
                        .motion(Spring::NONE),
                ),
        );
    }

    col()
        .key("nw-details-body")
        .w_full()
        .gap(4.0)
        .child(render_daylight_arc("nw-daylight-arc", solar_progress, pal))
        .child(sun_row)
        .child(obs_row)
}

fn footer_action_button(
    s: &NanoIslandState,
    key: &'static str,
    label: String,
    sym: Option<SfSymbol>,
    token: Option<CallbackToken>,
    pal: &WeatherIslandPalette,
) -> El {
    let mut btn = row()
        .key(key)
        .role("button")
        .label(label.clone())
        .h(24.0)
        .px(6.0)
        .gap(5.0)
        .radius(8.0)
        .hover(pal.pill_bg)
        .center_y()
        .hit()
        .on_press(dispatch_action(s, token))
        .motion(Spring::NONE);
    if let Some(sf) = sym {
        btn = btn.child(icon(icon_for_sf_symbol(sf), 11.5).color(pal.ice));
    }
    btn.child(
        text(label)
            .font(TextStyle::new(11.0, 560.0).features("'tnum' 1"))
            .color(pal.text_secondary)
            .motion(Spring::NONE),
    )
}

/// Renders the 1:1 NodeLane Weather Island interactive body (Header + Clickable Forecast/Details
/// + Borderless Footer). The full-bleed atmospheric sky backdrop is rendered underneath by the card shell.
pub(crate) fn render_nodelane_weather_body(
    s: &NanoIslandState,
    data: &NodeLaneWeatherData,
) -> El {
    let pal = weather_island_palette(data.scene, data.is_day, s.reduce_transparency);

    let body_content = match &data.mode {
        WeatherBodyMode::Hourly { row_labels, cols } => {
            render_forecast_matrix("nw-hourly-matrix", row_labels, cols, false, &pal)
        }
        WeatherBodyMode::Daily { row_labels, cols } => {
            render_forecast_matrix("nw-daily-matrix", row_labels, cols, true, &pal)
        }
        WeatherBodyMode::Details {
            solar_progress,
            solar_items,
            obs_items,
        } => render_details_body(*solar_progress, solar_items, obs_items, &pal),
    };

    let clickable_body = col()
        .key("nw-body-hit")
        .role("button")
        .label(data.detail_label.clone())
        .w_full()
        .shrink_by(0.0)
        .radius(10.0)
        .hover(pal.pill_bg)
        .hit()
        .on_press(dispatch_action(s, data.detail_token.clone()))
        .motion(Spring::NONE)
        .child(body_content);

    let detail_hint = row()
        .key("nw-detail-hint")
        .role("button")
        .label(data.detail_label.clone())
        .h(24.0)
        .px(6.0)
        .radius(8.0)
        .hover(pal.pill_bg)
        .center_y()
        .hit()
        .on_press(dispatch_action(s, data.detail_token.clone()))
        .motion(Spring::NONE)
        .child(
            text(data.detail_label.clone())
                .font(TextStyle::new(11.0, 520.0))
                .color(pal.text_muted)
                .motion(Spring::NONE),
        );

    let footer = row()
        .key("nw-footer")
        .w_full()
        .h(24.0)
        .gap(10.0)
        .center_y()
        .px(2.0)
        .child(footer_action_button(
            s,
            "nw-refresh-pill",
            data.refresh_label.clone(),
            Some(SfSymbol::Refresh),
            data.refresh_token.clone(),
            &pal,
        ))
        .child(footer_action_button(
            s,
            "nw-mode-pill",
            data.mode_label.clone(),
            None,
            data.mode_token.clone(),
            &pal,
        ))
        .child(el().grow(1.0))
        .child(detail_hint);

    col()
        .key("nw-nodelane-panel")
        .w_full()
        .h_full()
        .grow(1.0)
        .motion(Spring::NONE)
        .child(el().grow(0.90).min_h(4.0))
        .child(render_header(data, &pal))
        .child(el().grow(1.00).min_h(8.0))
        .child(clickable_body)
        .child(el().grow(0.70).min_h(6.0))
        .child(footer)
}

#[cfg(test)]
#[path = "weather_nodelane_tests.rs"]
mod weather_bridge_and_notch_tests;
