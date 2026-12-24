//! Primary and secondary MenuBar fullscreen suspension and top 2 DIP edge-peek transitions.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use shell_compositor::ensure_menubar_overlay_topmost_interactive;
use shell_win32::{
    FullscreenOverlayPeek, FullscreenOverlayPeekInput, FullscreenTransitionEvent,
    FullscreenTransitionMachine, MENU_PEEK_CAPTION_GUARD_RIGHT_DIP, MonitorWindowMode,
    is_cursor_at_top_wake_edge_with_right_guard,
};

use crate::layout::ShellWindowLayout;
use crate::multi_monitor::{SecondaryMenuBarRuntime, resolve_menubar_backdrop_mode};
use crate::popovers::PopoverController;
use crate::state::ShellRuntime;
use crate::watchdog::{UiStage, enter_ui_stage};

use super::super::menubar_compositor::{MenuBarCompositorState, SecondaryMenuBarHost};

fn tray_peek_delays(rt: &ShellRuntime) -> (u64, u64) {
    let store = rt.stores.settings_store.lock().unwrap_or_else(|e| e.into_inner());
    let prefs = &store.settings().preferences;
    if prefs.tray_visibility != 0 {
        (prefs.tray_delay.into(), prefs.hide_delay.into())
    } else {
        (0, shell_win32::PEEK_HIDE_DELAY_MS)
    }
}

pub(super) struct PrimaryMenubarFsState {
    pub(super) machine: FullscreenTransitionMachine,
    pub(super) peek: FullscreenOverlayPeek,
    pub(super) peeking: bool,
    pub(super) peek_hide_deadline_ms: Option<u64>,
}

impl PrimaryMenubarFsState {
    pub(super) fn new() -> Self {
        Self {
            machine: FullscreenTransitionMachine::new(),
            peek: FullscreenOverlayPeek::new(),
            peeking: false,
            peek_hide_deadline_ms: None,
        }
    }
}

pub(super) struct PrimaryMenubarFsCtx<'a> {
    pub(super) now_ms: u64,
    pub(super) mb_fs_exit_delay_ms: u64,
    pub(super) wake_dwell_ms: u64,
    pub(super) game_monitor: Option<isize>,
    pub(super) cursor_opt: Option<(i32, i32)>,
    pub(super) mouse_button_down: bool,
    pub(super) layout: &'a ShellWindowLayout,
    pub(super) runtime: &'a Arc<ShellRuntime>,
    pub(super) menubar_compositor: &'a Arc<Mutex<MenuBarCompositorState>>,
    pub(super) popovers: &'a Arc<Mutex<PopoverController>>,
}

pub(super) fn tick_primary_menubar_fullscreen(
    state: &mut PrimaryMenubarFsState,
    ctx: PrimaryMenubarFsCtx<'_>,
) -> bool {
    let hidden = ctx.runtime.tray_hidden_on_monitor(ctx.runtime.primary_monitor_id());
    let events = state.machine.update_with_show_delay(
        ctx.now_ms,
        hidden,
        ctx.mb_fs_exit_delay_ms,
    );
    for event in events {
        handle_primary_menubar_fs_event(state, event, &ctx);
    }
    if hidden && !state.machine.is_transitioning() {
        tick_primary_menubar_fs_peek(state, &ctx);
    }
    state.peek.is_menubar_armed() || state.peek_hide_deadline_ms.is_some()
}

