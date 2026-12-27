//! `PopoverController` show/toggle transitions, tooltip scheduling, and live HWND presentation.

use std::sync::{Arc, Mutex, Weak};

use shell_compositor::{
    MonitorBoundsPx, OutsideClickDismissGuard, PopoverAnchor, RectPx, compute_popover_rect_px,
    expand_card_rect_with_shadow_margin_px, get_primary_monitor_bounds_px, is_alt_key_down,
    show_popover_window_with_margin,
};
use shell_ui::{
    MENUBAR_HEIGHT_DIP, MenuBarTriggerKind, MenuSubmenuSide,
    POPOVER_SUBMENU_GAP_DIP, PopoverContent, compute_max_submenu_width_dip,
    compute_popover_size_dip, popover_corner_radius_dip,
};
use shell_win32::{PopoverToggleDecision, decide_toggle_transition};

use crate::state::ShellRuntime;
use crate::watchdog::{UiStage, enter_ui_stage};

use super::super::control_center::build_about_pc_state;
use super::super::volume_hud::VolumeHudController;
use super::mist::{
    CenterMist, UnlockedMistAction, execute_present_unlocked, keep_center_mist_behind_popover,
};
use super::monitor_context::PopoverMonitorContext;
use super::source::ActivePopoverSource;
use super::state::{
    PendingPopoverShow, PopoverClosePlan, PopoverController, execute_close_plan_unlocked,
};

fn compute_submenu_side_for_content(
    content: &PopoverContent,
    pre_monitor: MonitorBoundsPx,
    parent_card_rect_px: RectPx,
    pre_scale: f32,
) -> MenuSubmenuSide {
    let max_sub_w = compute_max_submenu_width_dip(content);
    if max_sub_w > 0.0 {
        let right_avail_dip = (pre_monitor.right - parent_card_rect_px.right) as f32 / pre_scale;
        let left_avail_dip = (parent_card_rect_px.left - pre_monitor.left) as f32 / pre_scale;
        if right_avail_dip < max_sub_w + POPOVER_SUBMENU_GAP_DIP + 4.0
            && left_avail_dip > right_avail_dip
        {
            MenuSubmenuSide::Left
        } else {
            MenuSubmenuSide::Right
        }
    } else {
        MenuSubmenuSide::Right
    }
}

#[allow(clippy::too_many_arguments)]
fn push_popover_state_content(
    state: Option<&mut shell_ui::PopoverState>,
    runtime: &ShellRuntime,
    content: PopoverContent,
    animate_entrance: bool,
    shadow_margin: f32,
    submenu_side: MenuSubmenuSide,
    active_alt: bool,
    force_frosted: bool,
    host_backdrop_unavailable: bool,
) {
    let active_locale = runtime.locale();
    let active_rm = runtime.effective_reduce_motion();
    let active_rt = runtime.effective_reduce_transparency();
    let active_cfg = runtime.current_motion_config();
    let is_headless = runtime.is_headless;
    let active_dark = runtime.effective_dark_theme();
    let low_cost_igpu = runtime.is_low_cost_igpu();
    let (frosted, glass_tinted, blur_percent) = {
        let store = runtime
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let s = store.settings();
        (
            s.preferences.frosted,
            s.glass_style == shell_win32::dock_store::GlassStyle::Tinted,
            s.preferences.blur,
        )
    };
    let apply_common = move |state: &mut shell_ui::PopoverState| {
        state.set_locale(active_locale);
        if !is_headless {
            state.dark = active_dark;
        }
        state.frosted = frosted;
        state.force_frosted = force_frosted;
        state.glass_tinted = glass_tinted;
        state.blur_percent = blur_percent;
        state.set_low_cost_igpu(low_cost_igpu);
        state.set_host_backdrop_unavailable(host_backdrop_unavailable);
        state.set_motion_config(active_cfg);
        state.set_reduce_motion(active_rm);
        state.set_reduce_transparency(active_rt);
        state.set_option_alt_held(active_alt);
        state.set_shadow_margin_dip(shadow_margin);
        state.set_submenu_side(submenu_side);
        if animate_entrance {
            state.open(content);
        } else {
            state.switch_content(content);
        }
    };
    if let Some(state) = state {
        apply_common(state);
    } else {
        runtime.windows.popover_handle.update(move |state, _| {
            apply_common(state);
        });
    }
}

