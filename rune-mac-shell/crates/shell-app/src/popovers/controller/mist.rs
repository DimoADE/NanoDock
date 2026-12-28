//! A click-through DWM surface below the popover keeps its WGC crop and hit region small.
use std::sync::{Arc, Mutex};

use rune::WindowHandle;
use shell_compositor::{
    CenterMistStyle, HostBackdropController, MenuSurfaceSubclass, MonitorBoundsPx,
    PopoverDismissTarget, RectPx, expand_card_rect_with_shadow_margin_px,
    get_hwnd_dpi_scale, get_primary_monitor_bounds_px, set_popover_click_through_layered,
    show_popover_window_with_margin, sync_window_dpi_scale,
};
use shell_win32::log_info;
use windows::Win32::{
    Foundation::HWND,
    System::Threading::GetCurrentThreadId,
    UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
        LWA_ALPHA, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
        SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowPos, WS_EX_LAYERED, WS_EX_NOACTIVATE,
        WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    },
};
use windows_core::w;

use crate::layout::ShellWindowLayout;
use crate::state::ShellRuntime;

use super::dismiss_guard::build_popover_dismiss_target;
use super::source::ActivePopoverSource;
use super::state::{
    PendingPopoverShow, PopoverController, set_hwnd_keyboard_focusable,
    sync_control_center_slider_cache,
};

pub(super) struct CenterMist {
    hwnd: isize,
    bounds: RectPx,
    style: CenterMistStyle,
    backdrop: Option<HostBackdropController>,
    visible: bool,
}

pub(super) fn resolve_center_mist_style(runtime: Option<&ShellRuntime>) -> CenterMistStyle {
    let Some(rt) = runtime else {
        return CenterMistStyle::default();
    };
    let dark = rt.effective_dark_theme();
    let (frosted, tinted, blur_percent) = {
        let store = rt
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let cfg = store.settings();
        (
            cfg.preferences.frosted,
            cfg.glass_style == shell_win32::dock_store::GlassStyle::Tinted,
            cfg.preferences.blur,
        )
    };
    CenterMistStyle {
        dark,
        frosted,
        tinted,
        blur_percent,
    }
}

fn mist_bounds(screen: MonitorBoundsPx) -> RectPx {
    let height = ((screen.bottom - screen.top) as f32 * 0.96).round() as i32;
    let width = ((height as f32 * 0.72).round() as i32).min(screen.right - screen.left);
    RectPx {
        left: screen.right - width,
        top: screen.top,
        right: screen.right,
        bottom: screen.top + height,
    }
}

/// Ensures the feathered top-right mist always extends comfortably past `card.left` (e.g. for
/// standalone MenuBar Network/Battery sheets anchored left of Control Center on compact screens).
pub(super) fn mist_bounds_for_card(screen: MonitorBoundsPx, card: RectPx) -> RectPx {
    let base = mist_bounds(screen);
    let feather_pad = (card.width() / 2).max(120);
    let min_left = card.left.saturating_sub(feather_pad).max(screen.left);
    RectPx {
        left: base.left.min(min_left),
        top: base.top,
        right: base.right,
        bottom: base.bottom,
    }
}

/// Keeps `mist_hwnd` immediately behind `popover_hwnd` in Z-order without activating or moving
/// either window (used during screenshot yield demotion and topmost restoration).
///
/// Automatically appends `SWP_ASYNCWINDOWPOS` when invoked from a background worker thread so
/// cross-thread `SetWindowPos` never synchronously interlocks with the UI thread's window state.
pub(crate) fn keep_center_mist_behind_popover(mist_hwnd: isize, popover_hwnd: isize) {
    if mist_hwnd == 0 || popover_hwnd == 0 || mist_hwnd == popover_hwnd {
        return;
    }
    let mist = HWND(mist_hwnd as *mut _);
    let pop = HWND(popover_hwnd as *mut _);
    unsafe {
        if !IsWindow(Some(mist)).as_bool()
            || !IsWindowVisible(mist).as_bool()
            || !IsWindow(Some(pop)).as_bool()
            || !IsWindowVisible(pop).as_bool()
        {
            return;
        }
        let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        let cur_tid = GetCurrentThreadId();
        let mist_tid = GetWindowThreadProcessId(mist, None);
        let pop_tid = GetWindowThreadProcessId(pop, None);
        if (mist_tid != 0 && mist_tid != cur_tid) || (pop_tid != 0 && pop_tid != cur_tid) {
            flags |= SWP_ASYNCWINDOWPOS;
        }
        let _ = SetWindowPos(mist, Some(pop), 0, 0, 0, 0, flags);
    }
}

impl CenterMist {
    #[inline]
    pub(super) fn hwnd(&self) -> isize {
        self.hwnd
    }

    #[inline]
    pub(super) fn bounds(&self) -> RectPx {
        self.bounds
    }

    #[inline]
    pub(super) fn style(&self) -> CenterMistStyle {
        self.style
    }

    #[inline]
    pub(super) fn is_visible(&self) -> bool {
        self.visible
    }

    #[inline]
    pub(super) fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub(super) fn tint_rgba(&self) -> [f32; 4] {
        self.style.tint_rgba()
    }

