//! Global and window-scoped Win32 hotkey registration helpers.
//!
//! Provides RAII guards for registering system hotkeys such as macOS-style same-app window
//! cycling (`Alt + ~` / `VK_OEM_3`, `MOD_ALT`) and cleanly unregistering them on `Drop`.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, MOD_ALT,
    MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, SendInput, UnregisterHotKey,
    VIRTUAL_KEY, VK_OEM_3,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PeekMessageW, PM_NOREMOVE, PostThreadMessageW,
    TranslateMessage, WM_HOTKEY, WM_QUIT, WM_USER,
};

use crate::window_style::validate_hwnd;
use crate::{CompositorError, Result};

/// Default hotkey ID for same-app window cycling (`Alt + ~`).
pub const WINDOW_CYCLE_HOTKEY_ID: i32 = 0x5743;

/// Human-readable label for [`CompositorHotkeySpec::alt_tilde`].
pub const WINDOW_CYCLE_HOTKEY_LABEL: &str = "Alt+~";

/// Win32 virtual-key code for US `` ` `` / `~` (`VK_OEM_3`, `0xC0`).
pub const VK_OEM_3_U32: u32 = VK_OEM_3.0 as u32;

/// Win32 `MOD_ALT` modifier flag (`0x0001`).
pub const HOTKEY_MOD_ALT: u32 = MOD_ALT.0;

/// Win32 `MOD_CONTROL` modifier flag (`0x0002`).
pub const HOTKEY_MOD_CONTROL: u32 = MOD_CONTROL.0;

/// Win32 `MOD_SHIFT` modifier flag (`0x0004`).
pub const HOTKEY_MOD_SHIFT: u32 = MOD_SHIFT.0;

/// Win32 `MOD_WIN` modifier flag (`0x0008`).
pub const HOTKEY_MOD_WIN: u32 = MOD_WIN.0;

/// Win32 `MOD_NOREPEAT` modifier flag (`0x4000`).
pub const HOTKEY_MOD_NOREPEAT: u32 = MOD_NOREPEAT.0;

/// Dedicated temporary ID used by [`probe_hotkey_available`].
const PROBE_HOTKEY_ID: i32 = 0x57FE;

/// Probes whether `(modifiers, vk)` can be registered with Windows `RegisterHotKey` right now.
///
/// Immediately calls `UnregisterHotKey` on success so no system hotkey remains held. Returns
/// `false` if another application (or this process) already owns the chord.
pub fn probe_hotkey_available(modifiers: u32, vk: u32) -> bool {
    if modifiers == 0 || vk == 0 {
        return false;
    }
    // SAFETY: `RegisterHotKey(None, ...)` registers against the calling thread's queue and is
    // immediately unregistered on success before returning.
    let ok = unsafe {
        RegisterHotKey(
            None,
            PROBE_HOTKEY_ID,
            HOT_KEY_MODIFIERS(modifiers | HOTKEY_MOD_NOREPEAT),
            vk,
        )
    }
    .is_ok();
    if ok {
        unsafe {
            let _ = UnregisterHotKey(None, PROBE_HOTKEY_ID);
        }
    }
    ok
}

/// Injects an unassigned virtual-key mask (`0xFF`) key-up event while `Alt` is held so releasing
/// `Alt` after an `Alt+MiddleHold` radial menu gesture does not activate the foreground window's
/// menu bar.
pub fn inject_alt_menu_mask_keyup() {
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0xFF),
                wScan: 0,
                dwFlags: KEYEVENTF_KEYUP,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    unsafe {
        let _ = SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
    }
}

/// Win32 `RegisterHotKey` specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompositorHotkeySpec {
    pub id: i32,
    pub modifiers: u32,
    pub vk: u32,
    pub label: &'static str,
}

impl CompositorHotkeySpec {
    /// Creates a custom [`CompositorHotkeySpec`].
    #[inline]
    pub const fn new(id: i32, modifiers: u32, vk: u32, label: &'static str) -> Self {
        Self {
            id,
            modifiers,
            vk,
            label,
        }
    }

    /// Returns the macOS-equivalent same-app window-cycling hotkey specification
    /// (`Alt + ~`, `MOD_ALT` + `VK_OEM_3`).
    #[inline]
    pub const fn alt_tilde(id: i32) -> Self {
        Self {
            id,
            modifiers: HOTKEY_MOD_ALT,
            vk: VK_OEM_3_U32,
            label: WINDOW_CYCLE_HOTKEY_LABEL,
        }
    }

