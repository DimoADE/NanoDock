//! 52pt Unified Liquid Glass Toolbar for NanoMonitor v2 (`MacToolbarGroup`, process actions,
//! `[Grouped | Flat | Tree]` view switcher, right-hand device drawer toggle, sampling interval
//! `MacPopUpButton`, and `MacSearchField`).

use macos_kit::chrome::{MacToolbarGroup, mac_toolbar_glass_button};
use macos_kit::controls::{MacPopUpButton, MacSearchField, SearchFieldStyle};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTheme};
use rune::{El, Icon, Tx, el, icon, row, text};

use shell_ui::colors::{MonitorPalette, monitor_palette};

use super::format::{interval_ms_for_option, interval_option_index};
use super::model::{MonitorAction, MonitorTab, ProcessViewMode};
use super::state::NanoMonitorState;
use super::strings::MonitorLabel;

pub(super) struct MonitorToolbarSlots {
    pub title: String,
    pub trailing: Vec<El>,
}

pub(super) fn build_toolbar_slots(
    s: &NanoMonitorState,
    theme: &MacTheme,
) -> MonitorToolbarSlots {
    let locale = s.locale;
    let pal = monitor_palette(s.dark, s.reduce_transparency);
    let small_theme = theme.with_size(ControlSize::Small);
    let title = tab_title(s.active_tab, locale).to_owned();

    let mut trailing = Vec::with_capacity(4);
    if s.active_tab != MonitorTab::Overview {
        trailing.push(build_search_field(s, &small_theme));
    }
    if s.active_tab.is_process_like_tab() {
        trailing.push(build_process_action_group(s, &small_theme));
    }
    if s.active_tab == MonitorTab::Processes {
        trailing.push(build_proc_view_mode_group(s, &pal, &small_theme));
    }
    if s.active_tab.is_device_tab() {
        trailing.push(build_device_drawer_toggle(s, &pal, &small_theme));
    }

    MonitorToolbarSlots { title, trailing }
}

pub(super) fn tab_title(tab: MonitorTab, locale: nano_i18n::UiLocale) -> &'static str {
    match tab {
        MonitorTab::Overview => MonitorLabel::TabOverview.text(locale),
        MonitorTab::Processes => MonitorLabel::TabProcesses.text(locale),
        MonitorTab::Cpu => MonitorLabel::TabCpu.text(locale),
        MonitorTab::Memory => MonitorLabel::TabMemory.text(locale),
        MonitorTab::Gpu => MonitorLabel::TabGpu.text(locale),
        MonitorTab::Disk => MonitorLabel::TabDisk.text(locale),
        MonitorTab::Network => MonitorLabel::TabNetwork.text(locale),
        MonitorTab::Startup => MonitorLabel::TabStartup.text(locale),
        MonitorTab::Services => MonitorLabel::TabServices.text(locale),
        MonitorTab::Ports => MonitorLabel::TabPorts.text(locale),
        MonitorTab::Governor => MonitorLabel::TabGovernor.text(locale),
    }
}

fn build_process_action_group(s: &NanoMonitorState, theme: &MacTheme) -> El {
    let locale = s.locale;
    let selected = s.selected_process();
    let has_sel = selected.is_some();
    let can_control = selected.is_some_and(|p| !p.is_protected && !p.is_self);
    let eco_active = selected.is_some_and(|p| p.eco_qos);
    let sel_pair = selected.map(|p| (p.pid, p.creation_time_100ns));

    let inspect_btn = toolbar_action_btn(
        "monitor-tb-inspect",
        &MacIcon::INFO_CIRCLE,
        MonitorLabel::ToolbarInspect.text(locale),
        s.inspector.open,
        has_sel,
        move |state: &mut NanoMonitorState, _tx: &mut Tx| {
            if let Some((pid, ct)) = sel_pair {
                state.open_inspector(pid, ct);
            }
        },
        theme,
    );

    let kill_btn = toolbar_action_btn(
        "monitor-tb-force-quit",
        &MacIcon::XMARK_OCTAGON,
        MonitorLabel::ToolbarForceQuit.text(locale),
        false,
        can_control,
        move |state: &mut NanoMonitorState, _tx: &mut Tx| {
            if let Some((pid, ct)) = sel_pair {
                state.request_terminate(pid, ct, false);
            }
        },
        theme,
    );

    let eco_btn = toolbar_action_btn(
        "monitor-tb-eco",
        &MacIcon::BOLT_ECO,
        MonitorLabel::ToolbarEcoMode.text(locale),
        eco_active,
        can_control,
        move |state: &mut NanoMonitorState, _tx: &mut Tx| {
            if let Some((pid, _)) = sel_pair {
                state.emit(MonitorAction::ToggleEcoQos {
                    pid,
                    enabled: !eco_active,
                });
            }
        },
        theme,
    );

    let group = MacToolbarGroup::new()
        .key("monitor-tb-actions")
        .island_height()
        .window_active(s.window_active)
        .item(inspect_btn)
        .separator()
        .item(kill_btn)
        .separator()
        .item(eco_btn)
        .build(theme);

    row()
        .key("monitor-tb-actions-freeze-wrap")
        .on_hover_change(|state: &mut NanoMonitorState, hovered: bool, _tx: &mut Tx| {
            state.set_action_bar_hovered(hovered);
        })
        .child(group)
}

fn toolbar_action_btn(
    key: &str,
    glyph: &'static Icon,
    label: &str,
    active: bool,
    enabled: bool,
    on_press: impl Fn(&mut NanoMonitorState, &mut Tx) + 'static,
    theme: &MacTheme,
) -> El {
    if enabled {
        mac_toolbar_glass_button(key, glyph, label, active, on_press, theme)
    } else {
        el().key(format!("{key}-disabled"))
            .size(24.0, 24.0)
            .center()
            .opacity(0.32)
            .role("button")
            .label(label)
            .child(
                icon(glyph, 12.0)
                    .color(theme.palette().label_tertiary)
                    .a11y_hidden(),
            )
    }
}

