//! Reversible dual-layer zero-flash cloak (`WS_EX_LAYERED | WS_EX_TRANSPARENT` + `LWA_ALPHA = 0`
//! combined with `DWMWA_CLOAK = 1`) for suppressed native Windows taskbars (`Shell_TrayWnd` and
//! every `Shell_SecondaryTrayWnd`).
//!
//! Why two layers exist:
//! 1. On multi-monitor Windows 11 systems with `ABS_AUTOHIDE`, Explorer synchronously calls
//!    `ShowWindow` / `SetWindowPos(SWP_SHOWWINDOW)` on `Shell_SecondaryTrayWnd` whenever apps open
//!    or close on the primary monitor. Keeping suppressed taskbars at `LWA_ALPHA = 0` +
//!    `WS_EX_TRANSPARENT` guarantees 0 visible pixels and 0 pointer hits during async WinEvent lag.
//! 2. On Windows 11 24H2–26H2 XAML taskbars (`Shell_TrayWnd`), Explorer can re-show the window or
//!    draw via `UpdateLayeredWindow` where `GetLayeredWindowAttributes` fails. Adding `DWMWA_CLOAK`
//!    (`DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &1u32, 4)`) instructs DWM directly to stop
//!    compositing the HWND even when layered attributes cannot be mutated, while remaining 100%
//!    reversible (`DWMWA_CLOAK = 0u32`) on clean exit, hot-toggle, panic, Ctrl+C, escape hotkey,
//!    or `--restore`.

use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{COLORREF, ERROR_SUCCESS, GetLastError, HWND, SetLastError};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAK, DWMWA_CLOAKED, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GWL_EXSTYLE, GetAncestor, GetLayeredWindowAttributes, GetWindowLongPtrW,
    HWND_TOPMOST, IsWindow, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, WS_EX_LAYERED,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT,
};

use super::tray_guard::is_tray_window_class;

/// Mask of extended style bits temporarily added while a taskbar is layered-cloaked.
pub(in crate::explorer_guard) const TRAY_CLOAK_EX_BITS: isize =
    (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize;

/// Original layered attributes captured if a taskbar window already had `WS_EX_LAYERED` prior to
/// cloaking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::explorer_guard) struct SavedTrayLayeredAttrs {
    pub(in crate::explorer_guard) color_key: u32,
    pub(in crate::explorer_guard) alpha: u8,
    pub(in crate::explorer_guard) flags: u32,
}

/// Exact pre-cloak style and DWM state saved before mutating a suppressed taskbar HWND.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::explorer_guard) struct SavedTrayCloak {
    pub(in crate::explorer_guard) orig_ex_style: isize,
    pub(in crate::explorer_guard) orig_layered: Option<SavedTrayLayeredAttrs>,
    pub(in crate::explorer_guard) layered_applied: bool,
    pub(in crate::explorer_guard) dwm_cloaked: bool,
}

/// Narrow Win32/DWM seam enabling deterministic unit tests of the dual-layer cloak state machine.
pub(in crate::explorer_guard) trait TrayCloakOps {
    fn is_live_root_window(&self, raw: isize) -> bool;
    fn read_ex_style(&self, raw: isize) -> Option<isize>;
    fn write_ex_style(&self, raw: isize, ex_style: isize) -> bool;
    fn read_layered_attrs(&self, raw: isize) -> Option<SavedTrayLayeredAttrs>;
    fn write_layered_attrs(&self, raw: isize, attrs: SavedTrayLayeredAttrs) -> bool;
    fn read_dwm_cloaked(&self, raw: isize) -> Option<u32>;
    fn set_dwm_cloak(&self, raw: isize, cloaked: bool) -> bool;
}

struct Win32TrayCloakOps;

impl TrayCloakOps for Win32TrayCloakOps {
    fn is_live_root_window(&self, raw: isize) -> bool {
        if raw == 0 {
            return false;
        }
        let hwnd = HWND(raw as *mut c_void);
        unsafe { IsWindow(Some(hwnd)).as_bool() && GetAncestor(hwnd, GA_ROOT) == hwnd }
    }

    fn read_ex_style(&self, raw: isize) -> Option<isize> {
        read_ex_style(HWND(raw as *mut c_void))
    }

