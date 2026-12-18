//! Thread-local hook context state, message pump helpers, and low-level event handlers.
//!
//! All low-level hook registration, unhook guards, and `HHOOK` ownership remain strictly confined
//! to `popover.rs`.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU,
    VK_RBUTTON, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, KBDLLHOOKSTRUCT, LLKHF_INJECTED, PostThreadMessageW, WM_APP, WM_KEYDOWN,
    WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::hit_test::RectPx;
use crate::raw_mouse_hub::{
    RI_MOUSE_LEFT_BUTTON_DOWN_FLAG, RI_MOUSE_LEFT_BUTTON_UP_FLAG,
    RI_MOUSE_MIDDLE_BUTTON_DOWN_FLAG, RI_MOUSE_RIGHT_BUTTON_DOWN_FLAG,
    RI_MOUSE_RIGHT_BUTTON_UP_FLAG,
};

use super::dismiss_tracker::{
    OutsideClickDismissOptions, OutsideHookShared, PopoverDismissAction, PopoverDismissTarget,
    PopoverDismissTracker, is_vk_high_bit_down,
};
use super::win_x_key::{WinXKeyDecision, WinXKeyState};

/// Private thread message posted from the low-level hook callback to its own hook thread loop so
/// user dismiss callbacks execute completely outside the OS low-level hook budget.
pub(super) const WM_DISMISS_TRIGGERED: u32 = WM_APP + 0x41;

/// Private thread message posted on `WM_LBUTTONUP` / `WM_RBUTTONUP` so the hook thread wakes
/// immediately after `CallNextHookEx` completes to sample live `GetAsyncKeyState` high bits.
pub(super) const WM_SYNC_BUTTON_STATE: u32 = WM_APP + 0x42;

/// Private thread message posted when `VK_MENU` (`Alt`) transitions in `WH_KEYBOARD_LL` while a
/// popover is open so live Option/Alt alternate menu labels refresh immediately.
pub(super) const WM_ALT_STATE_CHANGED: u32 = WM_APP + 0x43;

/// Private thread message posted when physical `Win+X` is intercepted by [`super::WinXHotkeyGuard`] so
/// Start Menu suppression (`0xFF` mask) and callback dispatch run outside the LL hook callback.
pub(super) const WM_WIN_X_TRIGGERED: u32 = WM_APP + 0x44;

/// Private thread message waking the dismiss thread when the async `WM_INPUT` hub delivers discrete
/// mouse button transitions (`RI_MOUSE_*`).
pub(super) const WM_RAW_MOUSE_BUTTON: u32 = WM_APP + 0x45;

/// Private thread message waking the persistent dismiss service thread to process Attach/Detach commands.
pub(super) const WM_DISMISS_SERVICE_CMD: u32 = WM_APP + 0x46;

pub(super) struct HookThreadContext {
    pub(super) thread_id: u32,
    pub(super) shared: Arc<OutsideHookShared>,
    pub(super) tracker: RefCell<PopoverDismissTracker>,
    pub(super) dismiss_on_escape: bool,
    /// Guards against the brief (<1ms) window where `WH_MOUSE_LL` delivers `WM_*BUTTONDOWN`
    /// slightly before Windows updates `GetAsyncKeyState` high bit. Cleared as soon as
    /// `GetAsyncKeyState` confirms down, `WM_*BUTTONUP` arrives, or one poll interval elapses.
    pub(super) pending_hook_left: std::cell::Cell<bool>,
    pub(super) pending_hook_right: std::cell::Cell<bool>,
    /// Optional pending Alt (`VK_MENU`) transition reported by `WH_KEYBOARD_LL`.
    pub(super) pending_hook_alt: std::cell::Cell<Option<bool>>,
    /// Tracks the latest `shared.rearm_generation` already applied to `tracker`.
    pub(super) last_rearm_gen: std::cell::Cell<usize>,
}

pub(super) struct ActiveHookEntry {
    pub(super) session_id: u64,
    pub(super) ctx: HookThreadContext,
}