fn handle_primary_menubar_fs_event(
    state: &mut PrimaryMenubarFsState,
    event: FullscreenTransitionEvent,
    ctx: &PrimaryMenubarFsCtx<'_>,
) {
    match event {
        FullscreenTransitionEvent::BeginHide => {
            state.peeking = false;
            state.peek_hide_deadline_ms = None;
            state.peek.reset();
            let pop_fs = Arc::clone(ctx.popovers);
            let rt_fs = Arc::clone(ctx.runtime);
            ctx.runtime.windows.popover_handle.update(move |pop_state, _| {
                if !rt_fs.is_dock_popover_open()
                    && let Ok(mut pop) = pop_fs.lock()
                {
                    pop.close_with_state(pop_state, &rt_fs);
                }
            });
            let menu_comp_ui = Arc::clone(ctx.menubar_compositor);
            ctx.runtime.windows.menubar_handle.update(move |mb_state, _| {
                let _stage = enter_ui_stage(UiStage::WindowLifecycle);
                mb_state.set_fullscreen_hidden(true);
                if let Ok(mut comp) = menu_comp_ui.lock() {
                    comp.begin_fullscreen_hide();
                }
            });
        }
        FullscreenTransitionEvent::FinishHide => {
            let menu_comp_ui = Arc::clone(ctx.menubar_compositor);
            ctx.runtime.windows.menubar_handle.update_if(move |_state, _| {
                let _stage = enter_ui_stage(UiStage::WindowLifecycle);
                if let Ok(mut comp) = menu_comp_ui.lock() {
                    comp.finish_fullscreen_hide();
                }
                false
            });
        }
        FullscreenTransitionEvent::BeginShow => {
            state.peek.reset();
            state.peeking = false;
            state.peek_hide_deadline_ms = None;
            let reduce_motion = ctx.runtime.effective_reduce_motion();
            let menu_comp_ui = Arc::clone(ctx.menubar_compositor);
            ctx.runtime.windows.menubar_handle.update(move |mb_state, _| {
                let _stage = enter_ui_stage(UiStage::WindowLifecycle);
                if let Ok(mut comp) = menu_comp_ui.lock() {
                    comp.begin_fullscreen_show_animated(reduce_motion);
                }
                mb_state.set_fullscreen_hidden(false);
            });
        }
        FullscreenTransitionEvent::FinishShow => {
            let menu_comp_ui = Arc::clone(ctx.menubar_compositor);
            ctx.runtime.windows.menubar_handle.update_if(move |_state, _| {
                let _stage = enter_ui_stage(UiStage::WindowLifecycle);
                if let Ok(mut comp) = menu_comp_ui.lock() {
                    comp.finish_fullscreen_show();
                }
                false
            });
        }
    }
}

fn tick_primary_menubar_fs_peek(state: &mut PrimaryMenubarFsState, ctx: &PrimaryMenubarFsCtx<'_>) {
    let monitor = ctx.layout.monitor_bounds_px();
    let primary_scale = (ctx.layout.scale as f32).max(0.5);
    let primary_hmon = ctx.runtime.primary_monitor_id();
    let suppress_edge_peek = ctx.game_monitor == Some(primary_hmon);
    let has_covering_window = ctx
        .runtime
        .has_top_covering_window_on_monitor(primary_hmon);
    let right_guard_dip = if !state.peeking && has_covering_window {
        MENU_PEEK_CAPTION_GUARD_RIGHT_DIP
    } else {
        0.0
    };
    let island_excl = (!state.peeking)
        .then(|| ctx.runtime.island_top_edge_exclusion_x_px(primary_hmon))
        .flatten();
    let in_island_wake_zone = island_excl.is_some_and(|(ex_l, ex_r)| {
        ctx.cursor_opt.is_some_and(|(cx, _)| cx >= ex_l && cx < ex_r)
    });
    let cursor_at_top_2dip = !suppress_edge_peek
        && !in_island_wake_zone
        && !ctx.mouse_button_down
        && ctx.cursor_opt.is_some_and(|pt| {
            is_cursor_at_top_wake_edge_with_right_guard(
                pt,
                monitor.left,
                monitor.right,
                monitor.top,
                primary_scale,
                right_guard_dip,
            )
        });
    let cursor_in_menubar = !suppress_edge_peek
        && state.peeking
        && ctx.cursor_opt.is_some_and(|(cx, cy)| {
            cx >= monitor.left
                && cx < monitor.right
                && cy >= monitor.top
                && cy <= monitor.top + ctx.layout.menubar_height_px() + 4
        });
    let primary_popover_open = ctx.runtime.is_menubar_popover_open()
        && (primary_hmon == 0 || ctx.runtime.active_focus_monitor() == primary_hmon);
    let show = if suppress_edge_peek && !primary_popover_open {
        state.peek.reset();
        false
    } else {
        let (activation, hide) = tray_peek_delays(ctx.runtime);
        let peek_dec = state.peek.update_menubar(
            FullscreenOverlayPeekInput {
                now_ms: ctx.now_ms,
                is_fullscreen: true,
                cursor_at_top_2dip,
                cursor_in_menubar,
                menubar_popover_open: primary_popover_open,
                cursor_at_bottom_4dip: false,
                cursor_in_dock: false,
                dock_popover_open: false,
                dock_autohide_delay_ms: ctx.wake_dwell_ms,
            },
            activation,
            hide,
        );
        peek_dec.show_menubar_overlay
    };
    if show == state.peeking {
        if !state.peeking
            && let Some(deadline) = state.peek_hide_deadline_ms
            && ctx.now_ms >= deadline
        {
            state.peek_hide_deadline_ms = None;
            let mc_ui = Arc::clone(ctx.menubar_compositor);
            ctx.runtime.windows.menubar_handle.update_if(move |_state, _| {
                if let Ok(mut comp) = mc_ui.lock() {
                    comp.finish_fullscreen_hide();
                }
                false
            });
        }
        return;
    }
    state.peeking = show;
    let reduce_motion = ctx.runtime.effective_reduce_motion();
    let mb_hwnd = ctx.runtime.menubar_hwnd();
    let mc_ui = Arc::clone(ctx.menubar_compositor);
    if show {
        state.peek_hide_deadline_ms = None;
        ctx.runtime.windows.menubar_handle.update(move |mb_state, _| {
            if let Ok(mut comp) = mc_ui.lock() {
                comp.begin_fullscreen_show_animated(reduce_motion);
            }
            mb_state.set_fullscreen_hidden(false);
            if mb_hwnd != 0 {
                let _ = ensure_menubar_overlay_topmost_interactive(mb_hwnd);
            }
        });
    } else if reduce_motion {
        state.peek_hide_deadline_ms = None;
        ctx.runtime.windows.menubar_handle.update(move |mb_state, _| {
            mb_state.set_fullscreen_hidden(true);
            if let Ok(mut comp) = mc_ui.lock() {
                comp.finish_fullscreen_hide();
            }
        });
    } else {
        state.peek_hide_deadline_ms = Some(
            ctx.now_ms
                .saturating_add(shell_win32::FULLSCREEN_SLIDE_SETTLE_MS),
        );
        ctx.runtime.windows.menubar_handle.update(move |mb_state, _| {
            mb_state.set_fullscreen_hidden(true);
        });
    }
}

