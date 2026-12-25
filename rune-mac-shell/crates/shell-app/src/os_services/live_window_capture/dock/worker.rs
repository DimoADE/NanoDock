use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, bounded, select_biased, unbounded};
use rune::NativeSurface;
use shell_win32::{BackdropWinEventKind, register_backdrop_win_event_listener};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowDisplayAffinity, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};

use super::Target;
use super::crop::same_capture_session;
use super::display_affinity::{
    monitor_uses_virtual_display_adapter_cached, monitor_uses_virtual_display_adapter_for_rect,
    resolve_effective_allow_screenshots,
};
use super::source::Source;
use super::stream::{StreamExit, stream};
use crate::os_services::thread_pool::MtaComGuard;

const FAILED_SOURCE_RETRY_COOLDOWN: Duration = Duration::from_millis(500);
const IDLE_RESCAN_INTERVAL: Duration = Duration::from_millis(350);
const IDLE_WINEVENT_MIN_GAP: Duration = Duration::from_millis(16);

pub(crate) struct BackdropCapture {
    target: Option<Target>,
    control: Option<Sender<Option<Target>>>,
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
    /// all normal/fullscreen windows: never uses `Source::Monitor` and never captures overlying
    /// application windows.
    pub(crate) fn sync_wallpaper_only_with_lens(
        &mut self,
        hwnd: isize,
        pos: (i32, i32),
        size: (i32, i32),
        lens: Option<[i32; 4]>,
        visible: bool,
    ) {
        self.sync_internal(hwnd, pos, size, lens, visible, true, true);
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
        let effective_allow_screenshots = if wallpaper_only || allow_screenshots || !active || hwnd == 0 {
            wallpaper_only || allow_screenshots
        } else {
            let on_virtual = monitor_uses_virtual_display_adapter_cached(pos, size);
            resolve_effective_allow_screenshots(allow_screenshots, on_virtual)
        };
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

fn run_worker_loop(
    surface: NativeSurface,
    updates: Receiver<Option<Target>>,
    win_events: Receiver<BackdropWinEventKind>,
) {
    let mut exclusion: Option<Exclusion> = None;
    let mut failed_source: Option<(Target, Source, Instant)> = None;
    let mut next = updates.recv().ok();
    while let Some(mut target) = next {
        for latest in updates.try_iter() {
            target = latest;
        }
        let Some(active) = target.filter(|t| t.active) else {
            drop(exclusion.take());
            failed_source = None;
            surface.clear();
            next = updates.recv().ok();
            continue;
        };
        let probe_at = Instant::now();
        // Drain stale WinEvents before resolving Z-order so any change arriving during
        // `Source::resolve` or `Source::open` wakes the stream immediately.
        for _ in win_events.try_iter() {}
        let mut effective_active = resolve_effective_target(active);
        let mut candidate = Source::resolve(effective_active);
        if effective_active.allow_screenshots || candidate != Some(Source::Monitor) {
            // Release any prior `WDA_EXCLUDEFROMCAPTURE` immediately before idle/fallback retries
            // (e.g. when migrating onto a virtual display adapter whose desktop yields to DWM
            // `HostBackdropController`), so the window can never stay hidden.
            drop(exclusion.take());
        }
        if candidate == Some(Source::Monitor) {
            let hwnd = HWND(effective_active.hwnd as *mut _);
            if exclusion.as_ref().map(|e| e.0) != Some(hwnd) {
                drop(exclusion.take());
                match Exclusion::apply(hwnd) {
                    Ok(guard) => exclusion = Some(guard),
                    Err(err) => {
                        eprintln!(
                            "[Glass] WDA_EXCLUDEFROMCAPTURE unavailable ({err}); degrading to per-window backdrop capture to prevent self-reflection"
                        );
                        effective_active.allow_screenshots = true;
                        candidate = Source::resolve(effective_active);
                    }
                }
            }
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
                if source == Source::Monitor {
                    // Release display affinity during cooldown so screenshots are never stuck
                    // excluded while display capture recovers transiently.
                    drop(exclusion.take());
                }
                failed_source = Some((effective_active, source, Instant::now()));
                next = Some(Some(active));
            }
        }
    }
    surface.clear();
}

struct Exclusion(HWND);

impl Exclusion {
    fn apply(hwnd: HWND) -> windows_core::Result<Self> {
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
                let _ = SetWindowDisplayAffinity(hwnd, WDA_NONE);
                return Err(windows_core::Error::from(
                    windows::Win32::Foundation::E_FAIL,
                ));
            }
        }
        Ok(Self(hwnd))
    }
}

impl Drop for Exclusion {
    fn drop(&mut self) {
        unsafe {
            let _ = SetWindowDisplayAffinity(self.0, WDA_NONE);
        }
    }
}
