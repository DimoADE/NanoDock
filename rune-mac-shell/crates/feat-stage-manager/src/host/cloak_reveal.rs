//! Atomic group reveal, layered/DWM self-healing, Z-order batch commit, and WAL release split
//! from [`super::cloak`] so both modules stay compact and single-responsibility.

use std::ffi::c_void;
use std::mem::size_of;

use shell_win32::{
    LWA_ALPHA_FLAG, LayeredWindowOps, MinAnimateSuppressor, SavedLayeredAttributes,
    WS_EX_LAYERED_BIT, Win32LayeredWindowOps, allow_set_foreground_window_any,
    is_window_uipi_elevated, restore_minimized_window_atomic,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAK, DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BeginDeferWindowPos, DeferWindowPos, EndDeferWindowPos, GetWindowPlacement, GetWindowRect,
    HWND_TOP, IsIconic, IsWindow, SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos,
    ShowWindowAsync, WINDOWPLACEMENT, WPF_RESTORETOMAXIMIZED,
};

use super::cloak::{
    CloakMethod, MIN_ANIMATE_ASYNC_OP_DELAY, WindowCloakTable, force_activate_stage_leader,
    sanitize_captured_orig_ex_style,
};
use super::shm_watchdog::WatchdogShmGuard;

/// Returns `true` only when a window whose layered/extended style was just restored is settled on
/// the desktop (not newly async-restored via `SC_RESTORE`, not `IsIconic`, and not at a minimized
/// `-32000` sentinel rect). Issuing `SetWindowPos(..., SWP_FRAMECHANGED | SWP_SHOWWINDOW)` while
/// `WS_MINIMIZE` has cleared before the window leaves `(-32000, -32000)` permanently bakes the
/// sentinel rect into `rcNormalPosition`.
#[inline]
pub fn should_apply_post_reveal_frame_changed(
    was_async_restored: bool,
    is_iconic: bool,
    cur_rect_px: Option<(i32, i32, i32, i32)>,
) -> bool {
    !was_async_restored
        && !is_iconic
        && cur_rect_px
            .is_some_and(|rect| !super::topology::is_minimized_or_sentinel_rect(false, rect))
}

/// Unconditionally self-heals non-ULW windows returning to stage (`alpha = 255`, stripping transient
/// `WS_EX_TRANSPARENT` and added `WS_EX_LAYERED`) while respecting `UpdateLayeredWindow` apps.
/// Returns `true` only when a layered attribute or extended style bit was actually mutated.
pub fn reveal_self_heal_window_with_ops(
    ops: &dyn LayeredWindowOps,
    raw_hwnd: isize,
    saved_orig_ex: Option<isize>,
    saved_lwa: Option<SavedLayeredAttributes>,
) -> bool {
    if raw_hwnd == 0 || !ops.is_window(raw_hwnd) {
        return false;
    }
    let Some(cur_ex) = ops.get_ex_style(raw_hwnd) else {
        return false;
    };
    let cur_has_layered = (cur_ex & WS_EX_LAYERED_BIT) != 0;
    let cur_lwa = cur_has_layered
        .then(|| ops.get_layered_attributes(raw_hwnd))
        .flatten();
    let is_ulw = cur_has_layered
        && cur_lwa.is_none()
        && saved_orig_ex
            .is_none_or(|orig| (orig & WS_EX_LAYERED_BIT) != 0 && saved_lwa.is_none());
    if is_ulw {
        let target_ex = sanitize_captured_orig_ex_style(saved_orig_ex.unwrap_or(cur_ex));
        if target_ex != cur_ex {
            let _ = ops.set_ex_style(raw_hwnd, target_ex);
            return true;
        }
        return false;
    }

    let mut mutated = false;
    if cur_has_layered {
        mutated = true;
        match saved_lwa.filter(|s| s.alpha > 2) {
            Some(s) => {
                let _ = ops.set_layered_attributes(raw_hwnd, s.color_key, s.alpha, s.flags);
            }
            None => {
                let _ = ops.set_layered_attributes(raw_hwnd, 0, 255, LWA_ALPHA_FLAG);
            }
        }
    }
    let target_ex = match saved_orig_ex {
        Some(orig) => sanitize_captured_orig_ex_style(orig),
        None => sanitize_captured_orig_ex_style(cur_ex) & !WS_EX_LAYERED_BIT,
    };
    if target_ex != cur_ex {
        let _ = ops.set_ex_style(raw_hwnd, target_ex);
        mutated = true;
    }
    mutated
}