    pub(super) fn new(bounds: RectPx, style: CenterMistStyle) -> Result<Self, String> {
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_NOREDIRECTIONBITMAP
                    | WS_EX_LAYERED,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                bounds.left,
                bounds.top,
                bounds.width(),
                bounds.height(),
                None,
                None,
                None,
                None,
            )
        }
        .map_err(|e| e.to_string())?;
        let mut mist = Self {
            hwnd: hwnd.0 as isize,
            bounds,
            style,
            backdrop: None,
            visible: false,
        };
        // Initialize per-window opacity before the first SWP_SHOWWINDOW. The
        // feathered alpha mask blends the single-pass tinted blur smoothly into the desktop.
        // Intentionally do NOT set `WDA_EXCLUDEFROMCAPTURE` on the mist surface so
        // screenshots capture the mist halo cleanly alongside the popover cards.
        unsafe { SetLayeredWindowAttributes(hwnd, Default::default(), 255, LWA_ALPHA) }
            .map_err(|e| e.to_string())?;
        mist.backdrop = Some(
            HostBackdropController::attach_center_mist_styled(
                mist.hwnd,
                bounds.width(),
                bounds.height(),
                style,
            )
            .map_err(|e| e.to_string())?,
        );
        Ok(mist)
    }

    pub(super) fn show_hwnd_behind(
        mist_hwnd: isize,
        rect: RectPx,
        popover: isize,
    ) -> Result<(), String> {
        unsafe {
            SetWindowPos(
                HWND(mist_hwnd as *mut _),
                Some(HWND(popover as *mut _)),
                rect.left,
                rect.top,
                rect.width(),
                rect.height(),
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }
        .map_err(|e| e.to_string())
    }

    pub(super) fn show_behind(&mut self, popover: isize) -> Result<(), String> {
        Self::show_hwnd_behind(self.hwnd, self.bounds, popover)?;
        self.visible = true;
        Ok(())
    }

    fn ensure_behind_if_visible(&self, popover: isize) {
        if self.visible {
            keep_center_mist_behind_popover(self.hwnd, popover);
        }
    }
}

impl Drop for CenterMist {
    fn drop(&mut self) {
        self.backdrop = None;
        unsafe {
            let _ = DestroyWindow(HWND(self.hwnd as *mut _));
        }
    }
}

/// Pure predicate deciding whether `CenterMist` (a near-fullscreen D2D1 backdrop window) should
/// be suppressed to avoid triple-blur bandwidth exhaustion on iGPUs or unsupported Win10 hosts.
#[inline]
pub(super) const fn should_suppress_center_mist_for_env(
    low_cost_igpu: bool,
    host_backdrop_supported: bool,
) -> bool {
    low_cost_igpu || !host_backdrop_supported
}

/// Returns `true` when `CenterMist` should be skipped for the live runtime environment.
#[inline]
pub(super) fn should_suppress_center_mist(runtime: Option<&ShellRuntime>) -> bool {
    let low_cost_igpu = runtime.is_some_and(ShellRuntime::is_low_cost_igpu);
    should_suppress_center_mist_for_env(
        low_cost_igpu,
        shell_compositor::is_host_backdrop_supported(),
    )
}

pub(super) type FloatingPanelRegion = (f32, f32, f32, f32, f32);

pub(super) struct PresentSnapshot {
    pub(super) hwnd: isize,
    pub(super) shadow_margin: f32,
    pub(super) surface_subclass: Option<Arc<Mutex<MenuSurfaceSubclass>>>,
    pub(super) window_handle: Option<WindowHandle>,
    pub(super) backdrop: Option<HostBackdropController>,
    pub(super) menu_content_with_submenus: Option<shell_ui::PopoverContent>,
    pub(super) is_window_fan: bool,
    pub(super) floating_regions: Option<Vec<FloatingPanelRegion>>,
    pub(super) has_center_mist: bool,
    pub(super) pending_mist_reveal: bool,
    pub(super) existing_mist_meta: Option<(RectPx, CenterMistStyle)>,
}

pub(super) enum UnlockedMistAction {
    Clear,
    KeepExisting,
    InstallNew(Box<CenterMist>),
}

pub(super) struct CommitPresentCleanup {
    pub(super) old_mist: Option<CenterMist>,
    pub(super) old_backdrop: Option<HostBackdropController>,
    pub(super) post_mist_op: Option<(isize, RectPx, bool)>,
}

pub(super) struct UnlockedPresentOutcome {
    pub(super) scale: f32,
    pub(super) card_rect_px: RectPx,
    pub(super) outer_rect_px: RectPx,
    pub(super) dismiss_target: PopoverDismissTarget,
    pub(super) backdrop: Option<HostBackdropController>,
    pub(super) mist_action: UnlockedMistAction,
    pub(super) is_floating_panel: bool,
    pub(super) reduce_transparency: bool,
    pub(super) frosted: bool,
    pub(super) floating_liquid: bool,
}

