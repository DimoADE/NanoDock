//! Pin window view wrapper, Win32 physical drag tracking, and wheel/keyboard gestures.

use std::sync::{Mutex, OnceLock};

use rune::{Cx, Drag, El, Key, KeyEvent, Phase, Spring, Tx, WheelEvent, el};
use shell_ui::shot::{ShotPinState, shot_pin_view};
use shell_win32::get_cursor_pos_px;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, GetWindowRect, LWA_ALPHA, SWP_FRAMECHANGED, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetLayeredWindowAttributes,
    SetWindowLongPtrW, SetWindowPos, WS_EX_LAYERED, WS_EX_TRANSPARENT, WindowFromPoint,
};

pub(crate) const PIN_ZOOM_MIN: u32 = 20;
pub(crate) const PIN_ZOOM_MAX: u32 = 500;
pub(crate) const PIN_ZOOM_STEP: i32 = 10;
pub(crate) const PIN_OPACITY_MIN: u32 = 10;
pub(crate) const PIN_OPACITY_MAX: u32 = 100;
pub(crate) const PIN_OPACITY_STEP: i32 = 5;
pub(crate) const PIN_MIN_DIP_W: f32 = 72.0;
pub(crate) const PIN_MIN_DIP_H: f32 = 64.0;
pub(crate) const PIN_FOLDED_DIP: f32 = 76.0;

#[derive(Clone, Copy)]
struct ActivePinDrag {
    hwnd: isize,
    win_origin_px: (i32, i32),
    cursor_start_px: (i32, i32),
}

static ACTIVE_PIN_DRAG: OnceLock<Mutex<Option<ActivePinDrag>>> = OnceLock::new();

fn active_drag_slot() -> &'static Mutex<Option<ActivePinDrag>> {
    ACTIVE_PIN_DRAG.get_or_init(|| Mutex::new(None))
}

/// Returns the current Win32 physical top-left screen origin of `hwnd`.
pub(crate) fn current_hwnd_origin(hwnd: isize) -> Option<(i32, i32)> {
    if hwnd == 0 {
        return None;
    }
    let mut rc = RECT::default();
    unsafe { GetWindowRect(HWND(hwnd as *mut _), &mut rc) }.ok()?;
    Some((rc.left, rc.top))
}