pub(super) struct SecondaryMenubarsFsCtx<'a> {
    pub(super) now_ms: u64,
    pub(super) modes_refreshed: bool,
    pub(super) game_monitor: Option<isize>,
    pub(super) cached_primary_mode: MonitorWindowMode,
    pub(super) cached_monitor_modes: &'a BTreeMap<isize, MonitorWindowMode>,
    pub(super) mb_fs_exit_delay_ms: u64,
    pub(super) wake_dwell_ms: u64,
    pub(super) cursor_opt: Option<(i32, i32)>,
    pub(super) mouse_button_down: bool,
    pub(super) runtime: &'a Arc<ShellRuntime>,
    pub(super) secondary_menubar_host: &'a Arc<Mutex<SecondaryMenuBarHost>>,
}

pub(super) fn tick_secondary_menubars_fullscreen(ctx: SecondaryMenubarsFsCtx<'_>) -> bool {
    let mut any_active_motion = false;
    let sec_menubars = ctx
        .secondary_menubar_host
        .try_lock()
        .map(|h| h.snapshot_instances())
        .unwrap_or_default();

    for (sec_rt, sec_comp) in &sec_menubars {
        let sec_mode = ctx
            .cached_monitor_modes
            .get(&sec_rt.hmonitor)
            .copied()
            .unwrap_or(MonitorWindowMode::NormalFloating);
        let sec_fs = ctx.runtime.tray_hidden_on_monitor(sec_rt.hmonitor);

        if ctx.modes_refreshed {
            sync_secondary_menubar_backdrop(
                sec_rt,
                sec_comp,
                ctx.cached_primary_mode,
                sec_mode,
                ctx.runtime.effective_reduce_transparency(),
            );
        }

        let (fs_events, sec_has_delayed_show) = {
            let mut fsm = sec_rt.fs_machine.lock().unwrap_or_else(|e| e.into_inner());
            let evs = fsm.update_with_show_delay(ctx.now_ms, sec_fs, ctx.mb_fs_exit_delay_ms);
            (evs, fsm.has_delayed_show() || fsm.is_transitioning())
        };
        if sec_has_delayed_show {
            any_active_motion = true;
        }
        for ev in fs_events {
            handle_secondary_menubar_fs_event(sec_rt, sec_comp, ev);
        }

        let sec_target_fs = sec_rt
            .fs_machine
            .lock()
            .map(|m| m.target_fullscreen())
            .unwrap_or(false);
        if sec_fs || sec_target_fs {
            let transitioning = sec_rt
                .fs_machine
                .lock()
                .map(|m| m.is_transitioning())
                .unwrap_or(false);
            if sec_fs
                && !transitioning
                && tick_secondary_menubar_fs_peek(sec_rt, sec_comp, &ctx)
            {
                any_active_motion = true;
            }
        }
    }
    any_active_motion
}