fn resolve_present_monitor_context_unlocked(
    hwnd: isize,
    pending: &PendingPopoverShow,
    runtime: &ShellRuntime,
) -> (MonitorBoundsPx, f32, ShellWindowLayout, isize, isize, isize) {
    if let Some(ctx) = pending.monitor_ctx {
        let target_scale = ctx.dpi_scale();
        let zoom = (shell_ui::tokens::shell_scale() as f32).max(0.5);
        let os_scale = (target_scale / zoom).max(0.5);
        let current_scale = get_hwnd_dpi_scale(hwnd).max(0.5);
        if (current_scale - os_scale).abs() > 1e-3 {
            let _ = sync_window_dpi_scale(hwnd, (os_scale * 96.0).round() as u32);
        }
        let mb_hwnd = if ctx.trigger_owner_hwnd != 0 && !pending.source.is_dock_popover() {
            ctx.trigger_owner_hwnd
        } else {
            runtime.menubar_hwnd_for_monitor(ctx.monitor_id)
        };
        (
            ctx.monitor_bounds_px(),
            target_scale,
            ctx.dock_layout,
            ctx.trigger_dock_hwnd,
            mb_hwnd,
            ctx.monitor_id,
        )
    } else {
        let zoom = (shell_ui::tokens::shell_scale() as f32).max(0.5);
        let cur_scale = get_hwnd_dpi_scale(hwnd).max(0.5) * zoom;
        let default_layout = if pending.source.is_dock_popover() {
            runtime.current_dock_layout()
        } else {
            runtime.current_layout()
        };
        (
            get_primary_monitor_bounds_px(),
            cur_scale,
            default_layout,
            runtime.dock_hwnd(),
            runtime.menubar_hwnd(),
            runtime.primary_monitor_id(),
        )
    }
}

pub(super) fn execute_present_unlocked(
    mut snap: PresentSnapshot,
    pending: &PendingPopoverShow,
    defer_mist_reveal: bool,
    runtime: &Arc<ShellRuntime>,
) -> std::result::Result<UnlockedPresentOutcome, Box<Option<HostBackdropController>>> {
    let expected_gen = pending.dismiss_generation;
    let (
        monitor,
        scale,
        dismiss_layout,
        trigger_dock_hwnd,
        trigger_menubar_hwnd,
        trigger_monitor_id,
    ) = resolve_present_monitor_context_unlocked(snap.hwnd, pending, runtime);
    let placement = super::submenu::compute_initial_popover_placement(
        pending.anchor,
        snap.menu_content_with_submenus.as_ref(),
        pending.size_dip,
        Some(pending.submenu_side),
        monitor,
        scale,
        snap.shadow_margin,
    );
    let (card_rect_px, outer_rect_px) = (placement.card_rect_px, placement.outer_rect_px);
    let inner_card_client_rect_px = placement.inner_card_client_rect_px;
    let card_offset_dip = placement.card_offset_dip;

    if let Some(ref sub_arc) = snap.surface_subclass
        && let Ok(sub) = sub_arc.lock()
    {
        sub.set_interactive_client_rect(Some(inner_card_client_rect_px));
    }

    let trigger_owner_hwnd = if pending.source.is_dock_popover() {
        trigger_dock_hwnd
    } else {
        trigger_menubar_hwnd
    };
    let dismiss_target = build_popover_dismiss_target(
        0,
        card_rect_px,
        &pending.source,
        pending.anchor,
        trigger_owner_hwnd,
        trigger_monitor_id,
        dismiss_layout,
        scale,
    );

    let os_scale = (scale / (shell_ui::tokens::shell_scale() as f32).max(0.5)).max(0.5);
    let outer_w_dip = (outer_rect_px.width() as f32) / os_scale;
    let outer_h_dip = (outer_rect_px.height() as f32) / os_scale;

    let _ = set_popover_click_through_layered(snap.hwnd, pending.source.is_tooltip());
    if let Some(wh) = &snap.window_handle {
        wh.resize_instant((outer_w_dip, outer_h_dip));
        wh.set_position((outer_rect_px.left, outer_rect_px.top));
    }
    log_info(format!(
        "popover show gen={expected_gen} source={:?} card_rect=({}, {}, {}, {}) outer_rect=({}, {}, {}, {}) card_dip=({:.1}, {:.1}) scale={scale}",
        pending.source,
        card_rect_px.left, card_rect_px.top, card_rect_px.right, card_rect_px.bottom,
        outer_rect_px.left, outer_rect_px.top, outer_rect_px.right, outer_rect_px.bottom,
        pending.size_dip.0, pending.size_dip.1,
    ));
    let wants_keyboard_focus = matches!(
        pending.source,
        ActivePopoverSource::WidgetGallery | ActivePopoverSource::WidgetSettings(_)
    );
    if !wants_keyboard_focus {
        set_hwnd_keyboard_focusable(snap.hwnd, false);
    }
    let (frosted, blur_percent) = {
        let store = runtime
            .stores
            .settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let p = &store.settings().preferences;
        (p.frosted, p.blur)
    };
    if let Some(bd) = snap.backdrop.as_mut() {
        let _ = bd.set_blur_sigma(
            shell_ui::surface_material::frost_radius_for_blur(blur_percent) * 0.5,
        );
    }
    let reduce_transparency = runtime.effective_reduce_transparency();
    let is_floating_panel = snap.is_window_fan || snap.floating_regions.is_some();
    let mut hidden_backdrop = None;
    let active_backdrop = if is_floating_panel || reduce_transparency {
        if let Some(bd) = snap.backdrop.as_mut() {
            let _ = bd.hide();
        }
        &mut hidden_backdrop
    } else {
        &mut snap.backdrop
    };
    if let Err(err) = show_popover_window_with_margin(
        snap.hwnd,
        active_backdrop,
        outer_rect_px,
        card_offset_dip,
        pending.size_dip,
        pending.corner_radius_dip,
        scale,
    ) {
        eprintln!("[shell-app] show_popover_window_with_margin failed: {err}");
        return Err(Box::new(snap.backdrop));
    }

    let (mist_action, floating_liquid) = prepare_floating_mist_unlocked(
        &mut snap,
        monitor,
        card_rect_px,
        inner_card_client_rect_px,
        scale,
        reduce_transparency,
        defer_mist_reveal,
        runtime,
    );

    if wants_keyboard_focus {
        set_hwnd_keyboard_focusable(snap.hwnd, true);
    }

    Ok(UnlockedPresentOutcome {
        scale,
        card_rect_px,
        outer_rect_px,
        dismiss_target,
        backdrop: snap.backdrop,
        mist_action,
        is_floating_panel,
        reduce_transparency,
        frosted,
        floating_liquid,
    })
}