/// Pure policy deciding whether `restore_cloaked_or_iconic_states` must skip issuing an
/// immediate Win32 restore (`ShowWindowAsync(SW_SHOWMAXIMIZED)` / `SC_RESTORE`) for `hwnd`
/// because the OS (e.g. `Alt+Tab` / Task Switcher) already activated and is asynchronously
/// restoring `hwnd`. Issuing a second restore while the OS `SC_RESTORE` is still queued causes
/// a Double-Restore / order-inversion race that unmaximizes a maximized window.
#[inline]
pub const fn should_defer_external_iconic_restore(
    hwnd: isize,
    external_activated_hwnd: Option<isize>,
    is_iconic: bool,
) -> bool {
    is_iconic && matches!(external_activated_hwnd, Some(ext) if ext == hwnd)
}

/// Window whose iconic restore was deferred because the OS (`Alt+Tab`) already activated it;
/// verified after a short settle window so a launcher that only called `SetForegroundWindow`
/// without restoring still recovers cleanly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DeferredExternalRestore {
    pub(super) hwnd: isize,
    pub(super) was_maximized: bool,
}

/// Atomically restores minimized / DWM-cloaked / `LWA_ALPHA` windows, commits `BeginDeferWindowPos`
/// Z-order, restores original styles & WAL, and reliably focuses the stage leader.
pub fn reveal_incoming_group_atomically(
    hwnds: &[isize],
    focus_hwnd: Option<isize>,
    table: &mut WindowCloakTable,
    wal: Option<&WatchdogShmGuard>,
) {
    let _ = reveal_incoming_group_with_external_hint(hwnds, focus_hwnd, None, table, wal);
}

/// Variant of [`reveal_incoming_group_atomically`] aware of an externally OS-activated HWND
/// (e.g. `Alt+Tab` `EVENT_SYSTEM_FOREGROUND`): avoids issuing a duplicate restore command against
/// that HWND while the OS restore is still in flight, returning any deferred iconic HWND so the
/// orchestrator can verify completion after a short settle window.
pub(super) fn reveal_incoming_group_with_external_hint(
    hwnds: &[isize],
    focus_hwnd: Option<isize>,
    external_activated_hwnd: Option<isize>,
    table: &mut WindowCloakTable,
    wal: Option<&WatchdogShmGuard>,
) -> Vec<DeferredExternalRestore> {
    let mut live: Vec<isize> = hwnds
        .iter()
        .copied()
        .filter(|&h| h != 0 && unsafe { IsWindow(Some(HWND(h as *mut c_void))).as_bool() })
        .collect();
    if live.is_empty() {
        return Vec::new();
    }

    // Restore companion windows before the focused stage leader so `SC_RESTORE` order
    // does not leave a background companion on top of `focus_hwnd`.
    if let Some(fh) = focus_hwnd
        && let Some(pos) = live.iter().position(|&h| h == fh)
    {
        live.remove(pos);
        live.push(fh);
    }

    let (async_restored, deferred_external) =
        restore_cloaked_or_iconic_states(&live, external_activated_hwnd, table);
    batch_commit_zorder(&live, &async_restored);
    restore_styles_and_wal(&live, &async_restored, table, wal);

    if let Some(fh) = focus_hwnd.filter(|h| live.contains(h))
        && !deferred_external.iter().any(|d| d.hwnd == fh)
    {
        force_activate_stage_leader(fh);
    }
    deferred_external
}

/// Fallback restore invoked strictly after the external-activation settle window if the OS only
/// transferred foreground focus without actually un-minimizing the window.
pub(super) fn restore_deferred_external_iconic_hwnd(raw: isize, was_maximized: bool) {
    if raw == 0 {
        return;
    }
    let hwnd = HWND(raw as *mut c_void);
    if !unsafe { IsWindow(Some(hwnd)).as_bool() } || !unsafe { IsIconic(hwnd).as_bool() } {
        return;
    }
    restore_minimized_respecting_maximized(raw, hwnd, was_maximized);
}