fn sync_menubar_active_trigger(
    runtime: &ShellRuntime,
    monitor_ctx: Option<PopoverMonitorContext>,
    menubar_trigger: Option<MenuBarTriggerKind>,
    tray_overflow_open: bool,
) {
    let active_mon_id = monitor_ctx
        .map(|c| c.monitor_id)
        .unwrap_or_else(|| runtime.primary_monitor_id());
    runtime.broadcast_to_all_menubars_if(move |state| {
        let on_mon =
            state.monitor_id == active_mon_id || (active_mon_id == 0 && state.monitor_id == 0);
        let desired = on_mon.then_some(menubar_trigger).flatten();
        let desired_coll = on_mon && tray_overflow_open;
        let changed =
            state.active_trigger != desired || state.tray_collection_open != desired_coll;
        state.active_trigger = desired;
        state.tray_collection_open = desired_coll;
        changed
    });
}

fn hide_volume_hud_weak(hud_weak: Option<Weak<Mutex<VolumeHudController>>>) {
    if let Some(weak) = hud_weak
        && let Some(hud_arc) = weak.upgrade()
        && let Ok(mut hud) = hud_arc.lock()
    {
        hud.hide();
    }
}

struct ShowContentPlan {
    old_guard: Option<OutsideClickDismissGuard>,
    hide_volume_hud: Option<Weak<Mutex<VolumeHudController>>>,
    live_pending: Option<PendingPopoverShow>,
}

fn sync_runtime_open_flags(runtime: &ShellRuntime, source: &ActivePopoverSource) -> bool {
    let is_cc = matches!(
        source,
        ActivePopoverSource::MenuBar(MenuBarTriggerKind::ControlCenter)
    );
    let is_net_menu = matches!(
        source,
        ActivePopoverSource::MenuBar(MenuBarTriggerKind::Network)
    );
    let is_nc = matches!(
        source,
        ActivePopoverSource::MenuBar(MenuBarTriggerKind::Clock)
    );
    let is_battery = matches!(
        source,
        ActivePopoverSource::MenuBar(MenuBarTriggerKind::Battery)
    );
    let is_ime = matches!(
        source,
        ActivePopoverSource::MenuBar(MenuBarTriggerKind::Ime)
    );
    let is_dock_popover = source.is_dock_popover();
    runtime.set_popover_open(true, is_dock_popover);
    if is_dock_popover {
        runtime.wake_dock_surface();
    }
    runtime.set_menubar_popover_open(source.menubar_trigger_kind().is_some());
    runtime.set_control_center_open(is_cc);
    runtime.set_network_menu_open(is_net_menu);
    runtime.set_notification_center_open(is_nc);
    runtime.set_battery_popover_open(is_battery);
    runtime.set_ime_popover_open(is_ime);
    runtime.set_window_fan_open(source.is_window_fan());
    runtime.set_tray_overflow_open(source.is_tray_overflow());
    is_cc || is_nc || is_net_menu || is_battery || is_ime
}

impl PopoverController {
    /// Opens or toggles a popover anchored at `anchor` with `content` strictly on pointer-down
    /// (`WM_LBUTTONDOWN` for MenuBar triggers) or context menu trigger.
    ///
    /// If `source` matches the currently open `active_source` (and was not just switched via
    /// Hover-to-Switch within the click grace window), closes the popover (Toggle Off) and marks
    /// `consumed_toggle = true` for that press cycle (never reopening on `WM_LBUTTONUP`).
    #[allow(dead_code)]
    pub fn open_or_toggle(
        &mut self,
        source: ActivePopoverSource,
        anchor: PopoverAnchor,
        content: PopoverContent,
        runtime: &Arc<ShellRuntime>,
        self_arc: &Arc<Mutex<Self>>,
    ) {
        self.open_or_toggle_on_monitor(source, anchor, None, content, runtime, self_arc);
    }

