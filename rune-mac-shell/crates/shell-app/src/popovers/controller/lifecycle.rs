//! `PopoverController` HWND lifecycle, subclass event hook, hide/release, and close paths.

use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use rune::WindowHandle;
use shell_compositor::{
    BackdropStyle, HostBackdropController, MenuSurfaceEvent, MenuSurfaceSubclass,
    configure_popover_window, get_hwnd_dpi_scale, hide_overlay_window,
};
use shell_win32::{
    DragTarget, MenuSessionEvent, MenuSessionState, is_debug_log_enabled, log_info,
    query_system_min_animate, query_system_reduce_motion,
};

use crate::state::ShellRuntime;
use crate::watchdog::{UiStage, enter_ui_stage};

use super::super::control_center::{
    finish_volume_slider_drag, volume_scalar_from_slider_rect_x_dip,
};
use super::source::{ActivePopoverSource, MENUBAR_NETWORK_TOOLTIP_ID, TOOLTIP_RELEASE_DEBOUNCE_MS};
use super::state::{
    PopoverClosePlan, PopoverController, ReleasedHwndResources, SliderRectDipSlot,
    execute_close_plan_unlocked, set_hwnd_keyboard_focusable,
};

fn handle_slider_mouse_down(
    hwnd: isize,
    client_x: i32,
    client_y: i32,
    rt_ev: &Arc<ShellRuntime>,
    pop_weak: &Weak<Mutex<PopoverController>>,
    sub_for_hook: &Weak<Mutex<MenuSurfaceSubclass>>,
    slider_cache: &SliderRectDipSlot,
) {
    if !rt_ev.is_control_center_open() || rt_ev.is_cc_floating_sheet_open() {
        return;
    }
    let eff_scale = get_hwnd_dpi_scale(hwnd).max(0.5);
    let win_x_dip = client_x as f32 / eff_scale;
    let win_y_dip = client_y as f32 / eff_scale;
    let rect_opt = *slider_cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((rx, ry, rw, rh)) = rect_opt
        && win_x_dip >= rx
        && win_x_dip <= rx + rw
        && win_y_dip >= ry
        && win_y_dip <= ry + rh
    {
        let scalar = volume_scalar_from_slider_rect_x_dip((rx, ry, rw, rh), win_x_dip);
        let _ = rt_ev.handle_menu_session(MenuSessionEvent::BeginDrag {
            target: DragTarget::VolumeSlider,
        });
        if let Some(pop_arc) = pop_weak.upgrade()
            && let Ok(pop) = pop_arc.try_lock()
        {
            pop.sync_dismiss_guard_paused(rt_ev);
        }
        if let Some(sub_up) = sub_for_hook.upgrade()
            && let Ok(sub_locked) = sub_up.lock()
            && let Err(err) = sub_locked.begin_drag_capture()
        {
            eprintln!("[shell-app] Popover begin_drag_capture failed: {err}");
        }
        rt_ev.windows.popover_handle.update(move |st, _| {
            st.set_active_slider_drag(true);
        });
        rt_ev.apply_user_volume_input(scalar, true);
    }
}

fn handle_slider_mouse_move(
    hwnd: isize,
    client_x: i32,
    left_button_down: bool,
    rt_ev: &Arc<ShellRuntime>,
    pop_weak: &Weak<Mutex<PopoverController>>,
    sub_for_hook: &Weak<Mutex<MenuSurfaceSubclass>>,
    slider_cache: &SliderRectDipSlot,
) {
    if rt_ev.menu_session_active_drag() == Some(DragTarget::VolumeSlider) {
        if left_button_down {
            let eff_scale = get_hwnd_dpi_scale(hwnd).max(0.5);
            let win_x_dip = client_x as f32 / eff_scale;
            let rect_opt = *slider_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(rect) = rect_opt {
                // Map X ONLY during active volume slider drag (ignore Y completely).
                let scalar = volume_scalar_from_slider_rect_x_dip(rect, win_x_dip);
                rt_ev.windows.popover_handle.update_if(|st, _| {
                    if st.active_slider_drag {
                        false
                    } else {
                        st.set_active_slider_drag(true);
                        true
                    }
                });
                rt_ev.apply_user_volume_input(scalar, true);
            }
        } else {
            let pop_up = pop_weak.upgrade();
            let sub_up = sub_for_hook.upgrade();
            finish_volume_slider_drag(rt_ev, pop_up.as_ref(), sub_up.as_ref());
        }
    } else if rt_ev.is_control_center_open()
        && slider_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_none()
    {
        let cache_fill = Arc::clone(slider_cache);
        rt_ev.windows.popover_handle.update(move |st, _| {
            if let Some(r) = st.volume_slider_rect_in_window_dip() {
                *cache_fill.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            }
        });
    }
}