/// Self-heals and uncloaks a still-live window before dropping its cloak record (e.g. during
/// unexpected `WinHide`/`WinCloaked` teardown), guaranteeing no `alpha=0 | WS_EX_TRANSPARENT`
/// zombie window can ever remain unreachable.
pub fn self_heal_cloaked_window_before_remove(
    raw_hwnd: isize,
    table: &mut WindowCloakTable,
    wal: Option<&WatchdogShmGuard>,
) {
    if raw_hwnd == 0 || !table.contains(raw_hwnd) {
        return;
    }
    let hwnd = HWND(raw_hwnd as *mut c_void);
    if !unsafe { IsWindow(Some(hwnd)).as_bool() } {
        table.remove(raw_hwnd);
        if let Some(shm) = wal {
            shm.table().unregister_after_reveal(raw_hwnd);
        }
        return;
    }
    if table.is_our_dwm_cloak(raw_hwnd) {
        let zero: u32 = 0;
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CLOAK,
                (&zero as *const u32).cast(),
                size_of::<u32>() as u32,
            );
        }
    }
    restore_styles_and_wal(&[raw_hwnd], &[], table, wal);
    table.clean_orig_ex_styles.remove(&raw_hwnd);
}

/// Pure policy deciding whether restoring a minimized window should explicitly invoke
/// `ShowWindowAsync(SW_SHOWMAXIMIZED)` before falling back to `restore_minimized_window_atomic`.
///
/// Non-elevated maximized windows (`was_maximized || restore_to_max_armed`) restore deterministically
/// via `SW_SHOWMAXIMIZED` without risking `SC_RESTORE`/`SW_RESTORE` unmaximizing custom-chrome apps.
#[inline]
pub const fn should_restore_via_show_maximized(
    is_elevated_uipi: bool,
    was_maximized: bool,
    restore_to_max_armed: bool,
) -> bool {
    !is_elevated_uipi && (was_maximized || restore_to_max_armed)
}

fn restore_minimized_respecting_maximized(raw: isize, hwnd: HWND, was_maximized: bool) {
    let _min_sup = MinAnimateSuppressor::acquire_with_delay(MIN_ANIMATE_ASYNC_OP_DELAY);
    let mut wp = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    let restore_to_max_armed = unsafe { GetWindowPlacement(hwnd, &mut wp) }.is_ok()
        && wp.showCmd == SW_SHOWMINIMIZED.0 as u32
        && (wp.flags.0 & WPF_RESTORETOMAXIMIZED.0) != 0;
    if should_restore_via_show_maximized(
        is_window_uipi_elevated(raw),
        was_maximized,
        restore_to_max_armed,
    ) {
        allow_set_foreground_window_any();
        if unsafe { ShowWindowAsync(hwnd, SW_SHOWMAXIMIZED).as_bool() } {
            return;
        }
    }
    let _ = restore_minimized_window_atomic(raw);
}

fn restore_cloaked_or_iconic_states(
    live: &[isize],
    external_activated_hwnd: Option<isize>,
    table: &WindowCloakTable,
) -> (Vec<isize>, Vec<DeferredExternalRestore>) {
    let mut async_restored = Vec::new();
    let mut deferred_external = Vec::new();
    for &raw in live {
        let hwnd = HWND(raw as *mut c_void);
        match table.entries.get(&raw).map(|e| e.method) {
            Some(CloakMethod::DwmCloak) => {
                let zero: u32 = 0;
                unsafe {
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_CLOAK,
                        (&zero as *const u32).cast(),
                        size_of::<u32>() as u32,
                    );
                }
            }
            Some(CloakMethod::MinimizedFallback { was_maximized, .. }) => {
                let is_iconic = unsafe { IsIconic(hwnd).as_bool() };
                if should_defer_external_iconic_restore(raw, external_activated_hwnd, is_iconic) {
                    deferred_external.push(DeferredExternalRestore {
                        hwnd: raw,
                        was_maximized,
                    });
                    async_restored.push(raw);
                } else if is_iconic {
                    restore_minimized_respecting_maximized(raw, hwnd, was_maximized);
                    async_restored.push(raw);
                }
            }
            Some(CloakMethod::LayeredAlpha { .. }) | None => {
                let is_iconic = unsafe { IsIconic(hwnd).as_bool() };
                if should_defer_external_iconic_restore(raw, external_activated_hwnd, is_iconic) {
                    let was_maximized = table
                        .last_known_maximized
                        .get(&raw)
                        .copied()
                        .unwrap_or(false);
                    deferred_external.push(DeferredExternalRestore {
                        hwnd: raw,
                        was_maximized,
                    });
                    async_restored.push(raw);
                } else if is_iconic {
                    restore_minimized_respecting_maximized(raw, hwnd, false);
                    async_restored.push(raw);
                }
            }
        }
    }
    (async_restored, deferred_external)
}

