//! Reversible zero-flash layered cloak (`WS_EX_LAYERED | WS_EX_TRANSPARENT` + `LWA_ALPHA = 0`)
//! for suppressed native Windows taskbars (`Shell_TrayWnd` and every `Shell_SecondaryTrayWnd`).
//!
//! Why this exists:
//! On multi-monitor Windows 11 systems with `ABS_AUTOHIDE`, Explorer synchronously calls
//! `ShowWindow` / `SetWindowPos(SWP_SHOWWINDOW)` on `Shell_SecondaryTrayWnd` whenever apps open
//! or close on the primary monitor. Because `WINEVENT_OUTOFCONTEXT` fires asynchronously
//! (~5–20 ms later), reactive `SW_HIDE` alone always loses 1–2 DWM frames and causes visible
//! flashing on the extended monitor.
//!
//! Keeping suppressed taskbars cloaked at `LWA_ALPHA = 0` + `WS_EX_TRANSPARENT` guarantees DWM
//! composites 0 visible pixels and intercepts 0 pointer hits even during those milliseconds, while
//! recording every window's exact pre-cloak `GWL_EXSTYLE` / layered attributes for 100% lossless
//! restoration on clean exit, hot-toggle, panic, Ctrl+C, escape hotkey, or `--restore`.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{COLORREF, ERROR_SUCCESS, GetLastError, HWND, SetLastError};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GWL_EXSTYLE, GetAncestor, GetLayeredWindowAttributes, GetWindowLongPtrW, IsWindow,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, SetLayeredWindowAttributes, SetWindowLongPtrW,
    WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

use super::tray_guard::is_tray_window_class;

/// Mask of extended style bits temporarily added while a taskbar is cloaked.
const TRAY_CLOAK_EX_BITS: isize = (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize;

/// Original layered attributes captured if a taskbar window already had `WS_EX_LAYERED` prior to
/// cloaking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::explorer_guard) struct SavedTrayLayeredAttrs {
    pub(in crate::explorer_guard) color_key: u32,
    pub(in crate::explorer_guard) alpha: u8,
    pub(in crate::explorer_guard) flags: u32,
}

/// Exact pre-cloak style state saved before mutating a suppressed taskbar HWND.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::explorer_guard) struct SavedTrayCloak {
    pub(in crate::explorer_guard) orig_ex_style: isize,
    pub(in crate::explorer_guard) orig_layered: Option<SavedTrayLayeredAttrs>,
}

static CLOAKED_TRAYS: OnceLock<Mutex<HashMap<isize, SavedTrayCloak>>> = OnceLock::new();

fn cloaked_trays() -> &'static Mutex<HashMap<isize, SavedTrayCloak>> {
    CLOAKED_TRAYS.get_or_init(|| Mutex::new(HashMap::new()))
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

/// Returns `true` if `hwnd` is currently tracked as cloaked by `ExplorerGuard`.
pub(crate) fn is_tray_hwnd_cloaked(hwnd: HWND) -> bool {
    let raw = hwnd.0 as isize;
    if raw == 0 {
        return false;
    }
    cloaked_trays()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains_key(&raw)
}

