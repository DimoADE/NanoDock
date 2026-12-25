//! Windows System Services management view (`MonitorTab::Services`).
//!
//! Provides status filter chips (`All` / `Running` / `Stopped`), service name & display name,
//! status pill badge, live PID, startup type, and quick Start / Stop control buttons.

use std::borrow::Cow;
use std::sync::Arc;

use macos_kit::containers::{MacTable, MacTableCell, MacTableColumn, MacTableRow};
use macos_kit::controls::MacButton;
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTheme};
use rune::{Align, El, col, row, text};

use shell_ui::colors::{MonitorPalette, monitor_palette};

use super::model::{MonitorAction, MonitorServiceItem};
use super::process_table::wrap_virtual_scroll_area;
use super::state::NanoMonitorState;
use super::strings::MonitorLabel;

const SERVICE_ROW_HEIGHT_DIP: f32 = 30.0;

pub(super) fn build_services_view(
    s: &NanoMonitorState,
    theme: &MacTheme,
    viewport_height_dip: f32,
) -> El {
    let _ = viewport_height_dip;
    let locale = s.locale;
    let pal = monitor_palette(s.dark, s.reduce_transparency);
    let subbar = build_services_subbar(s, &pal, theme);
    let service_indices = s.filtered_service_indices();

    let body = if service_indices.is_empty() {
        col()
            .key("monitor-services-empty")
            .w_full()
            .grow(1.0)
            .center()
            .padding(24.0)
            .child(
                text(MonitorLabel::ServiceEmpty.text(locale))
                    .font(MacTypography::style(MacTextRole::Subheadline, false))
                    .color(theme.palette().label_secondary),
            )
    } else {
        let columns = vec![
            MacTableColumn::new("name", MonitorLabel::ColServiceName.text(locale)).flex(2.2),
            MacTableColumn::new("status", MonitorLabel::ColStatus.text(locale)).width(96.0),
            MacTableColumn::new("pid", MonitorLabel::ColPid.text(locale))
                .width(72.0)
                .align(Align::End),
            MacTableColumn::new("start_type", MonitorLabel::ColStartType.text(locale)).width(120.0),
            MacTableColumn::new("actions", MonitorLabel::ColActions.text(locale))
                .width(96.0)
                .align(Align::End),
        ];
        let count = service_indices.len();
        let indices = Arc::new(service_indices);
        let keys_idx = Arc::clone(&indices);
        let build_idx = Arc::clone(&indices);
        let pal_owned = pal;
        let theme_owned = *theme;
        let table_el = MacTable::new()
            .key("monitor-services-table")
            .columns(columns)
            .row_height(SERVICE_ROW_HEIGHT_DIP)
            .first_column_inset(14.0)
            .window_active(s.window_active)
            .build_native_virtual_rows(
                count,
                move |st: &NanoMonitorState, i| {
                    let name = st
                        .services
                        .get(keys_idx[i])
                        .map_or("", |svc| svc.name.as_str());
                    Cow::Owned(format!("svc-row-{i}-{name}"))
                },
                move |st: &NanoMonitorState, i| {
                    let svc = &st.services[build_idx[i]];
                    build_service_row(i, svc, locale, &pal_owned, &theme_owned)
                },
                theme,
            );

        wrap_virtual_scroll_area(
            "monitor-services-scroll",
            table_el,
            &s.services_scroll_state,
            theme,
        )
    };

    col()
        .key("monitor-services-view")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(subbar)
        .child(body)
}

fn build_services_subbar(s: &NanoMonitorState, pal: &MonitorPalette, theme: &MacTheme) -> El {
    let locale = s.locale;
    let chips = row()
        .gap(5.0)
        .center_y()
        .child(svc_filter_chip(
            "svc-chip-all",
            MonitorLabel::FilterAll.text(locale),
            s.service_filter == 0,
            0,
            pal,
            theme,
        ))
        .child(svc_filter_chip(
            "svc-chip-running",
            MonitorLabel::ServiceRunning.text(locale),
            s.service_filter == 1,
            1,
            pal,
            theme,
        ))
        .child(svc_filter_chip(
            "svc-chip-stopped",
            MonitorLabel::ServiceStopped.text(locale),
            s.service_filter == 2,
            2,
            pal,
            theme,
        ));

    row()
        .key("monitor-services-subbar")
        .w_full()
        .h(38.0)
        .px(14.0)
        .justify_between()
        .center_y()
        .gap(8.0)
        .border_sides([0.0, 0.0, theme.hairline_dip(), 0.0], pal.card_border)
        .child(chips)
        .child(
            text(MonitorLabel::ServiceElevationHint.text(locale))
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(pal.text_tertiary)
                .truncate(),
        )
}

