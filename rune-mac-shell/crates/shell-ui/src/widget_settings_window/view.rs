//! Main view, NanoDock-matched `MacWindowChrome` + sidebar navigation, and reusable `macos-kit`
//! grouped-form helpers for the unified standalone Widget Settings window.

use macos_kit::MacTheme;
use macos_kit::chrome::{
    MacSidebarItem, MacSidebarSection, MacToolbar, MacWindowChrome, WindowChromeConfig,
};
use macos_kit::containers::{MacFormRow, MacGroupedForm};
use macos_kit::controls::{MacPopUpButton, MacSwitch};
use macos_kit::icons::MacIcon;
use rune::{Color, Cx, El, Key, KeyEvent, Live, ScrollFade, ScrollSpec, Spring, TextStyle, Tx, col, el, icon, row, text, text_input};
use shell_widget_ir::{SfSymbol, WidgetRenderMode, WidgetSize};

use crate::i18n::UiLocale;
use crate::widget_renderer::icon_for_sf_symbol;

use super::panels_core::render_core_widget_groups;
use super::panels_extra::render_extra_widget_groups;
use super::state::{
    WidgetPlacementKind, WidgetSettingsEntry, WidgetSettingsWindowAction,
    WidgetSettingsWindowState, loc3,
};

/// Declarative root view matching NanoDock's main Settings window architecture.
pub fn view(s: &WidgetSettingsWindowState, cx: &mut Cx<WidgetSettingsWindowState>) -> El {
    cx.zoom(crate::tokens::shell_scale() as f32);
    let loc = s.locale;
    let theme = MacTheme {
        dark: s.dark,
        dpi_scale: cx.env().scale,
        reduce_transparency: s.reduce_transparency,
        ..Default::default()
    };
    let mut layer = Vec::new();
    let title = s
        .active_entry()
        .map(|e| e.display_name.clone())
        .unwrap_or_else(|| loc3(loc, "小组件设置", "小元件設定", "Widget Settings").to_string());

    let main_content = build_content_pane(s, &theme, &mut layer);
    let chrome = MacWindowChrome::new(WindowChromeConfig::UnifiedToolbar)
        .key("widget-settings-window")
        .title(title)
        .shadow_headroom(Some(0.))
        .hide_traffic_lights(true)
        .toolbar(MacToolbar::new().trailing_inset(crate::win_controls::WIN_CTRL_GROUP_W_DIP))
        .sidebar(build_sidebar(s, &theme).h_full().min_h(0.))
        .content(main_content)
        .build(&theme);

    let win_controls = crate::win_controls::pin_top_right_controls(
        "widget-settings-win-controls-top-right",
        crate::win_controls::build_caption_controls(
            "widget-settings",
            crate::win_controls::WinControlsStyle {
                locale: loc,
                dark: s.dark,
                reduce_transparency: s.reduce_transparency,
                window_active: true,
            },
            |_: &mut WidgetSettingsWindowState, tx: &mut Tx| tx.minimize(),
            |_: &mut WidgetSettingsWindowState, tx: &mut Tx| tx.toggle_maximized(),
            |_: &mut WidgetSettingsWindowState, tx: &mut Tx| tx.close_window(),
        ),
    );
    crate::settings_window::window_frame_with_controls(chrome, win_controls, layer, &theme)
}