#[allow(clippy::too_many_arguments)]
fn prepare_floating_mist_unlocked(
    snap: &mut PresentSnapshot,
    monitor: MonitorBoundsPx,
    card_rect_px: RectPx,
    inner_card_client_rect_px: RectPx,
    scale: f32,
    reduce_transparency: bool,
    defer_mist_reveal: bool,
    runtime: &ShellRuntime,
) -> (UnlockedMistAction, bool) {
    if snap.is_window_fan {
        if let Some(bd) = snap.backdrop.as_mut() {
            let _ = bd.hide();
        }
        return (UnlockedMistAction::Clear, false);
    }
    let Some(regions) = snap.floating_regions.as_ref() else {
        return (UnlockedMistAction::Clear, false);
    };
    let liquid = !reduce_transparency;
    let want_mist = liquid
        && snap.has_center_mist
        && !should_suppress_center_mist(Some(runtime));
    let mut mist_active = false;
    let mut mist_action = UnlockedMistAction::Clear;
    if want_mist {
        let bounds = mist_bounds_for_card(monitor, card_rect_px);
        let style = resolve_center_mist_style(Some(runtime));
        if snap.existing_mist_meta == Some((bounds, style)) {
            mist_action = UnlockedMistAction::KeepExisting;
            mist_active = true;
        } else {
            match CenterMist::new(bounds, style) {
                Ok(mut new_mist) => {
                    let should_defer = defer_mist_reveal || snap.pending_mist_reveal;
                    if should_defer {
                        mist_action = UnlockedMistAction::InstallNew(Box::new(new_mist));
                        mist_active = true;
                    } else if let Err(err) = new_mist.show_behind(snap.hwnd) {
                        eprintln!("[shell-app] desktop mist: {err}");
                        drop(new_mist);
                    } else {
                        mist_action = UnlockedMistAction::InstallNew(Box::new(new_mist));
                        mist_active = true;
                    }
                }
                Err(err) => eprintln!("[shell-app] desktop mist: {err}"),
            }
        }
        if mist_active && let Some(bd) = snap.backdrop.as_mut() {
            let _ = bd.hide();
        }
    }
    if !mist_active
        && let Some(bd) = snap.backdrop.as_mut()
    {
        let offset = (
            inner_card_client_rect_px.left as f32 / scale,
            inner_card_client_rect_px.top as f32 / scale,
        );
        if let Err(err) = bd.sync_panel_regions(regions, offset, scale, reduce_transparency) {
            let _ = bd.hide();
            eprintln!("[shell-app] panel regions: {err}");
        }
    }
    (mist_action, liquid)
}

impl PopoverController {
    pub(super) fn snapshot_present_state(&mut self) -> PresentSnapshot {
        PresentSnapshot {
            hwnd: self.hwnd,
            shadow_margin: self.active_shadow_margin(),
            surface_subclass: self.surface_subclass.clone(),
            window_handle: self.window_handle.clone(),
            backdrop: self.backdrop.take(),
            menu_content_with_submenus: self
                .active_content
                .as_ref()
                .filter(|c| shell_ui::compute_max_submenu_width_dip(c) > 0.0)
                .cloned(),
            is_window_fan: self.is_window_fan_open(),
            floating_regions: self
                .active_content
                .as_ref()
                .and_then(shell_ui::popover::floating_panel_regions),
            has_center_mist: self
                .active_content
                .as_ref()
                .is_some_and(shell_ui::popover::has_center_mist),
            pending_mist_reveal: self.pending_mist_reveal,
            existing_mist_meta: self.mist.as_ref().map(|m| (m.bounds(), m.style())),
        }
    }