    fn write_ex_style(&self, raw: isize, ex_style: isize) -> bool {
        write_ex_style(HWND(raw as *mut c_void), ex_style)
    }

    fn read_layered_attrs(&self, raw: isize) -> Option<SavedTrayLayeredAttrs> {
        read_layered_attrs(HWND(raw as *mut c_void))
    }

    fn write_layered_attrs(&self, raw: isize, attrs: SavedTrayLayeredAttrs) -> bool {
        if raw == 0 {
            return false;
        }
        let hwnd = HWND(raw as *mut c_void);
        unsafe {
            SetLayeredWindowAttributes(
                hwnd,
                COLORREF(attrs.color_key),
                attrs.alpha,
                LAYERED_WINDOW_ATTRIBUTES_FLAGS(attrs.flags),
            )
        }
        .is_ok()
    }

    fn read_dwm_cloaked(&self, raw: isize) -> Option<u32> {
        read_dwm_cloaked(HWND(raw as *mut c_void))
    }

    fn set_dwm_cloak(&self, raw: isize, cloaked: bool) -> bool {
        set_dwm_cloak(HWND(raw as *mut c_void), cloaked)
    }
}

/// In-memory ledger tracking every taskbar HWND cloaked by `ExplorerGuard`.
#[derive(Debug, Default)]
pub(in crate::explorer_guard) struct TrayCloakLedger {
    entries: HashMap<isize, SavedTrayCloak>,
}

impl TrayCloakLedger {
    #[inline]
    pub(in crate::explorer_guard) fn contains(&self, raw: isize) -> bool {
        self.entries.contains_key(&raw)
    }

    #[cfg(test)]
    #[inline]
    pub(in crate::explorer_guard) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    #[inline]
    pub(in crate::explorer_guard) fn record_for(&self, raw: isize) -> Option<SavedTrayCloak> {
        self.entries.get(&raw).copied()
    }

    /// Applies (or re-asserts after Explorer drift) both the layered alpha-0 cloak and
    /// `DWMWA_CLOAK = 1` on `raw`.
    ///
    /// - Rejects null, dead, or non-root (`WS_CHILD`) windows.
    /// - Preserves the iron rule for `UpdateLayeredWindow`-drawn windows: if `WS_EX_LAYERED` is
    ///   already set on an untracked window and `GetLayeredWindowAttributes` fails, leaves
    ///   `GWL_EXSTYLE` / `LWA` untouched and still applies `DWMWA_CLOAK = 1`.
    /// - Returns `true` if at least one cloak layer (layered or DWM) is active.
    pub(in crate::explorer_guard) fn cloak(&mut self, raw: isize, ops: &impl TrayCloakOps) -> bool {
        if raw == 0 || !ops.is_live_root_window(raw) {
            return false;
        }

        let existing = self.entries.get(&raw).copied();
        let cur_ex = ops.read_ex_style(raw);

        let (mut record, can_try_layered) = if let Some(saved) = existing {
            let allow_layered = saved.layered_applied
                || saved.orig_layered.is_some()
                || (saved.orig_ex_style & WS_EX_LAYERED.0 as isize) == 0;
            (saved, allow_layered && cur_ex.is_some())
        } else {
            let orig_ex = cur_ex.unwrap_or(0);
            let had_layered = cur_ex.is_some_and(|ex| (ex & WS_EX_LAYERED.0 as isize) != 0);
            let (orig_layered, allow_layered) = if cur_ex.is_none() {
                (None, false)
            } else if had_layered {
                match ops.read_layered_attrs(raw) {
                    Some(attrs) => (Some(attrs), true),
                    // Never mutate an `UpdateLayeredWindow`-driven window's layered attributes;
                    // fall through to `DWMWA_CLOAK` instead of abandoning cloaking completely.
                    None => (None, false),
                }
            } else {
                (None, true)
            };
            let initial = SavedTrayCloak {
                orig_ex_style: orig_ex,
                orig_layered,
                layered_applied: false,
                dwm_cloaked: false,
            };
            // Record pre-cloak state BEFORE mutating so emergency restore always sees it.
            self.entries.insert(raw, initial);
            (initial, allow_layered)
        };

        let mut layered_ok = false;
        if can_try_layered && let Some(ex) = cur_ex {
            layered_ok = apply_layered_cloak_step(raw, ex, &record, existing.is_some(), ops);
            if layered_ok {
                record.layered_applied = true;
            }
        }

        let dwm_already_cloaked =
            record.dwm_cloaked && ops.read_dwm_cloaked(raw).is_some_and(|flags| flags != 0);
        let dwm_ok = if dwm_already_cloaked {
            true
        } else if ops.set_dwm_cloak(raw, true) {
            record.dwm_cloaked = true;
            true
        } else {
            false
        };

        if layered_ok || dwm_ok {
            self.entries.insert(raw, record);
            true
        } else {
            if existing.is_none() {
                self.entries.remove(&raw);
            }
            false
        }
    }

