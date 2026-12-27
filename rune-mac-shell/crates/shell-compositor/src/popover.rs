//! Multi-surface overlay controllers for `PopoverWindow` and `SpotlightWindow`.
//!
//! Provides smart monitor-clamped placement math, non-activating (`PopoverWindow`) and
//! focus-acquiring (`SpotlightWindow`) show/hide lifecycles synchronized with
//! [`crate::backdrop::HostBackdropController`], plus zero-idle-cost auto-dismiss mechanisms:
//!
//! - [`FocusDismissSubclass`] — `SetWindowSubclass` intercepting `WM_ACTIVATE` (`WA_INACTIVE`)
//!   for focus-bearing windows (`SpotlightWindow`).
//! - [`OutsideClickDismissGuard`] — async `WM_INPUT` (`RIDEV_INPUTSINK`) button watcher
//!   plus optional dedicated-thread `WH_KEYBOARD_LL` (`VK_ESCAPE` / `VK_MENU`) active strictly
//!   while a `WS_EX_NOACTIVATE` popover is visible, with 0 `WH_MOUSE_LL` pointer hooks and
//!   0% idle CPU cost.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::Duration;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_MENU;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HHOOK, HOOKPROC, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx,
    PM_NOREMOVE, PM_REMOVE, PeekMessageW, PostThreadMessageW, QS_ALLINPUT, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WINDOWS_HOOK_ID, WM_QUIT, WM_USER,
};

use crate::hit_test::RectPx;
use crate::{CompositorError, Result};

#[path = "popover_host/dismiss_tracker.rs"]
mod dismiss_tracker;
#[path = "popover_host/focus_dismiss.rs"]
mod focus_dismiss;
#[path = "popover_host/hook_dispatch.rs"]
mod hook_dispatch;
#[path = "popover_host/menu_drag_hit_test.rs"]
mod menu_drag_hit_test;
#[path = "popover_host/overlay_window.rs"]
mod overlay_window;
#[path = "popover_host/placement.rs"]
mod placement;
#[path = "popover_host/win_x_key.rs"]
mod win_x_key;

pub use crate::window_style::{configure_popover_window, configure_spotlight_window};
pub use dismiss_tracker::{
    OutsideClickDismissOptions, PopoverDismissAction, PopoverDismissTarget,
    PopoverDismissTracker, get_window_rect_px, local_dip_rect_to_screen_px,
    should_dismiss_outside_click, should_dismiss_outside_click_any_rect,
    should_dismiss_outside_click_rects,
};
pub use focus_dismiss::FocusDismissSubclass;
pub use menu_drag_hit_test::{
    MenuDragTarget, hit_test_menubar_and_popover_rects, hit_test_menubar_and_popover_screen_pt,
    hit_test_menubar_and_popover_with_card_px, hit_test_menubar_and_popover_with_cards_px,
};
pub use overlay_window::{
    acquire_overlay_foreground_focus, compute_volume_hud_rect_px, hide_overlay_window,
    hide_volume_hud_window, position_overlay_window_cloaked, position_overlay_window_hidden,
    show_popover_window, show_popover_window_with_margin, show_popover_window_with_regions,
    show_spotlight_window, show_spotlight_window_with_margin, show_volume_hud_window,
    show_volume_hud_window_with_margin,
};
pub use placement::{
    MonitorBoundsPx, POPOVER_ANCHOR_GAP_DIP, POPOVER_EDGE_MARGIN_DIP, PopoverAnchor,
    compute_popover_rect_px, compute_spotlight_rect_px, expand_card_rect_with_shadow_margin_px,
    get_primary_monitor_bounds_px,
};
pub use win_x_key::{WinXKeyDecision, WinXKeyState};

