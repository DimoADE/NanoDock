//! Startup Applications management view (`MonitorTab::Startup`).
//!
//! Displays auto-start apps from Registry Run keys and Startup folders with publisher info,
//! source location, boot impact severity badge, and a live `MacSwitch` toggle.

use std::borrow::Cow;
use std::sync::Arc;

use macos_kit::containers::{MacTable, MacTableCell, MacTableColumn, MacTableRow};
use macos_kit::controls::MacSwitch;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTheme};
use rune::{Align, El, col, row, text};

use shell_ui::colors::{MonitorPalette, monitor_palette};

use super::model::{MonitorAction, MonitorStartupItem};
use super::process_table::wrap_virtual_scroll_area;
use super::state::NanoMonitorState;
use super::strings::MonitorLabel;

const STARTUP_ROW_HEIGHT_DIP: f32 = 32.0;

pub(super) fn build_startup_view(
    s: &NanoMonitorState,
    theme: &MacTheme,
    viewport_height_dip: f32,
) -> El {
    let _ = viewport_height_dip;
    let locale = s.locale;
    let pal = monitor_palette(s.dark, s.reduce_transparency);
    let app_indices = s.filtered_startup_app_indices();
    if app_indices.is_empty() {
        return col()
            .key("monitor-startup-empty")
            .w_full()
            .grow(1.0)
            .center()
            .padding(24.0)
            .child(
                text(MonitorLabel::StartupEmpty.text(locale))
                    .font(MacTypography::style(MacTextRole::Subheadline, false))
                    .color(theme.palette().label_secondary),
            );
    }

    let columns = vec![
        MacTableColumn::new("name", MonitorLabel::ColStartupApp.text(locale)).flex(2.2),
        MacTableColumn::new("source", MonitorLabel::ColStartupSource.text(locale)).width(148.0),
        MacTableColumn::new("impact", MonitorLabel::ColStartupImpact.text(locale)).width(124.0),
        MacTableColumn::new("enabled", MonitorLabel::ColAutoStart.text(locale))
            .width(96.0)
            .align(Align::End),
    ];

    let count = app_indices.len();
    let indices = Arc::new(app_indices);
    let keys_idx = Arc::clone(&indices);
    let build_idx = Arc::clone(&indices);
    let pal_owned = pal;
    let theme_owned = *theme;
    let table_el = MacTable::new()
        .key("monitor-startup-table")
        .columns(columns)
        .row_height(STARTUP_ROW_HEIGHT_DIP)
        .first_column_inset(14.0)
        .window_active(s.window_active)
        .build_native_virtual_rows(
            count,
            move |st: &NanoMonitorState, i| {
                let id = st
                    .startup_apps
                    .get(keys_idx[i])
                    .map_or("", |a| a.id.as_str());
                Cow::Owned(format!("startup-row-{i}-{id}"))
            },
            move |st: &NanoMonitorState, i| {
                let app = &st.startup_apps[build_idx[i]];
                build_startup_row(i, app, &pal_owned, &theme_owned)
            },
            theme,
        );

    wrap_virtual_scroll_area(
        "monitor-startup-scroll",
        table_el,
        &s.startup_scroll_state,
        theme,
    )
}

fn build_startup_row(
    idx: usize,
    app: &MonitorStartupItem,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> MacTableRow {
    let name_slot = row()
        .gap(6.0)
        .center_y()
        .child(
            text(app.name.clone())
                .font(MacTypography::single_line(MacTextRole::Subheadline, true))
                .color(pal.text_primary)
                .truncate(),
        )
        .child(
            text(app.publisher.clone())
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(pal.text_tertiary)
                .truncate(),
        );

    let (imp_fg, imp_bg) = match app.impact_level {
        2 => (pal.high_load_red, pal.high_load_bg),
        1 => (pal.suspended_amber, pal.suspended_bg),
        _ => (pal.eco_qos_green, pal.eco_qos_bg),
    };
    let impact_badge = row()
        .h(18.0)
        .px(7.0)
        .radius(9.0)
        .center_y()
        .fill(imp_bg)
        .child(
            text(app.impact_label.clone())
                .font(MacTypography::single_line(MacTextRole::Caption2, true))
                .color(imp_fg),
        );

    let app_id = app.id.clone();
    let next_enabled = !app.enabled;
    let toggle = MacSwitch::new(app.enabled)
        .key(format!("startup-sw-{idx}"))
        .size(ControlSize::Small)
        .label(app.name.clone())
        .hide_label()
        .disabled(!app.can_toggle)
        .on_toggle(move |state: &mut NanoMonitorState| {
            if let Some(entry) = state.startup_apps.iter_mut().find(|a| a.id == app_id) {
                entry.enabled = next_enabled;
            }
            state.emit(MonitorAction::ToggleStartupApp {
                id: app_id.clone(),
                enabled: next_enabled,
            });
        })
        .build(theme);

    MacTableRow::new(
        format!("startup-row-{idx}-{}", app.id),
        vec![
            MacTableCell::slot(name_slot),
            MacTableCell::text(app.source_label.clone()),
            MacTableCell::slot(impact_badge),
            MacTableCell::slot(toggle),
        ],
    )
}