fn build_sidebar(s: &WidgetSettingsWindowState, theme: &MacTheme) -> El {
    use macos_kit::chrome::sidebar::{
        SIDEBAR_SEARCH_BOTTOM_GAP_DIP, SIDEBAR_SEARCH_HEIGHT_DIP, SIDEBAR_SEARCH_MARGIN_X_DIP,
    };
    use macos_kit::tokens::glass::SCROLL_EDGE_SOFT_FEATHER_DIP;
    use macos_optical::{MacosOpticalElExt, ProgressiveBlurSpec};

    const SEARCH_TOP_Y: f32 = 12.;
    const HEADER: f32 = SEARCH_TOP_Y + SIDEBAR_SEARCH_HEIGHT_DIP;
    const LIST_TOP: f32 = HEADER + SIDEBAR_SEARCH_BOTTOM_GAP_DIP;

    let mut list = col()
        .key("wset-win-sidebar-list")
        .role("list")
        .focus_group()
        .w_full()
        .px(14.)
        .pt(LIST_TOP)
        .pb(12.);

    list = build_sidebar_sections(s, list, theme);

    let stops = if theme.reduce_transparency {
        [(0.72, 0.), (0.82, 0.04), (0.90, 0.62)]
    } else {
        [(0.30, 0.), (0.70, 0.18), (0.86, 0.56)]
    };
    let fade = ScrollFade::strength(LIST_TOP)
        .stops(&stops)
        .with_end(ScrollFade::feather(SCROLL_EDGE_SOFT_FEATHER_DIP));

    let mut scroll = col()
        .key("wset-win-sidebar-scroll")
        .w_full()
        .h_full()
        .min_h(0.)
        .scroll(ScrollSpec::default())
        .scroll_margin(LIST_TOP)
        .scroll_fade(fade)
        .child(list);

    let header = col()
        .key("wset-win-sidebar-header")
        .absolute(0., 0.)
        .w_full()
        .h(LIST_TOP)
        .pt(SEARCH_TOP_Y)
        .px(SIDEBAR_SEARCH_MARGIN_X_DIP)
        .window_drag()
        .wheel_passes_below()
        .child(sidebar_search_field(s, theme).no_window_drag());

    let mut panel = el()
        .key("wset-win-sidebar-panel")
        .w_full()
        .h_full()
        .min_h(0.)
        .fill(theme.window_bg());

    if !theme.reduce_transparency {
        let opacity = Live::new(0.);
        let blur = el()
            .pin(Some(10.), Some(0.), Some(10.), None)
            .h(LIST_TOP)
            .live_opacity(&opacity)
            .progressive_blur(ProgressiveBlurSpec {
                axis_end_frac: [0.5, 0.3],
                end_sigma: 7.,
                screen_alpha: 0.,
                ..Default::default()
            })
            .a11y_hidden();
        scroll = scroll.on_scroll_offset(move |pos| {
            opacity.snap((pos.offset[1] / SIDEBAR_SEARCH_BOTTOM_GAP_DIP).clamp(0., 1.));
        });
        panel = panel.child(scroll).child(blur);
    } else {
        panel = panel.child(scroll);
    }
    let panel = panel.child(header);
    let sidebar = el().key("wset-win-sidebar").w(216.);
    if s.tiled_sidebar {
        return sidebar.child(crate::win_controls::settings_tiled_sidebar_surface(
            panel, theme, true,
        ));
    }
    let island = crate::win_controls::settings_floating_sidebar_surface(panel, theme, 14.);
    sidebar.padding(8.).child(island)
}

fn sidebar_search_field(s: &WidgetSettingsWindowState, theme: &MacTheme) -> El {
    let pal = theme.palette();
    let placeholder = loc3(s.locale, "搜索小组件", "搜尋小元件", "Search Widgets");
    let has_query = !s.search_query.text.is_empty();
    let mut r = row()
        .key("wset-win-search-box")
        .w_full()
        .h(28.)
        .px(8.)
        .gap(6.)
        .items_center()
        .radius(8.)
        .continuous_corners()
        .fill(pal.fill_tertiary)
        .border(theme.hairline_dip(), pal.progress_track_stroke)
        .child(icon(&MacIcon::SEARCH, 12.5).color(pal.label_secondary))
        .child(
            text_input(&s.search_query, TextStyle::new(12.5, 450.))
                .key("wset-win-search-input")
                .label(placeholder)
                .single_line()
                .grow(1.)
                .min_w(0.)
                .color(pal.label_primary)
                .caret(theme.accent_color(), theme.accent_color().alpha(0.32))
                .placeholder(placeholder, pal.label_tertiary)
                .on_edit(|st: &mut WidgetSettingsWindowState| &mut st.search_query),
        );
    if has_query {
        r = r.child(
            row()
                .key("wset-win-search-clear")
                .role("button")
                .label(loc3(s.locale, "清除搜索", "清除搜尋", "Clear Search"))
                .size(16., 16.)
                .center()
                .radius(8.)
                .fill(pal.label_tertiary.alpha(0.22))
                .hit()
                .on_press(|st: &mut WidgetSettingsWindowState| st.search_query.clear())
                .motion(Spring::NONE)
                .child(icon(&MacIcon::XMARK, 8.).color(pal.label_primary)),
        );
    }
    r
}