fn svc_filter_chip(
    key: &str,
    label: &str,
    active: bool,
    filter_val: u8,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(22.0)
        .px(9.0)
        .radius(11.0)
        .center_y()
        .fill(if active { pal.chip_active_bg } else { pal.card_fill })
        .border(
            theme.hairline_dip(),
            if active { pal.chip_active_border } else { pal.card_border },
        )
        .hover(pal.neutral_hover)
        .hit()
        .on_press(move |state: &mut NanoMonitorState| {
            state.service_filter = filter_val;
        })
        .child(
            text(label.to_owned())
                .font(MacTypography::single_line(MacTextRole::Caption2, active))
                .color(if active { pal.chip_active_fg } else { pal.text_secondary }),
        )
}

fn build_service_row(
    idx: usize,
    svc: &MonitorServiceItem,
    locale: nano_i18n::UiLocale,
    pal: &MonitorPalette,
    theme: &MacTheme,
) -> MacTableRow {
    let is_running = svc.status.eq_ignore_ascii_case("running");
    let is_pending = svc.status.eq_ignore_ascii_case("pending");

    let name_slot = row()
        .gap(6.0)
        .center_y()
        .child(
            text(svc.name.clone())
                .font(MacTypography::single_line(MacTextRole::Subheadline, true))
                .color(pal.text_primary)
                .truncate(),
        )
        .child(
            text(svc.display_name.clone())
                .font(MacTypography::single_line(MacTextRole::Caption2, false))
                .color(pal.text_tertiary)
                .truncate(),
        );

    let (st_lbl, st_fg, st_bg) = if is_running {
        (MonitorLabel::ServiceRunning.text(locale), pal.eco_qos_green, pal.eco_qos_bg)
    } else if is_pending {
        (MonitorLabel::ServicePending.text(locale), pal.suspended_amber, pal.suspended_bg)
    } else {
        (MonitorLabel::ServiceStopped.text(locale), pal.restricted_lock_fg, pal.restricted_lock_bg)
    };
    let status_badge = row()
        .h(18.0)
        .px(7.0)
        .radius(9.0)
        .center_y()
        .fill(st_bg)
        .child(
            text(st_lbl)
                .font(MacTypography::single_line(MacTextRole::Caption2, true))
                .color(st_fg),
        );

    let pid_text = if svc.pid > 0 {
        svc.pid.to_string()
    } else {
        "—".to_owned()
    };

    let svc_name = svc.name.clone();
    let btn_label = if is_running {
        MonitorLabel::ServiceStop.text(locale)
    } else {
        MonitorLabel::ServiceStart.text(locale)
    };
    let action_btn = MacButton::new(btn_label)
        .key(format!("svc-action-{idx}"))
        .size(ControlSize::Mini)
        .disabled(!svc.can_control || is_pending)
        .on_press(move |state: &mut NanoMonitorState| {
            if is_running {
                if let Some(item) = state.services.iter_mut().find(|it| it.name == svc_name) {
                    item.status = "stopped".to_owned();
                    item.pid = 0;
                }
                state.emit(MonitorAction::StopService {
                    name: svc_name.clone(),
                });
            } else {
                if let Some(item) = state.services.iter_mut().find(|it| it.name == svc_name) {
                    item.status = "running".to_owned();
                }
                state.emit(MonitorAction::StartService {
                    name: svc_name.clone(),
                });
            }
        })
        .build(theme);

    MacTableRow::new(
        format!("svc-row-{idx}-{}", svc.name),
        vec![
            MacTableCell::slot(name_slot),
            MacTableCell::slot(status_badge),
            MacTableCell::tabular(pid_text),
            MacTableCell::text(svc.start_type.clone()),
            MacTableCell::slot(action_btn),
        ],
    )
}
