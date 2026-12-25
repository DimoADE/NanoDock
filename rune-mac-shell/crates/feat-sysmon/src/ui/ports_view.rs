//! Active & listening TCP/UDP port occupancy table with live search filtering,
//! quick inspector trigger, and safe port release (terminate owning process).

use std::borrow::Cow;
use std::sync::Arc;

use macos_kit::containers::{MacTable, MacTableCell, MacTableColumn, MacTableRow};
use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::tokens::typography::{MacTextRole, MacTypography};
use macos_kit::{ControlSize, MacTheme};
use rune::{Align, El, col, row, text};

use super::model::MonitorPortItem;
use super::process_table::wrap_virtual_scroll_area;
use super::state::NanoMonitorState;
use super::strings::MonitorLabel;

const PORT_ROW_HEIGHT_DIP: f32 = 30.0;

pub(super) fn build_ports_view(
    s: &NanoMonitorState,
    theme: &MacTheme,
    viewport_height_dip: f32,
) -> El {
    let _ = viewport_height_dip;
    let locale = s.locale;
    let port_indices = s.filtered_port_indices();
    if port_indices.is_empty() {
        return col()
            .key("monitor-ports-empty")
            .w_full()
            .grow(1.0)
            .center()
            .padding(24.0)
            .child(
                text(MonitorLabel::PortEmpty.text(locale))
                    .font(MacTypography::style(MacTextRole::Subheadline, false))
                    .color(theme.palette().label_secondary),
            );
    }

    let columns = vec![
        MacTableColumn::new("proto", MonitorLabel::ColProtocol.text(locale)).width(64.0),
        MacTableColumn::new("local_port", MonitorLabel::ColLocalPort.text(locale))
            .width(126.0)
            .align(Align::Start),
        MacTableColumn::new("remote", MonitorLabel::ColRemoteAddr.text(locale)).flex(1.2),
        MacTableColumn::new("state", MonitorLabel::ColState.text(locale)).width(98.0),
        MacTableColumn::new("pid", MonitorLabel::ColPid.text(locale))
            .width(68.0)
            .align(Align::End),
        MacTableColumn::new("owner", MonitorLabel::ColOwnerProcess.text(locale)).flex(1.3),
        MacTableColumn::new("actions", MonitorLabel::ColActions.text(locale)).width(156.0),
    ];

    let count = port_indices.len();
    let indices = Arc::new(port_indices);
    let keys_idx = Arc::clone(&indices);
    let build_idx = Arc::clone(&indices);
    let theme_owned = *theme;
    let table_el = MacTable::new()
        .key("monitor-ports-table")
        .columns(columns)
        .row_height(PORT_ROW_HEIGHT_DIP)
        .first_column_inset(14.0)
        .window_active(s.window_active)
        .build_native_virtual_rows(
            count,
            move |st: &NanoMonitorState, i| {
                let port_num = st.ports.get(keys_idx[i]).map_or(0, |x| x.local_port);
                Cow::Owned(format!("port-row-{i}-{port_num}"))
            },
            move |st: &NanoMonitorState, i| {
                let port = &st.ports[build_idx[i]];
                build_port_row(i, port, locale, &theme_owned)
            },
            theme,
        );

    wrap_virtual_scroll_area("monitor-ports-scroll", table_el, &s.ports_scroll_state, theme)
}

fn build_port_row(
    idx: usize,
    port: &MonitorPortItem,
    locale: nano_i18n::UiLocale,
    theme: &MacTheme,
) -> MacTableRow {
    let local_text = format!("{}:{}", port.local_addr, port.local_port);
    let remote_text = if port.remote_port == 0 {
        port.remote_addr.clone()
    } else {
        format!("{}:{}", port.remote_addr, port.remote_port)
    };
    let pid = port.pid;
    let creation = port.creation_time_100ns;
    let proc_name = port.process_name.clone();
    let is_protected = port.is_protected;

    let actions = row()
        .gap(6.0)
        .center_y()
        .child(
            MacButton::new(MonitorLabel::ToolbarInspect.text(locale))
                .key(format!("port-inspect-{idx}-{pid}"))
                .size(ControlSize::Mini)
                .on_press(move |state: &mut NanoMonitorState| {
                    state.selected_pid = Some((pid, creation));
                    state.open_inspector(pid, creation);
                    state.inspector.process_name = proc_name.clone();
                })
                .build(theme),
        )
        .child(
            MacButton::new(MonitorLabel::PortRelease.text(locale))
                .key(format!("port-release-{idx}-{pid}"))
                .size(ControlSize::Mini)
                .role(ButtonRole::Destructive)
                .disabled(is_protected)
                .on_press(move |state: &mut NanoMonitorState| {
                    state.request_terminate(pid, creation, false);
                })
                .build(theme),
        );

    MacTableRow::new(
        format!("port-row-{idx}-{}", port.local_port),
        vec![
            MacTableCell::text(port.protocol.clone()),
            MacTableCell::tabular(local_text),
            MacTableCell::tabular(remote_text),
            MacTableCell::text(port.state.clone()),
            MacTableCell::tabular(pid.to_string()),
            MacTableCell::text(port.process_name.clone()),
            MacTableCell::slot(actions),
        ],
    )
}