fn build_sidebar_sections(
    s: &WidgetSettingsWindowState,
    mut list: El,
    theme: &MacTheme,
) -> El {
    let loc = s.locale;
    let q = s.search_query.text.trim().to_ascii_lowercase();
    let active_id = s.active_entry().map(|e| e.instance_id);

    let matches_query = |e: &WidgetSettingsEntry| {
        if q.is_empty() {
            return true;
        }
        e.display_name.to_ascii_lowercase().contains(&q)
            || e.widget_id.to_ascii_lowercase().contains(&q)
    };

    let desktop: Vec<&WidgetSettingsEntry> = s
        .entries
        .iter()
        .filter(|e| matches!(e.placement, WidgetPlacementKind::DesktopCard { .. }) && matches_query(e))
        .collect();
    let nc: Vec<&WidgetSettingsEntry> = s
        .entries
        .iter()
        .filter(|e| matches!(e.placement, WidgetPlacementKind::NotificationCenter) && matches_query(e))
        .collect();

    let mut dup_counts: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for e in &s.entries {
        *dup_counts.entry(e.widget_id.as_str()).or_insert(0) += 1;
    }

    if !desktop.is_empty() {
        let mut sec = MacSidebarSection::new(loc3(loc, "桌面小组件", "桌面小元件", "Desktop Widgets"))
            .key("wset-sec-desktop")
            .first_section(true)
            .reveal_chevron(false);
        for e in desktop {
            let inst_id = e.instance_id;
            let show_tag = dup_counts.get(e.widget_id.as_str()).copied().unwrap_or(0) > 1
                || matches!(
                    e.placement,
                    WidgetPlacementKind::DesktopCard {
                        stack_position: Some(_),
                        ..
                    }
                );
            let mut item = MacSidebarItem::new(format!("wset-nav-{inst_id}"), e.display_name.clone())
                .icon(icon_for_sf_symbol(e.symbol()))
                .selected(active_id == Some(inst_id))
                .on_select(move |st: &mut WidgetSettingsWindowState| st.select_instance(inst_id));
            if show_tag {
                let tag = short_size_tag(e.current_size, loc);
                item = item.trailing(
                    text(tag)
                        .font(TextStyle::new(10.5, 560.))
                        .color(theme.palette().label_tertiary),
                );
            }
            sec = sec.item(item);
        }
        list = list.child(sec.build(theme));
    }

    if !nc.is_empty() {
        let mut sec = MacSidebarSection::new(loc3(loc, "通知中心", "通知中心", "Notification Center"))
            .key("wset-sec-nc")
            .first_section(s.entries.iter().all(|e| matches!(e.placement, WidgetPlacementKind::NotificationCenter)))
            .reveal_chevron(false);
        for e in nc {
            let inst_id = e.instance_id;
            let item = MacSidebarItem::new(format!("wset-nav-{inst_id}"), e.display_name.clone())
                .icon(icon_for_sf_symbol(e.symbol()))
                .selected(active_id == Some(inst_id))
                .on_select(move |st: &mut WidgetSettingsWindowState| st.select_instance(inst_id));
            sec = sec.item(item);
        }
        list = list.child(sec.build(theme));
    }

    if s.entries.is_empty() {
        list = list.child(
            text(loc3(loc, "桌面暂无小组件", "桌面暫無小元件", "No mounted widgets"))
                .font(TextStyle::new(12., 480.))
                .color(theme.palette().label_tertiary)
                .px(8.)
                .py(12.),
        );
    }

    list
}