fn handle_slider_mouse_up_or_capture_changed(
    rt_ev: &Arc<ShellRuntime>,
    pop_weak: &Weak<Mutex<PopoverController>>,
    sub_for_hook: &Weak<Mutex<MenuSurfaceSubclass>>,
) {
    let is_active_slider = rt_ev.menu_session_active_drag() == Some(DragTarget::VolumeSlider);
    if is_active_slider || rt_ev.is_control_center_open() {
        let pop_up = pop_weak.upgrade();
        let sub_up = sub_for_hook.upgrade();
        if is_active_slider {
            finish_volume_slider_drag(rt_ev, pop_up.as_ref(), sub_up.as_ref());
        } else {
            if let Some(sub) = sub_up.as_ref()
                && let Ok(sub_locked) = sub.lock()
            {
                sub_locked.end_drag_capture();
            }
            rt_ev.windows.popover_handle.update_if(|st, _| {
                if st.active_slider_drag {
                    st.set_active_slider_drag(false);
                    true
                } else {
                    false
                }
            });
        }
    }
}

fn handle_popover_surface_event(
    hwnd: isize,
    ev: MenuSurfaceEvent,
    rt_ev: &Arc<ShellRuntime>,
    pop_weak: &Weak<Mutex<PopoverController>>,
    sub_for_hook: &Weak<Mutex<MenuSurfaceSubclass>>,
    slider_cache: &SliderRectDipSlot,
) {
    match ev {
        MenuSurfaceEvent::AltKeyChanged { alt_down } => {
            rt_ev.set_option_alt_held(alt_down);
        }
        MenuSurfaceEvent::SettingChange(ev) => {
            if ev.affects_window_animations() {
                rt_ev.sync_os_animation_settings(
                    query_system_reduce_motion(),
                    query_system_min_animate(),
                );
            }
            if ev.affects_reduce_transparency() {
                let _ = rt_ev.refresh_personalize_from_os();
            }
        }
        MenuSurfaceEvent::MouseDown {
            msg: 0x0201 | 0x0203,
            client_x,
            client_y,
            ..
        } => {
            handle_slider_mouse_down(
                hwnd,
                client_x,
                client_y,
                rt_ev,
                pop_weak,
                sub_for_hook,
                slider_cache,
            );
        }
        MenuSurfaceEvent::MouseMove {
            client_x,
            client_y,
            left_button_down,
            ..
        } => {
            if rt_ev.is_window_fan_open() {
                let eff_scale = get_hwnd_dpi_scale(hwnd).max(0.5);
                let win_x_dip = client_x as f32 / eff_scale;
                let win_y_dip = client_y as f32 / eff_scale;
                rt_ev.windows.popover_handle.update_if(move |st, tx| {
                    let m = st.shadow_margin_dip.max(0.0);
                    st.update_window_fan_pointer(win_x_dip - m, win_y_dip - m, Some(tx))
                });
            } else {
                handle_slider_mouse_move(
                    hwnd,
                    client_x,
                    left_button_down,
                    rt_ev,
                    pop_weak,
                    sub_for_hook,
                    slider_cache,
                );
            }
        }
        MenuSurfaceEvent::MouseUp { msg: 0x0202, .. } | MenuSurfaceEvent::CaptureChanged => {
            handle_slider_mouse_up_or_capture_changed(rt_ev, pop_weak, sub_for_hook);
        }
        MenuSurfaceEvent::MouseLeave => {
            rt_ev.windows.popover_handle.update_if(|st, tx| {
                let mut changed = false;
                if (st.hovered_menu_index.is_some() || st.hovered_submenu_item_index.is_some())
                    && !st.active_slider_drag
                {
                    st.hovered_menu_index = None;
                    st.hovered_submenu_item_index = None;
                    tx.instant();
                    changed = true;
                }
                changed |= st.clear_window_fan_hover(Some(tx));
                changed
            });
        }
        MenuSurfaceEvent::StateUpdated => {
            if rt_ev.is_control_center_open() {
                let cache_fill = Arc::clone(slider_cache);
                rt_ev.windows.popover_handle.update(move |st, _| {
                    if let Some(r) = st.volume_slider_rect_in_window_dip() {
                        *cache_fill.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
                    }
                });
            } else {
                rt_ev.windows.popover_handle.wake();
            }
        }
        _ => {}
    }
}