    pub(super) fn commit_unlocked_present(
        &mut self,
        outcome: UnlockedPresentOutcome,
        source: &ActivePopoverSource,
        defer_mist_reveal: bool,
        runtime: &ShellRuntime,
    ) -> CommitPresentCleanup {
        self.dpi_scale = outcome.scale;
        self.active_card_rect_px = Some(outcome.card_rect_px);
        self.active_outer_rect_px = Some(outcome.outer_rect_px);
        self.active_parent_card_rect_px = Some(outcome.card_rect_px);
        self.active_submenu_card_rect_px = None;
        self.active_open_submenu = None;
        self.active_dismiss_target = Some(outcome.dismiss_target);

        let old_backdrop = outcome.backdrop.and_then(|bd| self.backdrop.replace(bd));
        let mut old_mist = None;
        let mut post_mist_op = None;
        match outcome.mist_action {
            UnlockedMistAction::Clear => {
                self.pending_mist_reveal = false;
                runtime.set_center_mist_hwnd(0);
                old_mist = self.mist.take();
            }
            UnlockedMistAction::InstallNew(new_mist) => {
                let new_mist = *new_mist;
                let should_defer = defer_mist_reveal || self.pending_mist_reveal;
                self.pending_mist_reveal = should_defer && !new_mist.is_visible();
                runtime.set_center_mist_hwnd(new_mist.hwnd());
                old_mist = self.mist.replace(new_mist);
            }
            UnlockedMistAction::KeepExisting => {
                let should_defer = defer_mist_reveal || self.pending_mist_reveal;
                if let Some(mist) = self.mist.as_ref() {
                    runtime.set_center_mist_hwnd(mist.hwnd());
                    if should_defer && !mist.is_visible() {
                        self.pending_mist_reveal = true;
                    } else if !mist.is_visible() {
                        self.pending_mist_reveal = false;
                        post_mist_op = Some((mist.hwnd(), mist.bounds(), true));
                    } else {
                        self.pending_mist_reveal = false;
                        post_mist_op = Some((mist.hwnd(), mist.bounds(), false));
                    }
                }
            }
        }

        let card = outcome.card_rect_px;
        let outer = outcome.outer_rect_px;
        if outcome.is_floating_panel {
            let mist_active = self.mist.is_some();
            let lens_tint = resolve_mist_lens_backdrop_tint(
                mist_active,
                self.allow_screenshots,
                self.mist.as_ref().map(CenterMist::tint_rgba),
            );
            if let Some(slot) = &self.lens_backdrop_tint {
                slot.set(lens_tint);
            }
            if outcome.floating_liquid && let Some(capture) = &mut self.capture {
                capture.sync_with_lens(
                    self.hwnd,
                    (outer.left, outer.top),
                    (outer.width(), outer.height()),
                    Some([card.left, card.top, card.right, card.bottom]),
                    true,
                    self.allow_screenshots,
                );
            } else if let Some(capture) = &mut self.capture {
                capture.stop();
            }
        } else {
            if let Some(slot) = &self.lens_backdrop_tint {
                slot.set([0.0; 4]);
            }
            let force_frosted = self
                .active_source
                .as_ref()
                .is_some_and(ActivePopoverSource::is_dock_context_menu);
            let want_liquid = !outcome.reduce_transparency
                && !(outcome.frosted || force_frosted)
                && self.hwnd != 0
                && !self.is_window_fan_open();
            if want_liquid && let Some(capture) = &mut self.capture {
                capture.sync_with_lens(
                    self.hwnd,
                    (outer.left, outer.top),
                    (outer.width(), outer.height()),
                    Some([card.left, card.top, card.right, card.bottom]),
                    true,
                    self.allow_screenshots,
                );
            } else if let Some(capture) = &mut self.capture {
                capture.stop();
            }
        }

        sync_control_center_slider_cache(self, source, runtime);
        CommitPresentCleanup {
            old_mist,
            old_backdrop,
            post_mist_op,
        }
    }

    pub(super) fn stop_glass_capture(&mut self, runtime: Option<&ShellRuntime>) {
        self.pending_mist_reveal = false;
        // Always clear `center_mist_hwnd` BEFORE dropping `self.mist` (`DestroyWindow`) so
        // background Z-order workers never observe a stale/destroyed HWND.
        if let Some(rt) = runtime {
            rt.set_center_mist_hwnd(0);
        }
        self.mist = None;
        if let Some(slot) = &self.lens_backdrop_tint {
            slot.set([0.0; 4]);
        }
        if let Some(capture) = &mut self.capture {
            capture.stop();
        }
    }