thread_local! {
    static HOOK_THREAD_CTX: RefCell<Vec<ActiveHookEntry>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn sync_rearm_if_needed(ctx: &HookThreadContext) {
    let rearm_gen = ctx.shared.rearm_generation.load(Ordering::Acquire);
    if rearm_gen != ctx.last_rearm_gen.replace(rearm_gen) {
        let left = ctx.shared.rearm_left_down.load(Ordering::Acquire);
        let right = ctx.shared.rearm_right_down.load(Ordering::Acquire);
        ctx.pending_hook_left.set(false);
        ctx.pending_hook_right.set(false);
        let mut tracker = ctx.tracker.borrow_mut();
        *tracker = PopoverDismissTracker::new(left, right);
        if !left && !right {
            let _ = tracker.evaluate(false, false, None, RectPx::default(), &[]);
        }
    }
}

fn query_live_cursor_px() -> Option<(i32, i32)> {
    let mut pt = POINT::default();
    // SAFETY: `GetCursorPos` writes physical screen coordinates into `pt`.
    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
        Some((pt.x, pt.y))
    } else {
        None
    }
}

/// RAII guard clearing `HOOK_THREAD_CTX` after all installed hooks have been unhooked.
pub(super) struct HookThreadCtxGuard;

impl Drop for HookThreadCtxGuard {
    fn drop(&mut self) {
        let _ = HOOK_THREAD_CTX.try_with(|cell| cell.borrow_mut().clear());
    }
}

pub(super) fn attach_hook_session_ctx(
    session_id: u64,
    thread_id: u32,
    shared: &Arc<OutsideHookShared>,
    initial_tracker: PopoverDismissTracker,
    dismiss_on_escape: bool,
) {
    HOOK_THREAD_CTX.with(|cell| {
        let mut entries = cell.borrow_mut();
        entries.retain(|e| e.session_id != session_id);
        entries.push(ActiveHookEntry {
            session_id,
            ctx: HookThreadContext {
                thread_id,
                shared: Arc::clone(shared),
                tracker: RefCell::new(initial_tracker),
                dismiss_on_escape,
                pending_hook_left: std::cell::Cell::new(false),
                pending_hook_right: std::cell::Cell::new(false),
                pending_hook_alt: std::cell::Cell::new(None),
                last_rearm_gen: std::cell::Cell::new(0),
            },
        });
    });
}

pub(super) fn detach_hook_session_ctx(session_id: u64) {
    HOOK_THREAD_CTX.with(|cell| {
        cell.borrow_mut().retain(|e| e.session_id != session_id);
    });
}

pub(super) fn sync_initial_button_release_for(session_id: u64) {
    // Immediate tick-0 button sync: if opened after button release (e.g. Dock right-click
    // `on_secondary_press`), transition `wait_initial_release: true -> false` cleanly before
    // blocking, without ever dismissing.
    HOOK_THREAD_CTX.with(|cell| {
        let entries = cell.borrow();
        if let Some(entry) = entries.iter().find(|e| e.session_id == session_id) {
            let left_down = is_vk_high_bit_down(VK_LBUTTON);
            let right_down = is_vk_high_bit_down(VK_RBUTTON);
            let mut tracker = entry.ctx.tracker.borrow_mut();
            let _ = tracker.evaluate(left_down, right_down, None, RectPx::default(), &[]);
        }
    });
}

/// Returns `true` if `session_id` is in a transient state (waiting for initial opening button
/// release or awaiting `GetAsyncKeyState` sync for a pending raw mouse press) that requires
/// 16 ms polling instead of steady-state `INFINITE` blocking.
pub(super) fn session_needs_fast_poll(session_id: u64) -> bool {
    HOOK_THREAD_CTX.with(|cell| {
        let entries = cell.borrow();
        let Some(entry) = entries.iter().find(|e| e.session_id == session_id) else {
            return false;
        };
        if entry.ctx.shared.stopped.load(Ordering::Acquire)
            || entry.ctx.shared.dismissed.load(Ordering::Acquire)
            || entry.ctx.shared.paused.load(Ordering::Acquire)
        {
            return false;
        }
        std::cell::Cell::get(&entry.ctx.pending_hook_left)
            || std::cell::Cell::get(&entry.ctx.pending_hook_right)
            || entry.ctx.tracker.borrow().is_waiting_initial_release()
    })
}

pub(super) fn take_pending_hook_alt_for(session_id: u64) -> Option<bool> {
    HOOK_THREAD_CTX.with(|cell| {
        cell.borrow()
            .iter()
            .find(|e| e.session_id == session_id)
            .and_then(|e| e.ctx.pending_hook_alt.take())
    })
}