fn install_popover_surface_subclass(
    hwnd: isize,
    runtime: &Arc<ShellRuntime>,
    self_arc: &Arc<Mutex<PopoverController>>,
    slider_rect_win_dip: &SliderRectDipSlot,
) -> Option<Arc<Mutex<MenuSurfaceSubclass>>> {
    let click_logger = is_debug_log_enabled().then(|| {
        Arc::new(|msg: u32, x: i32, y: i32| {
            log_info(format!("popover click msg=0x{msg:x} client=({x}, {y})"));
        }) as Arc<dyn Fn(u32, i32, i32) + Send + Sync>
    });
    match MenuSurfaceSubclass::install_with_events(hwnd, false, click_logger, None, None) {
        Ok(sub) => {
            let sub_arc = Arc::new(Mutex::new(sub));
            // Capture `Weak` references inside `event_hook` so `MenuSurfaceSubclass` (`on_event`)
            // never forms a strong `Arc` reference cycle with `sub_arc`, `self_arc`, or `runtime`.
            let sub_for_hook = Arc::downgrade(&sub_arc);
            let rt_weak = Arc::downgrade(runtime);
            let pop_weak = Arc::downgrade(self_arc);
            let slider_cache = Arc::clone(slider_rect_win_dip);
            let event_hook: shell_compositor::MenuSurfaceEventHook = Arc::new(move |ev| {
                let Some(rt_ev) = rt_weak.upgrade() else {
                    return;
                };
                handle_popover_surface_event(
                    hwnd,
                    ev,
                    &rt_ev,
                    &pop_weak,
                    &sub_for_hook,
                    &slider_cache,
                );
            });
            if let Ok(sub_locked) = sub_arc.lock() {
                sub_locked.set_event_hook(Some(event_hook));
            }
            Some(sub_arc)
        }
        Err(err) => {
            eprintln!("[shell-app] Popover MenuSurfaceSubclass failed: {err}");
            None
        }
    }
}

fn attach_popover_host_backdrop(hwnd: isize) -> (Option<HostBackdropController>, bool) {
    if !shell_compositor::is_host_backdrop_supported() {
        return (None, true);
    }
    match HostBackdropController::attach_with_style(hwnd, BackdropStyle::popover()) {
        Ok(mut controller) => {
            if !controller.uses_effect_brush() {
                eprintln!(
                    "[shell-app] warning: Popover HostBackdrop fell back to raw HostBackdropBrush"
                );
            }
            let _ = controller.hide();
            (Some(controller), false)
        }
        Err(err) => {
            eprintln!("[shell-app] Popover HostBackdropController failed: {err}");
            (None, true)
        }
    }
}