use dismiss_tracker::{OutsideHookShared, is_vk_high_bit_down};
use hook_dispatch::{
    HookThreadCtxGuard, WM_ALT_STATE_CHANGED, WM_DISMISS_SERVICE_CMD, WM_DISMISS_TRIGGERED,
    WM_RAW_MOUSE_BUTTON, WM_SYNC_BUTTON_STATE, WM_WIN_X_TRIGGERED, WinXThreadCtxGuard,
    attach_hook_session_ctx, detach_hook_session_ctx, evaluate_dismiss_poll_tick_for,
    handle_keyboard_hook_event, handle_raw_mouse_button_event, handle_winx_keyboard_event,
    init_winx_hook_ctx, replace_shared_target, replace_shared_target_rects,
    session_needs_fast_poll, sync_initial_button_release_for, take_pending_hook_alt_for,
    update_alt_state_if_changed,
};
use win_x_key::inject_win_menu_mask_keyup;

#[cfg(test)]
#[allow(unused_imports)]
use std::cell::RefCell;
#[cfg(test)]
#[allow(unused_imports)]
use crate::backdrop::HostBackdropController;
#[cfg(test)]
#[allow(unused_imports)]
use crate::window_style::get_hwnd_dpi_scale;
#[cfg(test)]
#[allow(unused_imports)]
use hook_dispatch::{HookThreadContext, sync_rearm_if_needed};
#[cfg(test)]
#[allow(unused_imports)]
use windows::Win32::UI::Input::KeyboardAndMouse::VK_LWIN;
#[cfg(test)]
#[allow(unused_imports)]
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, WA_INACTIVE, WM_ACTIVATE, WM_KEYDOWN, WM_KEYUP,
};

// ---------------------------------------------------------------------------
// OutsideClickDismissGuard + Persistent Lazy-Started Input Hook Service
// ---------------------------------------------------------------------------

struct AttachSessionCmd {
    session_id: u64,
    shared: Arc<OutsideHookShared>,
    initial_tracker: PopoverDismissTracker,
    initial_alt: bool,
    options: OutsideClickDismissOptions,
    on_dismiss: Arc<dyn Fn() + Send + Sync>,
    reply_tx: mpsc::SyncSender<Result<()>>,
}

enum DismissServiceCommand {
    Attach(AttachSessionCmd),
    Detach {
        session_id: u64,
        done_tx: Option<mpsc::SyncSender<()>>,
    },
}

struct DismissHookServiceHandle {
    thread_id: u32,
    hook_thread_rust_id: ThreadId,
    commands: Arc<Mutex<VecDeque<DismissServiceCommand>>>,
}

static DISMISS_HOOK_SERVICE: Mutex<Option<Arc<DismissHookServiceHandle>>> = Mutex::new(None);
static NEXT_DISMISS_SESSION_ID: AtomicU64 = AtomicU64::new(1);
const DISMISS_SERVICE_REPLY_TIMEOUT: Duration = Duration::from_millis(800);

fn ensure_dismiss_hook_service() -> Result<Arc<DismissHookServiceHandle>> {
    let mut guard = DISMISS_HOOK_SERVICE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(svc) = guard.as_ref() {
        return Ok(Arc::clone(svc));
    }

    let commands = Arc::new(Mutex::new(VecDeque::<DismissServiceCommand>::new()));
    let thread_commands = Arc::clone(&commands);
    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<(u32, ThreadId)>>(1);

    thread::Builder::new()
        .name("shell-popover-dismiss-hook".to_string())
        .spawn(move || {
            run_persistent_dismiss_service_thread(thread_commands, ready_tx);
        })
        .map_err(|e| CompositorError::win32("spawn(OutsideClickDismissGuard)", e.to_string()))?;

    let (thread_id, hook_thread_rust_id) = match ready_rx.recv_timeout(DISMISS_SERVICE_REPLY_TIMEOUT)
    {
        Ok(Ok(ids)) => ids,
        Ok(Err(err)) => return Err(err),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            return Err(CompositorError::win32(
                "OutsideClickDismissGuard",
                "timed out waiting for persistent hook service thread initialization",
            ));
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            return Err(CompositorError::win32(
                "OutsideClickDismissGuard",
                "persistent hook service thread exited before initialization completed",
            ));
        }
    };

    let svc = Arc::new(DismissHookServiceHandle {
        thread_id,
        hook_thread_rust_id,
        commands,
    });
    *guard = Some(Arc::clone(&svc));
    Ok(svc)
}