    pub(super) fn sync_center_mist(
        &mut self,
        monitor: MonitorBoundsPx,
        card: RectPx,
        runtime: Option<&ShellRuntime>,
        defer_show: bool,
    ) -> Result<(), String> {
        if should_suppress_center_mist(runtime) {
            self.pending_mist_reveal = false;
            if let Some(rt) = runtime {
                rt.set_center_mist_hwnd(0);
            }
            self.mist = None;
            return Ok(());
        }
        let bounds = mist_bounds_for_card(monitor, card);
        let style = resolve_center_mist_style(runtime);
        let recreated = self
            .mist
            .as_ref()
            .is_none_or(|mist| mist.bounds != bounds || mist.style != style);
        if recreated {
            if let Some(rt) = runtime {
                rt.set_center_mist_hwnd(0);
            }
            self.mist = None;
            self.mist = Some(CenterMist::new(bounds, style)?);
        }
        let should_defer = defer_show || self.pending_mist_reveal;
        let popover_hwnd = self.hwnd;
        if let Some(mist) = self.mist.as_mut() {
            if let Some(rt) = runtime {
                rt.set_center_mist_hwnd(mist.hwnd);
            }
            if should_defer && !mist.visible {
                self.pending_mist_reveal = true;
            } else if !mist.visible {
                self.pending_mist_reveal = false;
                mist.show_behind(popover_hwnd)?;
            } else {
                self.pending_mist_reveal = false;
                mist.ensure_behind_if_visible(popover_hwnd);
            }
        }
        Ok(())
    }

    pub(super) fn sync_floating_backdrop(
        &mut self,
        reduce_transparency: bool,
        runtime: Option<&ShellRuntime>,
    ) -> bool {
        self.sync_floating_backdrop_with_mist_defer(reduce_transparency, runtime, false)
    }

    pub(super) fn sync_floating_backdrop_with_mist_defer(
        &mut self,
        reduce_transparency: bool,
        runtime: Option<&ShellRuntime>,
        defer_mist_reveal: bool,
    ) -> bool {
        if self.is_window_fan_open() {
            self.stop_glass_capture(runtime);
            if let Some(backdrop) = &mut self.backdrop {
                let _ = backdrop.hide();
            }
            return true;
        }
        let regions = self
            .active_content
            .as_ref()
            .and_then(shell_ui::popover::floating_panel_regions);
        // The footer still uses the Dock lens when notification cards are frosted.
        let liquid = !reduce_transparency && regions.is_some();
        if !liquid || self.active_card_rect_px.is_none() {
            self.stop_glass_capture(runtime);
        }
        let mist = liquid
            && self
                .active_content
                .as_ref()
                .is_some_and(shell_ui::popover::has_center_mist)
            && !should_suppress_center_mist(runtime);
        if !mist {
            self.pending_mist_reveal = false;
            if let Some(rt) = runtime {
                rt.set_center_mist_hwnd(0);
            }
            self.mist = None;
        }
        let Some(regions) = regions else {
            return false;
        };
        let Some(card) = self.active_card_rect_px else {
            return true;
        };
        let scale = self.dpi_scale.max(0.5);
        let margin = self.active_shadow_margin();
        let (outer, inner) = expand_card_rect_with_shadow_margin_px(card, margin, scale);
        let offset = (inner.left as f32 / scale, inner.top as f32 / scale);
        let mut mist_active = false;
        if mist {
            let monitor = self
                .last_monitor_ctx
                .map(|ctx| ctx.monitor_bounds_px())
                .unwrap_or_else(get_primary_monitor_bounds_px);
            if let Err(error) = self.sync_center_mist(monitor, card, runtime, defer_mist_reveal) {
                self.pending_mist_reveal = false;
                if let Some(rt) = runtime {
                    rt.set_center_mist_hwnd(0);
                }
                self.mist = None;
                eprintln!("[shell-app] desktop mist: {error}");
            } else {
                if let Some(backdrop) = &mut self.backdrop {
                    let _ = backdrop.hide();
                }
                mist_active = true;
            }
        }
        let lens_tint = resolve_mist_lens_backdrop_tint(
            mist_active,
            self.allow_screenshots,
            self.mist.as_ref().map(CenterMist::tint_rgba),
        );
        if let Some(slot) = &self.lens_backdrop_tint {
            slot.set(lens_tint);
        }
        if liquid && let Some(capture) = &mut self.capture {
            capture.sync_with_lens(
                self.hwnd,
                (outer.left, outer.top),
                (outer.width(), outer.height()),
                Some([card.left, card.top, card.right, card.bottom]),
                true,
                self.allow_screenshots,
            );
        }
        if mist_active {
            return true;
        }
        if let Some(backdrop) = &mut self.backdrop
            && let Err(error) =
                backdrop.sync_panel_regions(&regions, offset, scale, reduce_transparency)
        {
            let _ = backdrop.hide();
            eprintln!("[shell-app] panel regions: {error}");
        }
        true
    }