pub(super) fn update_alt_state_if_changed(
    shared: &OutsideHookShared,
    options: &OutsideClickDismissOptions,
    cb_tx: &std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>>,
    last_alt: &mut bool,
    alt_now: bool,
) {
    if alt_now != *last_alt {
        *last_alt = alt_now;
        shared.alt_down.store(alt_now, Ordering::Release);
        if let Some(ref on_alt) = options.on_alt_changed {
            let cb = Arc::clone(on_alt);
            if cb_tx.send(Box::new(move || cb(alt_now))).is_err() {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_alt(alt_now)));
            }
        }
    }
}

pub(super) fn evaluate_dismiss_poll_tick_for(
    session_id: u64,
    shared: &OutsideHookShared,
    options: &OutsideClickDismissOptions,
    cb_tx: &std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>>,
    last_alt: &mut bool,
) -> bool {
    // Poll `GetAsyncKeyState(VK_MENU)` on every wakeup/tick as a fail-safe so Alt release
    // outside hook focus or initial held-Alt state never stays stale.
    let async_alt = is_vk_high_bit_down(VK_MENU);
    update_alt_state_if_changed(shared, options, cb_tx, last_alt, async_alt);

    HOOK_THREAD_CTX.with(|cell| {
        let borrow = cell.borrow();
        let Some(entry) = borrow.iter().find(|e| e.session_id == session_id) else {
            return false;
        };
        let ctx = &entry.ctx;
        if ctx.shared.dismissed.load(Ordering::Acquire) {
            return false;
        }
        sync_rearm_if_needed(ctx);
        if ctx.shared.paused.load(Ordering::Acquire) {
            ctx.pending_hook_left.set(false);
            ctx.pending_hook_right.set(false);
            return false;
        }

        let async_left = is_vk_high_bit_down(VK_LBUTTON);
        let async_right = is_vk_high_bit_down(VK_RBUTTON);

        // Reconcile the sub-ms lag where `WM_INPUT` observed DOWN just before
        // `GetAsyncKeyState` updated; clear pending flag after one check either way.
        let left_down = if async_left {
            ctx.pending_hook_left.set(false);
            true
        } else {
            ctx.pending_hook_left.replace(false)
        };
        let right_down = if async_right {
            ctx.pending_hook_right.set(false);
            true
        } else {
            ctx.pending_hook_right.replace(false)
        };

        let mut tracker = ctx.tracker.borrow_mut();
        let needs_hit_test = !tracker.is_waiting_initial_release()
            && ((left_down && !tracker.prev_left_down)
                || (right_down && !tracker.prev_right_down));

        let action = if needs_hit_test {
            let cursor_px = query_live_cursor_px();
            if let Ok(target) = ctx.shared.target.try_read() {
                let (popover_rects, trigger_rects) = target.resolve_all_physical_rects();
                tracker.evaluate_multi(
                    left_down,
                    right_down,
                    cursor_px,
                    &popover_rects,
                    &trigger_rects,
                )
            } else {
                tracker.evaluate(left_down, right_down, None, RectPx::default(), &[])
            }
        } else {
            tracker.evaluate(left_down, right_down, None, RectPx::default(), &[])
        };

        action == PopoverDismissAction::Dismiss && !ctx.shared.dismissed.swap(true, Ordering::AcqRel)
    })
}