    /// Enables or disables `MOD_NOREPEAT` on this hotkey specification.
    #[inline]
    pub const fn with_norepeat(mut self, norepeat: bool) -> Self {
        if norepeat {
            self.modifiers |= HOTKEY_MOD_NOREPEAT;
        } else {
            self.modifiers &= !HOTKEY_MOD_NOREPEAT;
        }
        self
    }

    /// Converts the modifier mask to `windows`'s strongly-typed [`HOT_KEY_MODIFIERS`].
    #[inline]
    pub const fn win32_modifiers(self) -> HOT_KEY_MODIFIERS {
        HOT_KEY_MODIFIERS(self.modifiers)
    }
}

/// RAII guard for a hotkey registered directly onto an existing window (`HWND`).
///
/// Automatically calls `UnregisterHotKey` on `Drop`.
pub struct WindowHotkeyGuard {
    hwnd: HWND,
    spec: CompositorHotkeySpec,
    registered: bool,
}

// SAFETY: `WindowHotkeyGuard` only holds an `HWND` value and `CompositorHotkeySpec`;
// `UnregisterHotKey` is safe to call on teardown for the registered `(hwnd, id)` pair.
unsafe impl Send for WindowHotkeyGuard {}

impl WindowHotkeyGuard {
    /// Registers `spec` against `hwnd` and returns an RAII guard that unregisters it on `Drop`.
    pub fn register(hwnd: isize, spec: CompositorHotkeySpec) -> Result<Self> {
        let hwnd_win = validate_hwnd(hwnd)?;
        // SAFETY: `hwnd_win` passed `IsWindow` validation.
        unsafe {
            RegisterHotKey(Some(hwnd_win), spec.id, spec.win32_modifiers(), spec.vk).map_err(
                |e| {
                    CompositorError::win32(
                        "RegisterHotKey(WindowHotkeyGuard)",
                        format!("{} (id={}): {e}", spec.label, spec.id),
                    )
                },
            )?;
        }
        Ok(Self {
            hwnd: hwnd_win,
            spec,
            registered: true,
        })
    }

    /// Registers `Alt + ~` ([`CompositorHotkeySpec::alt_tilde`] with [`WINDOW_CYCLE_HOTKEY_ID`])
    /// onto `hwnd`.
    pub fn register_alt_tilde(hwnd: isize) -> Result<Self> {
        Self::register(hwnd, CompositorHotkeySpec::alt_tilde(WINDOW_CYCLE_HOTKEY_ID))
    }

    /// Returns the raw `HWND` as `isize`.
    pub fn hwnd(&self) -> isize {
        self.hwnd.0 as isize
    }

    /// Returns the registered [`CompositorHotkeySpec`].
    pub const fn spec(&self) -> CompositorHotkeySpec {
        self.spec
    }
}

impl Drop for WindowHotkeyGuard {
    fn drop(&mut self) {
        if self.registered {
            self.registered = false;
            // SAFETY: Best-effort cleanup; if `hwnd` was already destroyed, Windows cleans up
            // window-bound hotkeys and `UnregisterHotKey` harmlessly returns an error.
            unsafe {
                let _ = UnregisterHotKey(Some(self.hwnd), self.spec.id);
            }
        }
    }
}

const WM_HOTKEY_DISPATCH_CMD: u32 = WM_USER + 0x41;
const MIN_WIN32_HOTKEY_ID: i32 = 1;
const MAX_WIN32_HOTKEY_ID: i32 = 0xBFFF;

struct ActiveHotkey {
    caller_id: i32,
    callback: Arc<dyn Fn(i32) + Send + Sync>,
}

struct RegisterReport {
    registered_ids: Vec<i32>,
    registered_win32_ids: Vec<(i32, i32)>,
    failed_specs: Vec<(CompositorHotkeySpec, String)>,
}

enum HotkeyCmd {
    Register {
        specs: Vec<CompositorHotkeySpec>,
        strict: bool,
        on_hotkey: Arc<dyn Fn(i32) + Send + Sync>,
        reply: mpsc::SyncSender<Result<RegisterReport>>,
    },
    Unregister {
        win32_ids: Vec<i32>,
        reply: mpsc::SyncSender<()>,
    },
}