    pub(super) fn sync_standard_popover_glass_capture(
        &mut self,
        runtime: &ShellRuntime,
        outer_rect_px: RectPx,
        lens_rect_px: [i32; 4],
        reduce_transparency: bool,
    ) {
        let (frosted, blur_percent) = {
            let store = runtime
                .stores
                .settings_store
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let p = &store.settings().preferences;
            (p.frosted, p.blur)
        };
        if let Some(bd) = self.backdrop.as_mut() {
            let _ = bd.set_blur_sigma(
                shell_ui::surface_material::frost_radius_for_blur(blur_percent) * 0.5,
            );
        }
        if let Some(slot) = &self.lens_backdrop_tint {
            slot.set([0.0; 4]);
        }
        self.pending_mist_reveal = false;
        runtime.set_center_mist_hwnd(0);
        self.mist = None;
        let force_frosted = self
            .active_source
            .as_ref()
            .is_some_and(ActivePopoverSource::is_dock_context_menu);
        let effective_frosted = frosted || force_frosted;
        let want_liquid = !reduce_transparency
            && !effective_frosted
            && self.hwnd != 0
            && !self.is_window_fan_open();
        if want_liquid && let Some(capture) = &mut self.capture {
            capture.sync_with_lens(
                self.hwnd,
                (outer_rect_px.left, outer_rect_px.top),
                (outer_rect_px.width(), outer_rect_px.height()),
                Some(lens_rect_px),
                true,
                self.allow_screenshots,
            );
        } else if let Some(capture) = &mut self.capture {
            capture.stop();
        }
    }

    /// Reveals a deferred `CenterMist` surface on the exact vsync that Rune uncloaks the lazily
    /// created `PopoverWindow` after Frame 0 presents, eliminating the pre-frame dark veil flash.
    #[cfg(test)]
    pub fn on_frame_drawn(&mut self) {
        if !self.pending_mist_reveal {
            return;
        }
        self.pending_mist_reveal = false;
        let popover_hwnd = self.hwnd;
        if popover_hwnd == 0 || self.active_source.is_none() {
            return;
        }
        if let Some(mist) = self.mist.as_mut()
            && !mist.visible
            && let Err(err) = mist.show_behind(popover_hwnd)
        {
            eprintln!("[shell-app] desktop mist deferred reveal: {err}");
        }
    }

    /// Lock-free variant of [`Self::on_frame_drawn`]: drops `Mutex<PopoverController>` BEFORE
    /// invoking Win32 `SetWindowPos(SWP_SHOWWINDOW)` to reveal a deferred `CenterMist` surface.
    pub fn on_frame_drawn_arc(popovers: &Arc<Mutex<Self>>, runtime: &ShellRuntime) {
        let reveal = {
            let Ok(mut ctrl) = popovers.try_lock() else {
                // Reentrant or contended frame draw: wake Rune to reveal on the immediate next turn.
                runtime.windows.popover_handle.wake();
                return;
            };
            if !ctrl.pending_mist_reveal {
                return;
            }
            ctrl.pending_mist_reveal = false;
            let popover_hwnd = ctrl.hwnd;
            if popover_hwnd == 0 || ctrl.active_source.is_none() {
                return;
            }
            ctrl.mist.as_ref().and_then(|mist| {
                (!mist.visible).then_some((
                    mist.hwnd,
                    mist.bounds,
                    popover_hwnd,
                    ctrl.dismiss_generation,
                ))
            })
        };
        if let Some((mist_hwnd, bounds, popover_hwnd, expected_gen)) = reveal {
            match CenterMist::show_hwnd_behind(mist_hwnd, bounds, popover_hwnd) {
                Ok(()) => {
                    if let Ok(mut ctrl) = popovers.lock()
                        && ctrl.dismiss_generation == expected_gen
                        && let Some(mist) = ctrl.mist.as_mut()
                        && mist.hwnd == mist_hwnd
                    {
                        mist.visible = true;
                    }
                }
                Err(err) => eprintln!("[shell-app] desktop mist deferred reveal: {err}"),
            }
        }
    }
}