fn sync_secondary_menubar_backdrop(
    sec_rt: &Arc<SecondaryMenuBarRuntime>,
    sec_comp: &Arc<Mutex<MenuBarCompositorState>>,
    primary_mode: MonitorWindowMode,
    sec_mode: MonitorWindowMode,
    reduce_transparency: bool,
) {
    let desired_mode = resolve_menubar_backdrop_mode(primary_mode, sec_mode, reduce_transparency);
    if desired_mode == sec_rt.current_backdrop_mode() {
        return;
    }
    sec_rt.set_backdrop_mode(desired_mode);
    sec_rt.app_handle.update_if(move |state, _| {
        if state.backdrop_mode != desired_mode {
            state.backdrop_mode = desired_mode;
            true
        } else {
            false
        }
    });
    if let Ok(c) = sec_comp.lock() {
        let _ = c.post_state_updated();
    }
    sec_rt.app_handle.wake();
}

fn handle_secondary_menubar_fs_event(
    sec_rt: &Arc<SecondaryMenuBarRuntime>,
    sec_comp: &Arc<Mutex<MenuBarCompositorState>>,
    ev: FullscreenTransitionEvent,
) {
    match ev {
        FullscreenTransitionEvent::BeginHide => {
            sec_rt.fullscreen_active.store(true, Ordering::Release);
            sec_rt.fullscreen_peeking.store(false, Ordering::Release);
            sec_rt.peek_hide_deadline_ms.store(0, Ordering::Release);
            if let Ok(mut pk) = sec_rt.fs_peek.lock() {
                pk.reset();
            }
            let comp_ui = Arc::clone(sec_comp);
            sec_rt.app_handle.update(move |state, _| {
                state.set_fullscreen_hidden(true);
                if let Ok(mut c) = comp_ui.lock() {
                    c.begin_fullscreen_hide();
                }
            });
        }
        FullscreenTransitionEvent::FinishHide => {
            let comp_ui = Arc::clone(sec_comp);
            sec_rt.app_handle.update_if(move |_, _| {
                if let Ok(mut c) = comp_ui.lock() {
                    c.finish_fullscreen_hide();
                }
                false
            });
        }
        FullscreenTransitionEvent::BeginShow => {
            sec_rt.fullscreen_active.store(false, Ordering::Release);
            sec_rt.fullscreen_peeking.store(false, Ordering::Release);
            sec_rt.peek_hide_deadline_ms.store(0, Ordering::Release);
            if let Ok(mut pk) = sec_rt.fs_peek.lock() {
                pk.reset();
            }
            let comp_ui = Arc::clone(sec_comp);
            sec_rt.app_handle.update(move |state, _| {
                if let Ok(mut c) = comp_ui.lock() {
                    c.begin_fullscreen_show();
                }
                state.set_fullscreen_hidden(false);
            });
        }
        FullscreenTransitionEvent::FinishShow => {
            let comp_ui = Arc::clone(sec_comp);
            sec_rt.app_handle.update_if(move |_, _| {
                if let Ok(mut c) = comp_ui.lock() {
                    c.finish_fullscreen_show();
                }
                false
            });
        }
    }
}