impl PopoverController {
    /// Lock-free variant of [`Self::attach_hwnd`]: runs `configure_popover_window`,
    /// `MenuSurfaceSubclass::install_with_events`, `HostBackdropController::attach_with_style`,
    /// and subsequent live presentation / stale hide strictly OUTSIDE `Mutex<PopoverController>`.
    pub fn attach_hwnd_arc(
        popovers: &Arc<Mutex<Self>>,
        handle: &WindowHandle,
        hwnd: isize,
        runtime: &Arc<ShellRuntime>,
    ) {
        enum PostAttach {
            Present(super::state::PendingPopoverShow),
            HideStale {
                backdrop: Option<HostBackdropController>,
                release_on_close: bool,
            },
            None,
        }

        let slider_slot = {
            let Ok(ctrl) = popovers.lock() else {
                return;
            };
            Arc::clone(&ctrl.slider_rect_win_dip)
        };

        if let Err(err) = configure_popover_window(hwnd) {
            eprintln!("[shell-app] Popover configure_popover_window failed: {err}");
        }
        let sub_arc = install_popover_surface_subclass(hwnd, runtime, popovers, &slider_slot);
        let dpi_scale = get_hwnd_dpi_scale(hwnd);
        let (backdrop, attach_failed) = attach_popover_host_backdrop(hwnd);

        let (post, old_sub, old_backdrop) = {
            let Ok(mut ctrl) = popovers.lock() else {
                drop(sub_arc);
                drop(backdrop);
                return;
            };
            ctrl.window_handle = Some(handle.clone());
            ctrl.hwnd = hwnd;
            runtime.set_popover_hwnd(hwnd);
            let old_sub = sub_arc.and_then(|s| ctrl.surface_subclass.replace(s));
            ctrl.dpi_scale = dpi_scale;
            let old_backdrop = ctrl.backdrop.take();
            ctrl.backdrop = backdrop;
            ctrl.backdrop_attach_failed = attach_failed;

            let backdrop_unavailable =
                !runtime.is_headless && (ctrl.backdrop_attach_failed || ctrl.backdrop.is_none());
            let low_cost_igpu = runtime.is_low_cost_igpu();
            runtime.windows.popover_handle.update(move |st, _| {
                st.set_low_cost_igpu(low_cost_igpu);
                st.set_host_backdrop_unavailable(backdrop_unavailable);
            });

            let post = if let Some(pending) = ctrl.pending_show.take()
                && pending.dismiss_generation == ctrl.dismiss_generation
            {
                PostAttach::Present(pending)
            } else if ctrl.active_source.is_none() {
                PostAttach::HideStale {
                    backdrop: ctrl.backdrop.take(),
                    release_on_close: ctrl.release_on_close,
                }
            } else {
                PostAttach::None
            };
            (post, old_sub, old_backdrop)
        };

        drop(old_sub);
        drop(old_backdrop);
        match post {
            PostAttach::Present(pending) => {
                // Defer `CenterMist` reveal until `on_frame_drawn` fires on Frame 0 so the mist
                // veil never flashes onto screen while Rune still has the fresh HWND cloaked.
                Self::present_on_live_hwnd_arc(popovers, pending, true, runtime);
            }
            PostAttach::HideStale {
                mut backdrop,
                release_on_close,
            } => {
                let _ = hide_overlay_window(hwnd, backdrop.as_mut());
                if let Some(bd) = backdrop {
                    let stale = {
                        if let Ok(mut ctrl) = popovers.lock()
                            && ctrl.hwnd == hwnd
                            && ctrl.backdrop.is_none()
                        {
                            ctrl.backdrop = Some(bd);
                            None
                        } else {
                            Some(bd)
                        }
                    };
                    drop(stale);
                }
                if release_on_close {
                    runtime.windows.popover_handle.hide();
                }
            }
            PostAttach::None => {}
        }
    }

