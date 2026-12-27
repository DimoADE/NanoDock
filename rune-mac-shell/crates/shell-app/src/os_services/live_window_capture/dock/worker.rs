use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, bounded, select_biased, unbounded};
use rune::NativeSurface;
use shell_win32::{BackdropWinEventKind, register_backdrop_win_event_listener};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowDisplayAffinity, GetWindowThreadProcessId, IsWindow, SetWindowDisplayAffinity,
    WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};

use super::Target;
use super::crop::same_capture_session;
use super::display_affinity::{
    monitor_uses_virtual_display_adapter_cached, monitor_uses_virtual_display_adapter_for_rect,
    resolve_effective_allow_screenshots,
};
use super::source::Source;
use super::stream::{StreamExit, stream};
use crate::os_services::raii_handles::is_process_shutting_down;
use crate::os_services::thread_pool::MtaComGuard;

const FAILED_SOURCE_RETRY_COOLDOWN: Duration = Duration::from_millis(500);
const IDLE_RESCAN_INTERVAL: Duration = Duration::from_millis(350);
const IDLE_WINEVENT_MIN_GAP: Duration = Duration::from_millis(16);

pub(crate) struct BackdropCapture {
    target: Option<Target>,
    control: Option<Sender<Option<Target>>>,
    /// Display-affinity guard owned strictly on the window-owning UI thread so
    /// `SetWindowDisplayAffinity` is never invoked cross-thread from `glass-background` while the
    /// UI thread is hiding or destroying the HWND.
    exclusion: Option<Exclusion>,
    /// Surface + wake retained until the first active target is synced, so hidden overlays
    /// (`popover`, `apps_launcher`, empty desktop widgets) spawn zero `glass-background` threads
    /// and zero D3D11/WGC resources while idle.
    pending: Option<PendingSpawn>,
}