fn build_content_pane(
    s: &WidgetSettingsWindowState,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> El {
    let loc = s.locale;
    let viewport = col()
        .key("wset-win-content-scroll")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.)
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::feather(16.));

    let Some(entry) = s.active_entry() else {
        let empty_card = MacGroupedForm::new()
            .key("wset-win-empty")
            .header(loc3(loc, "桌面小组件", "桌面小元件", "Desktop Widgets"))
            .row(
                MacFormRow::new(loc3(loc, "当前没有已添加的小组件", "目前沒有已加入的小元件", "No widgets added yet"))
                    .subtitle(loc3(
                        loc,
                        "打开小组件库添加桌面或通知中心小组件后，即可在此统一配置。",
                        "開啟小元件庫加入桌面或通知中心小元件後，即可在此統一設定。",
                        "Add desktop or Notification Center widgets from the Widget Gallery to configure them here.",
                    ))
                    .trailing(action_pill_button(
                        "wset-open-gallery",
                        loc3(loc, "打开小组件库", "開啟小元件庫", "Open Gallery"),
                        true,
                        false,
                        theme,
                        |st| st.emit(WidgetSettingsWindowAction::OpenWidgetGallery),
                    )),
            )
            .build(theme);
        return viewport.child(col().w_full().padding(22.).gap(16.).child(empty_card));
    };

    let mut content = col().w_full().padding(22.).gap(16.);
    content = content.child(render_summary_banner(entry, loc, theme));

    let domain_groups = match entry.widget_id.as_str() {
        "weather_air" | "stocks_crypto" | "quick_translate" | "clock_calendar" | "world_clock" => {
            render_core_widget_groups(s, entry, theme, layer)
        }
        _ => render_extra_widget_groups(s, entry, theme, layer),
    };
    for grp in domain_groups {
        content = content.child(grp);
    }

    content = content.child(render_common_layout_and_actions(s, entry, theme, layer));
    viewport.child(content)
}

fn render_summary_banner(
    entry: &WidgetSettingsEntry,
    loc: UiLocale,
    theme: &MacTheme,
) -> El {
    let subtitle = match &entry.placement {
        WidgetPlacementKind::DesktopCard {
            monitor_label,
            stack_position: Some((pos, total)),
            ..
        } => match loc {
            UiLocale::ZhCn => format!("桌面智能叠放（第 {pos}/{total} 页）· {} · {monitor_label}", size_label(entry.current_size, loc)),
            UiLocale::ZhTw | UiLocale::ZhHk => format!("桌面智慧型堆疊（第 {pos}/{total} 頁）· {} · {monitor_label}", size_label(entry.current_size, loc)),
            UiLocale::EnUs => format!("Desktop Smart Stack ({pos}/{total}) · {} · {monitor_label}", size_label(entry.current_size, loc)),
        },
        WidgetPlacementKind::DesktopCard { monitor_label, .. } => {
            format!("{} · {monitor_label}", size_label(entry.current_size, loc))
        }
        WidgetPlacementKind::NotificationCenter => {
            loc3(loc, "通知中心小组件", "通知中心小元件", "Notification Center Widget").to_string()
        }
    };
    let inst_id = entry.instance_id;
    MacGroupedForm::new()
        .key(format!("wset-banner-{inst_id}"))
        .row(
            MacFormRow::new(entry.display_name.clone())
                .subtitle(subtitle)
                .leading(
                    el().size(32., 32.)
                        .radius(9.)
                        .continuous_corners()
                        .center()
                        .fill(theme.accent_color().alpha(0.14))
                        .child(icon(icon_for_sf_symbol(entry.symbol()), 17.).color(theme.accent_color())),
                )
                .trailing(action_pill_button(
                    &format!("wset-reset-{inst_id}"),
                    loc3(loc, "恢复默认", "回復預設", "Reset"),
                    false,
                    false,
                    theme,
                    move |st| {
                        st.emit(WidgetSettingsWindowAction::ResetDefaults {
                            instance_id: inst_id,
                        });
                    },
                )),
        )
        .build(theme)
}