    fn detach_resources_on_hwnd_released(&mut self, runtime: &ShellRuntime) -> ReleasedHwndResources {
        self.pending_mist_reveal = false;
        // Clear `center_mist_hwnd` BEFORE dropping `CenterMist` (`DestroyWindow`).
        runtime.set_center_mist_hwnd(0);
        if let Some(slot) = &self.lens_backdrop_tint {
            slot.set([0.0; 4]);
        }
        if let Some(capture) = &mut self.capture {
            capture.stop();
        }
        let old_hwnd = self.hwnd;
        let resources = ReleasedHwndResources {
            _mist: self.mist.take(),
            _dismiss_guard: self.dismiss_guard.take(),
            _backdrop: self.backdrop.take(),
            _surface_subclass: self.surface_subclass.take(),
        };
        self.backdrop_attach_failed = false;
        self.hwnd = 0;
        self.window_handle = None;
        self.active_outer_rect_px = None;
        self.deferred_release_at = None;
        runtime.set_popover_hwnd(0);
        runtime.set_tooltip_release_delay(None);
        if old_hwnd != 0 {
            runtime.unregister_own_hwnd(old_hwnd);
        }
        resources
    }

    /// Lock-free variant of [`Self::on_hwnd_released`]: detaches `CenterMist`,
    /// `OutsideClickDismissGuard`, `HostBackdropController`, and `MenuSurfaceSubclass` under a
    /// brief lock, then drops all native Win32/hook resources strictly OUTSIDE
    /// `Mutex<PopoverController>`.
    pub fn on_hwnd_released_arc(popovers: &Arc<Mutex<Self>>, runtime: &ShellRuntime) {
        let _stage = enter_ui_stage(UiStage::WindowLifecycle);
        let resources = {
            let Ok(mut ctrl) = popovers.lock() else {
                return;
            };
            ctrl.detach_resources_on_hwnd_released(runtime)
        };
        drop(resources);
    }