/// Toggles cross-process click-through style (`WS_EX_LAYERED | WS_EX_TRANSPARENT`) on `hwnd`.
///
/// Under Win32/DWM, `WS_EX_TRANSPARENT` alone without `WS_EX_LAYERED` does NOT pass mouse clicks
/// through DirectComposition (`WS_EX_NOREDIRECTIONBITMAP`) windows.
pub(crate) fn set_hwnd_click_through(hwnd: isize, enabled: bool) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let h = HWND(hwnd as *mut _);
        let cur = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let bits = (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize;
        let next = if enabled { cur | bits } else { cur & !bits };
        if next != cur {
            let _ = SetWindowLongPtrW(h, GWL_EXSTYLE, next);
            if enabled {
                let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            }
            let _ = SetWindowPos(
                h,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

fn handle_pin_window_drag(phase: Phase) {
    match phase {
        Phase::Down => {
            if let Some((cx, cy)) = get_cursor_pos_px() {
                let raw = unsafe { WindowFromPoint(POINT { x: cx, y: cy }) };
                let hwnd = raw.0 as isize;
                if let Some(origin) = current_hwnd_origin(hwnd) {
                    *active_drag_slot().lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(ActivePinDrag {
                            hwnd,
                            win_origin_px: origin,
                            cursor_start_px: (cx, cy),
                        });
                }
            }
        }
        Phase::Move => {
            let drag = *active_drag_slot().lock().unwrap_or_else(|e| e.into_inner());
            if let (Some(d), Some((cx, cy))) = (drag, get_cursor_pos_px()) {
                let nx = d.win_origin_px.0.saturating_add(cx - d.cursor_start_px.0);
                let ny = d.win_origin_px.1.saturating_add(cy - d.cursor_start_px.1);
                unsafe {
                    let _ = SetWindowPos(
                        HWND(d.hwnd as *mut _),
                        None,
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                    );
                }
            }
        }
        Phase::Up => {
            *active_drag_slot().lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }
}

fn handle_pin_wheel(st: &mut ShotPinState, ev: WheelEvent) -> bool {
    let delta = ev.ticks.unwrap_or(ev.dy);
    if delta.abs() <= f32::EPSILON {
        return false;
    }
    let dir = if delta > 0.0 { 1 } else { -1 };
    if ev.mods.ctrl || ev.mods.cmd {
        let next = (st.opacity_percent as i32 + dir * PIN_OPACITY_STEP)
            .clamp(PIN_OPACITY_MIN as i32, PIN_OPACITY_MAX as i32) as f32;
        if let Some(cb) = &st.callbacks.on_adjust_opacity {
            cb(next);
        }
    } else {
        let next = (st.zoom_percent as i32 + dir * PIN_ZOOM_STEP)
            .clamp(PIN_ZOOM_MIN as i32, PIN_ZOOM_MAX as i32) as f32;
        if let Some(cb) = &st.callbacks.on_adjust_zoom {
            cb(next);
        }
    }
    true
}

fn handle_pin_key(st: &mut ShotPinState, ev: &KeyEvent) -> bool {
    match &ev.key {
        Key::Escape => {
            if st.menu_open {
                st.menu_open = false;
            } else if let Some(cb) = &st.callbacks.on_close {
                cb();
            }
            true
        }
        Key::Command('c') => {
            if let Some(cb) = &st.callbacks.on_copy {
                cb();
            }
            true
        }
        Key::Command('s') => {
            if let Some(cb) = &st.callbacks.on_save {
                cb();
            }
            true
        }
        Key::Command('0') => {
            if let Some(cb) = &st.callbacks.on_reset_zoom {
                cb();
            }
            true
        }
        Key::Text(t) if !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.alt => {
            let Some(ch) = t.chars().next() else {
                return false;
            };
            match ch.to_ascii_uppercase() {
                '0' => {
                    if let Some(cb) = &st.callbacks.on_reset_zoom {
                        cb();
                    }
                    true
                }
                'R' => {
                    let cb = if ev.mods.shift {
                        &st.callbacks.on_rotate_ccw
                    } else {
                        &st.callbacks.on_rotate_cw
                    };
                    if let Some(f) = cb {
                        f();
                    }
                    true
                }
                'H' => {
                    if let Some(cb) = &st.callbacks.on_flip_h {
                        cb();
                    }
                    true
                }
                'V' => {
                    if let Some(cb) = &st.callbacks.on_flip_v {
                        cb();
                    }
                    true
                }
                'E' => {
                    if let Some(cb) = &st.callbacks.on_reannotate {
                        cb();
                    }
                    true
                }
                'T' | 'O' => {
                    if let Some(cb) = &st.callbacks.on_ocr {
                        cb();
                    }
                    true
                }
                'F' => {
                    if let Some(cb) = &st.callbacks.on_toggle_fold {
                        cb();
                    }
                    true
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// Host wrapper around `shell_ui::shot::shot_pin_view` binding window drag, double-click action,
/// wheel zoom / `Ctrl+Wheel` opacity, and full RustPin pin keyboard shortcuts.
pub(crate) fn pin_host_view(state: &ShotPinState, _cx: &mut Cx<ShotPinState>) -> El {
    let w = state.width_dip.max(PIN_MIN_DIP_W);
    let h = state.height_dip.max(PIN_MIN_DIP_H);
    let inner = shot_pin_view(state);
    el().key("shot-pin-host-wrap")
        .size(w, h)
        .motion(Spring::NONE)
        .focusable(true)
        .no_focus_ring()
        .hit()
        .on_drag(|st: &mut ShotPinState, d: &mut Drag, _tx: &mut Tx| {
            if st.menu_open && d.phase == Phase::Down {
                st.menu_open = false;
                return;
            }
            if d.phase == Phase::Down
                && (st.bar_hovered || ((st.hovered || st.bar_hovered) && !st.folded && d.y <= 44.0))
            {
                return;
            }
            handle_pin_window_drag(d.phase);
        })
        .on_double_press(|st: &mut ShotPinState| {
            if st.bar_hovered {
                return;
            }
            if st.folded {
                if let Some(cb) = &st.callbacks.on_toggle_fold {
                    cb();
                }
            } else if let Some(cb) = &st.callbacks.on_reannotate {
                cb();
            }
        })
        .on_wheel(|st: &mut ShotPinState, ev: WheelEvent, _tx: &mut Tx| handle_pin_wheel(st, ev))
        .on_key_preview(|st: &mut ShotPinState, ev: &KeyEvent, _tx: &mut Tx| handle_pin_key(st, ev))
        .child(inner)
}