    /// Removes `raw` from the ledger and symmetrically restores both `DWMWA_CLOAK = 0` and any
    /// layered attributes that were modified. Returns `true` if `raw` was tracked.
    #[cfg(test)]
    pub(in crate::explorer_guard) fn uncloak(
        &mut self,
        raw: isize,
        ops: &impl TrayCloakOps,
    ) -> bool {
        let Some(record) = self.entries.remove(&raw) else {
            return false;
        };
        apply_saved_cloak_restore(raw, record, ops);
        true
    }

    /// Drains and restores every currently tracked cloaked taskbar HWND. Idempotent.
    #[cfg(test)]
    pub(in crate::explorer_guard) fn restore_all(&mut self, ops: &impl TrayCloakOps) {
        let drained: Vec<(isize, SavedTrayCloak)> = self.entries.drain().collect();
        for (raw, record) in drained {
            if raw != 0 {
                apply_saved_cloak_restore(raw, record, ops);
            }
        }
    }
}

fn apply_layered_cloak_step(
    raw: isize,
    cur_ex: isize,
    record: &SavedTrayCloak,
    already_recorded: bool,
    ops: &impl TrayCloakOps,
) -> bool {
    let want_ex = cur_ex | TRAY_CLOAK_EX_BITS;
    let mut style_written = false;
    if cur_ex != want_ex {
        if !ops.write_ex_style(raw, want_ex) {
            return false;
        }
        style_written = true;
    }

    let needs_alpha_zero = style_written
        || ops
            .read_layered_attrs(raw)
            .is_none_or(|a| a.alpha != 0 || (a.flags & LWA_ALPHA.0) == 0);
    if needs_alpha_zero {
        let ok = ops.write_layered_attrs(
            raw,
            SavedTrayLayeredAttrs {
                color_key: 0,
                alpha: 0,
                flags: LWA_ALPHA.0,
            },
        );
        if !ok {
            if !already_recorded && style_written {
                let _ = ops.write_ex_style(raw, record.orig_ex_style);
            }
            return false;
        }
    }
    true
}

fn apply_saved_cloak_restore(raw: isize, record: SavedTrayCloak, ops: &impl TrayCloakOps) {
    if raw == 0 || !ops.is_live_root_window(raw) {
        return;
    }
    if record.dwm_cloaked {
        let _ = ops.set_dwm_cloak(raw, false);
    }
    if !record.layered_applied {
        return;
    }
    match record.orig_layered {
        Some(saved) => {
            let _ = ops.write_layered_attrs(raw, saved);
            let _ = ops.write_ex_style(raw, record.orig_ex_style);
        }
        None => {
            // Restore full opacity BEFORE stripping `WS_EX_LAYERED` so DWM never holds stale alpha=0.
            let _ = ops.write_layered_attrs(
                raw,
                SavedTrayLayeredAttrs {
                    color_key: 0,
                    alpha: 255,
                    flags: LWA_ALPHA.0,
                },
            );
            let _ = ops.write_ex_style(raw, record.orig_ex_style);
        }
    }
}

static CLOAKED_TRAYS: OnceLock<Mutex<TrayCloakLedger>> = OnceLock::new();
static DEMOTED_TRAY_ZORDERS: OnceLock<Mutex<HashMap<isize, bool>>> = OnceLock::new();
static LAST_DWM_CLOAK_FAIL_LOG_SECS: AtomicU64 = AtomicU64::new(0);
const DWM_CLOAK_FAIL_LOG_INTERVAL_SECS: u64 = 60;