    /// Lock-free variant of [`Self::open_or_toggle_on_monitor`]: drops `Mutex<PopoverController>`
    /// before executing Win32 `SendMessageTimeoutW`, `SetWindowPos`, `CreateWindowExW`,
    /// `DestroyWindow`, and `OutsideClickDismissGuard` start/drop.
    pub fn open_or_toggle_on_monitor_arc(
        popovers: &Arc<Mutex<Self>>,
        source: ActivePopoverSource,
        anchor: PopoverAnchor,
        monitor_ctx: Option<PopoverMonitorContext>,
        content: PopoverContent,
        runtime: &Arc<ShellRuntime>,
    ) -> Option<MenuBarTriggerKind> {
        enum Decision {
            KeepOpen(Option<MenuBarTriggerKind>),
            ToggleOff(Box<PopoverClosePlan>),
            Open(Box<ShowContentPlan>),
        }
        let decision = {
            let Ok(mut ctrl) = popovers.lock() else {
                return None;
            };
            let hover_elapsed_ms = ctrl
                .last_hover_switch_at
                .map(|t| t.elapsed().as_millis() as u64);
            match decide_toggle_transition(ctrl.active_source.as_ref(), &source, hover_elapsed_ms) {
                PopoverToggleDecision::KeepOpenAfterHoverSwitch => {
                    ctrl.last_hover_switch_at = None;
                    ctrl.consumed_toggle = false;
                    Decision::KeepOpen(ctrl.active_menubar_trigger())
                }
                PopoverToggleDecision::ToggleOff => {
                    let plan = ctrl.prepare_close_plan(runtime, false, false, false, true);
                    ctrl.consumed_toggle = true;
                    Decision::ToggleOff(Box::new(plan))
                }
                PopoverToggleDecision::Open => {
                    ctrl.last_hover_switch_at = None;
                    ctrl.consumed_toggle = false;
                    let animate = ctrl
                        .active_source
                        .as_ref()
                        .is_none_or(ActivePopoverSource::is_tooltip);
                    let plan = ctrl.prepare_show_content(
                        None,
                        source,
                        anchor,
                        monitor_ctx,
                        content,
                        animate,
                        true,
                        runtime,
                    );
                    Decision::Open(Box::new(plan))
                }
            }
        };

        match decision {
            Decision::KeepOpen(kind) => kind,
            Decision::ToggleOff(plan) => {
                execute_close_plan_unlocked(*plan, Some(popovers), None, runtime);
                None
            }
            Decision::Open(plan) => {
                Self::finish_show_content_plan_arc(popovers, *plan, runtime);
                popovers
                    .lock()
                    .ok()
                    .and_then(|ctrl| ctrl.active_menubar_trigger())
            }
        }
    }

    /// Lock-free MenuBar Hover-to-Switch entry point: switches an already-open MenuBar popover
    /// in-place while running Win32 presentation and dismiss-guard updates outside the mutex.
    pub(crate) fn switch_menubar_menu_in_place_arc(
        popovers: &Arc<Mutex<Self>>,
        target_kind: MenuBarTriggerKind,
        anchor: PopoverAnchor,
        monitor_ctx: Option<PopoverMonitorContext>,
        content: PopoverContent,
        runtime: &Arc<ShellRuntime>,
    ) -> Option<MenuBarTriggerKind> {
        let plan = {
            let Ok(mut ctrl) = popovers.lock() else {
                return None;
            };
            if ctrl.active_menubar_trigger().is_none()
                || ctrl.active_menubar_trigger() == Some(target_kind)
            {
                return None;
            }
            ctrl.last_hover_switch_at = None;
            ctrl.prepare_show_content(
                None,
                ActivePopoverSource::MenuBar(target_kind),
                anchor,
                monitor_ctx,
                content,
                false,
                true,
                runtime,
            )
        };
        Self::finish_show_content_plan_arc(popovers, plan, runtime);
        Some(target_kind)
    }