pub(super) fn handle_raw_mouse_button_event(btn_flags: u16, pt: (i32, i32)) {
    let left_up = (btn_flags & RI_MOUSE_LEFT_BUTTON_UP_FLAG) != 0;
    let right_up = (btn_flags & RI_MOUSE_RIGHT_BUTTON_UP_FLAG) != 0;
    let left_down = (btn_flags & RI_MOUSE_LEFT_BUTTON_DOWN_FLAG) != 0;
    let right_down = (btn_flags & RI_MOUSE_RIGHT_BUTTON_DOWN_FLAG) != 0;
    let middle_down = (btn_flags & RI_MOUSE_MIDDLE_BUTTON_DOWN_FLAG) != 0;

    if left_up || right_up {
        HOOK_THREAD_CTX.with(|cell| {
            let mut posted_sync = false;
            for entry in cell.borrow().iter() {
                let ctx = &entry.ctx;
                if ctx.shared.stopped.load(Ordering::Acquire) {
                    continue;
                }
                sync_rearm_if_needed(ctx);
                if left_up {
                    ctx.pending_hook_left.set(false);
                }
                if right_up {
                    ctx.pending_hook_right.set(false);
                }
                if !posted_sync && !ctx.shared.paused.load(Ordering::Acquire) {
                    posted_sync = true;
                    unsafe {
                        let _ = PostThreadMessageW(
                            ctx.thread_id,
                            WM_SYNC_BUTTON_STATE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            }
        });
    }

    if left_down || right_down || middle_down {
        let live_cursor = query_live_cursor_px().or(Some(pt));
        HOOK_THREAD_CTX.with(|cell| {
            for entry in cell.borrow().iter() {
                let ctx = &entry.ctx;
                if ctx.shared.stopped.load(Ordering::Acquire)
                    || ctx.shared.dismissed.load(Ordering::Acquire)
                {
                    continue;
                }
                sync_rearm_if_needed(ctx);
                if ctx.shared.paused.load(Ordering::Acquire) {
                    continue;
                }
                let mut tracker = ctx.tracker.borrow_mut();
                if tracker.is_waiting_initial_release() {
                    if left_down {
                        tracker.prev_left_down = true;
                    }
                    if right_down {
                        tracker.prev_right_down = true;
                    }
                    continue;
                }

                let next_left = if left_down {
                    ctx.pending_hook_left.set(true);
                    true
                } else {
                    tracker.prev_left_down
                };
                let next_right = if right_down {
                    ctx.pending_hook_right.set(true);
                    true
                } else {
                    tracker.prev_right_down
                };

                let action = if let Ok(target) = ctx.shared.target.try_read() {
                    let (popover_rects, trigger_rects) = target.resolve_all_physical_rects();
                    if left_down || right_down {
                        tracker.evaluate_multi(
                            next_left,
                            next_right,
                            live_cursor,
                            &popover_rects,
                            &trigger_rects,
                        )
                    } else if let Some((cx, cy)) = live_cursor {
                        let inside = popover_rects.iter().any(|r| r.contains(cx, cy))
                            || trigger_rects.iter().any(|r| r.contains(cx, cy));
                        if inside {
                            PopoverDismissAction::KeepOpen
                        } else {
                            PopoverDismissAction::Dismiss
                        }
                    } else {
                        PopoverDismissAction::KeepOpen
                    }
                } else {
                    PopoverDismissAction::KeepOpen
                };

                if action == PopoverDismissAction::Dismiss
                    && !ctx.shared.dismissed.swap(true, Ordering::AcqRel)
                {
                    unsafe {
                        let _ = PostThreadMessageW(
                            ctx.thread_id,
                            WM_DISMISS_TRIGGERED,
                            WPARAM(entry.session_id as usize),
                            LPARAM(0),
                        );
                    }
                }
            }
        });
    }
}

pub(super) fn handle_keyboard_hook_event(wparam: WPARAM, lparam: LPARAM) {
    let msg = wparam.0 as u32;
    // SAFETY: For `WH_KEYBOARD_LL` with `ncode >= 0`, `lparam` points to `KBDLLHOOKSTRUCT`.
    let vk = unsafe { (*(lparam.0 as *const KBDLLHOOKSTRUCT)).vkCode };
    let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

    if is_down && vk == u32::from(VK_ESCAPE.0) {
        HOOK_THREAD_CTX.with(|cell| {
            for entry in cell.borrow().iter() {
                let ctx = &entry.ctx;
                if ctx.dismiss_on_escape
                    && !ctx.shared.paused.load(Ordering::Acquire)
                    && !ctx.shared.stopped.load(Ordering::Acquire)
                    && !ctx.shared.dismissed.swap(true, Ordering::AcqRel)
                {
                    // SAFETY: Non-blocking post to our own hook thread.
                    unsafe {
                        let _ = PostThreadMessageW(
                            ctx.thread_id,
                            WM_DISMISS_TRIGGERED,
                            WPARAM(entry.session_id as usize),
                            LPARAM(0),
                        );
                    }
                }
            }
        });
    } else if (is_down || is_up)
        && (vk == u32::from(VK_MENU.0)
            || vk == u32::from(VK_LMENU.0)
            || vk == u32::from(VK_RMENU.0))
    {
        let next_alt = if is_down {
            true
        } else if vk == u32::from(VK_LMENU.0) {
            is_vk_high_bit_down(VK_RMENU)
        } else if vk == u32::from(VK_RMENU.0) {
            is_vk_high_bit_down(VK_LMENU)
        } else {
            false
        };
        HOOK_THREAD_CTX.with(|cell| {
            let mut posted = false;
            for entry in cell.borrow().iter() {
                let ctx = &entry.ctx;
                if !ctx.shared.stopped.load(Ordering::Acquire) {
                    ctx.pending_hook_alt.set(Some(next_alt));
                    if !posted {
                        posted = true;
                        unsafe {
                            let _ = PostThreadMessageW(
                                ctx.thread_id,
                                WM_ALT_STATE_CHANGED,
                                WPARAM(usize::from(next_alt)),
                                LPARAM(0),
                            );
                        }
                    }
                }
            }
        });
    }
}

pub(super) struct WinXHookContext {
    pub(super) thread_id: u32,
    pub(super) stopped: Arc<std::sync::atomic::AtomicBool>,
    pub(super) state: RefCell<WinXKeyState>,
}

thread_local! {
    static WINX_HOOK_CTX: RefCell<Option<WinXHookContext>> = const { RefCell::new(None) };
}

pub(super) struct WinXThreadCtxGuard;

impl Drop for WinXThreadCtxGuard {
    fn drop(&mut self) {
        let _ = WINX_HOOK_CTX.try_with(|cell| *cell.borrow_mut() = None);
    }
}

pub(super) fn init_winx_hook_ctx(
    thread_id: u32,
    stopped: &Arc<std::sync::atomic::AtomicBool>,
) {
    WINX_HOOK_CTX.with(|cell| {
        *cell.borrow_mut() = Some(WinXHookContext {
            thread_id,
            stopped: Arc::clone(stopped),
            state: RefCell::new(WinXKeyState::default()),
        });
    });
}

pub(super) fn handle_winx_keyboard_event(wparam: WPARAM, lparam: LPARAM) -> bool {
    let msg = wparam.0 as u32;
    // SAFETY: For `WH_KEYBOARD_LL` with `ncode >= 0`, `lparam` points to `KBDLLHOOKSTRUCT`.
    let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    let is_injected = (kb.flags.0 & LLKHF_INJECTED.0) != 0;
    let ctrl_down = is_vk_high_bit_down(VK_CONTROL)
        || is_vk_high_bit_down(VK_LCONTROL)
        || is_vk_high_bit_down(VK_RCONTROL);
    let alt_down = is_vk_high_bit_down(VK_MENU)
        || is_vk_high_bit_down(VK_LMENU)
        || is_vk_high_bit_down(VK_RMENU);
    let shift_down = is_vk_high_bit_down(VK_SHIFT)
        || is_vk_high_bit_down(VK_LSHIFT)
        || is_vk_high_bit_down(VK_RSHIFT);
    let async_win_down = is_vk_high_bit_down(VK_LWIN) || is_vk_high_bit_down(VK_RWIN);

    let decision = WINX_HOOK_CTX.with(|cell| {
        cell.borrow().as_ref().and_then(|ctx| {
            if ctx.stopped.load(Ordering::Acquire) {
                return None;
            }
            let decision = ctx.state.borrow_mut().evaluate(
                msg,
                kb.vkCode,
                is_injected,
                ctrl_down,
                alt_down,
                shift_down,
                async_win_down,
            );
            if decision == WinXKeyDecision::SwallowAndTrigger {
                // SAFETY: Non-blocking post to our own hook thread queue.
                unsafe {
                    let _ = PostThreadMessageW(
                        ctx.thread_id,
                        WM_WIN_X_TRIGGERED,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
            Some(decision)
        })
    });

    matches!(
        decision,
        Some(WinXKeyDecision::SwallowAndTrigger | WinXKeyDecision::SwallowSilent)
    )
}

pub(super) fn replace_shared_target_rects(
    shared: &OutsideHookShared,
    popover_rect_px: RectPx,
    grace_rect_px: Option<RectPx>,
) {
    let mut guard = shared
        .target
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.fallback_popover_rect_px = popover_rect_px;
    guard.extra_popover_rects_px.clear();
    guard.fallback_trigger_rects_px = grace_rect_px.into_iter().collect();
}

pub(super) fn replace_shared_target(shared: &OutsideHookShared, target: PopoverDismissTarget) {
    let mut guard = shared
        .target
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = target;
}