fn tick_secondary_menubar_fs_peek(
    sec_rt: &Arc<SecondaryMenuBarRuntime>,
    sec_comp: &Arc<Mutex<MenuBarCompositorState>>,
    ctx: &SecondaryMenubarsFsCtx<'_>,
) -> bool {
    let sec_layout = sec_rt.current_layout();
    let sec_mon = sec_layout.monitor_bounds_px();
    let sec_scale = (sec_layout.scale as f32).max(0.5);
    let prev_peek = sec_rt.fullscreen_peeking.load(Ordering::Acquire);
    let suppress_edge_peek = ctx.game_monitor == Some(sec_rt.hmonitor);
    let has_covering_window = ctx
        .runtime
        .has_top_covering_window_on_monitor(sec_rt.hmonitor);
    let right_guard_dip = if !prev_peek && has_covering_window {
        MENU_PEEK_CAPTION_GUARD_RIGHT_DIP
    } else {
        0.0
    };
    let island_excl = (!prev_peek)
        .then(|| ctx.runtime.island_top_edge_exclusion_x_px(sec_rt.hmonitor))
        .flatten();
    let in_island_wake_zone = island_excl.is_some_and(|(ex_l, ex_r)| {
        ctx.cursor_opt.is_some_and(|(cx, _)| cx >= ex_l && cx < ex_r)
    });
    let at_top_2dip = !suppress_edge_peek
        && !in_island_wake_zone
        && !ctx.mouse_button_down
        && ctx.cursor_opt.is_some_and(|pt| {
            is_cursor_at_top_wake_edge_with_right_guard(
                pt,
                sec_mon.left,
                sec_mon.right,
                sec_mon.top,
                sec_scale,
                right_guard_dip,
            )
        });
    let in_mb = !suppress_edge_peek
        && prev_peek
        && ctx.cursor_opt.is_some_and(|(cx, cy)| {
            cx >= sec_mon.left
                && cx < sec_mon.right
                && cy >= sec_mon.top
                && cy <= sec_mon.top + sec_layout.menubar_height_px() + 4
        });
    let sec_popover_open = ctx.runtime.is_menubar_popover_open()
        && ctx.runtime.active_focus_monitor() == sec_rt.hmonitor;
    let show = if suppress_edge_peek && !sec_popover_open {
        sec_rt
            .fs_peek
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reset();
        false
    } else {
        let (activation, hide) = tray_peek_delays(ctx.runtime);
        let peek_dec = sec_rt
            .fs_peek
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .update_menubar(
                FullscreenOverlayPeekInput {
                    now_ms: ctx.now_ms,
                    is_fullscreen: true,
                    cursor_at_top_2dip: at_top_2dip,
                    cursor_in_menubar: in_mb,
                    menubar_popover_open: sec_popover_open,
                    cursor_at_bottom_4dip: false,
                    cursor_in_dock: false,
                    dock_popover_open: false,
                    dock_autohide_delay_ms: ctx.wake_dwell_ms,
                },
                activation,
                hide,
            );
        peek_dec.show_menubar_overlay
    };
    if show != prev_peek {
        sec_rt.fullscreen_peeking.store(show, Ordering::Release);
        let reduce_motion = ctx.runtime.effective_reduce_motion();
        let comp_ui = Arc::clone(sec_comp);
        let sec_hwnd = sec_rt.menubar_hwnd.load(Ordering::Acquire);
        if show {
            sec_rt.peek_hide_deadline_ms.store(0, Ordering::Release);
            sec_rt.app_handle.update(move |state, _| {
                if let Ok(mut c) = comp_ui.lock() {
                    c.begin_fullscreen_show_animated(reduce_motion);
                }
                state.set_fullscreen_hidden(false);
                if sec_hwnd != 0 {
                    let _ = ensure_menubar_overlay_topmost_interactive(sec_hwnd);
                }
            });
        } else if reduce_motion {
            sec_rt.peek_hide_deadline_ms.store(0, Ordering::Release);
            sec_rt.app_handle.update(move |state, _| {
                state.set_fullscreen_hidden(true);
                if let Ok(mut c) = comp_ui.lock() {
                    c.finish_fullscreen_hide();
                }
            });
        } else {
            let deadline = ctx
                .now_ms
                .saturating_add(shell_win32::FULLSCREEN_SLIDE_SETTLE_MS)
                .max(1);
            sec_rt
                .peek_hide_deadline_ms
                .store(deadline, Ordering::Release);
            sec_rt.app_handle.update(move |state, _| {
                state.set_fullscreen_hidden(true);
            });
        }
    } else if !prev_peek {
        let deadline = sec_rt.peek_hide_deadline_ms.load(Ordering::Acquire);
        if deadline != 0 && ctx.now_ms >= deadline {
            sec_rt.peek_hide_deadline_ms.store(0, Ordering::Release);
            let comp_ui = Arc::clone(sec_comp);
            sec_rt.app_handle.update_if(move |_, _| {
                if let Ok(mut c) = comp_ui.lock() {
                    c.finish_fullscreen_hide();
                }
                false
            });
        }
    }
    sec_rt.fullscreen_peeking.load(Ordering::Acquire)
        || at_top_2dip
        || sec_rt.peek_hide_deadline_ms.load(Ordering::Acquire) != 0
}