/// Computes the mist-lens signal for `OpticalCompositor` on `CenterMist`-backed panels.
///
/// Whenever `CenterMist` is active behind the popover window (both `allow_screenshots == true`
/// per-window WGC capture and `allow_screenshots == false` monitor capture), signaling a non-zero
/// `LensBackdropTint` switches untinted desktop-lens cards into the decoupled mist-lens shader
/// path: the flat interior stays translucent so the real radially-feathered DWM `CenterMist`
/// shines directly through (never a milky white sheet and never an opaque black slab), while the
/// curved glass bezel refracts the sharp captured desktop via 3D Snell-Descartes optics.
#[inline]
pub(super) fn resolve_mist_lens_backdrop_tint(
    mist_active: bool,
    _allow_screenshots: bool,
    mist_tint: Option<[f32; 4]>,
) -> [f32; 4] {
    if mist_active {
        mist_tint.unwrap_or([0.0; 4])
    } else {
        [0.0; 4]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_mist_suppressed_on_igpu_or_unsupported_host_backdrop() {
        assert!(!should_suppress_center_mist_for_env(false, true));
        assert!(should_suppress_center_mist_for_env(true, true));
        assert!(should_suppress_center_mist_for_env(false, false));
        assert!(should_suppress_center_mist_for_env(true, false));
    }

    #[test]
    fn mist_lens_tint_activates_whenever_center_mist_is_active() {
        let mist = [10.0 / 255.0, 11.0 / 255.0, 15.0 / 255.0, 0.76];
        assert_eq!(resolve_mist_lens_backdrop_tint(true, true, Some(mist)), mist);
        assert_eq!(resolve_mist_lens_backdrop_tint(true, false, Some(mist)), mist);
        assert_eq!(
            resolve_mist_lens_backdrop_tint(false, true, Some(mist)),
            [0.0; 4]
        );
        assert_eq!(resolve_mist_lens_backdrop_tint(true, true, None), [0.0; 4]);
    }

    use shell_compositor::{PopoverAnchor, compute_popover_rect_px};
    use shell_ui::{PopoverContent, compute_popover_size_dip};

    fn top_right_crop(bounds: MonitorBoundsPx, scale: f32, content: PopoverContent) -> RectPx {
        let mut controller = PopoverController::new(String::new(), true);
        let size = compute_popover_size_dip(&content);
        controller.active_content = Some(content);
        let card = compute_popover_rect_px(
            PopoverAnchor::TopRight {
                margin_right_dip: 8.,
                menubar_height_dip: shell_ui::MENUBAR_HEIGHT_DIP,
            },
            size,
            bounds,
            scale,
        );
        let margin = controller.active_shadow_margin();
        let (outer, inner) = expand_card_rect_with_shadow_margin_px(card, margin, scale);
        assert_eq!(inner.left + outer.left, card.left);
        assert!(controller.is_window_point_in_card_dip(margin + 1., margin + 1.));
        assert!(!controller.is_window_point_in_card_dip(margin - 1., margin + 1.));
        outer
    }

    #[test]
    fn center_capture_including_the_shadow_stays_inside_the_trigger_monitor() {
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let bounds = MonitorBoundsPx::new(-2560, -200, 0, 1240);
            for content in [
                PopoverContent::ControlCenter(Default::default()),
                PopoverContent::NotificationCenter(Default::default()),
            ] {
                let outer = top_right_crop(bounds, scale, content);
                assert!(
                    outer.left >= bounds.left && outer.right <= bounds.right,
                    "{outer:?}"
                );
                assert!(
                    outer.top >= bounds.top && outer.bottom <= bounds.bottom,
                    "{outer:?}"
                );
            }
        }
    }

    // Requires an unlocked interactive Windows desktop with monitor capture enabled.
    // Only inspect shared texture dimensions. No desktop pixels are mapped or saved.
    #[test]
    #[ignore = "live Windows Graphics Capture"]
    fn wgc_publishes_client_sized_center_textures_at_the_screen_edge() {
        use crate::os_services::live_window_capture::dock::worker::BackdropCapture;
        use std::time::Duration;

        let bounds = shell_compositor::get_primary_monitor_bounds_px();
        let host = CenterMist::new(mist_bounds(bounds), CenterMistStyle::default()).unwrap();
        let hwnd = HWND(host.hwnd as *mut _);
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::SetWindowDisplayAffinity(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::WDA_NONE,
            )
        }
        .unwrap();
        let surface = rune::NativeSurface::new();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut worker = BackdropCapture::start(surface.clone(), move || {
            let _ = tx.send(());
        })
        .unwrap();
        for content in [
            PopoverContent::ControlCenter(Default::default()),
            PopoverContent::NotificationCenter(Default::default()),
        ] {
            let rect = top_right_crop(bounds, 1., content);
            worker.sync(
                host.hwnd,
                (rect.left, rect.top),
                (rect.width(), rect.height()),
                true,
                false,
            );
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            loop {
                rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                    .unwrap();
                if surface
                    .latest()
                    .is_some_and(|frame| frame.size == [rect.width() as u32, rect.height() as u32])
                {
                    break;
                }
            }
        }
        worker.stop();
        drop(worker);
        while surface.latest().is_some() {
            rx.recv_timeout(Duration::from_secs(2)).unwrap();
        }
    }

    #[test]
    fn hidden_mist_attaches_blur_and_releases_its_native_window() {
        use windows::Win32::UI::WindowsAndMessaging::{IsWindow, IsWindowVisible};
        let bounds = mist_bounds(MonitorBoundsPx {
            left: 0,
            top: 0,
            right: 1280,
            bottom: 720,
        });
        let mist = CenterMist::new(bounds, CenterMistStyle::default()).unwrap();
        let hwnd = HWND(mist.hwnd as *mut _);
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());
        assert!(mist.backdrop.as_ref().unwrap().uses_effect_brush());
        drop(mist);
        assert!(!unsafe { IsWindow(Some(hwnd)) }.as_bool());
    }

    #[test]
    fn mist_is_anchored_to_the_trigger_display_even_at_negative_origins() {
        let bounds = mist_bounds(MonitorBoundsPx {
            left: -1920,
            top: -180,
            right: 0,
            bottom: 900,
        });
        assert_eq!((bounds.right, bounds.top), (0, -180));
        assert!(bounds.width() > 700 && bounds.height() > 1000);
        assert!(bounds.left >= -1920 && bounds.bottom <= 900);

        // Standalone Network / Battery sheet positioned further left still stays inside mist.
        let compact = MonitorBoundsPx::new(0, 0, 1280, 720);
        let left_card = RectPx::new(620, 34, 940, 452);
        let expanded = mist_bounds_for_card(compact, left_card);
        assert_eq!(expanded.right, compact.right);
        assert!(expanded.left < left_card.left);
        assert!(expanded.left >= compact.left);
    }
}