    /// Periodic hook (called from the status ticker once the tooltip release deadline is due)
    /// that completes deferred GPU release after a tray tooltip stays hidden past
    /// [`TOOLTIP_RELEASE_DEBOUNCE_MS`].
    pub fn poll_deferred_release(&mut self, runtime: &ShellRuntime) {
        if self.release_on_close
            && self.active_source.is_none()
            && self.pending_show.is_none()
            && self.hwnd != 0
            && self
                .deferred_release_at
                .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.deferred_release_at = None;
            runtime.set_tooltip_release_delay(None);
            runtime.windows.popover_handle.hide();
        }
    }

    pub(super) fn prepare_close_plan(
        &mut self,
        runtime: &ShellRuntime,
        defer_gpu_release: bool,
        hard_hide: bool,
        force_hide: bool,
        push_state_update: bool,
    ) -> PopoverClosePlan {
        let was_open = force_hide
            || self.active_source.is_some()
            || self.pending_show.is_some()
            || (self.hwnd != 0 && (!defer_gpu_release || self.deferred_release_at.is_none()));
        let was_battery = self.active_source
            == Some(ActivePopoverSource::MenuBar(shell_ui::MenuBarTriggerKind::Battery));
        let was_window_fan = self
            .active_source
            .as_ref()
            .is_some_and(ActivePopoverSource::is_window_fan);
        let was_tray_overflow = self
            .active_source
            .as_ref()
            .is_some_and(ActivePopoverSource::is_tray_overflow);
        let was_tooltip_only = !force_hide
            && self
                .active_source
                .as_ref()
                .is_some_and(ActivePopoverSource::is_tooltip)
            && !runtime.is_menubar_popover_open();
        let was_widget_drag_source = matches!(
            self.active_source,
            Some(ActivePopoverSource::WidgetGallery | ActivePopoverSource::WidgetStackEditor(_))
        );

        self.active_source = None;
        self.pending_mist_reveal = false;
        // Always clear `center_mist_hwnd` BEFORE removing `self.mist` so background threads never
        // observe a destroyed mist HWND.
        runtime.set_center_mist_hwnd(0);
        let old_mist = self.mist.take();
        if let Some(slot) = &self.lens_backdrop_tint {
            slot.set([0.0; 4]);
        }
        if let Some(capture) = &mut self.capture {
            capture.stop();
        }
        self.active_content = None;
        self.active_card_rect_px = None;
        self.active_outer_rect_px = None;
        self.active_open_submenu = None;
        self.active_submenu_card_rect_px = None;
        self.active_parent_card_rect_px = None;
        self.active_dismiss_target = None;
        self.last_monitor_ctx = None;
        *self
            .slider_rect_win_dip
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
        self.pending_show = None;
        self.last_hover_switch_at = None;
        self.dismiss_generation = self.dismiss_generation.wrapping_add(1);
        if !force_hide {
            self.tooltip_generation = self.tooltip_generation.wrapping_add(1);
        }
        self.pause_dismiss_guard_override = false;
        let old_guard = self.dismiss_guard.take();

        runtime.set_popover_open(false, false);
        runtime.set_menubar_popover_open(false);
        runtime.set_control_center_open(false);
        runtime.set_network_menu_open(false);
        runtime.set_notification_center_open(false);
        runtime.set_battery_popover_open(false);
        runtime.set_ime_popover_open(false);
        runtime.set_window_fan_open(false);
        runtime.set_tray_overflow_open(false);
        runtime.set_cc_floating_sheet_open(false);
        runtime.clear_cc_transient_sheet_state();
        if let Some(hub) = runtime.os_services_hub() {
            hub.stop_bluetooth_nearby_scan();
        }
        if was_battery {
            crate::os_services::flush_power_meter_async();
        }
        if was_window_fan {
            runtime.window_fan_closed();
        }
        if was_tray_overflow {
            runtime.dismiss_tray_overflow_visit();
        }
        if !was_tooltip_only && runtime.menu_session_state() != MenuSessionState::ClosingPress {
            runtime.force_close_menu_session();
        }

        let (surface_subclass, hide_hwnd, backdrop) = if was_open {
            if !self.release_on_close {
                runtime.set_tooltip_release_delay(None);
            } else if defer_gpu_release && self.hwnd != 0 {
                // Visually hidden immediately; defer DX12 SwapChain teardown briefly so sliding
                // horizontally across adjacent tray icons reuses the live surface without GPU thrash.
                self.deferred_release_at =
                    Some(Instant::now() + Duration::from_millis(TOOLTIP_RELEASE_DEBOUNCE_MS));
                runtime.set_tooltip_release_delay(Some(TOOLTIP_RELEASE_DEBOUNCE_MS));
            } else {
                self.deferred_release_at = None;
                runtime.set_tooltip_release_delay(None);
            }
            let bd = if self.hwnd != 0 {
                self.backdrop.take()
            } else {
                None
            };
            (self.surface_subclass.clone(), self.hwnd, bd)
        } else {
            (None, 0, None)
        };

        PopoverClosePlan {
            old_mist,
            old_guard,
            hwnd_to_unfocus: self.hwnd,
            was_open,
            was_widget_drag_source,
            surface_subclass,
            hide_hwnd,
            backdrop,
            release_on_close: self.release_on_close,
            defer_gpu_release,
            hard_hide,
            push_state_update,
        }
    }

    pub(super) fn close_inner(
        &mut self,
        runtime: &ShellRuntime,
        defer_gpu_release: bool,
        hard_hide: bool,
    ) {
        let _stage = enter_ui_stage(UiStage::PopoverClose);
        let plan = self.prepare_close_plan(runtime, defer_gpu_release, hard_hide, false, true);
        execute_close_plan_unlocked(plan, None, Some(&mut self.backdrop), runtime);
    }

    /// Lock-free variant of [`Self::close`]: prepares state teardown under a brief lock, then
    /// executes `DestroyWindow`, `OutsideClickDismissGuard::drop`, `ShowWindow(SW_HIDE)`, and
    /// `SetWindowLongW` strictly OUTSIDE `Mutex<PopoverController>`.
    pub fn close_arc(popovers: &Arc<Mutex<Self>>, runtime: &ShellRuntime) {
        Self::close_arc_with_opts(popovers, runtime, false, false);
    }

    pub(super) fn close_arc_with_opts(
        popovers: &Arc<Mutex<Self>>,
        runtime: &ShellRuntime,
        defer_gpu_release: bool,
        hard_hide: bool,
    ) {
        let _stage = enter_ui_stage(UiStage::PopoverClose);
        let plan = {
            let Ok(mut ctrl) = popovers.lock() else {
                return;
            };
            ctrl.prepare_close_plan(runtime, defer_gpu_release, hard_hide, false, true)
        };
        execute_close_plan_unlocked(plan, Some(popovers), None, runtime);
    }

    /// Non-blocking variant of [`Self::close_arc`] safe to call from reentrant Win32 WndProc
    /// callbacks (`WM_CAPTURECHANGED`, etc.): returns `false` immediately without blocking if
    /// `Mutex<PopoverController>` is already held on the current thread.
    pub fn try_close_arc(popovers: &Arc<Mutex<Self>>, runtime: &ShellRuntime) -> bool {
        let _stage = enter_ui_stage(UiStage::PopoverClose);
        let plan = {
            let Ok(mut ctrl) = popovers.try_lock() else {
                return false;
            };
            ctrl.prepare_close_plan(runtime, false, false, false, true)
        };
        execute_close_plan_unlocked(plan, Some(popovers), None, runtime);
        true
    }

    /// Lock-free variant of [`Self::close_with_state`].
    pub fn close_with_state_arc(
        popovers: &Arc<Mutex<Self>>,
        state: &mut shell_ui::PopoverState,
        runtime: &ShellRuntime,
    ) {
        let _stage = enter_ui_stage(UiStage::PopoverClose);
        let plan = {
            let Ok(mut ctrl) = popovers.lock() else {
                return;
            };
            ctrl.prepare_close_plan(runtime, false, false, true, false)
        };
        execute_close_plan_unlocked(plan, Some(popovers), None, runtime);
        state.close();
    }

    /// Generation-guarded lock-free variant of [`Self::close_with_state`] used by
    /// `OutsideClickDismissGuard`'s UI callback.
    pub(super) fn close_with_state_if_gen_arc(
        popovers: &Arc<Mutex<Self>>,
        expected_gen: u64,
        record_outside_menubar_dismiss: bool,
        state: &mut shell_ui::PopoverState,
        runtime: &ShellRuntime,
    ) {
        let _stage = enter_ui_stage(UiStage::PopoverClose);
        let plan = {
            let Ok(mut ctrl) = popovers.lock() else {
                return;
            };
            if ctrl.dismiss_generation != expected_gen {
                return;
            }
            let dismissed_menubar_kind = if record_outside_menubar_dismiss {
                ctrl.active_menubar_trigger()
            } else {
                None
            };
            let plan = ctrl.prepare_close_plan(runtime, false, false, true, false);
            if let Some(kind) = dismissed_menubar_kind {
                ctrl.record_outside_menubar_dismiss(kind);
            }
            plan
        };
        execute_close_plan_unlocked(plan, Some(popovers), None, runtime);
        state.close();
    }

    /// Non-blocking, lock-free variant of [`Self::close_tooltip_only`] safe for reentrant Win32
    /// WndProc callbacks (`WM_MOUSELEAVE`). Returns `false` if the controller lock is contended.
    pub fn try_close_tooltip_only_arc(popovers: &Arc<Mutex<Self>>, runtime: &ShellRuntime) -> bool {
        let plan = {
            let Ok(mut ctrl) = popovers.try_lock() else {
                return false;
            };
            if !ctrl
                .active_source
                .as_ref()
                .is_some_and(ActivePopoverSource::is_tooltip)
            {
                return true;
            }
            ctrl.prepare_close_plan(runtime, true, false, false, true)
        };
        let _stage = enter_ui_stage(UiStage::PopoverClose);
        execute_close_plan_unlocked(plan, Some(popovers), None, runtime);
        true
    }

    /// Non-blocking, lock-free variant of [`Self::close_tooltip_hard`]. Returns `false` if the
    /// controller lock is contended.
    pub fn try_close_tooltip_hard_arc(popovers: &Arc<Mutex<Self>>, runtime: &ShellRuntime) -> bool {
        let plan = {
            let Ok(mut ctrl) = popovers.try_lock() else {
                return false;
            };
            if let Some(ref active) = ctrl.active_source {
                if !active.is_tooltip() {
                    return true;
                }
                ctrl.prepare_close_plan(runtime, true, true, false, true)
            } else {
                ctrl.tooltip_generation = ctrl.tooltip_generation.wrapping_add(1);
                if ctrl
                    .pending_show
                    .as_ref()
                    .is_some_and(|p| p.source.is_tooltip())
                {
                    ctrl.prepare_close_plan(runtime, true, true, false, true)
                } else {
                    return true;
                }
            }
        };
        let _stage = enter_ui_stage(UiStage::PopoverClose);
        execute_close_plan_unlocked(plan, Some(popovers), None, runtime);
        true
    }

    /// Non-blocking, lock-free variant of [`Self::close_network_tooltip_hard`]. Returns `false` if
    /// the controller lock is contended.
    pub fn try_close_network_tooltip_hard_arc(
        popovers: &Arc<Mutex<Self>>,
        runtime: &ShellRuntime,
    ) -> bool {
        let is_net_tip = |src: &ActivePopoverSource| {
            matches!(src, ActivePopoverSource::TrayTooltip(id) if id == MENUBAR_NETWORK_TOOLTIP_ID)
        };
        let plan = {
            let Ok(mut ctrl) = popovers.try_lock() else {
                return false;
            };
            let matches = if let Some(ref active) = ctrl.active_source {
                is_net_tip(active)
            } else {
                ctrl.pending_show.as_ref().is_some_and(|p| is_net_tip(&p.source))
            };
            if !matches {
                return true;
            }
            ctrl.prepare_close_plan(runtime, true, true, false, true)
        };
        let _stage = enter_ui_stage(UiStage::PopoverClose);
        execute_close_plan_unlocked(plan, Some(popovers), None, runtime);
        true
    }

    /// Temporarily toggles `WS_EX_NOACTIVATE` on `PopoverWindow` so inline Wi-Fi password
    /// entry inside the Control Center floating sheet receives keyboard input cleanly, restoring
    /// non-activating overlay behavior immediately when the password field closes.
    pub fn set_keyboard_focusable(&self, focusable: bool) {
        set_hwnd_keyboard_focusable(self.hwnd, focusable);
    }

    /// Closes the popover, releases `OutsideClickDismissGuard`, hides (and in live mode releases)
    /// the overlay SwapChain + `HostBackdrop`, updates `ShellRuntime::set_popover_open(false, false)`,
    /// and clears the MenuBar's active trigger highlight.
    pub fn close(&mut self, runtime: &ShellRuntime) {
        self.close_inner(runtime, false, false);
    }

    /// Closes the popover only when it is currently showing a lightweight tray hover tooltip
    /// (hides visually right away and debounces DX12 SwapChain release by `1.2s`).
    pub fn close_tooltip_only(&mut self, runtime: &ShellRuntime) {
        if self
            .active_source
            .as_ref()
            .is_some_and(ActivePopoverSource::is_tooltip)
        {
            self.close_inner(runtime, true, false);
        }
    }

    /// Closes the popover synchronously on the Rune UI thread when `PopoverState` is already
    /// borrowed inside `popover_handle.update(...)`.
    pub fn close_with_state(&mut self, state: &mut shell_ui::PopoverState, runtime: &ShellRuntime) {
        let _stage = enter_ui_stage(UiStage::PopoverClose);
        let plan = self.prepare_close_plan(runtime, false, false, true, false);
        execute_close_plan_unlocked(plan, None, Some(&mut self.backdrop), runtime);
        state.close();
    }
}