fn cloaked_trays() -> &'static Mutex<TrayCloakLedger> {
    CLOAKED_TRAYS.get_or_init(|| Mutex::new(TrayCloakLedger::default()))
}

fn demoted_tray_zorders() -> &'static Mutex<HashMap<isize, bool>> {
    DEMOTED_TRAY_ZORDERS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Records `raw -> was_topmost` once without overwriting an earlier pre-demotion topmost flag.
/// Returns `true` when `raw` was newly inserted.
fn insert_demoted_zorder(map: &mut HashMap<isize, bool>, raw: isize, was_topmost: bool) -> bool {
    if raw == 0 || map.contains_key(&raw) {
        return false;
    }
    map.insert(raw, was_topmost);
    true
}

/// Captures `hwnd`'s pre-demotion `WS_EX_TOPMOST` state before moving it to `HWND_BOTTOM` so
/// clean exit, hot-toggle, emergency restore, and `--restore` can restore its topmost band.
pub(in crate::explorer_guard) fn record_demoted_tray_zorder(hwnd: HWND) -> bool {
    let raw = hwnd.0 as isize;
    if raw == 0 {
        return false;
    }
    let was_topmost = read_ex_style(hwnd).is_some_and(|ex| (ex & WS_EX_TOPMOST.0 as isize) != 0);
    let mut map = demoted_tray_zorders()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    insert_demoted_zorder(&mut map, raw, was_topmost)
}

/// Removes a newly recorded demotion entry if `SetWindowPos(HWND_BOTTOM)` failed immediately.
pub(in crate::explorer_guard) fn unrecord_demoted_tray_zorder(raw: isize) {
    if raw == 0 {
        return;
    }
    let mut map = demoted_tray_zorders()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    map.remove(&raw);
}

fn restore_demoted_tray_zorder(raw: isize) -> bool {
    if raw == 0 {
        return false;
    }
    let was_topmost = demoted_tray_zorders()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&raw);
    if was_topmost != Some(true) {
        return false;
    }
    let hwnd = HWND(raw as *mut c_void);
    if !unsafe { IsWindow(Some(hwnd)).as_bool() } {
        return false;
    }
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    };
    true
}

fn restore_all_demoted_tray_zorders() {
    let drained: Vec<(isize, bool)> = {
        let mut map = demoted_tray_zorders()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        map.drain().collect()
    };
    for (raw, was_topmost) in drained {
        if raw == 0 || !was_topmost {
            continue;
        }
        let hwnd = HWND(raw as *mut c_void);
        if unsafe { IsWindow(Some(hwnd)).as_bool() } {
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
            };
        }
    }
}

#[inline]
fn should_log_dwm_cloak_failure(
    slot: &AtomicU64,
    now_secs: u64,
    min_interval_secs: u64,
) -> bool {
    let prev = slot.load(Ordering::Acquire);
    (prev == 0 || now_secs.saturating_sub(prev) >= min_interval_secs)
        && slot
            .compare_exchange(prev, now_secs.max(1), Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
}

fn format_dwm_cloak_failure(raw_hwnd: isize, cloaked: bool, hr: u32) -> String {
    let flag = u32::from(cloaked);
    format!(
        "explorer_guard DwmSetWindowAttribute(DWMWA_CLOAK={flag}) failed hwnd=0x{raw_hwnd:x} hr=0x{hr:08x}"
    )
}

fn log_dwm_cloak_failure_throttled(hwnd: HWND, cloaked: bool, hr: u32) {
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1);
    if should_log_dwm_cloak_failure(
        &LAST_DWM_CLOAK_FAIL_LOG_SECS,
        now_secs,
        DWM_CLOAK_FAIL_LOG_INTERVAL_SECS,
    ) {
        crate::logger::log_warn(format_dwm_cloak_failure(hwnd.0 as isize, cloaked, hr));
    }
}