fn render_common_layout_and_actions(
    s: &WidgetSettingsWindowState,
    entry: &WidgetSettingsEntry,
    theme: &MacTheme,
    layer: &mut Vec<El>,
) -> El {
    let loc = s.locale;
    let inst_id = entry.instance_id;
    let mut form = MacGroupedForm::new()
        .key(format!("wset-common-{inst_id}"))
        .header(loc3(loc, "外观与管理", "外觀與管理", "Appearance & Management"));

    if let Some(card_id) = entry.desktop_card_id() {
        let desktop_sizes: Vec<WidgetSize> = entry
            .supported_sizes
            .iter()
            .copied()
            .filter(|sz| {
                matches!(
                    sz,
                    WidgetSize::Small | WidgetSize::Medium | WidgetSize::Large | WidgetSize::XLarge
                )
            })
            .collect();
        if desktop_sizes.len() > 1 {
            let labels: Vec<String> = desktop_sizes
                .iter()
                .map(|sz| size_label(*sz, loc).to_string())
                .collect();
            let sel = desktop_sizes
                .iter()
                .position(|sz| *sz == entry.current_size)
                .unwrap_or(0);
            let sizes_cb = desktop_sizes.clone();
            form = form.row(
                MacFormRow::new(loc3(loc, "卡片尺寸", "卡片尺寸", "Widget Size"))
                    .subtitle(loc3(
                        loc,
                        "调整该卡片在桌面上的显示尺寸",
                        "調整該卡片在桌面上的顯示尺寸",
                        "Resize this widget card on your desktop",
                    ))
                    .trailing(popup_button(
                        s,
                        &format!("wset-size-{card_id}"),
                        labels,
                        Some(sel),
                        theme,
                        layer,
                        move |st, idx| {
                            if let Some(&sz) = sizes_cb.get(idx) {
                                st.emit(WidgetSettingsWindowAction::SetCardSize {
                                    card_id,
                                    size: sz,
                                });
                            }
                        },
                    )),
            );
        }

        let mode_opts = vec![
            loc3(loc, "跟随全局设置", "跟隨全域設定", "Follow Global").to_string(),
            loc3(loc, "全彩", "全彩", "Full Color").to_string(),
            loc3(loc, "通透玻璃", "通透玻璃", "Clear Glass").to_string(),
            loc3(loc, "着墨玻璃", "著墨玻璃", "Tinted Glass").to_string(),
            loc3(loc, "单色活力", "單色活力", "Vibrant Monochrome").to_string(),
        ];
        let mode_sel = match entry.mode_override {
            None => 0,
            Some(WidgetRenderMode::FullColor) => 1,
            Some(WidgetRenderMode::Clear) => 2,
            Some(WidgetRenderMode::Tinted) => 3,
            Some(WidgetRenderMode::Vibrant) => 4,
        };
        form = form.row(
            MacFormRow::new(loc3(loc, "单卡渲染风格", "單卡渲染風格", "Card Appearance"))
                .subtitle(loc3(
                    loc,
                    "覆盖此卡片在液态玻璃下的通透/着墨效果",
                    "覆蓋此卡片在液態玻璃下的通透/著墨效果",
                    "Override Clear/Tinted Liquid Glass style for this card",
                ))
                .trailing(popup_button(
                    s,
                    &format!("wset-mode-{card_id}"),
                    mode_opts,
                    Some(mode_sel),
                    theme,
                    layer,
                    move |st, idx| {
                        let mode = match idx {
                            1 => Some(WidgetRenderMode::FullColor),
                            2 => Some(WidgetRenderMode::Clear),
                            3 => Some(WidgetRenderMode::Tinted),
                            4 => Some(WidgetRenderMode::Vibrant),
                            _ => None,
                        };
                        st.emit(WidgetSettingsWindowAction::SetCardMode { card_id, mode });
                    },
                )),
        );
    }

    form = form
        .row(
            MacFormRow::new(loc3(loc, "管理全部小组件", "管理全部小元件", "Manage All Widgets"))
                .subtitle(loc3(
                    loc,
                    "打开小组件库添加更多桌面或通知中心小组件",
                    "開啟小元件庫加入更多桌面或通知中心小元件",
                    "Open Widget Gallery to add more desktop or Notification Center widgets",
                ))
                .trailing(action_pill_button(
                    &format!("wset-gal-{inst_id}"),
                    loc3(loc, "打开小组件库", "開啟小元件庫", "Widget Gallery"),
                    false,
                    false,
                    theme,
                    |st| st.emit(WidgetSettingsWindowAction::OpenWidgetGallery),
                )),
        )
        .row(
            MacFormRow::new(loc3(loc, "移除此小组件", "移除此小元件", "Remove Widget"))
                .subtitle(loc3(
                    loc,
                    "从当前位置移除该小组件实例",
                    "從目前位置移除該小元件實例",
                    "Remove this widget instance from its current location",
                ))
                .trailing(action_pill_button(
                    &format!("wset-rm-{inst_id}"),
                    loc3(loc, "移除", "移除", "Remove"),
                    false,
                    true,
                    theme,
                    move |st| {
                        st.emit(WidgetSettingsWindowAction::RemoveWidget {
                            instance_id: inst_id,
                        });
                    },
                )),
        );

    form.build(theme)
}