fn batch_commit_zorder(live: &[isize], async_restored: &[isize]) {
    let non_iconic: Vec<isize> = live
        .iter()
        .copied()
        .filter(|&raw| {
            !async_restored.contains(&raw)
                && !unsafe { IsIconic(HWND(raw as *mut c_void)).as_bool() }
        })
        .collect();
    if non_iconic.is_empty() {
        return;
    }
    if let Ok(mut hdwp) = unsafe { BeginDeferWindowPos(non_iconic.len() as i32) } {
        let mut insert_after = HWND_TOP;
        let z_flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        for &raw in non_iconic.iter().rev() {
            let hwnd = HWND(raw as *mut c_void);
            if let Ok(next_hdwp) =
                unsafe { DeferWindowPos(hdwp, hwnd, Some(insert_after), 0, 0, 0, 0, z_flags) }
            {
                hdwp = next_hdwp;
                insert_after = hwnd;
            }
        }
        unsafe {
            let _ = EndDeferWindowPos(hdwp);
        }
    }
}

/// Testable core of [`restore_styles_and_wal`]: restores styles, DWM transitions, and WAL ONLY
/// for windows actually present in `table.entries` (never replaying cached `clean_orig_ex_styles`
/// onto uncloaked windows) and clears any cached `clean_orig_ex_styles` entry upon reveal.
pub(super) fn restore_styles_and_wal_with_ops(
    live: &[isize],
    table: &mut WindowCloakTable,
    wal: Option<&WatchdogShmGuard>,
    ops: &dyn LayeredWindowOps,
    mut on_style_mutated: impl FnMut(isize),
    mut on_finish_cloaked: impl FnMut(isize),
) {
    for &raw in live {
        let clean_backup = table.clean_orig_ex_styles.remove(&raw);
        let Some(entry) = table.entries.remove(&raw) else {
            // Window was not cloaked by Stage Manager: never replay cached styles or touch WAL.
            continue;
        };
        let was_minimized_fallback =
            matches!(entry.method, CloakMethod::MinimizedFallback { .. });
        let (saved_ex, saved_lwa) = match entry.method {
            CloakMethod::LayeredAlpha {
                orig_ex_style,
                orig_layered,
            } => (
                Some(sanitize_captured_orig_ex_style(orig_ex_style)),
                orig_layered,
            ),
            _ => match clean_backup {
                Some((ex, lwa)) => (Some(sanitize_captured_orig_ex_style(ex)), lwa),
                None => (None, None),
            },
        };
        if !was_minimized_fallback
            && reveal_self_heal_window_with_ops(ops, raw, saved_ex, saved_lwa)
        {
            on_style_mutated(raw);
        }
        on_finish_cloaked(raw);
        if let Some(shm) = wal {
            shm.table().unregister_after_reveal(raw);
        }
    }
}