fn read_ex_style(hwnd: HWND) -> Option<isize> {
    if hwnd.0.is_null() {
        return None;
    }
    unsafe {
        SetLastError(ERROR_SUCCESS);
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if style == 0 && GetLastError() != ERROR_SUCCESS {
            return None;
        }
        Some(style)
    }
}

fn write_ex_style(hwnd: HWND, ex_style: isize) -> bool {
    if hwnd.0.is_null() {
        return false;
    }
    unsafe {
        SetLastError(ERROR_SUCCESS);
        let prev = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style);
        !(prev == 0 && GetLastError() != ERROR_SUCCESS)
    }
}

fn read_layered_attrs(hwnd: HWND) -> Option<SavedTrayLayeredAttrs> {
    if hwnd.0.is_null() {
        return None;
    }
    let mut cr = COLORREF(0);
    let mut alpha = 0u8;
    let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
    let ok = unsafe {
        GetLayeredWindowAttributes(hwnd, Some(&mut cr), Some(&mut alpha), Some(&mut flags))
    }
    .is_ok();
    ok.then_some(SavedTrayLayeredAttrs {
        color_key: cr.0,
        alpha,
        flags: flags.0,
    })
}

/// Reads `DWMWA_CLOAKED` flags (`0` when uncloaked, non-zero when DWM-cloaked).
pub(in crate::explorer_guard) fn read_dwm_cloaked(hwnd: HWND) -> Option<u32> {
    if hwnd.0.is_null() || !unsafe { IsWindow(Some(hwnd)).as_bool() } {
        return None;
    }
    let mut cloaked: u32 = 0;
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast::<c_void>(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok()
    .then_some(cloaked)
}

fn set_dwm_cloak(hwnd: HWND, cloaked: bool) -> bool {
    if hwnd.0.is_null() || !unsafe { IsWindow(Some(hwnd)).as_bool() } {
        return false;
    }
    let value: u32 = u32::from(cloaked);
    match unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            (&raw const value).cast::<c_void>(),
            size_of::<u32>() as u32,
        )
    } {
        Ok(()) => true,
        Err(err) => {
            let hr = err.code().0 as u32;
            log_dwm_cloak_failure_throttled(hwnd, cloaked, hr);
            false
        }
    }
}

/// Returns `true` if `hwnd` is currently tracked as cloaked by `ExplorerGuard`.
pub(crate) fn is_tray_hwnd_cloaked(hwnd: HWND) -> bool {
    let raw = hwnd.0 as isize;
    if raw == 0 {
        return false;
    }
    cloaked_trays()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(raw)
}

/// Applies (or re-asserts if Explorer drifted) the dual-layer reversible cloak (`WS_EX_LAYERED |
/// WS_EX_TRANSPARENT` + `LWA_ALPHA = 0`, plus `DWMWA_CLOAK = 1`) on a top-level taskbar HWND.
pub(in crate::explorer_guard) fn cloak_tray_window(hwnd: HWND) -> bool {
    let raw = hwnd.0 as isize;
    if raw == 0 {
        return false;
    }
    let mut ledger = cloaked_trays().lock().unwrap_or_else(|e| e.into_inner());
    ledger.cloak(raw, &Win32TrayCloakOps)
}

/// Symmetrically restores a tracked cloaked taskbar HWND (`DWMWA_CLOAK = 0` and pre-cloak
/// `GWL_EXSTYLE` / layered attributes). Returns `true` if `hwnd` was tracked.
pub(in crate::explorer_guard) fn uncloak_tray_window(hwnd: HWND) -> bool {
    let raw = hwnd.0 as isize;
    if raw == 0 {
        return false;
    }
    let record = cloaked_trays()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entries
        .remove(&raw);
    if let Some(saved) = record {
        apply_saved_cloak_restore(raw, saved, &Win32TrayCloakOps);
        return true;
    }
    false
}

