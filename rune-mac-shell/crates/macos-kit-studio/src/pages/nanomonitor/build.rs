//! Root layout, Band 1 (12 monitoring `MacIcon` strip), and Band 3 (switchable live stage
//! frame) for the NanoMonitor Specimen page.

use macos_kit::controls::{BadgeStyle, MacBadge, MacSegmentedControl};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacLanguage, MacTheme};
use rune::{Color, El, Icon, Spring, Transition, col, el, icon, row, text};
use shell_ui::UiLocale;
use shell_ui::colors::{MonitorPalette, monitor_palette};
use shell_ui::monitor::{NanoMonitorState, demo_state};

use crate::stage::{
    header_badge_theme, page_header, stage_card, stage_card_with_header_actions,
};
use crate::state::{StudioPageId, StudioState};

use super::charts_band::build_charts_gallery_card;
use super::diagnostics_tabs::{build_governor_preview_tab, build_ports_preview_tab};
use super::processes_tab::build_cpu_processes_preview_tab;

#[inline]
pub(super) fn ui_locale(lang: MacLanguage) -> UiLocale {
    match lang {
        MacLanguage::En => UiLocale::EnUs,
        MacLanguage::Zh => UiLocale::ZhCn,
    }
}

/// Renders the NanoMonitor Specimen workbench page.
pub fn build(state: &StudioState) -> El {
    let theme = &state.theme;
    let locale = ui_locale(theme.language);
    let pal = monitor_palette(theme.dark, theme.reduce_transparency);
    let demo = demo_state(locale, theme.dark, theme.reduce_transparency);

    let mode_text = match (theme.dark, theme.reduce_transparency) {
        (true, false) => theme.tr("Dark · Liquid Glass", "深色 · 液态玻璃"),
        (false, false) => theme.tr("Light · Liquid Glass", "浅色 · 液态玻璃"),
        (true, true) => theme.tr("Dark · Reduced Transparency", "深色 · 降低透明度"),
        (false, true) => theme.tr("Light · Reduced Transparency", "浅色 · 降低透明度"),
    };
    let badge = MacBadge::new(mode_text)
        .badge_style(BadgeStyle::Accent)
        .icon(&MacIcon::CPU_CHIP)
        .build(&header_badge_theme(state.backdrop, theme));
    let header = page_header(StudioPageId::NanoMonitor, theme, state.backdrop, Some(badge));

    col()
        .key("page-nanomonitor-root")
        .w_full()
        .gap(16.0)
        .child(header)
        .child(build_icon_strip_card(&pal, theme))
        .child(build_charts_gallery_card(state, &demo, &pal, theme))
        .child(build_live_preview_card(state, &demo, &pal, theme))
}