struct DispatcherThreadState {
    active: HashMap<i32, ActiveHotkey>,
    next_id: i32,
}

impl DispatcherThreadState {
    fn new() -> Self {
        Self {
            active: HashMap::new(),
            next_id: MIN_WIN32_HOTKEY_ID,
        }
    }
}

thread_local! {
    static DISPATCHER_STATE: RefCell<Option<DispatcherThreadState>> = const { RefCell::new(None) };
}

struct DispatcherThreadCleanup;

impl Drop for DispatcherThreadCleanup {
    fn drop(&mut self) {
        DISPATCHER_STATE.with(|cell| {
            if let Some(state) = cell.borrow_mut().take() {
                for win32_id in state.active.keys().copied() {
                    // SAFETY: Unregisters any remaining hotkeys on this owning thread before exit.
                    unsafe {
                        let _ = UnregisterHotKey(None, win32_id);
                    }
                }
            }
        });
    }
}

struct SharedHotkeyDispatcher {
    thread_id: u32,
    active_guards: usize,
    cmd_queue: Arc<Mutex<VecDeque<HotkeyCmd>>>,
    join_handle: Option<JoinHandle<()>>,
}

static SHARED_DISPATCHER: Mutex<Option<SharedHotkeyDispatcher>> = Mutex::new(None);