    fn finish_show_content_plan_arc(
        popovers: &Arc<Mutex<Self>>,
        plan: ShowContentPlan,
        runtime: &Arc<ShellRuntime>,
    ) {
        drop(plan.old_guard);
        hide_volume_hud_weak(plan.hide_volume_hud);
        if let Some(pending) = plan.live_pending {
            runtime.windows.popover_handle.show();
            Self::present_on_live_hwnd_arc(popovers, pending, false, runtime);
        }
    }

    /// Monitor-aware variant of [`Self::open_or_toggle`] anchoring Dock popovers onto a specific
    /// monitor's bounds and DPI scale (supporting mixed-DPI multi-monitor secondary Docks).
    pub fn open_or_toggle_on_monitor(
        &mut self,
        source: ActivePopoverSource,
        anchor: PopoverAnchor,
        monitor_ctx: Option<PopoverMonitorContext>,
        content: PopoverContent,
        runtime: &Arc<ShellRuntime>,
        self_arc: &Arc<Mutex<Self>>,
    ) {
        let hover_elapsed_ms = self
            .last_hover_switch_at
            .map(|t| t.elapsed().as_millis() as u64);
        match decide_toggle_transition(self.active_source.as_ref(), &source, hover_elapsed_ms) {
            PopoverToggleDecision::KeepOpenAfterHoverSwitch => {
                self.last_hover_switch_at = None;
                self.consumed_toggle = false;
            }
            PopoverToggleDecision::ToggleOff => {
                self.close(runtime);
                self.consumed_toggle = true;
            }
            PopoverToggleDecision::Open => {
                self.last_hover_switch_at = None;
                self.consumed_toggle = false;
                let animate = self
                    .active_source
                    .as_ref()
                    .is_none_or(ActivePopoverSource::is_tooltip);
                self.show_content_on_monitor(
                    source,
                    anchor,
                    monitor_ctx,
                    content,
                    animate,
                    true,
                    runtime,
                    self_arc,
                );
            }
        }
    }

    /// Shows a lightweight tray tooltip bubble below a MenuBar system tray icon without overriding
    /// any open MenuBar menu, Control Center, or Dock context menu.
    #[allow(dead_code)]
    pub fn show_tray_tooltip(
        &mut self,
        tray_id: String,
        tooltip: String,
        anchor_x_dip: f32,
        runtime: &Arc<ShellRuntime>,
        self_arc: &Arc<Mutex<Self>>,
    ) {
        self.show_tray_tooltip_on_monitor(tray_id, tooltip, anchor_x_dip, None, runtime, self_arc);
    }

    /// Monitor-aware variant of [`Self::show_tray_tooltip`].
    pub fn show_tray_tooltip_on_monitor(
        &mut self,
        tray_id: String,
        tooltip: String,
        anchor_x_dip: f32,
        monitor_ctx: Option<PopoverMonitorContext>,
        runtime: &Arc<ShellRuntime>,
        self_arc: &Arc<Mutex<Self>>,
    ) {
        let trimmed = tooltip.trim();
        if trimmed.is_empty() {
            self.close_tooltip_only(runtime);
            return;
        }
        if let Some(ref active) = self.active_source {
            if !active.is_tooltip() {
                return;
            }
            if *active == ActivePopoverSource::TrayTooltip(tray_id.clone())
                && self.last_monitor_ctx.map(|c| c.monitor_id)
                    == monitor_ctx.map(|c| c.monitor_id)
                && self
                    .active_content
                    .as_ref()
                    .is_some_and(|c| matches!(c, PopoverContent::Tooltip(prev) if prev == trimmed))
            {
                return;
            }
        }
        let content = PopoverContent::Tooltip(trimmed.to_string());
        let (tip_w, _) = compute_popover_size_dip(&content);
        let anchor = PopoverAnchor::BelowMenuBar {
            anchor_x_dip: (anchor_x_dip - tip_w * 0.5).max(6.0),
            menubar_height_dip: MENUBAR_HEIGHT_DIP,
        };
        if self.hwnd != 0 {
            let expected_tip_gen = self.tooltip_generation;
            let self_weak: Weak<Mutex<Self>> = Arc::downgrade(self_arc);
            let rt_ui = Arc::clone(runtime);
            let source = ActivePopoverSource::TrayTooltip(tray_id);
            let was_visible = self.active_source.is_some();
            runtime.windows.popover_handle.update(move |state, _| {
                let Some(ctrl_arc) = self_weak.upgrade() else {
                    return;
                };
                let plan = {
                    let Ok(mut ctrl) = ctrl_arc.lock() else {
                        return;
                    };
                    if ctrl.tooltip_generation != expected_tip_gen {
                        return;
                    }
                    if let Some(ref active) = ctrl.active_source
                        && !active.is_tooltip()
                    {
                        return;
                    }
                    if was_visible && ctrl.active_source.is_none() {
                        return;
                    }
                    let animate = ctrl.active_source.is_none();
                    ctrl.prepare_show_content(
                        Some(state),
                        source,
                        anchor,
                        monitor_ctx,
                        content,
                        animate,
                        false,
                        &rt_ui,
                    )
                };
                Self::finish_show_content_plan_arc(&ctrl_arc, plan, &rt_ui);
            });
            return;
        }

        let animate = self.active_source.is_none();
        self.show_content_on_monitor(
            ActivePopoverSource::TrayTooltip(tray_id),
            anchor,
            monitor_ctx,
            content,
            animate,
            false,
            runtime,
            self_arc,
        );
    }