/// On-demand low-level input hook guard that dismisses a non-activating `PopoverWindow` strictly
/// on a post-release rising-edge press outside its physical `GetWindowRect` and outside its active
/// trigger button's physical screen rect, or on `Escape`, and optionally tracks live `VK_MENU`
/// (`Alt`) transitions for alternate menu labels.
///
/// Backed by a lazily started persistent background service thread so opening and closing popovers
/// performs zero OS thread spawns/joins and incurs **0% idle hook/CPU cost** (`INFINITE` wait with
/// all hooks uninstalled when no popover is open, and steady-state `INFINITE` wait while open).
pub struct OutsideClickDismissGuard {
    session_id: u64,
    service: Arc<DismissHookServiceHandle>,
    shared: Arc<OutsideHookShared>,
    paused: Arc<AtomicBool>,
}

impl OutsideClickDismissGuard {
    /// Installs an active async `WM_INPUT` (`RIDEV_INPUTSINK`) + `WH_KEYBOARD_LL` (`VK_ESCAPE`)
    /// dismiss guard for the popover at `popover_rect_px`, ignoring clicks inside `grace_rect_px`.
    pub fn start(
        popover_rect_px: RectPx,
        grace_rect_px: Option<RectPx>,
        on_dismiss: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self> {
        Self::start_for_target(
            PopoverDismissTarget::from_rects(popover_rect_px, grace_rect_px),
            true,
            on_dismiss,
        )
    }

    /// Installs an active async `WM_INPUT` (`RIDEV_INPUTSINK`) dismiss guard, optionally also
    /// watching `VK_ESCAPE` via `WH_KEYBOARD_LL`.
    pub fn start_with_options(
        popover_rect_px: RectPx,
        grace_rect_px: Option<RectPx>,
        dismiss_on_escape: bool,
        on_dismiss: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self> {
        Self::start_for_target(
            PopoverDismissTarget::from_rects(popover_rect_px, grace_rect_px),
            dismiss_on_escape,
            on_dismiss,
        )
    }

    /// Installs an active dismiss guard backed by live `GetWindowRect(popover_hwnd)` and
    /// `GetWindowRect(trigger_owner_hwnd)` queries and a strict [`PopoverDismissTracker`].
    pub fn start_for_target(
        target: PopoverDismissTarget,
        dismiss_on_escape: bool,
        on_dismiss: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self> {
        Self::start_with_callbacks(
            target,
            OutsideClickDismissOptions {
                dismiss_on_escape,
                initially_paused: false,
                on_alt_changed: None,
            },
            on_dismiss,
        )
    }

    /// Installs an active dismiss guard with full [`OutsideClickDismissOptions`], including live
    /// `VK_MENU` (`Alt`) change notifications while `PopoverWindow` is open.
    pub fn start_with_callbacks(
        target: PopoverDismissTarget,
        options: OutsideClickDismissOptions,
        on_dismiss: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Self> {
        // Sample live high-bit (`0x8000`) states synchronously on open BEFORE waking the service
        // thread so fast opening presses are captured accurately.
        let initial_tracker = PopoverDismissTracker::from_live_buttons();
        let initial_alt = is_vk_high_bit_down(VK_MENU);
        let paused = Arc::new(AtomicBool::new(options.initially_paused));

        let service = ensure_dismiss_hook_service()?;
        let session_id = NEXT_DISMISS_SESSION_ID.fetch_add(1, Ordering::Relaxed);

        let shared = Arc::new(OutsideHookShared {
            target: RwLock::new(target),
            dismissed: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            alt_down: AtomicBool::new(initial_alt),
            paused: Arc::clone(&paused),
            rearm_generation: AtomicUsize::new(0),
            rearm_left_down: AtomicBool::new(false),
            rearm_right_down: AtomicBool::new(false),
        });

        let (reply_tx, reply_rx) = mpsc::sync_channel::<Result<()>>(1);
        {
            let mut q = service
                .commands
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            q.push_back(DismissServiceCommand::Attach(AttachSessionCmd {
                session_id,
                shared: Arc::clone(&shared),
                initial_tracker,
                initial_alt,
                options,
                on_dismiss,
                reply_tx,
            }));
        }
        // SAFETY: `service.thread_id` initialized its Win32 message queue before exposing its TID.
        if let Err(err) = unsafe {
            PostThreadMessageW(
                service.thread_id,
                WM_DISMISS_SERVICE_CMD,
                WPARAM(0),
                LPARAM(0),
            )
        } {
            let mut q = service
                .commands
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            q.retain(|cmd| {
                !matches!(cmd, DismissServiceCommand::Attach(a) if a.session_id == session_id)
            });
            return Err(CompositorError::win32(
                "PostThreadMessageW(WM_DISMISS_SERVICE_CMD)",
                err.to_string(),
            ));
        }

        match reply_rx.recv_timeout(DISMISS_SERVICE_REPLY_TIMEOUT) {
            Ok(Ok(())) => Ok(Self {
                session_id,
                service,
                shared,
                paused,
            }),
            Ok(Err(err)) => Err(err),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                shared.stopped.store(true, Ordering::Release);
                {
                    let mut q = service
                        .commands
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    q.retain(|cmd| {
                        !matches!(cmd, DismissServiceCommand::Attach(a) if a.session_id == session_id)
                    });
                    q.push_back(DismissServiceCommand::Detach {
                        session_id,
                        done_tx: None,
                    });
                }
                // SAFETY: Best-effort wakeup so any late-attached session is detached cleanly.
                unsafe {
                    let _ = PostThreadMessageW(
                        service.thread_id,
                        WM_DISMISS_SERVICE_CMD,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                Err(CompositorError::win32(
                    "OutsideClickDismissGuard",
                    "timed out waiting for persistent hook service thread to attach session",
                ))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(CompositorError::win32(
                "OutsideClickDismissGuard",
                "persistent hook service thread stopped while attaching session",
            )),
        }
    }

    /// Returns `true` if `VK_MENU` (`Alt`) is currently held down as observed by the guard.
    pub fn is_alt_down(&self) -> bool {
        self.shared.alt_down.load(Ordering::Acquire)
    }

    /// Atomically updates the active popover and optional grace rectangles without reinstalling
    /// the hook (e.g., when a popover dynamically resizes while open).
    pub fn update_rects(&self, popover_rect_px: RectPx, grace_rect_px: Option<RectPx>) {
        replace_shared_target_rects(&self.shared, popover_rect_px, grace_rect_px);
    }

    /// Atomically replaces the full [`PopoverDismissTarget`] without reinstalling the hook.
    pub fn update_target(&self, target: PopoverDismissTarget) {
        replace_shared_target(&self.shared, target);
    }

    /// Returns `true` if an outside click or `Escape` key press has already triggered dismissal.
    pub fn is_dismissed(&self) -> bool {
        self.shared.dismissed.load(Ordering::Acquire)
    }

    /// Pauses or resumes outside-click trigger checks (e.g. during active slider or menu drag).
    ///
    /// When unpausing (`true -> false`), samples live mouse-button state and re-arms
    /// [`PopoverDismissTracker`] so a button held during drag and released outside never misfires
    /// a stale outside dismiss.
    pub fn set_paused(&self, paused: bool) {
        if paused {
            self.paused.store(true, Ordering::Release);
            return;
        }
        if self.paused.load(Ordering::Acquire) {
            self.shared.request_rearm();
            if self.paused.swap(false, Ordering::AcqRel) {
                // SAFETY: `self.service.thread_id` initialized its message queue via `PeekMessageW`.
                unsafe {
                    let _ = PostThreadMessageW(
                        self.service.thread_id,
                        WM_SYNC_BUTTON_STATE,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            }
        }
    }

    /// Returns `true` if outside-click trigger checks are currently paused.
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn service_thread_id(&self) -> u32 {
        self.service.thread_id
    }
}

impl Drop for OutsideClickDismissGuard {
    fn drop(&mut self) {
        self.shared.stopped.store(true, Ordering::Release);
        let on_hook_thread = thread::current().id() == self.service.hook_thread_rust_id;
        let (done_tx, done_rx) = if on_hook_thread {
            (None, None)
        } else {
            let (tx, rx) = mpsc::sync_channel::<()>(1);
            (Some(tx), Some(rx))
        };
        {
            let mut q = self
                .service
                .commands
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            q.push_back(DismissServiceCommand::Detach {
                session_id: self.session_id,
                done_tx,
            });
        }
        // SAFETY: `self.service.thread_id` had its message queue initialized via `PeekMessageW`.
        unsafe {
            let _ = PostThreadMessageW(
                self.service.thread_id,
                WM_DISMISS_SERVICE_CMD,
                WPARAM(0),
                LPARAM(0),
            );
        }
        if let Some(rx) = done_rx {
            let _ = rx.recv_timeout(Duration::from_millis(500));
        }
    }
}

/// RAII guard for a Win32 hook handle (`HHOOK`) that unconditionally unhooks on drop.
struct OwnedHook(HHOOK);

impl OwnedHook {
    /// Installs a Win32 hook via `SetWindowsHookExW` and owns its handle until drop.
    unsafe fn install(
        id_hook: WINDOWS_HOOK_ID,
        lpfn: HOOKPROC,
        context: &'static str,
    ) -> Result<Self> {
        // SAFETY: Caller supplies a valid Win32 hook ID and matching callback procedure.
        unsafe { SetWindowsHookExW(id_hook, lpfn, None, 0) }
            .map(Self)
            .map_err(|err| CompositorError::win32(context, err.to_string()))
    }
}

impl Drop for OwnedHook {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` was installed on this thread via `SetWindowsHookExW` and is
            // unhooked exactly once here.
            unsafe {
                let _ = UnhookWindowsHookEx(self.0);
            }
        }
    }
}

struct ActiveDismissSession {
    session_id: u64,
    shared: Arc<OutsideHookShared>,
    options: OutsideClickDismissOptions,
    on_dismiss: Arc<dyn Fn() + Send + Sync>,
    fired_callback: bool,
    last_alt: bool,
    needs_key_hook: bool,
}

fn dispatch_dismiss_callback(
    session: &mut ActiveDismissSession,
    cb_tx: &mpsc::Sender<Box<dyn FnOnce() + Send>>,
) {
    if session.fired_callback || session.shared.stopped.load(Ordering::Acquire) {
        return;
    }
    session.fired_callback = true;
    let cb = Arc::clone(&session.on_dismiss);
    if cb_tx.send(Box::new(move || cb())).is_err() {
        // Never invoke `on_dismiss` synchronously on the persistent hook service thread: doing so
        // can ABBA-deadlock with a UI thread holding a business lock while awaiting Attach/Detach.
        let fallback_cb = Arc::clone(&session.on_dismiss);
        let _ = thread::Builder::new()
            .name("shell-compositor-dismiss-cb-fallback".to_string())
            .spawn(move || {
                let _ = catch_unwind(AssertUnwindSafe(|| fallback_cb()));
            });
    }
}

fn compute_service_wait_ms(sessions: &[ActiveDismissSession]) -> u32 {
    if sessions.is_empty() {
        return u32::MAX; // INFINITE: 0% CPU / 0 wakeups when idle.
    }
    let mut needs_alt_poll = false;
    for session in sessions {
        if session.fired_callback
            || session.shared.stopped.load(Ordering::Acquire)
            || session.shared.dismissed.load(Ordering::Acquire)
        {
            continue;
        }
        if session_needs_fast_poll(session.session_id) {
            return 16;
        }
        if session.options.on_alt_changed.is_some() {
            needs_alt_poll = true;
        }
    }
    if needs_alt_poll {
        120
    } else {
        // Steady-state: no initial release wait, no pending hook down, no Alt observer ->
        // sleep indefinitely until WM_INPUT / WH_KEYBOARD_LL / set_paused / Detach wakes us.
        u32::MAX
    }
}

type RawButtonQueue = Arc<Mutex<VecDeque<(u16, (i32, i32))>>>;

unsafe fn process_dismiss_service_commands(
    thread_id: u32,
    commands: &Mutex<VecDeque<DismissServiceCommand>>,
    raw_queue: &RawButtonQueue,
    sessions: &mut Vec<ActiveDismissSession>,
    key_hook: &mut Option<OwnedHook>,
    raw_mouse_sub: &mut Option<crate::raw_mouse_hub::RawMouseSubscription>,
) {
    let pending: Vec<DismissServiceCommand> = commands
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .drain(..)
        .collect();
    for cmd in pending {
        match cmd {
            DismissServiceCommand::Attach(req) => {
                let needs_key_hook =
                    req.options.dismiss_on_escape || req.options.on_alt_changed.is_some();
                if needs_key_hook && key_hook.is_none() {
                    match unsafe {
                        OwnedHook::install(
                            WH_KEYBOARD_LL,
                            Some(low_level_keyboard_proc),
                            "SetWindowsHookExW(WH_KEYBOARD_LL)",
                        )
                    } {
                        Ok(hook) => *key_hook = Some(hook),
                        Err(err) => {
                            let _ = req.reply_tx.send(Err(err));
                            continue;
                        }
                    }
                }
                if raw_mouse_sub.is_none() {
                    let q_cb = Arc::clone(raw_queue);
                    *raw_mouse_sub =
                        Some(crate::raw_mouse_hub::subscribe_raw_mouse_buttons(Arc::new(
                            move |btn_flags, pt| {
                                if let Ok(mut q) = q_cb.lock() {
                                    q.push_back((btn_flags, pt));
                                }
                                unsafe {
                                    let _ = PostThreadMessageW(
                                        thread_id,
                                        WM_RAW_MOUSE_BUTTON,
                                        WPARAM(0),
                                        LPARAM(0),
                                    );
                                }
                            },
                        )));
                }
                attach_hook_session_ctx(
                    req.session_id,
                    thread_id,
                    &req.shared,
                    req.initial_tracker,
                    req.options.dismiss_on_escape,
                );
                sync_initial_button_release_for(req.session_id);
                sessions.push(ActiveDismissSession {
                    session_id: req.session_id,
                    shared: req.shared,
                    options: req.options,
                    on_dismiss: req.on_dismiss,
                    fired_callback: false,
                    last_alt: req.initial_alt,
                    needs_key_hook,
                });
                let _ = req.reply_tx.send(Ok(()));
            }
            DismissServiceCommand::Detach {
                session_id,
                done_tx,
            } => {
                sessions.retain(|s| s.session_id != session_id);
                detach_hook_session_ctx(session_id);
                if !sessions.iter().any(|s| s.needs_key_hook) {
                    *key_hook = None;
                }
                if sessions.is_empty() {
                    *raw_mouse_sub = None;
                    if let Ok(mut q) = raw_queue.lock() {
                        q.clear();
                    }
                }
                if let Some(tx) = done_tx {
                    let _ = tx.send(());
                }
            }
        }
    }
}

fn run_persistent_dismiss_service_thread(
    commands: Arc<Mutex<VecDeque<DismissServiceCommand>>>,
    ready_tx: mpsc::SyncSender<Result<(u32, ThreadId)>>,
) {
    // SAFETY: Win32 thread-local message pump and on-demand low-level hook installation/teardown.
    unsafe {
        let thread_id = GetCurrentThreadId();
        let rust_tid = thread::current().id();
        // Force creation of this thread's Win32 message queue before exposing `thread_id`.
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);

        let (cb_tx, cb_rx) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
        let _cb_worker = thread::Builder::new()
            .name("shell-compositor-dismiss-cb".to_string())
            .spawn(move || {
                for job in cb_rx {
                    let _ = catch_unwind(AssertUnwindSafe(job));
                }
            })
            .ok();

        let _ctx_guard = HookThreadCtxGuard;
        if ready_tx.send(Ok((thread_id, rust_tid))).is_err() {
            return;
        }

        let raw_queue: RawButtonQueue = Arc::new(Mutex::new(VecDeque::new()));
        let mut sessions: Vec<ActiveDismissSession> = Vec::new();
        let mut key_hook: Option<OwnedHook> = None;
        let mut raw_mouse_sub: Option<crate::raw_mouse_hub::RawMouseSubscription> = None;

        loop {
            process_dismiss_service_commands(
                thread_id,
                &commands,
                &raw_queue,
                &mut sessions,
                &mut key_hook,
                &mut raw_mouse_sub,
            );

            let has_pending_cmd = !commands
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_empty();
            if has_pending_cmd {
                continue;
            }

            let wait_ms = compute_service_wait_ms(&sessions);
            let _ = MsgWaitForMultipleObjectsEx(None, wait_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);

            let mut quit = false;
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                match msg.message {
                    WM_QUIT => {
                        quit = true;
                        break;
                    }
                    WM_DISMISS_SERVICE_CMD => {
                        process_dismiss_service_commands(
                            thread_id,
                            &commands,
                            &raw_queue,
                            &mut sessions,
                            &mut key_hook,
                            &mut raw_mouse_sub,
                        );
                    }
                    WM_DISMISS_TRIGGERED => {
                        let target_id = msg.wParam.0 as u64;
                        for session in &mut sessions {
                            if (target_id == 0 && session.shared.dismissed.load(Ordering::Acquire))
                                || session.session_id == target_id
                            {
                                dispatch_dismiss_callback(session, &cb_tx);
                            }
                        }
                    }
                    WM_ALT_STATE_CHANGED => {
                        for session in &mut sessions {
                            if session.shared.stopped.load(Ordering::Acquire) {
                                continue;
                            }
                            let alt_now = take_pending_hook_alt_for(session.session_id)
                                .unwrap_or_else(|| is_vk_high_bit_down(VK_MENU));
                            update_alt_state_if_changed(
                                &session.shared,
                                &session.options,
                                &cb_tx,
                                &mut session.last_alt,
                                alt_now,
                            );
                        }
                    }
                    WM_RAW_MOUSE_BUTTON => {
                        let queued: Vec<(u16, (i32, i32))> = raw_queue
                            .lock()
                            .map(|mut q| q.drain(..).collect())
                            .unwrap_or_default();
                        for (btn_flags, pt) in queued {
                            handle_raw_mouse_button_event(btn_flags, pt);
                        }
                    }
                    _ => {
                        // `WM_SYNC_BUTTON_STATE` wakes the loop to reconcile live key states below.
                    }
                }
            }
            if quit {
                break;
            }

            // Re-drain any commands posted while processing events before polling active sessions.
            process_dismiss_service_commands(
                thread_id,
                &commands,
                &raw_queue,
                &mut sessions,
                &mut key_hook,
                &mut raw_mouse_sub,
            );

            for session in &mut sessions {
                if session.fired_callback || session.shared.stopped.load(Ordering::Acquire) {
                    continue;
                }
                if evaluate_dismiss_poll_tick_for(
                    session.session_id,
                    &session.shared,
                    &session.options,
                    &cb_tx,
                    &mut session.last_alt,
                ) {
                    dispatch_dismiss_callback(session, &cb_tx);
                }
            }
        }
    }
}

unsafe extern "system" fn low_level_keyboard_proc(
    ncode: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if ncode >= 0 && lparam.0 != 0 {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            handle_keyboard_hook_event(wparam, lparam);
        }));
    }
    // SAFETY: Always pass through immediately so system keyboard input never lags.
    unsafe { CallNextHookEx(None, ncode, wparam, lparam) }
}

// ---------------------------------------------------------------------------
// Win+X Quick Link Hotkey Interceptor (`WH_KEYBOARD_LL`)
// ---------------------------------------------------------------------------

/// Global low-level keyboard hook taking over Windows `Win+X` (which `explorer.exe` reserves via
/// `RegisterHotKey` at session logon) and invoking `on_trigger` on a dedicated non-blocking worker.
pub struct WinXHotkeyGuard {
    thread_id: u32,
    stopped: Arc<AtomicBool>,
    join_handle: Option<JoinHandle<()>>,
}

impl WinXHotkeyGuard {
    /// Installs the `WH_KEYBOARD_LL` `Win+X` interceptor thread and invokes `on_trigger` whenever
    /// physical `Win+X` is pressed cleanly.
    pub fn start(on_trigger: Arc<dyn Fn() + Send + Sync>) -> Result<Self> {
        let stopped = Arc::new(AtomicBool::new(false));
        let thread_stopped = Arc::clone(&stopped);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32>>(1);

        let join_handle = thread::Builder::new()
            .name("shell-compositor-winx-hook".to_string())
            .spawn(move || run_winx_hook_thread(thread_stopped, on_trigger, ready_tx))
            .map_err(|e| CompositorError::win32("spawn(WinXHotkeyGuard)", e.to_string()))?;

        match ready_rx.recv_timeout(DISMISS_SERVICE_REPLY_TIMEOUT) {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                stopped,
                join_handle: Some(join_handle),
            }),
            Ok(Err(err)) => {
                let _ = join_handle.join();
                Err(err)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                stopped.store(true, Ordering::Release);
                Err(CompositorError::win32(
                    "WinXHotkeyGuard",
                    "timed out waiting for Win+X hook thread initialization",
                ))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                let _ = join_handle.join();
                Err(CompositorError::win32(
                    "WinXHotkeyGuard",
                    "Win+X hook thread exited before initialization completed",
                ))
            }
        }
    }
}

impl Drop for WinXHotkeyGuard {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        // SAFETY: `self.thread_id` had its Win32 message queue initialized via `PeekMessageW`.
        unsafe {
            let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(handle) = self.join_handle.take()
            && handle.thread().id() != thread::current().id()
        {
            let _ = handle.join();
        }
    }
}

fn run_winx_hook_thread(
    stopped: Arc<AtomicBool>,
    on_trigger: Arc<dyn Fn() + Send + Sync>,
    ready_tx: mpsc::SyncSender<Result<u32>>,
) {
    // SAFETY: Win32 thread-local message pump + `WH_KEYBOARD_LL` installation/teardown.
    unsafe {
        let thread_id = GetCurrentThreadId();
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);

        init_winx_hook_ctx(thread_id, &stopped);
        let _ctx_guard = WinXThreadCtxGuard;

        let _key_hook = match OwnedHook::install(
            WH_KEYBOARD_LL,
            Some(win_x_keyboard_proc),
            "SetWindowsHookExW(WH_KEYBOARD_LL, WinX)",
        ) {
            Ok(hook) => hook,
            Err(err) => {
                drop(_ctx_guard);
                let _ = ready_tx.send(Err(err));
                return;
            }
        };

        if ready_tx.send(Ok(thread_id)).is_err() {
            return;
        }

        let (cb_tx, cb_rx) = mpsc::channel::<Arc<dyn Fn() + Send + Sync>>();
        let cb_worker = thread::Builder::new()
            .name("shell-compositor-winx-cb".to_string())
            .spawn(move || {
                for cb in cb_rx {
                    let _ = catch_unwind(AssertUnwindSafe(|| cb()));
                }
            })
            .ok();

        while !stopped.load(Ordering::Acquire) {
            let _ = MsgWaitForMultipleObjectsEx(None, u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    drop(cb_tx);
                    drop(_key_hook);
                    if let Some(handle) = cb_worker {
                        let _ = handle.join();
                    }
                    return;
                }
                if msg.message == WM_WIN_X_TRIGGERED && !stopped.load(Ordering::Acquire) {
                    inject_win_menu_mask_keyup();
                    if cb_tx.send(Arc::clone(&on_trigger)).is_err() {
                        let fallback_cb = Arc::clone(&on_trigger);
                        let _ = thread::Builder::new()
                            .name("shell-compositor-winx-cb-fallback".to_string())
                            .spawn(move || {
                                let _ = catch_unwind(AssertUnwindSafe(|| fallback_cb()));
                            });
                    }
                }
            }
        }
        drop(cb_tx);
        drop(_key_hook);
        if let Some(handle) = cb_worker {
            let _ = handle.join();
        }
    }
}

unsafe extern "system" fn win_x_keyboard_proc(
    ncode: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let swallow = ncode >= 0
        && lparam.0 != 0
        && catch_unwind(AssertUnwindSafe(|| handle_winx_keyboard_event(wparam, lparam)))
            .unwrap_or(false);
    if swallow {
        return LRESULT(1);
    }
    // SAFETY: Pass through every non-Win+X event immediately.
    unsafe { CallNextHookEx(None, ncode, wparam, lparam) }
}

#[cfg(test)]
mod tests;