fn allocate_win32_hotkey_id(active: &HashMap<i32, ActiveHotkey>, next_id: &mut i32) -> Option<i32> {
    let span = (MAX_WIN32_HOTKEY_ID - MIN_WIN32_HOTKEY_ID + 1) as usize;
    for _ in 0..span {
        let candidate = *next_id;
        *next_id = if candidate >= MAX_WIN32_HOTKEY_ID {
            MIN_WIN32_HOTKEY_ID
        } else {
            candidate + 1
        };
        if candidate != PROBE_HOTKEY_ID && !active.contains_key(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn register_specs_on_thread(
    state: &mut DispatcherThreadState,
    specs: Vec<CompositorHotkeySpec>,
    strict: bool,
    on_hotkey: Arc<dyn Fn(i32) + Send + Sync>,
) -> Result<RegisterReport> {
    let mut registered_ids = Vec::with_capacity(specs.len());
    let mut registered_win32_ids = Vec::with_capacity(specs.len());
    let mut failed_specs = Vec::new();
    let mut strict_err: Option<CompositorError> = None;

    for spec in specs {
        let Some(win32_id) = allocate_win32_hotkey_id(&state.active, &mut state.next_id) else {
            let detail = "exhausted Win32 hotkey ID range".to_string();
            if strict {
                strict_err = Some(CompositorError::win32(
                    "RegisterHotKey(GlobalHotkeyGuard)",
                    format!("{} (id={}): {detail}", spec.label, spec.id),
                ));
                break;
            }
            failed_specs.push((spec, detail));
            continue;
        };
        // SAFETY: Called strictly on the dedicated Win32 hotkey message-pump thread.
        match unsafe { RegisterHotKey(None, win32_id, spec.win32_modifiers(), spec.vk) } {
            Ok(()) => {
                state.active.insert(
                    win32_id,
                    ActiveHotkey {
                        caller_id: spec.id,
                        callback: Arc::clone(&on_hotkey),
                    },
                );
                registered_ids.push(spec.id);
                registered_win32_ids.push((spec.id, win32_id));
            }
            Err(err) => {
                let detail = err.to_string();
                if strict {
                    strict_err = Some(CompositorError::win32(
                        "RegisterHotKey(GlobalHotkeyGuard)",
                        format!("{} (id={}): {detail}", spec.label, spec.id),
                    ));
                    break;
                }
                failed_specs.push((spec, detail));
            }
        }
    }

    if let Some(err) = strict_err {
        for (_, win32_id) in registered_win32_ids {
            state.active.remove(&win32_id);
            // SAFETY: Unregisters a hotkey registered on this same thread above.
            unsafe {
                let _ = UnregisterHotKey(None, win32_id);
            }
        }
        return Err(err);
    }

    Ok(RegisterReport {
        registered_ids,
        registered_win32_ids,
        failed_specs,
    })
}

fn unregister_ids_on_thread(state: &mut DispatcherThreadState, win32_ids: &[i32]) {
    for &win32_id in win32_ids {
        if state.active.remove(&win32_id).is_some() {
            // SAFETY: Unregisters a hotkey registered on this same thread.
            unsafe {
                let _ = UnregisterHotKey(None, win32_id);
            }
        }
    }
}

fn drain_hotkey_commands(cmd_queue: &Mutex<VecDeque<HotkeyCmd>>) {
    loop {
        let next_cmd = cmd_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front();
        let Some(cmd) = next_cmd else {
            break;
        };
        match cmd {
            HotkeyCmd::Register {
                specs,
                strict,
                on_hotkey,
                reply,
            } => {
                let result = DISPATCHER_STATE.with(|cell| {
                    let mut borrow = cell.borrow_mut();
                    let state = borrow.as_mut().expect("dispatcher thread state initialized");
                    register_specs_on_thread(state, specs, strict, on_hotkey)
                });
                match result {
                    Ok(report) => {
                        let rollback_ids: Vec<i32> = report
                            .registered_win32_ids
                            .iter()
                            .map(|&(_, wid)| wid)
                            .collect();
                        if reply.send(Ok(report)).is_err() {
                            DISPATCHER_STATE.with(|cell| {
                                if let Some(state) = cell.borrow_mut().as_mut() {
                                    unregister_ids_on_thread(state, &rollback_ids);
                                }
                            });
                        }
                    }
                    Err(err) => {
                        let _ = reply.send(Err(err));
                    }
                }
            }
            HotkeyCmd::Unregister { win32_ids, reply } => {
                DISPATCHER_STATE.with(|cell| {
                    if let Some(state) = cell.borrow_mut().as_mut() {
                        unregister_ids_on_thread(state, &win32_ids);
                    }
                });
                let _ = reply.send(());
            }
        }
    }
}

fn spawn_shared_hotkey_dispatcher() -> Result<SharedHotkeyDispatcher> {
    let (ready_tx, ready_rx) = mpsc::sync_channel::<u32>(1);
    let cmd_queue = Arc::new(Mutex::new(VecDeque::<HotkeyCmd>::new()));
    let cmd_queue_thread = Arc::clone(&cmd_queue);

    let join_handle = thread::Builder::new()
        .name("shell-compositor-hotkeys".to_string())
        .spawn(move || {
            // SAFETY: Win32 thread message queue initialization before signaling readiness.
            let tid = unsafe { GetCurrentThreadId() };
            let mut msg = MSG::default();
            unsafe {
                let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
            }
            DISPATCHER_STATE.with(|cell| {
                *cell.borrow_mut() = Some(DispatcherThreadState::new());
            });
            let _cleanup = DispatcherThreadCleanup;
            if ready_tx.send(tid).is_err() {
                return;
            }

            // SAFETY: Win32 message pump for hotkeys owned by this dedicated thread.
            while unsafe { GetMessageW(&mut msg, None, 0, 0).0 } > 0 {
                if msg.message == WM_QUIT {
                    break;
                }
                if msg.message == WM_HOTKEY_DISPATCH_CMD {
                    drain_hotkey_commands(&cmd_queue_thread);
                    continue;
                }
                if msg.message == WM_HOTKEY {
                    let win32_id = msg.wParam.0 as i32;
                    let hit = DISPATCHER_STATE.with(|cell| {
                        cell.borrow()
                            .as_ref()
                            .and_then(|state| state.active.get(&win32_id))
                            .map(|entry| (entry.caller_id, Arc::clone(&entry.callback)))
                    });
                    if let Some((caller_id, cb)) = hit {
                        cb(caller_id);
                    }
                    continue;
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        })
        .map_err(|e| CompositorError::win32("spawn(GlobalHotkeyGuard)", e.to_string()))?;

    match ready_rx.recv() {
        Ok(thread_id) if thread_id != 0 => Ok(SharedHotkeyDispatcher {
            thread_id,
            active_guards: 0,
            cmd_queue,
            join_handle: Some(join_handle),
        }),
        _ => {
            let _ = join_handle.join();
            Err(CompositorError::win32(
                "GlobalHotkeyGuard",
                "hotkey thread terminated before startup",
            ))
        }
    }
}

fn acquire_dispatcher_slot() -> Result<(u32, Arc<Mutex<VecDeque<HotkeyCmd>>>)> {
    let mut slot = SHARED_DISPATCHER.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_none() {
        *slot = Some(spawn_shared_hotkey_dispatcher()?);
    }
    let disp = slot.as_mut().expect("shared hotkey dispatcher initialized");
    disp.active_guards += 1;
    Ok((disp.thread_id, Arc::clone(&disp.cmd_queue)))
}

fn release_dispatcher_slot() {
    let shutdown_target = {
        let mut slot = SHARED_DISPATCHER.lock().unwrap_or_else(|e| e.into_inner());
        let Some(disp) = slot.as_mut() else {
            return;
        };
        disp.active_guards = disp.active_guards.saturating_sub(1);
        if disp.active_guards == 0 {
            slot.take()
        } else {
            None
        }
    };

    if let Some(mut disp) = shutdown_target {
        if disp.thread_id != 0 {
            // SAFETY: Dispatcher thread message queue was created before `spawn_shared_hotkey_dispatcher` returned.
            unsafe {
                let _ = PostThreadMessageW(disp.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(join_handle) = disp.join_handle.take()
            && join_handle.thread().id() != thread::current().id()
        {
            let _ = join_handle.join();
        }
    }
}

/// Shared background-thread Win32 `WM_HOTKEY` listener supporting one or more
/// [`CompositorHotkeySpec`] registrations (including `Alt + ~` / `VK_OEM_3`), cleanly
/// unregistering every registered hotkey when dropped.
pub struct GlobalHotkeyGuard {
    #[cfg(test)]
    dispatcher_thread_id: u32,
    registered_ids: Vec<i32>,
    registered_win32_ids: Vec<(i32, i32)>,
    failed_specs: Vec<(CompositorHotkeySpec, String)>,
    attached: bool,
}

impl GlobalHotkeyGuard {
    /// Registers all `specs` via `RegisterHotKey` on the shared Win32 hotkey dispatcher thread.
    ///
    /// Resilient by default: if one hotkey is already held by another application, the remaining
    /// hotkeys still register and the failure is recorded in [`Self::failed_specs`]. Call
    /// [`Self::start_strict`] to fail if any spec fails to register.
    pub fn start(
        specs: Vec<CompositorHotkeySpec>,
        on_hotkey: Arc<dyn Fn(i32) + Send + Sync>,
    ) -> Result<Self> {
        Self::start_inner(specs, false, on_hotkey)
    }

    /// Registers all `specs` on the shared Win32 hotkey dispatcher thread, requiring every spec
    /// to register successfully. If any registration fails, previously registered specs are
    /// immediately unregistered and an error is returned.
    pub fn start_strict(
        specs: Vec<CompositorHotkeySpec>,
        on_hotkey: Arc<dyn Fn(i32) + Send + Sync>,
    ) -> Result<Self> {
        Self::start_inner(specs, true, on_hotkey)
    }

    /// Convenience helper registering `Alt + ~` (`VK_OEM_3`, `MOD_ALT`) on [`WINDOW_CYCLE_HOTKEY_ID`].
    pub fn start_alt_tilde(on_cycle: Arc<dyn Fn() + Send + Sync>) -> Result<Self> {
        Self::start(
            vec![CompositorHotkeySpec::alt_tilde(WINDOW_CYCLE_HOTKEY_ID)],
            Arc::new(move |id| {
                if id == WINDOW_CYCLE_HOTKEY_ID {
                    on_cycle();
                }
            }),
        )
    }

    fn start_inner(
        specs: Vec<CompositorHotkeySpec>,
        strict: bool,
        on_hotkey: Arc<dyn Fn(i32) + Send + Sync>,
    ) -> Result<Self> {
        if specs.is_empty() {
            return Ok(Self {
                #[cfg(test)]
                dispatcher_thread_id: 0,
                registered_ids: Vec::new(),
                registered_win32_ids: Vec::new(),
                failed_specs: Vec::new(),
                attached: false,
            });
        }

        let (tid, cmd_queue) = acquire_dispatcher_slot()?;
        // SAFETY: `GetCurrentThreadId` is a plain Win32 query.
        let same_thread = unsafe { GetCurrentThreadId() } == tid;
        let result = if same_thread {
            // Re-entrant registration inside a hotkey callback on the dispatcher thread:
            // register directly in-place instead of posting and deadlocking on our own queue.
            DISPATCHER_STATE.with(|cell| {
                let mut borrow = cell.borrow_mut();
                match borrow.as_mut() {
                    Some(state) => register_specs_on_thread(state, specs, strict, on_hotkey),
                    None => Err(CompositorError::win32(
                        "GlobalHotkeyGuard",
                        "hotkey thread state unavailable",
                    )),
                }
            })
        } else {
            let (tx, rx) = mpsc::sync_channel::<Result<RegisterReport>>(1);
            cmd_queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push_back(HotkeyCmd::Register {
                    specs,
                    strict,
                    on_hotkey,
                    reply: tx,
                });

            // SAFETY: Dispatcher thread message queue was created before `acquire_dispatcher_slot` returned.
            if let Err(err) =
                unsafe { PostThreadMessageW(tid, WM_HOTKEY_DISPATCH_CMD, WPARAM(0), LPARAM(0)) }
            {
                release_dispatcher_slot();
                return Err(CompositorError::win32(
                    "PostThreadMessageW(GlobalHotkeyGuard)",
                    err.to_string(),
                ));
            }

            match rx.recv() {
                Ok(res) => res,
                Err(_) => Err(CompositorError::win32(
                    "GlobalHotkeyGuard",
                    "hotkey thread terminated before startup",
                )),
            }
        };

        match result {
            Ok(report) => {
                if report.registered_win32_ids.is_empty() {
                    release_dispatcher_slot();
                    return Ok(Self {
                        #[cfg(test)]
                        dispatcher_thread_id: 0,
                        registered_ids: report.registered_ids,
                        registered_win32_ids: report.registered_win32_ids,
                        failed_specs: report.failed_specs,
                        attached: false,
                    });
                }
                Ok(Self {
                    #[cfg(test)]
                    dispatcher_thread_id: tid,
                    registered_ids: report.registered_ids,
                    registered_win32_ids: report.registered_win32_ids,
                    failed_specs: report.failed_specs,
                    attached: true,
                })
            }
            Err(err) => {
                release_dispatcher_slot();
                Err(err)
            }
        }
    }

    /// Returns `true` if `hotkey_id` was successfully registered.
    pub fn is_registered(&self, hotkey_id: i32) -> bool {
        self.registered_ids.contains(&hotkey_id)
    }

    /// Returns all successfully registered hotkey IDs.
    pub fn registered_ids(&self) -> &[i32] {
        &self.registered_ids
    }

    /// Returns any hotkey specs that failed to register (non-strict mode).
    pub fn failed_specs(&self) -> &[(CompositorHotkeySpec, String)] {
        &self.failed_specs
    }

    #[cfg(test)]
    fn win32_id_for(&self, caller_id: i32) -> Option<i32> {
        self.registered_win32_ids
            .iter()
            .find_map(|&(cid, wid)| (cid == caller_id).then_some(wid))
    }
}

impl Drop for GlobalHotkeyGuard {
    fn drop(&mut self) {
        if !self.attached {
            return;
        }
        self.attached = false;

        let win32_ids: Vec<i32> = self
            .registered_win32_ids
            .drain(..)
            .map(|(_, wid)| wid)
            .collect();
        if !win32_ids.is_empty() {
            let target = {
                let slot = SHARED_DISPATCHER.lock().unwrap_or_else(|e| e.into_inner());
                slot.as_ref()
                    .map(|disp| (disp.thread_id, Arc::clone(&disp.cmd_queue)))
            };
            if let Some((tid, cmd_queue)) = target {
                // SAFETY: `GetCurrentThreadId` is a plain Win32 query.
                if unsafe { GetCurrentThreadId() } == tid {
                    // Re-entrant drop inside a hotkey callback on the dispatcher thread:
                    // unregister synchronously in-place without waiting on our own queue.
                    DISPATCHER_STATE.with(|cell| {
                        if let Some(state) = cell.borrow_mut().as_mut() {
                            unregister_ids_on_thread(state, &win32_ids);
                        }
                    });
                } else {
                    let (reply_tx, reply_rx) = mpsc::sync_channel::<()>(1);
                    cmd_queue
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push_back(HotkeyCmd::Unregister {
                            win32_ids,
                            reply: reply_tx,
                        });
                    // SAFETY: Dispatcher thread message queue stays alive while `active_guards >= 1`.
                    let posted = unsafe {
                        PostThreadMessageW(tid, WM_HOTKEY_DISPATCH_CMD, WPARAM(0), LPARAM(0))
                    }
                    .is_ok();
                    if posted {
                        let _ = reply_rx.recv();
                    }
                }
            }
        }
        release_dispatcher_slot();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_HOTKEY_SERIALIZE: Mutex<()> = Mutex::new(());

    #[test]
    fn alt_tilde_spec_matches_vk_oem_3_and_mod_alt() {
        let spec = CompositorHotkeySpec::alt_tilde(WINDOW_CYCLE_HOTKEY_ID);
        assert_eq!(spec.id, WINDOW_CYCLE_HOTKEY_ID);
        assert_eq!(spec.modifiers, HOTKEY_MOD_ALT);
        assert_eq!(spec.vk, 0xC0); // VK_OEM_3
        assert_eq!(spec.label, "Alt+~");
        assert_eq!(spec.win32_modifiers(), MOD_ALT);

        let norepeat = spec.with_norepeat(true);
        assert_eq!(norepeat.modifiers, HOTKEY_MOD_ALT | HOTKEY_MOD_NOREPEAT);
        assert_eq!(norepeat.with_norepeat(false).modifiers, HOTKEY_MOD_ALT);
    }

    #[test]
    fn global_hotkey_guard_shares_single_thread_and_unregisters_cleanly_on_drop() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{VK_F22, VK_F23};

        let _serial = TEST_HOTKEY_SERIALIZE.lock().unwrap_or_else(|e| e.into_inner());
        let hits_a = Arc::new(AtomicUsize::new(0));
        let hits_b = Arc::new(AtomicUsize::new(0));
        let hits_a_cb = Arc::clone(&hits_a);
        let hits_b_cb = Arc::clone(&hits_b);

        let spec_a = CompositorHotkeySpec::new(
            0x5453,
            HOTKEY_MOD_ALT | HOTKEY_MOD_CONTROL | HOTKEY_MOD_SHIFT,
            VK_F23.0 as u32,
            "Ctrl+Alt+Shift+F23",
        );
        // Deliberately reuse caller ID `0x5453` on a different key combo to verify unique Win32 ID allocation.
        let spec_b = CompositorHotkeySpec::new(
            0x5453,
            HOTKEY_MOD_ALT | HOTKEY_MOD_CONTROL | HOTKEY_MOD_SHIFT,
            VK_F22.0 as u32,
            "Ctrl+Alt+Shift+F22",
        );

        let guard_a = GlobalHotkeyGuard::start_strict(
            vec![spec_a],
            Arc::new(move |id| {
                if id == 0x5453 {
                    hits_a_cb.fetch_add(1, Ordering::Relaxed);
                }
            }),
        )
        .expect("register test hotkey A");
        let guard_b = GlobalHotkeyGuard::start_strict(
            vec![spec_b],
            Arc::new(move |id| {
                if id == 0x5453 {
                    hits_b_cb.fetch_add(1, Ordering::Relaxed);
                }
            }),
        )
        .expect("register test hotkey B");

        assert!(guard_a.is_registered(0x5453));
        assert!(guard_b.is_registered(0x5453));
        assert_eq!(guard_a.registered_ids(), &[0x5453]);
        assert_ne!(guard_a.dispatcher_thread_id, 0);
        assert_eq!(
            guard_a.dispatcher_thread_id, guard_b.dispatcher_thread_id,
            "multiple GlobalHotkeyGuard registrations must share one OS thread"
        );

        let wid_a = guard_a.win32_id_for(0x5453).expect("win32 id A");
        let wid_b = guard_b.win32_id_for(0x5453).expect("win32 id B");
        assert_ne!(wid_a, wid_b);

        // Duplicate key combo must still fail synchronously in strict mode.
        assert!(GlobalHotkeyGuard::start_strict(vec![spec_a], Arc::new(|_| {})).is_err());

        // Simulate WM_HOTKEY delivery to the shared thread and verify independent dispatch.
        let tid = guard_a.dispatcher_thread_id;
        unsafe {
            PostThreadMessageW(tid, WM_HOTKEY, WPARAM(wid_a as usize), LPARAM(0)).expect("post A");
            PostThreadMessageW(tid, WM_HOTKEY, WPARAM(wid_b as usize), LPARAM(0)).expect("post B");
        }
        for _ in 0..50 {
            if hits_a.load(Ordering::Relaxed) >= 1 && hits_b.load(Ordering::Relaxed) >= 1 {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(hits_a.load(Ordering::Relaxed), 1);
        assert_eq!(hits_b.load(Ordering::Relaxed), 1);

        // Dropping A must unregister A while keeping B live on the same thread.
        drop(guard_a);
        let guard_a2 = GlobalHotkeyGuard::start_strict(vec![spec_a], Arc::new(|_| {}))
            .expect("re-register A after drop must succeed");
        assert_eq!(guard_a2.dispatcher_thread_id, guard_b.dispatcher_thread_id);

        // Dropping all guards stops the shared dispatcher thread cleanly.
        drop(guard_a2);
        drop(guard_b);
        assert!(SHARED_DISPATCHER.lock().unwrap().is_none());
    }

    #[test]
    fn global_hotkey_callback_reentrant_register_and_self_drop_do_not_deadlock() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{VK_F20, VK_F21};
        let _serial = TEST_HOTKEY_SERIALIZE.lock().unwrap_or_else(|e| e.into_inner());
        let mods = HOTKEY_MOD_ALT | HOTKEY_MOD_CONTROL | HOTKEY_MOD_SHIFT;
        let outer = CompositorHotkeySpec::new(0x5460, mods, VK_F20.0 as u32, "Ctrl+Alt+Shift+F20");
        let inner = CompositorHotkeySpec::new(0x5461, mods, VK_F21.0 as u32, "Ctrl+Alt+Shift+F21");
        let slot: Arc<Mutex<Option<GlobalHotkeyGuard>>> = Arc::new(Mutex::new(None));
        let slot_cb = Arc::clone(&slot);
        let (done_tx, done_rx) = mpsc::sync_channel::<bool>(1);
        let done_tx = Mutex::new(done_tx);
        let guard = GlobalHotkeyGuard::start_strict(
            vec![outer],
            Arc::new(move |_| {
                let nested = GlobalHotkeyGuard::start_strict(vec![inner], Arc::new(|_| {}));
                let ok = nested.is_ok();
                drop(nested);
                let taken = slot_cb.lock().unwrap().take();
                drop(taken);
                let _ = done_tx.lock().unwrap().send(ok);
            }),
        )
        .expect("register outer hotkey");
        let (tid, wid) = (guard.dispatcher_thread_id, guard.win32_id_for(0x5460).unwrap());
        *slot.lock().unwrap() = Some(guard);
        unsafe { PostThreadMessageW(tid, WM_HOTKEY, WPARAM(wid as usize), LPARAM(0)).unwrap() };
        assert!(done_rx.recv_timeout(std::time::Duration::from_secs(2)).expect("no deadlock"));
        let again = GlobalHotkeyGuard::start_strict(vec![outer], Arc::new(|_| {}))
            .expect("re-register outer after synchronous self-drop");
        drop(again);
        assert!(SHARED_DISPATCHER.lock().unwrap().is_none());
    }

    #[test]
    fn window_hotkey_guard_registers_on_live_hwnd_and_unregisters_on_drop() {
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::Input::KeyboardAndMouse::VK_F24;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_EX_TOOLWINDOW, WS_POPUP,
        };
        use windows_core::w;

        let hwnd = unsafe {
            let hinstance = GetModuleHandleW(None).expect("GetModuleHandleW");
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("shell-compositor-test-hotkey"),
                WS_POPUP,
                0,
                0,
                64,
                64,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .expect("CreateWindowExW")
        };

        let spec = CompositorHotkeySpec::new(
            0x5454,
            HOTKEY_MOD_ALT | HOTKEY_MOD_CONTROL | HOTKEY_MOD_SHIFT,
            VK_F24.0 as u32,
            "Ctrl+Alt+Shift+F24",
        );

        let guard = WindowHotkeyGuard::register(hwnd.0 as isize, spec).expect("WindowHotkeyGuard");
        assert_eq!(guard.hwnd(), hwnd.0 as isize);
        assert_eq!(guard.spec(), spec);
        drop(guard);

        // Re-registering immediately verifies Drop called UnregisterHotKey.
        let guard2 =
            WindowHotkeyGuard::register(hwnd.0 as isize, spec).expect("re-register after drop");
        drop(guard2);

        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}