    /// Transitions the currently open popover in-place to the About This PC card.
    pub fn switch_to_about_pc(
        &mut self,
        runtime: &Arc<ShellRuntime>,
        self_arc: &Arc<Mutex<Self>>,
    ) {
        let anchor = self.last_anchor.unwrap_or(PopoverAnchor::BelowMenuBar {
            anchor_x_dip: 8.0,
            menubar_height_dip: MENUBAR_HEIGHT_DIP,
        });
        let content = PopoverContent::AboutPc(build_about_pc_state(runtime.locale(), runtime));
        self.show_content(
            ActivePopoverSource::AboutPc,
            anchor,
            content,
            true,
            true,
            runtime,
            self_arc,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn show_content(
        &mut self,
        source: ActivePopoverSource,
        anchor: PopoverAnchor,
        content: PopoverContent,
        animate_entrance: bool,
        needs_dismiss_guard: bool,
        runtime: &Arc<ShellRuntime>,
        self_arc: &Arc<Mutex<Self>>,
    ) {
        self.show_content_on_monitor(
            source,
            anchor,
            None,
            content,
            animate_entrance,
            needs_dismiss_guard,
            runtime,
            self_arc,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_content_on_monitor(
        &mut self,
        source: ActivePopoverSource,
        anchor: PopoverAnchor,
        monitor_ctx: Option<PopoverMonitorContext>,
        content: PopoverContent,
        animate_entrance: bool,
        needs_dismiss_guard: bool,
        runtime: &Arc<ShellRuntime>,
        self_arc: &Arc<Mutex<Self>>,
    ) {
        self.show_content_with_state(
            None,
            source,
            anchor,
            monitor_ctx,
            content,
            animate_entrance,
            needs_dismiss_guard,
            runtime,
            self_arc,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_show_content(
        &mut self,
        state: Option<&mut shell_ui::PopoverState>,
        source: ActivePopoverSource,
        anchor: PopoverAnchor,
        monitor_ctx: Option<PopoverMonitorContext>,
        content: PopoverContent,
        animate_entrance: bool,
        needs_dismiss_guard: bool,
        runtime: &Arc<ShellRuntime>,
    ) -> ShowContentPlan {
        let _stage = enter_ui_stage(UiStage::PopoverShow);
        self.deferred_release_at = None;
        runtime.set_tooltip_release_delay(None);
        self.consumed_toggle = false;
        self.last_outside_menubar_dismiss = None;

        // When Hover-to-Switch or in-place resize updates an already-open popover with an active
        // dismiss guard, reuse that guard in-place via `update_target` without tearing down and
        // respawning the low-level mouse/keyboard hook thread.
        let reuse_guard = needs_dismiss_guard
            && self.hwnd != 0
            && self
                .dismiss_guard
                .as_ref()
                .is_some_and(|g| !g.is_dismissed());
        let old_guard = if !reuse_guard {
            self.dismiss_generation = self.dismiss_generation.wrapping_add(1);
            self.dismiss_guard.take()
        } else {
            None
        };
        let expected_gen = self.dismiss_generation;

        let size_dip = compute_popover_size_dip(&content);
        let corner_radius_dip = popover_corner_radius_dip(&content);
        let menubar_trigger = source.menubar_trigger_kind();

        let active_alt = is_alt_key_down();
        runtime.set_option_alt_held(active_alt);
        let shadow_margin = self.shadow_margin(&content);
        let (pre_monitor, pre_scale) = monitor_ctx
            .map(|c| (c.monitor_bounds_px(), c.dpi_scale()))
            .unwrap_or_else(|| {
                if self.hwnd == 0 && !self.release_on_close {
                    let ctx = PopoverMonitorContext::primary(runtime);
                    (ctx.monitor_bounds_px(), ctx.dpi_scale())
                } else {
                    (
                        get_primary_monitor_bounds_px(),
                        (runtime.current_layout().scale as f32).max(0.5),
                    )
                }
            });
        let parent_card_rect_px = compute_popover_rect_px(anchor, size_dip, pre_monitor, pre_scale);
        let submenu_side =
            compute_submenu_side_for_content(&content, pre_monitor, parent_card_rect_px, pre_scale);
        let cached_content = content.clone();
        let backdrop_unavailable = !runtime.is_headless
            && (!shell_compositor::is_host_backdrop_supported() || self.backdrop_attach_failed);
        push_popover_state_content(
            state,
            runtime,
            content,
            animate_entrance,
            shadow_margin,
            submenu_side,
            active_alt,
            source.is_dock_context_menu(),
            backdrop_unavailable,
        );
        let is_tray_overflow = source.is_tray_overflow();
        sync_menubar_active_trigger(runtime, monitor_ctx, menubar_trigger, is_tray_overflow);

        let pending = PendingPopoverShow {
            source: source.clone(),
            anchor,
            monitor_ctx,
            size_dip,
            corner_radius_dip,
            needs_dismiss_guard,
            dismiss_generation: expected_gen,
        };

        let should_hide_hud = sync_runtime_open_flags(runtime, &source);
        let hide_volume_hud = should_hide_hud.then(|| self.volume_hud.clone()).flatten();
        self.active_source = Some(source);
        self.active_content = Some(cached_content);
        self.active_submenu_side = submenu_side;
        self.active_open_submenu = None;
        self.active_submenu_card_rect_px = None;
        self.active_parent_card_rect_px = Some(parent_card_rect_px);
        self.last_anchor = Some(anchor);
        self.last_monitor_ctx = monitor_ctx;

        if self.hwnd == 0 {
            self.queue_lazy_popover_show(
                pending,
                pre_monitor,
                pre_scale,
                shadow_margin,
                runtime,
            );
            return ShowContentPlan {
                old_guard,
                hide_volume_hud,
                live_pending: None,
            };
        }

        ShowContentPlan {
            old_guard,
            hide_volume_hud,
            live_pending: Some(pending),
        }
    }

    fn queue_lazy_popover_show(
        &mut self,
        pending: PendingPopoverShow,
        pre_monitor: MonitorBoundsPx,
        pre_scale: f32,
        shadow_margin: f32,
        runtime: &ShellRuntime,
    ) {
        let card_rect_px =
            compute_popover_rect_px(pending.anchor, pending.size_dip, pre_monitor, pre_scale);
        self.active_card_rect_px = Some(card_rect_px);
        if !self.release_on_close {
            let frame_dip = [
                card_rect_px.left as f32 / pre_scale,
                card_rect_px.top as f32 / pre_scale,
                pending.size_dip.0.max(1.0),
                pending.size_dip.1.max(1.0),
            ];
            runtime.windows.popover_handle.update(move |_, tx| {
                tx.instant();
                tx.set_window_frame(frame_dip);
            });
            runtime.windows.popover_handle.show();
            return;
        }
        let (outer_rect_px, _) =
            expand_card_rect_with_shadow_margin_px(card_rect_px, shadow_margin, pre_scale);
        self.pending_show = Some(pending);
        runtime
            .windows
            .popover_handle
            .set_position((outer_rect_px.left, outer_rect_px.top));
        runtime.windows.popover_handle.show();
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn show_content_with_state(
        &mut self,
        state: Option<&mut shell_ui::PopoverState>,
        source: ActivePopoverSource,
        anchor: PopoverAnchor,
        monitor_ctx: Option<PopoverMonitorContext>,
        content: PopoverContent,
        animate_entrance: bool,
        needs_dismiss_guard: bool,
        runtime: &Arc<ShellRuntime>,
        self_arc: &Arc<Mutex<Self>>,
    ) {
        let plan = self.prepare_show_content(
            state,
            source,
            anchor,
            monitor_ctx,
            content,
            animate_entrance,
            needs_dismiss_guard,
            runtime,
        );
        drop(plan.old_guard);
        hide_volume_hud_weak(plan.hide_volume_hud);
        if let Some(pending) = plan.live_pending {
            // Route show through `AppHandle` to cancel any pending queued `Hide` before revealing.
            runtime.windows.popover_handle.show();
            self.present_on_live_hwnd(pending, false, runtime, self_arc);
        }
    }

    pub(super) fn present_on_live_hwnd_arc(
        popovers: &Arc<Mutex<Self>>,
        pending: PendingPopoverShow,
        defer_mist_reveal: bool,
        runtime: &Arc<ShellRuntime>,
    ) {
        let expected_gen = pending.dismiss_generation;
        let Some(snap) = ({
            let Ok(mut ctrl) = popovers.lock() else {
                return;
            };
            if ctrl.hwnd == 0
                || ctrl.dismiss_generation != expected_gen
                || ctrl.active_source.is_none()
            {
                return;
            }
            Some(ctrl.snapshot_present_state())
        }) else {
            return;
        };

        let hwnd = snap.hwnd;
        let outcome = match execute_present_unlocked(snap, &pending, defer_mist_reveal, runtime) {
            Ok(out) => out,
            Err(backdrop) => {
                let backdrop = *backdrop;
                let stale = {
                    if let Ok(mut ctrl) = popovers.lock()
                        && ctrl.hwnd == hwnd
                        && ctrl.backdrop.is_none()
                    {
                        ctrl.backdrop = backdrop;
                        None
                    } else {
                        backdrop
                    }
                };
                drop(stale);
                Self::close_arc_with_opts(popovers, runtime, false, true);
                return;
            }
        };

        let (committed, old_mist, old_backdrop, post_mist_op) = {
            let Ok(mut ctrl) = popovers.lock() else {
                let new_mist = match outcome.mist_action {
                    UnlockedMistAction::InstallNew(m) => Some(*m),
                    _ => None,
                };
                drop(new_mist);
                drop(outcome.backdrop);
                return;
            };
            if ctrl.hwnd != hwnd
                || ctrl.dismiss_generation != expected_gen
                || ctrl.active_source.is_none()
            {
                let new_mist = match outcome.mist_action {
                    UnlockedMistAction::InstallNew(m) => Some(*m),
                    _ => None,
                };
                (false, new_mist, outcome.backdrop, None)
            } else {
                let cleanup = ctrl.commit_unlocked_present(
                    outcome,
                    &pending.source,
                    defer_mist_reveal,
                    runtime,
                );
                (
                    true,
                    cleanup.old_mist,
                    cleanup.old_backdrop,
                    cleanup.post_mist_op,
                )
            }
        };

        drop(old_mist);
        drop(old_backdrop);
        if !committed {
            return;
        }
        if let Some((mist_hwnd, bounds, needs_show)) = post_mist_op {
            if needs_show {
                match CenterMist::show_hwnd_behind(mist_hwnd, bounds, hwnd) {
                    Ok(()) => {
                        if let Ok(mut ctrl) = popovers.lock()
                            && ctrl.dismiss_generation == expected_gen
                            && let Some(mist) = ctrl.mist.as_mut()
                            && mist.hwnd() == mist_hwnd
                        {
                            mist.set_visible(true);
                        }
                    }
                    Err(err) => eprintln!("[shell-app] desktop mist: {err}"),
                }
            } else {
                keep_center_mist_behind_popover(mist_hwnd, hwnd);
            }
        }

        let dismiss_target = {
            popovers
                .lock()
                .ok()
                .and_then(|c| c.active_dismiss_target.clone())
        };
        if let Some(target) = dismiss_target {
            Self::install_or_update_dismiss_guard_arc(
                popovers,
                pending.needs_dismiss_guard,
                target,
                expected_gen,
                runtime,
            );
        }
    }

    pub(super) fn present_on_live_hwnd(
        &mut self,
        pending: PendingPopoverShow,
        defer_mist_reveal: bool,
        runtime: &Arc<ShellRuntime>,
        self_arc: &Arc<Mutex<Self>>,
    ) {
        if self.hwnd == 0 {
            return;
        }
        let hwnd = self.hwnd;
        let expected_gen = pending.dismiss_generation;
        let snap = self.snapshot_present_state();
        let outcome = match execute_present_unlocked(snap, &pending, defer_mist_reveal, runtime) {
            Ok(out) => out,
            Err(backdrop) => {
                self.backdrop = *backdrop;
                self.close_inner(runtime, false, true);
                return;
            }
        };
        let cleanup =
            self.commit_unlocked_present(outcome, &pending.source, defer_mist_reveal, runtime);
        drop(cleanup.old_mist);
        drop(cleanup.old_backdrop);
        if let Some((mist_hwnd, bounds, needs_show)) = cleanup.post_mist_op {
            if needs_show {
                if let Err(err) = CenterMist::show_hwnd_behind(mist_hwnd, bounds, hwnd) {
                    eprintln!("[shell-app] desktop mist: {err}");
                } else if let Some(mist) = self.mist.as_mut()
                    && mist.hwnd() == mist_hwnd
                {
                    mist.set_visible(true);
                }
            } else {
                keep_center_mist_behind_popover(mist_hwnd, hwnd);
            }
        }
        if let Some(target) = self.active_dismiss_target.clone() {
            self.install_or_update_dismiss_guard(
                pending.needs_dismiss_guard,
                target,
                expected_gen,
                runtime,
                self_arc,
            );
        }
    }

    /// Synchronizes an open Popover window's `HostBackdropController` and Liquid Glass capture
    /// immediately when OS `Reduce Transparency` or global surface style toggles.
    pub fn sync_reduce_transparency_backdrop(
        &mut self,
        reduce_transparency: bool,
        runtime: &ShellRuntime,
    ) {
        if self.hwnd == 0 || self.active_source.is_none() {
            return;
        }
        if self.sync_floating_backdrop(reduce_transparency, Some(runtime)) {
            return;
        }
        if self.active_open_submenu.is_some() {
            self.sync_submenu_geometry(self.active_open_submenu, runtime);
            return;
        }
        if reduce_transparency {
            self.stop_glass_capture(Some(runtime));
            if let Some(bd) = self.backdrop.as_mut() {
                let _ = bd.hide();
            }
            return;
        }
        let (Some(card_rect_px), Some(content)) =
            (self.active_card_rect_px, self.active_content.as_ref())
        else {
            return;
        };
        let scale = self.dpi_scale.max(0.5);
        let shadow_margin = self.shadow_margin(content);
        let (outer_rect_px, inner_card_client) =
            expand_card_rect_with_shadow_margin_px(card_rect_px, shadow_margin, scale);
        let card_offset_dip = (
            inner_card_client.left as f32 / scale,
            inner_card_client.top as f32 / scale,
        );
        let size_dip = compute_popover_size_dip(content);
        let radius_dip = popover_corner_radius_dip(content);
        let _ = show_popover_window_with_margin(
            self.hwnd,
            &mut self.backdrop,
            outer_rect_px,
            card_offset_dip,
            size_dip,
            radius_dip,
            scale,
        );
        self.sync_standard_popover_glass_capture(
            runtime,
            outer_rect_px,
            [
                card_rect_px.left,
                card_rect_px.top,
                card_rect_px.right,
                card_rect_px.bottom,
            ],
            reduce_transparency,
        );
    }
}