/// Applies (or re-asserts if Explorer drifted) the reversible alpha-0 + click-through cloak on a
/// top-level taskbar HWND (`Shell_TrayWnd` or `Shell_SecondaryTrayWnd`).
///
/// - Rejects null, dead, or non-root (`WS_CHILD`) windows.
/// - Preserves the iron rule for `UpdateLayeredWindow`-drawn windows: if `WS_EX_LAYERED` is
///   already set on an untracked window and `GetLayeredWindowAttributes` fails, leaves it untouched.
/// - Zero-mutation fast path when already cloaked with `WS_EX_LAYERED | WS_EX_TRANSPARENT` and
///   `LWA_ALPHA == 0`.
pub(in crate::explorer_guard) fn cloak_tray_window(hwnd: HWND) -> bool {
    let raw = hwnd.0 as isize;
    if raw == 0 || !unsafe { IsWindow(Some(hwnd)).as_bool() } {
        return false;
    }
    if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
        return false;
    }

    let already_recorded = {
        let map = cloaked_trays().lock().unwrap_or_else(|e| e.into_inner());
        map.contains_key(&raw)
    };

    let Some(cur_ex) = read_ex_style(hwnd) else {
        return false;
    };

    if !already_recorded {
        let had_layered = (cur_ex & WS_EX_LAYERED.0 as isize) != 0;
        let orig_layered = if had_layered {
            // Never mutate an `UpdateLayeredWindow`-driven window whose LWA state cannot be read.
            let Some(attrs) = read_layered_attrs(hwnd) else {
                return false;
            };
            Some(attrs)
        } else {
            None
        };

        // Record original pre-cloak style BEFORE mutating so panic / Ctrl+C / emergency restore
        // always recovers the exact original window style.
        {
            let mut map = cloaked_trays().lock().unwrap_or_else(|e| e.into_inner());
            map.entry(raw).or_insert(SavedTrayCloak {
                orig_ex_style: cur_ex,
                orig_layered,
            });
        }
    }

    let want_ex = cur_ex | TRAY_CLOAK_EX_BITS;
    let mut style_written = false;
    if cur_ex != want_ex {
        if !write_ex_style(hwnd, want_ex) {
            if !already_recorded {
                let mut map = cloaked_trays().lock().unwrap_or_else(|e| e.into_inner());
                map.remove(&raw);
            }
            return false;
        }
        style_written = true;
    }

    // Fast path: skip redundant `SetLayeredWindowAttributes` when already alpha-0 layered.
    let needs_alpha_zero = style_written
        || read_layered_attrs(hwnd)
            .is_none_or(|a| a.alpha != 0 || (a.flags & LWA_ALPHA.0) == 0);
    if needs_alpha_zero
        && unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 0, LWA_ALPHA) }.is_err()
    {
        if !already_recorded {
            let saved = cloaked_trays()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&raw);
            if let Some(record) = saved {
                apply_saved_cloak_restore(hwnd, record);
            }
        }
        return false;
    }
    true
}

fn apply_saved_cloak_restore(hwnd: HWND, record: SavedTrayCloak) {
    if !unsafe { IsWindow(Some(hwnd)).as_bool() } {
        return;
    }
    match record.orig_layered {
        Some(saved) => {
            let _ = unsafe {
                SetLayeredWindowAttributes(
                    hwnd,
                    COLORREF(saved.color_key),
                    saved.alpha,
                    LAYERED_WINDOW_ATTRIBUTES_FLAGS(saved.flags),
                )
            };
            let _ = write_ex_style(hwnd, record.orig_ex_style);
        }
        None => {
            // Restore full opacity BEFORE stripping `WS_EX_LAYERED` so DWM never holds stale alpha=0.
            let _ = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA) };
            let _ = write_ex_style(hwnd, record.orig_ex_style);
        }
    }
}

/// Restores a previously cloaked taskbar HWND back to its exact pre-cloak `GWL_EXSTYLE` and
/// layered attributes. If `raw` is not in the in-memory map (e.g. standalone `--restore` after a
/// hard kill of a previous process) AND `raw` is a native taskbar class still stuck at
/// `WS_EX_LAYERED` + `LWA_ALPHA == 0`, clears the orphaned cloak back to opaque interactive state.
///
/// Returns `true` if any cloak state was restored.
pub(crate) fn restore_tray_cloak_or_orphaned(raw: isize) -> bool {
    if raw == 0 {
        return false;
    }
    let hwnd = HWND(raw as *mut c_void);
    let saved = cloaked_trays()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&raw);
    if let Some(record) = saved {
        apply_saved_cloak_restore(hwnd, record);
        return true;
    }

    // Standalone `--restore` / orphaned-process fallback for native Explorer taskbar classes only.
    if !unsafe { IsWindow(Some(hwnd)).as_bool() } || !is_tray_window_class(hwnd) {
        return false;
    }
    let Some(cur_ex) = read_ex_style(hwnd) else {
        return false;
    };
    if (cur_ex & WS_EX_LAYERED.0 as isize) == 0 {
        return false;
    }
    let Some(attrs) = read_layered_attrs(hwnd) else {
        return false;
    };
    if (attrs.flags & LWA_ALPHA.0) != 0 && attrs.alpha == 0 {
        let _ = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA) };
        let _ = write_ex_style(hwnd, cur_ex & !TRAY_CLOAK_EX_BITS);
        return true;
    }
    false
}

/// Drains and restores every currently tracked cloaked taskbar HWND. Idempotent.
pub(in crate::explorer_guard) fn restore_all_cloaked_trays() {
    let drained: Vec<(isize, SavedTrayCloak)> = {
        let mut map = cloaked_trays().lock().unwrap_or_else(|e| e.into_inner());
        map.drain().collect()
    };
    for (raw, record) in drained {
        if raw != 0 {
            apply_saved_cloak_restore(HWND(raw as *mut c_void), record);
        }
    }
}

#[cfg(test)]
pub(in crate::explorer_guard) fn cloaked_tray_count() -> usize {
    cloaked_trays()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .len()
}