fn restore_styles_and_wal(
    live: &[isize],
    async_restored: &[isize],
    table: &mut WindowCloakTable,
    wal: Option<&WatchdogShmGuard>,
) {
    let ops = Win32LayeredWindowOps;
    restore_styles_and_wal_with_ops(
        live,
        table,
        wal,
        &ops,
        |raw| {
            let hwnd = HWND(raw as *mut c_void);
            let is_iconic = unsafe { IsIconic(hwnd).as_bool() };
            let mut rc = RECT::default();
            let cur_rect_px = unsafe { GetWindowRect(hwnd, &mut rc) }
                .is_ok()
                .then_some((rc.left, rc.top, rc.right, rc.bottom));
            if should_apply_post_reveal_frame_changed(
                async_restored.contains(&raw),
                is_iconic,
                cur_rect_px,
            ) {
                let flags = SWP_NOMOVE
                    | SWP_NOSIZE
                    | SWP_NOZORDER
                    | SWP_NOACTIVATE
                    | SWP_FRAMECHANGED
                    | SWP_SHOWWINDOW;
                unsafe {
                    let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, flags);
                }
            }
        },
        |raw| {
            let hwnd = HWND(raw as *mut c_void);
            let zero: u32 = 0;
            unsafe {
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_TRANSITIONS_FORCEDISABLED,
                    (&zero as *const u32).cast(),
                    size_of::<u32>() as u32,
                );
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;
    use windows::Win32::UI::WindowsAndMessaging::{WS_EX_APPWINDOW, WS_EX_TRANSPARENT};

    #[derive(Default)]
    struct MockLayeredOps {
        ex_styles: Mutex<HashMap<isize, isize>>,
        lwa: Mutex<HashMap<isize, SavedLayeredAttributes>>,
    }

    impl LayeredWindowOps for MockLayeredOps {
        fn is_window(&self, hwnd: isize) -> bool {
            self.ex_styles.lock().unwrap().contains_key(&hwnd)
        }
        fn get_ex_style(&self, hwnd: isize) -> Option<isize> {
            self.ex_styles.lock().unwrap().get(&hwnd).copied()
        }
        fn set_ex_style(&self, hwnd: isize, ex_style: isize) -> bool {
            self.ex_styles.lock().unwrap().insert(hwnd, ex_style);
            true
        }
        fn get_layered_attributes(&self, hwnd: isize) -> Option<SavedLayeredAttributes> {
            self.lwa.lock().unwrap().get(&hwnd).copied()
        }
        fn set_layered_attributes(
            &self,
            hwnd: isize,
            color_key: u32,
            alpha: u8,
            flags: u32,
        ) -> bool {
            self.lwa.lock().unwrap().insert(
                hwnd,
                SavedLayeredAttributes {
                    color_key,
                    alpha,
                    flags,
                },
            );
            true
        }
    }

    #[test]
    fn post_reveal_frame_changed_guard_blocks_async_restored_iconic_and_sentinel_rects() {
        let sentinel = Some((-32000, -32000, -31840, -31972));
        let normal = Some((120, 80, 1280, 820));
        let left_monitor = Some((-1920, 40, -640, 840));

        assert!(!should_apply_post_reveal_frame_changed(true, false, normal));
        assert!(!should_apply_post_reveal_frame_changed(true, false, sentinel));
        assert!(!should_apply_post_reveal_frame_changed(false, true, normal));
        assert!(!should_apply_post_reveal_frame_changed(false, false, sentinel));
        assert!(!should_apply_post_reveal_frame_changed(false, false, None));
        assert!(!should_apply_post_reveal_frame_changed(
            false,
            false,
            Some((100, 100, 100, 400))
        ));

        assert!(should_apply_post_reveal_frame_changed(false, false, normal));
        assert!(should_apply_post_reveal_frame_changed(
            false,
            false,
            left_monitor
        ));
    }

    #[test]
    fn restore_styles_and_wal_skips_frame_changed_for_async_restored_or_sentinel_layered_window() {
        const ASYNC_HWND: isize = 0x9101;
        const SENTINEL_HWND: isize = 0x9102;
        const SETTLED_HWND: isize = 0x9103;

        let orig_ex = WS_EX_APPWINDOW.0 as isize;
        let cloaked_ex = orig_ex | WS_EX_LAYERED_BIT | (WS_EX_TRANSPARENT.0 as isize);
        let ops = MockLayeredOps::default();
        let mut table = WindowCloakTable::default();
        for hwnd in [ASYNC_HWND, SENTINEL_HWND, SETTLED_HWND] {
            ops.ex_styles.lock().unwrap().insert(hwnd, cloaked_ex);
            ops.lwa.lock().unwrap().insert(
                hwnd,
                SavedLayeredAttributes {
                    color_key: 0,
                    alpha: 1,
                    flags: LWA_ALPHA_FLAG,
                },
            );
            table.insert_test_cloak_entry(
                hwnd,
                CloakMethod::LayeredAlpha {
                    orig_ex_style: orig_ex,
                    orig_layered: None,
                },
            );
        }

        let async_restored = [ASYNC_HWND];
        let rects = HashMap::from([
            (ASYNC_HWND, (-32000, -32000, -31840, -31972)),
            (SENTINEL_HWND, (-32000, -32000, -31840, -31972)),
            (SETTLED_HWND, (200, 120, 1400, 900)),
        ]);
        let mut swp_called = Vec::new();
        let mut finished = Vec::new();
        restore_styles_and_wal_with_ops(
            &[ASYNC_HWND, SENTINEL_HWND, SETTLED_HWND],
            &mut table,
            None,
            &ops,
            |raw| {
                if should_apply_post_reveal_frame_changed(
                    async_restored.contains(&raw),
                    false,
                    rects.get(&raw).copied(),
                ) {
                    swp_called.push(raw);
                }
            },
            |raw| finished.push(raw),
        );

        for hwnd in [ASYNC_HWND, SENTINEL_HWND, SETTLED_HWND] {
            assert_eq!(ops.ex_styles.lock().unwrap()[&hwnd], orig_ex);
            assert_eq!(ops.lwa.lock().unwrap()[&hwnd].alpha, 255);
            assert!(!table.contains(hwnd));
        }
        assert_eq!(finished, vec![ASYNC_HWND, SENTINEL_HWND, SETTLED_HWND]);
        assert_eq!(swp_called, vec![SETTLED_HWND]);
    }
}