fn build_icon_strip_card(pal: &MonitorPalette, theme: &MacTheme) -> El {
    let entries: [(&str, &str, &str, &'static Icon, Color); 12] = [
        ("cpu", "CPU_CHIP", "处理器", &MacIcon::CPU_CHIP, pal.cpu_total),
        ("mem", "MEMORY_CHIP", "内存芯片", &MacIcon::MEMORY_CHIP, pal.mem_used),
        ("gpu", "GPU_CARD", "显卡加速", &MacIcon::GPU_CARD, pal.gpu_primary),
        ("disk", "INTERNAL_DRIVE", "内置磁盘", &MacIcon::INTERNAL_DRIVE, pal.disk_read),
        ("net", "NETWORK_WAVE", "网络波纹", &MacIcon::NETWORK_WAVE, pal.net_download),
        ("port", "PORT_PLUG", "端口插头", &MacIcon::PORT_PLUG, pal.net_upload),
        ("gov", "GAUGE_SPEED", "性能仪表", &MacIcon::GAUGE_SPEED, pal.cpu_e_core),
        ("info", "INFO_CIRCLE", "进程详情", &MacIcon::INFO_CIRCLE, pal.text_primary),
        ("stop", "XMARK_OCTAGON", "强制结束", &MacIcon::XMARK_OCTAGON, pal.high_load_red),
        ("eco", "BOLT_ECO", "效率模式", &MacIcon::BOLT_ECO, pal.eco_qos_green),
        ("tree", "TREE_HIERARCHY", "进程树", &MacIcon::TREE_HIERARCHY, pal.mem_compressed),
        ("pause", "PAUSE_CIRCLE", "暂停采样", &MacIcon::PAUSE_CIRCLE, pal.suspended_amber),
    ];

    let mut grid = row().key("nm-icon-strip").w_full().gaps(10.0, 10.0).flex_wrap();
    for (id, code, zh_lbl, glyph, tint) in entries {
        let subtitle = match theme.language {
            MacLanguage::En => code,
            MacLanguage::Zh => zh_lbl,
        };
        let tile = col()
            .key(format!("nm-icon-tile-{id}"))
            .w(128.0)
            .padding(10.0)
            .gap(6.0)
            .items_center()
            .radius(10.0)
            .continuous_corners()
            .fill(pal.card_fill)
            .border(theme.hairline_dip(), pal.card_border)
            .child(
                el().size(32.0, 32.0)
                    .radius(8.0)
                    .continuous_corners()
                    .center()
                    .fill(pal.card_elevated_fill)
                    .child(icon(glyph, 17.0).color(tint)),
            )
            .child(
                text(code)
                    .font(MacTypography::single_line(MacTextRole::Caption2, true))
                    .color(pal.text_primary)
                    .truncate(),
            )
            .child(
                text(subtitle)
                    .font(MacTypography::single_line(MacTextRole::Caption2, false))
                    .color(pal.text_tertiary)
                    .truncate(),
            );
        grid = grid.child(tile);
    }

    stage_card(
        theme.tr(
            "Band 1 — 12 Monitoring Vector Icons",
            "第一区 — 12 枚监控专属矢量图标",
        ),
        Some(theme.tr(
            "SF-inspired pure vector icons authored for NanoMonitor navigation, process badges, and toolbar actions.",
            "专为 NanoMonitor 侧栏导航、进程徽章与工具栏操作设计的 12 枚纯矢量监控图标。",
        )),
        theme,
        grid,
    )
}

fn build_live_preview_card(
    state: &StudioState,
    demo: &NanoMonitorState,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    let tab_labels = [
        theme.tr("CPU & Processes", "CPU 与进程"),
        theme.tr("Active Ports", "端口占用"),
        theme.tr("Governor (Dry-Run)", "资源调度 · 演练"),
    ];
    let tab_switcher = MacSegmentedControl::new(&tab_labels, Some(state.monitor_specimen.active_tab))
        .key("nm-preview-tab-seg")
        .size(ControlSize::Small)
        .on_select_tx(|s: &mut StudioState, idx, tx| {
            s.monitor_specimen.active_tab = idx.min(2);
            s.set_widget_focus(None);
            tx.blur();
        })
        .build(theme);

    let active_body = match state.monitor_specimen.active_tab {
        1 => build_ports_preview_tab(demo, pal, theme),
        2 => build_governor_preview_tab(state, demo, pal, theme),
        _ => build_cpu_processes_preview_tab(state, demo, pal, theme),
    };

    let embedded_frame = col()
        .key("nm-live-stage-frame")
        .motion(Spring::NONE)
        .transition(Transition::none())
        .w_full()
        .radius(12.0)
        .continuous_corners()
        .fill(pal.card_fill)
        .border(theme.hairline_dip(), pal.card_border)
        .clip_rounded(12.0)
        .child(active_body.motion(Spring::NONE).transition(Transition::none()));

    stage_card_with_header_actions(
        theme.tr(
            "Band 3 — Embedded Switchable NanoMonitor Live Card",
            "第三区 — 内置可切页 NanoMonitor 实景预览卡片",
        ),
        Some(theme.tr(
            "Switch tabs to verify Light, Dark, and Reduce Transparency across the virtualized zebra process table, port occupancy list, and Dry-Run Governor.",
            "切换标签即可在亮色、暗色与降低透明度三态下实景检验虚拟斑马纹进程表、端口占用与演练调度状态。",
        )),
        Some(tab_switcher),
        theme,
        embedded_frame,
    )
}