struct PendingSpawn {
    surface: NativeSurface,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl BackdropCapture {
    pub(crate) fn start(
        surface: NativeSurface,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Option<Self> {
        Some(Self {
            target: None,
            control: None,
            exclusion: None,
            pending: Some(PendingSpawn {
                surface,
                wake: Arc::new(wake),
            }),
        })
    }

    fn ensure_spawned(&mut self) -> Option<&Sender<Option<Target>>> {
        if self.control.is_none() {
            let pending = self.pending.take()?;
            let (control, updates) = unbounded::<Option<Target>>();
            let surface = pending.surface;
            let wake = pending.wake;
            let spawned = std::thread::Builder::new()
                .name("glass-background".into())
                .spawn(move || {
                    let _com = MtaComGuard::enter();
                    surface.set_waker(wake);
                    let (ev_tx, win_events) = bounded::<BackdropWinEventKind>(4);
                    let _win_event_guard = register_backdrop_win_event_listener(Arc::new(
                        move |kind, _hwnd| {
                            let _ = ev_tx.try_send(kind);
                        },
                    ));
                    run_worker_loop(surface, updates, win_events);
                });
            match spawned {
                Ok(_) => self.control = Some(control),
                Err(_) => return None,
            }
        }
        self.control.as_ref()
    }

    pub(crate) fn stop(&mut self) {
        if self.target.take().is_some()
            && let Some(control) = &self.control
        {
            let _ = control.send(None);
        }
        // Release `WDA_EXCLUDEFROMCAPTURE` synchronously on the UI thread before the caller hides
        // or destroys the HWND, eliminating cross-thread `SetWindowDisplayAffinity` races.
        drop(self.exclusion.take());
    }

    #[cfg(test)]
    pub(crate) fn sync(
        &mut self,
        hwnd: isize,
        pos: (i32, i32),
        size: (i32, i32),
        visible: bool,
        allow_screenshots: bool,
    ) {
        self.sync_with_lens(hwnd, pos, size, None, visible, allow_screenshots);
    }

    pub(crate) fn sync_with_lens(
        &mut self,
        hwnd: isize,
        pos: (i32, i32),
        size: (i32, i32),
        lens: Option<[i32; 4]>,
        visible: bool,
        allow_screenshots: bool,
    ) {
        self.sync_internal(hwnd, pos, size, lens, visible, allow_screenshots, false);
    }

    /// Synchronizes a wallpaper-only desktop surface (such as Desktop Widgets) that sits below
    /// all normal/fullscreen windows: static wallpapers read directly from `IDesktopWallpaper`,
    /// while live wallpaper engines may use unobstructed `Source::Monitor` when
    /// `allow_screenshots == false` and no external window overlaps `lens`.
    pub(crate) fn sync_wallpaper_only_with_lens(
        &mut self,
        hwnd: isize,
        pos: (i32, i32),
        size: (i32, i32),
        lens: Option<[i32; 4]>,
        visible: bool,
        allow_screenshots: bool,
    ) {
        self.sync_internal(hwnd, pos, size, lens, visible, allow_screenshots, true);
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_internal(
        &mut self,
        hwnd: isize,
        pos: (i32, i32),
        size: (i32, i32),
        lens: Option<[i32; 4]>,
        visible: bool,
        allow_screenshots: bool,
        wallpaper_only: bool,
    ) {
        let resolved_lens = lens.unwrap_or([
            pos.0,
            pos.1,
            pos.0.saturating_add(size.0),
            pos.1.saturating_add(size.1),
        ]);
        let active = visible && size.0 > 0 && size.1 > 0;
        let mut effective_allow_screenshots =
            if allow_screenshots || !active || hwnd == 0 {
                allow_screenshots
            } else {
                // Use a direct Win32 check on initial affinity acquisition (or HWND change) so a
                // newly attached virtual/remote display adapter never receives
                // `WDA_EXCLUDEFROMCAPTURE`, while steady-state hover updates use the cached check.
                let on_virtual = if self.exclusion.as_ref().map(|e| e.0) == Some(hwnd) {
                    monitor_uses_virtual_display_adapter_cached(pos, size)
                } else {
                    monitor_uses_virtual_display_adapter_for_rect(pos, size)
                };
                resolve_effective_allow_screenshots(allow_screenshots, on_virtual)
            };

        if active && !effective_allow_screenshots && hwnd != 0 {
            if self.exclusion.as_ref().map(|e| e.0) != Some(hwnd) {
                drop(self.exclusion.take());
                match Exclusion::apply(hwnd) {
                    Ok(guard) => self.exclusion = Some(guard),
                    Err(err) => {
                        eprintln!(
                            "[Glass] WDA_EXCLUDEFROMCAPTURE unavailable ({err}); degrading to per-window backdrop capture to prevent self-reflection"
                        );
                        effective_allow_screenshots = true;
                    }
                }
            }
        } else {
            drop(self.exclusion.take());
        }

        let target = (hwnd != 0).then_some(Target {
            active,
            allow_screenshots: effective_allow_screenshots,
            wallpaper_only,
            hwnd,
            pos,
            size,
            lens: resolved_lens,
        });
        if target != self.target {
            self.target = target;
            match target {
                Some(active) => {
                    if let Some(control) = self.ensure_spawned() {
                        let _ = control.send(Some(active));
                    }
                }
                None => {
                    if let Some(control) = &self.control {
                        let _ = control.send(None);
                    }
                }
            }
        }
    }
}

impl Drop for BackdropCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn wait_for_idle_retry(
    target: Option<Target>,
    updates: &Receiver<Option<Target>>,
    win_events: &Receiver<BackdropWinEventKind>,
    last_probe: Instant,
) -> Option<Option<Target>> {
    select_biased! {
        recv(updates) -> update => update.ok(),
        recv(win_events) -> _ => {
            for _ in win_events.try_iter() {}
            if let Some(gap) = IDLE_WINEVENT_MIN_GAP.checked_sub(last_probe.elapsed()) {
                select_biased! {
                    recv(updates) -> update => return update.ok(),
                    default(gap) => {}
                }
            }
            Some(target)
        }
        default(IDLE_RESCAN_INTERVAL) => Some(target),
    }
}

fn resolve_effective_target(active: Target) -> Target {
    if active.allow_screenshots {
        return active;
    }
    let on_virtual = monitor_uses_virtual_display_adapter_for_rect(active.pos, active.size);
    Target {
        allow_screenshots: resolve_effective_allow_screenshots(
            active.allow_screenshots,
            on_virtual,
        ),
        ..active
    }
}

fn is_live_window(hwnd: HWND) -> bool {
    !hwnd.0.is_null() && unsafe { IsWindow(Some(hwnd)) }.as_bool()
}

fn is_window_owned_by_current_thread(hwnd: HWND) -> bool {
    if !is_live_window(hwnd) {
        return false;
    }
    let mut pid = 0u32;
    let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    tid != 0 && pid == std::process::id() && tid == unsafe { GetCurrentThreadId() }
}

fn is_window_excluded_from_capture(hwnd: HWND) -> bool {
    if !is_live_window(hwnd) {
        return false;
    }
    let mut applied = 0u32;
    unsafe { GetWindowDisplayAffinity(hwnd, &mut applied) }.is_ok()
        && applied == WDA_EXCLUDEFROMCAPTURE.0
}

fn run_worker_loop(
    surface: NativeSurface,
    updates: Receiver<Option<Target>>,
    win_events: Receiver<BackdropWinEventKind>,
) {
    let mut failed_source: Option<(Target, Source, Instant)> = None;
    let mut next = updates.recv().ok();
    while let Some(mut target) = next {
        for latest in updates.try_iter() {
            target = latest;
        }
        let Some(active) = target.filter(|t| t.active) else {
            failed_source = None;
            surface.clear();
            next = updates.recv().ok();
            continue;
        };
        let hwnd = HWND(active.hwnd as *mut _);
        if !is_live_window(hwnd) {
            failed_source = None;
            surface.clear();
            next = updates.recv().ok();
            continue;
        }
        let probe_at = Instant::now();
        // Drain stale WinEvents before resolving Z-order so any change arriving during
        // `Source::resolve` or `Source::open` wakes the stream immediately.
        for _ in win_events.try_iter() {}
        let mut effective_active = resolve_effective_target(active);
        let mut candidate = Source::resolve(effective_active);
        if candidate == Some(Source::Monitor) && !is_window_excluded_from_capture(hwnd) {
            // Never call `SetWindowDisplayAffinity` cross-thread from `glass-background`. If the
            // UI thread has already released affinity (e.g. during close/destroy) or could not apply
            // it, degrade safely to per-window backdrop capture to prevent self-reflection.
            if !is_live_window(hwnd) {
                failed_source = None;
                surface.clear();
                next = updates.recv().ok();
                continue;
            }
            effective_active.allow_screenshots = true;
            candidate = Source::resolve(effective_active);
        }
        if candidate.is_none() {
            failed_source = None;
            surface.clear();
        }
        let is_cooling_down = |s: &Source| {
            failed_source.as_ref().is_some_and(|(ft, fs, at)| {
                same_capture_session(*ft, effective_active)
                    && fs == s
                    && at.elapsed() < FAILED_SOURCE_RETRY_COOLDOWN
            })
        };
        let Some(source) = candidate.filter(|s| !is_cooling_down(s)) else {
            next = wait_for_idle_retry(target, &updates, &win_events, probe_at);
            continue;
        };
        failed_source = None;
        match stream(effective_active, source.clone(), &updates, &win_events, &surface) {
            Ok(StreamExit::Update(updated)) => {
                let keep_frame = updated.is_some_and(|u| {
                    u.active
                        && u.hwnd == effective_active.hwnd
                        && u.pos == effective_active.pos
                        && u.size == effective_active.size
                });
                if !keep_frame {
                    surface.clear();
                }
                next = Some(updated);
            }
            Err(err) => {
                eprintln!("[Glass] using system backdrop: {err}");
                surface.clear();
                failed_source = Some((effective_active, source, Instant::now()));
                next = Some(Some(active));
            }
        }
    }
    surface.clear();
}

struct Exclusion(isize);

impl Exclusion {
    fn apply(raw_hwnd: isize) -> windows_core::Result<Self> {
        let hwnd = HWND(raw_hwnd as *mut _);
        if is_process_shutting_down() || !is_window_owned_by_current_thread(hwnd) {
            return Err(windows_core::Error::from(
                windows::Win32::Foundation::E_ACCESSDENIED,
            ));
        }
        let mut previous = 0;
        unsafe {
            if GetWindowDisplayAffinity(hwnd, &mut previous).is_ok() && previous != WDA_NONE.0 {
                return Err(windows_core::Error::from(
                    windows::Win32::Foundation::E_ACCESSDENIED,
                ));
            }
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
            let mut applied = 0;
            if GetWindowDisplayAffinity(hwnd, &mut applied).is_err()
                || applied != WDA_EXCLUDEFROMCAPTURE.0
            {
                if is_window_owned_by_current_thread(hwnd) {
                    let _ = SetWindowDisplayAffinity(hwnd, WDA_NONE);
                }
                return Err(windows_core::Error::from(
                    windows::Win32::Foundation::E_FAIL,
                ));
            }
        }
        Ok(Self(raw_hwnd))
    }
}

impl Drop for Exclusion {
    fn drop(&mut self) {
        if is_process_shutting_down() {
            return;
        }
        let hwnd = HWND(self.0 as *mut _);
        if !is_window_owned_by_current_thread(hwnd) {
            return;
        }
        unsafe {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_NONE);
        }
    }
}