/// Restores a previously cloaked taskbar HWND back to its exact pre-cloak `DWMWA_CLOAK`,
/// `GWL_EXSTYLE`, and layered attributes. If `raw` is not in the in-memory map (e.g. standalone
/// `--restore` after a hard kill of a previous process) AND `raw` is a native taskbar class still
/// stuck DWM-cloaked or at `WS_EX_LAYERED` + `LWA_ALPHA == 0`, clears the orphaned cloak back to
/// opaque interactive state.
///
/// Returns `true` if any cloak state was restored.
pub(crate) fn restore_tray_cloak_or_orphaned(raw: isize) -> bool {
    if raw == 0 {
        return false;
    }
    let hwnd = HWND(raw as *mut c_void);
    let restored_zorder = restore_demoted_tray_zorder(raw);
    if uncloak_tray_window(hwnd) {
        return true;
    }

    // Standalone `--restore` / orphaned-process fallback for native Explorer taskbar classes only.
    if !unsafe { IsWindow(Some(hwnd)).as_bool() } || !is_tray_window_class(hwnd) {
        return restored_zorder;
    }
    let mut restored_any = false;
    if read_dwm_cloaked(hwnd).is_some_and(|flags| flags != 0) && set_dwm_cloak(hwnd, false) {
        restored_any = true;
    }
    if let Some(cur_ex) = read_ex_style(hwnd) {
        if (cur_ex & WS_EX_LAYERED.0 as isize) != 0
            && let Some(attrs) = read_layered_attrs(hwnd)
            && (attrs.flags & LWA_ALPHA.0) != 0
            && attrs.alpha == 0
        {
            let _ = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA) };
            let _ = write_ex_style(hwnd, cur_ex & !TRAY_CLOAK_EX_BITS);
            restored_any = true;
        }
        if !restored_zorder && (cur_ex & WS_EX_TOPMOST.0 as isize) == 0 {
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
            };
            restored_any = true;
        }
    }
    restored_any || restored_zorder
}

/// Drains and restores every currently tracked cloaked taskbar HWND. Idempotent.
pub(in crate::explorer_guard) fn restore_all_cloaked_trays() {
    let drained: Vec<(isize, SavedTrayCloak)> = {
        let mut ledger = cloaked_trays().lock().unwrap_or_else(|e| e.into_inner());
        ledger.entries.drain().collect()
    };
    for (raw, record) in drained {
        if raw != 0 {
            apply_saved_cloak_restore(raw, record, &Win32TrayCloakOps);
        }
    }
    restore_all_demoted_tray_zorders();
}

#[cfg(test)]
pub(in crate::explorer_guard) fn cloaked_tray_count() -> usize {
    cloaked_trays()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .len()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::atomic::AtomicU64;

    use super::{
        format_dwm_cloak_failure, insert_demoted_zorder, should_log_dwm_cloak_failure,
    };

    #[test]
    fn dwm_cloak_failure_log_throttles_after_first_error_and_formats_hresult() {
        let slot = AtomicU64::new(0);
        assert!(should_log_dwm_cloak_failure(&slot, 100, 60));
        assert!(!should_log_dwm_cloak_failure(&slot, 100, 60));
        assert!(!should_log_dwm_cloak_failure(&slot, 159, 60));
        assert!(should_log_dwm_cloak_failure(&slot, 160, 60));
        assert!(!should_log_dwm_cloak_failure(&slot, 180, 60));

        let msg_cloak = format_dwm_cloak_failure(0x1234, true, 0x8007_0005);
        assert!(msg_cloak.contains("DWMWA_CLOAK=1"));
        assert!(msg_cloak.contains("hwnd=0x1234"));
        assert!(msg_cloak.contains("hr=0x80070005"));

        let msg_uncloak = format_dwm_cloak_failure(0x5678, false, 0x8000_4005);
        assert!(msg_uncloak.contains("DWMWA_CLOAK=0"));
        assert!(msg_uncloak.contains("hwnd=0x5678"));
        assert!(msg_uncloak.contains("hr=0x80004005"));
    }

    #[test]
    fn demoted_zorder_record_preserves_initial_topmost_flag() {
        let mut map = HashMap::new();
        assert!(!insert_demoted_zorder(&mut map, 0, true));
        assert!(insert_demoted_zorder(&mut map, 0xABCD, true));
        // Subsequent fallback attempts after demotion observe WS_EX_TOPMOST == 0 and must NOT
        // overwrite the original `was_topmost = true` bit.
        assert!(!insert_demoted_zorder(&mut map, 0xABCD, false));
        assert_eq!(map.get(&0xABCD), Some(&true));
    }
}