pub(super) fn popup_button(
    s: &WidgetSettingsWindowState,
    key: &str,
    options: Vec<String>,
    selected: Option<usize>,
    theme: &MacTheme,
    layer: &mut Vec<El>,
    on_select: impl Fn(&mut WidgetSettingsWindowState, usize) + Clone + 'static,
) -> El {
    let open = s.open_popup.as_deref() == Some(key);
    let id = key.to_owned();
    let max_w = options
        .iter()
        .map(|o| {
            o.chars()
                .map(|c| if c.is_ascii() { 7.2 } else { 13.5 })
                .sum::<f32>()
        })
        .fold(0.0f32, f32::max);
    let width = (max_w + 46.).clamp(156., 236.);
    MacPopUpButton::new(format!("{key}-popup"), &options, selected)
        .width(width)
        .open(open)
        .on_toggle(move |st: &mut WidgetSettingsWindowState| {
            st.open_popup = (!open).then(|| id.clone());
        })
        .on_close(|st: &mut WidgetSettingsWindowState| st.open_popup = None)
        .on_select(move |st: &mut WidgetSettingsWindowState, i, _| on_select(st, i))
        .build_with_layer(theme, layer)
}

pub(super) fn switch_option_row(
    key: &str,
    title: &str,
    subtitle: Option<&str>,
    checked: bool,
    inst_id: u64,
    opt_key: &'static str,
    theme: &MacTheme,
) -> MacFormRow {
    let next_val = if checked { "false" } else { "true" };
    let mut r = MacFormRow::new(title).trailing(
        MacSwitch::new(checked)
            .key(format!("{key}-sw"))
            .label(title)
            .hide_label()
            .on_toggle(move |st: &mut WidgetSettingsWindowState| {
                st.emit(WidgetSettingsWindowAction::SetOption {
                    instance_id: inst_id,
                    key: opt_key.to_string(),
                    value: next_val.to_string(),
                });
            })
            .build(theme),
    );
    if let Some(sub) = subtitle {
        r = r.subtitle(sub);
    }
    r
}

pub(super) fn action_pill_button(
    key: &str,
    label: &str,
    primary: bool,
    destructive: bool,
    theme: &MacTheme,
    on_press: impl Fn(&mut WidgetSettingsWindowState) + 'static,
) -> El {
    let pal = theme.palette();
    let (bg, fg) = if primary {
        (theme.accent_color(), Color::WHITE)
    } else if destructive {
        (pal.fill_tertiary, crate::colors::destructive_red_for(theme.dark))
    } else {
        (pal.fill_tertiary, pal.label_primary)
    };
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(26.)
        .px(11.)
        .center()
        .radius(7.)
        .continuous_corners()
        .fill(bg)
        .border(theme.hairline_dip(), if primary { Color::TRANSPARENT } else { pal.progress_track_stroke })
        .hover_brightness(if primary { 1.08 } else { 1.06 })
        .hit()
        .on_press(on_press)
        .motion(Spring::NONE)
        .child(text(label).font(TextStyle::new(12., 580.)).color(fg))
}

pub(super) fn inline_input_action_bar(
    key: &str,
    s: &WidgetSettingsWindowState,
    use_secondary: bool,
    placeholder: &str,
    btn_label: &str,
    theme: &MacTheme,
    on_submit: impl Fn(&mut WidgetSettingsWindowState, String) + Clone + 'static,
) -> El {
    let pal = theme.palette();
    let active = if use_secondary {
        &s.input_secondary
    } else {
        &s.input_primary
    };
    let on_enter = on_submit.clone();
    let field = text_input(active, TextStyle::new(12.5, 460.))
        .key(format!("{key}-input"))
        .label(placeholder)
        .single_line()
        .grow(1.)
        .min_w(0.)
        .color(pal.label_primary)
        .caret(theme.accent_color(), theme.accent_color().alpha(0.32))
        .placeholder(placeholder, pal.label_tertiary)
        .on_edit(move |st: &mut WidgetSettingsWindowState| {
            if use_secondary {
                &mut st.input_secondary
            } else {
                &mut st.input_primary
            }
        })
        .on_input_key(move |st: &mut WidgetSettingsWindowState, ev: &KeyEvent, _tx: &mut Tx| {
            if ev.key == Key::Enter {
                let txt = if use_secondary {
                    st.input_secondary.text.trim().to_string()
                } else {
                    st.input_primary.text.trim().to_string()
                };
                on_enter(st, txt);
                return true;
            }
            false
        });

    let input_box = row()
        .key(format!("{key}-box"))
        .grow(1.)
        .min_w(0.)
        .h(28.)
        .px(9.)
        .items_center()
        .radius(7.)
        .continuous_corners()
        .fill(pal.fill_tertiary)
        .border(theme.hairline_dip(), pal.progress_track_stroke)
        .child(field);

    let btn = action_pill_button(
        &format!("{key}-btn"),
        btn_label,
        true,
        false,
        theme,
        move |st| {
            let txt = if use_secondary {
                st.input_secondary.text.trim().to_string()
            } else {
                st.input_primary.text.trim().to_string()
            };
            on_submit(st, txt);
        },
    );

    row()
        .w_full()
        .gap(8.)
        .items_center()
        .child(input_box)
        .child(btn)
}

