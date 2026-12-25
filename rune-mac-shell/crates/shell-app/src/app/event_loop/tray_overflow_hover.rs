//! MenuBar `[ ⊞ ]` Tray Icon Collection hover-dwell & top-down Safe Triangle corridor ticker.

use std::sync::{Arc, Mutex};

use crate::popovers::{PopoverController, PopoverMonitorContext, open_tray_overflow_on_monitor};
use crate::state::{
    ShellRuntime, TRAY_OVERFLOW_OPEN_DWELL_MS, TrayOverflowAction, TrayOverflowCorridorGeometry,
    TrayOverflowTickInput,
};

use super::super::dock_compositor::is_escape_key_down;

pub(super) struct TrayOverflowTickCtx<'a> {
    pub(super) now_ms: u64,
    pub(super) cursor_opt: Option<(i32, i32)>,
    pub(super) runtime: &'a Arc<ShellRuntime>,
    pub(super) popovers: &'a Arc<Mutex<PopoverController>>,
}

pub(super) fn tick_tray_overflow_hover(ctx: &TrayOverflowTickCtx<'_>) -> bool {
    let has_slot = ctx.runtime.has_any_tray_collection_slot();
    let is_open = ctx.runtime.is_tray_overflow_open();
    if !has_slot && !is_open {
        return false;
    }

    let hovered_slot = ctx
        .cursor_opt
        .and_then(|pt| ctx.runtime.find_hovered_tray_collection_slot(pt));
    let (blocking_popover_open, card_rect_px, card_scale) = ctx
        .popovers
        .try_lock()
        .map(|p| {
            let scale = p
                .last_monitor_ctx()
                .map(|c| c.dpi_scale())
                .unwrap_or_else(|| (ctx.runtime.current_layout().scale as f32).max(0.5));
            (
                p.is_blocking_tray_overflow(),
                p.is_tray_overflow_open()
                    .then(|| p.active_card_rect_px())
                    .flatten(),
                scale,
            )
        })
        .unwrap_or((false, None, 1.0));

    let cursor_in_card = card_rect_px.is_some_and(|r| {
        ctx.cursor_opt.is_some_and(|(cx, cy)| {
            let slack = (8.0 * card_scale).round() as i32;
            cx >= r.left - slack
                && cx <= r.right + slack
                && cy >= r.top - slack
                && cy <= r.bottom + slack
        })
    });
    let corridor_geometry = ctx.cursor_opt.map(|cursor_px| TrayOverflowCorridorGeometry {
        cursor_px,
        card_rect_px: card_rect_px.map(|r| [r.left, r.top, r.right, r.bottom]),
        scale: card_scale,
    });
    let hovered_pair = hovered_slot
        .as_ref()
        .map(|s| (s.monitor_id, s.anchor_x_dip));
    let active_hover = hovered_slot.is_some() || cursor_in_card || card_rect_px.is_some();

    let action = ctx.runtime.tick_tray_overflow(
        TrayOverflowTickInput {
            now_ms: ctx.now_ms,
            dwell_ms: TRAY_OVERFLOW_OPEN_DWELL_MS,
            hovered_monitor: hovered_pair,
            cursor_in_card,
            suppressed_by_ui: !has_slot || blocking_popover_open || is_escape_key_down(),
        },
        corridor_geometry,
    );
    dispatch_tray_overflow_action(action, ctx.runtime, ctx.popovers);
    active_hover
}

fn resolve_menubar_monitor_context(
    monitor_id: isize,
    runtime: &ShellRuntime,
) -> PopoverMonitorContext {
    let topology = runtime.current_monitor_topology();
    if let Some(desc) = topology
        .monitors()
        .iter()
        .find(|d| d.hmonitor == monitor_id)
    {
        let layout = crate::layout::compute_shell_layout_from_metrics(desc.metrics);
        return PopoverMonitorContext::for_menubar(
            desc.hmonitor,
            desc.metrics,
            layout,
            runtime.menubar_hwnd_for_monitor(desc.hmonitor),
        );
    }
    PopoverMonitorContext::primary(runtime)
}

fn dispatch_tray_overflow_action(
    action: TrayOverflowAction,
    runtime: &Arc<ShellRuntime>,
    popovers: &Arc<Mutex<PopoverController>>,
) {
    match action {
        TrayOverflowAction::Open {
            monitor_id,
            anchor_x_dip,
        } => {
            let mon_ctx = resolve_menubar_monitor_context(monitor_id, runtime);
            runtime.mark_tray_overflow_opened(monitor_id);
            let rt_ui = Arc::clone(runtime);
            let pop_ui = Arc::clone(popovers);
            runtime.windows.menubar_handle.update_if(move |_, _| {
                if rt_ui.active_tray_overflow_monitor() != Some(monitor_id) {
                    return false;
                }
                if !open_tray_overflow_on_monitor(
                    monitor_id,
                    anchor_x_dip,
                    mon_ctx,
                    &rt_ui,
                    &pop_ui,
                ) {
                    rt_ui.dismiss_tray_overflow_visit();
                }
                false
            });
        }
        TrayOverflowAction::Close => {
            let rt_ui = Arc::clone(runtime);
            let pop_ui = Arc::clone(popovers);
            runtime.windows.menubar_handle.update_if(move |_, _| {
                if let Ok(mut ctrl) = pop_ui.lock() {
                    ctrl.close_tray_overflow_only(&rt_ui);
                }
                false
            });
        }
        TrayOverflowAction::None => {}
    }
}