fn build_proc_view_mode_group(
    s: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let locale = s.locale;
    let mode = s.effective_proc_view_mode();
    let grouped = view_mode_pill_btn(
        "monitor-tb-grouped",
        MonitorLabel::ToolbarGroupedView.text(locale),
        mode == ProcessViewMode::Grouped,
        ProcessViewMode::Grouped,
        pal,
    );
    let flat = view_mode_pill_btn(
        "monitor-tb-flat",
        MonitorLabel::ToolbarFlatView.text(locale),
        mode == ProcessViewMode::Flat,
        ProcessViewMode::Flat,
        pal,
    );
    let tree = view_mode_pill_btn(
        "monitor-tb-tree",
        MonitorLabel::ToolbarTreeView.text(locale),
        mode == ProcessViewMode::Tree,
        ProcessViewMode::Tree,
        pal,
    );

    MacToolbarGroup::new()
        .key("monitor-tb-view-mode")
        .island_height()
        .window_active(s.window_active)
        .item(grouped)
        .separator()
        .item(flat)
        .separator()
        .item(tree)
        .build(theme)
}

fn view_mode_pill_btn(
    key: &str,
    label: &str,
    active: bool,
    target: ProcessViewMode,
    pal: &MonitorPalette,
) -> El {
    let mut btn = row()
        .key(key)
        .role("button")
        .label(label)
        .h(22.0)
        .px(8.0)
        .radius(11.0)
        .center_y()
        .hover(pal.neutral_hover)
        .hit()
        .on_press(move |state: &mut NanoMonitorState| {
            state.set_proc_view_mode(target);
        });
    if active {
        btn = btn.fill(pal.chip_active_bg);
    }
    btn.child(
        text(label)
            .font(MacTypography::single_line(MacTextRole::Caption1, active))
            .color(if active {
                pal.chip_active_fg
            } else {
                pal.text_secondary
            }),
    )
}

fn build_device_drawer_toggle(
    s: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let locale = s.locale;
    let open = s.device_drawer_open;
    let label = if open {
        MonitorLabel::ToolbarDrawerCollapse.text(locale)
    } else {
        MonitorLabel::ToolbarDrawerExpand.text(locale)
    };
    let next_open = !open;

    let mut btn = row()
        .key("monitor-tb-drawer-toggle")
        .role("button")
        .label(label)
        .help(label)
        .h(22.0)
        .px(8.0)
        .gap(5.0)
        .radius(11.0)
        .center_y()
        .hover(pal.neutral_hover)
        .hit()
        .on_press(move |state: &mut NanoMonitorState| {
            state.device_drawer_open = next_open;
            state.emit(MonitorAction::SetDeviceDrawerOpen(next_open));
        })
        .child(
            icon(&MacIcon::SIDEBAR_RIGHT, 11.5)
                .color(if open {
                    pal.chip_active_fg
                } else {
                    pal.text_secondary
                })
                .a11y_hidden(),
        )
        .child(
            text(label)
                .font(MacTypography::single_line(MacTextRole::Caption1, open))
                .color(if open {
                    pal.chip_active_fg
                } else {
                    pal.text_secondary
                }),
        );
    if open {
        btn = btn.fill(pal.chip_active_bg);
    }

    MacToolbarGroup::new()
        .key("monitor-tb-drawer-group")
        .island_height()
        .window_active(s.window_active)
        .item(btn)
        .build(theme)
}

pub(super) fn build_interval_popup(
    s: &NanoMonitorState,
    theme: &MacTheme,
    popup_layer: &mut Vec<El>,
) -> El {
    let locale = s.locale;
    let options = [
        MonitorLabel::IntervalHalfSec.text(locale),
        MonitorLabel::IntervalOneSec.text(locale),
        MonitorLabel::IntervalTwoSec.text(locale),
        MonitorLabel::IntervalFiveSec.text(locale),
        MonitorLabel::IntervalPaused.text(locale),
    ];
    let selected = interval_option_index(s.sample_interval_ms, s.paused);
    let open = s.open_interval_popup;
    MacPopUpButton::new("monitor-interval-popup", &options, Some(selected))
        .width(74.0)
        .pill(true)
        .open(open)
        .window_active(s.window_active)
        .on_toggle(move |state: &mut NanoMonitorState| {
            state.open_interval_popup = !open;
        })
        .on_close(|state: &mut NanoMonitorState| {
            state.open_interval_popup = false;
        })
        .on_select(|state: &mut NanoMonitorState, idx, _| {
            let ms = interval_ms_for_option(idx);
            state.open_interval_popup = false;
            if ms == 0 {
                state.paused = true;
            } else {
                state.paused = false;
                state.sample_interval_ms = ms;
            }
            state.emit(MonitorAction::SetSampleIntervalMs(ms));
        })
        .build_with_layer(theme, popup_layer)
}

fn build_search_field(s: &NanoMonitorState, theme: &MacTheme) -> El {
    let locale = s.locale;
    let placeholder = MonitorLabel::ToolbarSearchPlaceholder.text(locale);
    MacSearchField::new(&s.search)
        .key("monitor-toolbar-search")
        .field_style(SearchFieldStyle::ToolbarPill)
        .width(Some(182.0))
        .placeholder(placeholder)
        .label(placeholder)
        .window_active(s.window_active)
        .on_edit(|state: &mut NanoMonitorState| &mut state.search)
        .build(theme)
}