pub(super) fn removable_list_row(
    key: &str,
    title: String,
    subtitle: Option<String>,
    remove_label: &str,
    theme: &MacTheme,
    on_remove: impl Fn(&mut WidgetSettingsWindowState) + 'static,
) -> MacFormRow {
    let danger = crate::colors::destructive_red_for(theme.dark);
    let mut r = MacFormRow::new(title).trailing(
        row()
            .key(format!("{key}-del"))
            .role("button")
            .label(remove_label)
            .size(26., 26.)
            .center()
            .radius(7.)
            .hover_brightness(1.1)
            .hit()
            .on_press(on_remove)
            .motion(Spring::NONE)
            .child(icon(icon_for_sf_symbol(SfSymbol::Trash), 13.).color(danger)),
    );
    if let Some(sub) = subtitle {
        r = r.subtitle(sub);
    }
    r
}

pub(super) fn chip_bar(items: Vec<El>) -> El {
    let mut r = row().w_full().gap(6.).items_center();
    for item in items {
        r = r.child(item);
    }
    r
}

pub(super) fn quick_chip(
    key: &str,
    label: &str,
    active: bool,
    theme: &MacTheme,
    on_press: impl Fn(&mut WidgetSettingsWindowState) + 'static,
) -> El {
    let pal = theme.palette();
    let (bg, fg) = if active {
        (theme.accent_color(), Color::WHITE)
    } else {
        (pal.fill_tertiary, pal.label_primary)
    };
    row()
        .key(key)
        .role("button")
        .label(label)
        .grow(1.)
        .min_w(0.)
        .h(26.)
        .px(8.)
        .center()
        .radius(7.)
        .continuous_corners()
        .fill(bg)
        .border(theme.hairline_dip(), if active { Color::TRANSPARENT } else { pal.progress_track_stroke })
        .hover_brightness(1.07)
        .hit()
        .on_press(on_press)
        .motion(Spring::NONE)
        .child(
            text(label)
                .font(TextStyle::new(11.5, 580.))
                .color(fg)
                .truncate(),
        )
}

pub(super) fn hint_banner_row(
    leading_sym: SfSymbol,
    title: &str,
    subtitle: &str,
    theme: &MacTheme,
) -> MacFormRow {
    MacFormRow::new(title)
        .subtitle(subtitle)
        .leading(icon(icon_for_sf_symbol(leading_sym), 15.).color(theme.accent_color()))
}

fn size_label(sz: WidgetSize, loc: UiLocale) -> &'static str {
    match sz {
        WidgetSize::Small => loc3(loc, "小尺寸 (S)", "小尺寸 (S)", "Small (S)"),
        WidgetSize::Medium => loc3(loc, "中尺寸 (M)", "中尺寸 (M)", "Medium (M)"),
        WidgetSize::Large => loc3(loc, "大尺寸 (L)", "大尺寸 (L)", "Large (L)"),
        WidgetSize::XLarge => loc3(loc, "特大尺寸 (XL)", "特大尺寸 (XL)", "Extra Large (XL)"),
        _ => loc3(loc, "通知中心", "通知中心", "Accessory"),
    }
}

fn short_size_tag(sz: WidgetSize, loc: UiLocale) -> &'static str {
    match sz {
        WidgetSize::Small => loc3(loc, "小", "小", "S"),
        WidgetSize::Medium => loc3(loc, "中", "中", "M"),
        WidgetSize::Large => loc3(loc, "大", "大", "L"),
        WidgetSize::XLarge => "XL",
        _ => "",
    }
}
