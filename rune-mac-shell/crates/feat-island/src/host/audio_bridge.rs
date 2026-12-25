//! Bridges an injected [`IslandAudioBackend`] (per-process WASAPI loopback FFT + zero-polling
//! per-application CoreAudio session mixer) into [`IslandModuleHub`].
//!
//! Lifecycle guarantees:
//! - Disabled / headless mode: zero threads, zero COM session hooks.
//! - Media active: zero-polling session watcher tracks all non-system audio sessions.
//! - Track playing: per-process visualizer captures ONLY the playing app's process tree and
//!   pushes 4-band FFT levels directly to `NanoIslandState::set_live_audio_levels` at 30 Hz.
//! - Track paused/stopped: loopback capture and 30 Hz feeder stop immediately (0 FPS idle).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rune::AppHandle;
use shell_island_core::AudioAppSessionEntry;

use crate::ui::NanoIslandState;

use super::bridge_api::{
    IslandAudioBackend, IslandAudioSessionSnapshot, IslandAudioVisualizerHandle,
    IslandAudioWatcherHandle,
};

const SPECTRUM_PUSH_INTERVAL: Duration = Duration::from_millis(33);

/// Pure UI-stable mixer state: apps that stop playing keep their row position while the mixer
/// is open (preventing lines from jumping under the cursor), and only disappear once their
/// audio session expires.
#[derive(Debug, Default, Clone)]
pub(crate) struct IslandAudioMixerState {
    lines: Vec<IslandAudioSessionSnapshot>,
}

impl IslandAudioMixerState {
    pub(crate) fn update(&mut self, sessions: &[IslandAudioSessionSnapshot]) {
        self.lines
            .retain(|line| sessions.iter().any(|s| s.group_id == line.group_id));
        for line in &mut self.lines {
            if let Some(s) = sessions.iter().find(|s| s.group_id == line.group_id) {
                line.volume_01 = s.volume_01;
                line.muted = s.muted;
                line.active = s.active;
                line.pids = s.pids.clone();
            }
        }
        for s in sessions.iter().filter(|s| s.active) {
            if !self.lines.iter().any(|l| l.group_id == s.group_id) {
                self.lines.push(s.clone());
            }
        }
        if self.lines.is_empty() {
            for s in sessions.iter().take(6) {
                if !self.lines.iter().any(|l| l.group_id == s.group_id) {
                    self.lines.push(s.clone());
                }
            }
        }
    }

    pub(crate) fn set_optimistic_volume(&mut self, group_id: u64, volume_01: f32) {
        if let Some(line) = self.lines.iter_mut().find(|l| l.group_id == group_id) {
            line.volume_01 = volume_01.clamp(0.0, 1.0);
            if volume_01 > 0.0 {
                line.muted = false;
            }
        }
    }

    pub(crate) fn set_optimistic_muted(&mut self, group_id: u64, muted: bool) {
        if let Some(line) = self.lines.iter_mut().find(|l| l.group_id == group_id) {
            line.muted = muted;
        }
    }

    pub(crate) fn lines(&self) -> &[IslandAudioSessionSnapshot] {
        &self.lines
    }

    pub(crate) fn clear(&mut self) {
        self.lines.clear();
    }
}

struct AudioBridgeState {
    watcher: Option<Box<dyn IslandAudioWatcherHandle>>,
    mixer: IslandAudioMixerState,
    visualizer: Box<dyn IslandAudioVisualizerHandle>,
    current_aumid: String,
    current_pid: Option<u32>,
    current_group_id: Option<u64>,
    playing: bool,
    ui_visible: bool,
}

type SessionsChangedCallback = Arc<dyn Fn() + Send + Sync>;

/// Thread-safe coordinator for per-process FFT visualization and per-app audio session mixing.
pub(crate) struct IslandAudioBridge {
    is_headless: bool,
    backend: Arc<dyn IslandAudioBackend>,
    state: Arc<Mutex<AudioBridgeState>>,
    island_handle: Arc<RwLock<Option<AppHandle<NanoIslandState>>>>,
    on_sessions_changed: Arc<RwLock<Option<SessionsChangedCallback>>>,
    feeder_running: Arc<AtomicBool>,
    feeder_worker: Mutex<Option<JoinHandle<()>>>,
}

impl IslandAudioBridge {
    pub(crate) fn new(
        is_headless: bool,
        backend: Arc<dyn IslandAudioBackend>,
        island_handle: Arc<RwLock<Option<AppHandle<NanoIslandState>>>>,
    ) -> Self {
        let visualizer = backend.create_visualizer();
        Self {
            is_headless,
            backend,
            state: Arc::new(Mutex::new(AudioBridgeState {
                watcher: None,
                mixer: IslandAudioMixerState::default(),
                visualizer,
                current_aumid: String::new(),
                current_pid: None,
                current_group_id: None,
                playing: false,
                ui_visible: false,
            })),
            island_handle,
            on_sessions_changed: Arc::new(RwLock::new(None)),
            feeder_running: Arc::new(AtomicBool::new(false)),
            feeder_worker: Mutex::new(None),
        }
    }

    pub(crate) fn set_on_sessions_changed(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        *self
            .on_sessions_changed
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(cb);
    }

    /// Enables or stops the zero-polling per-app session watcher when media island toggles.
    pub(crate) fn set_enabled(self: &Arc<Self>, enabled: bool) {
        if self.is_headless || !enabled {
            self.stop_all();
            return;
        }
        let need_start = self.lock_state().watcher.is_none();
        if !need_start {
            return;
        }
        let weak = Arc::downgrade(self);
        let watcher = self.backend.start_session_watcher(Arc::new(move |sessions| {
            if let Some(bridge) = weak.upgrade() {
                bridge.apply_raw_sessions(sessions);
            }
        }));
        let mut st = self.lock_state();
        if st.watcher.is_none() {
            st.watcher = watcher;
        }
    }

    /// Updates the currently playing GSMTC source (`app_id`, `playing`), switching per-process
    /// loopback capture and resolving the matching per-app mixer `group_id`.
    pub(crate) fn sync_media_source(self: &Arc<Self>, app_id: &str, playing: bool) {
        if self.is_headless {
            return;
        }
        let trimmed = app_id.trim();
        let pid = if trimmed.is_empty() {
            None
        } else {
            let cached = {
                let st = self.lock_state();
                if st.current_aumid == trimmed && st.current_pid.is_some() {
                    Some(st.current_pid)
                } else {
                    None
                }
            };
            match cached {
                Some(p) => p,
                None => self.backend.process_for_aumid(trimmed),
            }
        };

        let should_run_feeder = {
            let mut st = self.lock_state();
            st.current_aumid = trimmed.to_owned();
            st.current_pid = pid;
            st.playing = playing;
            st.current_group_id = resolve_current_group_id(st.mixer.lines(), pid, trimmed);
            if playing && st.ui_visible {
                st.visualizer.follow(pid);
            } else {
                st.visualizer.follow(None);
            }
            st.visualizer.is_capturing()
        };

        if should_run_feeder {
            self.ensure_spectrum_feeder();
        } else {
            self.stop_spectrum_feeder();
            self.push_live_levels(None);
        }
    }

    /// Pauses WASAPI per-process loopback capture & 30 Hz FFT pushes whenever NanoIsland is
    /// hidden, fullscreen-suppressed, or collapsed to `HiddenEdge`, resuming seamlessly when
    /// visible again while media is playing.
    pub(crate) fn set_ui_visible(self: &Arc<Self>, visible: bool) {
        if self.is_headless {
            return;
        }
        let (changed, should_run_feeder) = {
            let mut st = self.lock_state();
            if st.ui_visible == visible {
                return;
            }
            st.ui_visible = visible;
            let pid = st.current_pid;
            if visible && st.playing {
                st.visualizer.follow(pid);
            } else {
                st.visualizer.follow(None);
            }
            (true, st.visualizer.is_capturing())
        };
        if !changed {
            return;
        }
        if should_run_feeder {
            self.ensure_spectrum_feeder();
        } else {
            self.stop_spectrum_feeder();
            self.push_live_levels(None);
        }
    }

    /// Rebinds CoreAudio session notifications after default render device switches.
    pub(crate) fn rebind_default_endpoint(&self) {
        if let Some(ref watcher) = self.lock_state().watcher {
            watcher.rebind_default_endpoint();
        }
    }

    /// Returns a UI-ready snapshot of all active per-app audio mixer rows.
    pub(crate) fn mixer_entries(&self) -> Vec<AudioAppSessionEntry> {
        let st = self.lock_state();
        let cur_group = st.current_group_id;
        st.mixer
            .lines()
            .iter()
            .map(|line| AudioAppSessionEntry {
                group_id: line.group_id,
                name: line.display_name.clone(),
                volume_01: line.volume_01,
                muted: line.muted,
                active: line.active,
                is_current_media: cur_group == Some(line.group_id),
            })
            .collect()
    }

    /// Returns `(volume_01, muted)` for the active media player's dedicated CoreAudio session
    /// when matched, so the Media island volume slider reflects the player rather than master.
    pub(crate) fn current_media_session_volume(&self) -> Option<(f32, bool)> {
        let st = self.lock_state();
        let group_id = st.current_group_id?;
        st.mixer
            .lines()
            .iter()
            .find(|l| l.group_id == group_id)
            .map(|l| (l.volume_01, l.muted))
    }

    /// Attempts to set volume (`0..=100`) on the currently playing media app's own session.
    /// Returns `true` if a matching session existed and was updated (caller should skip master).
    pub(crate) fn set_current_media_volume_percent(&self, percent: u8) -> bool {
        let group_id = self.lock_state().current_group_id;
        match group_id {
            Some(gid) => self.set_app_volume_percent(gid, percent),
            None => false,
        }
    }

    /// Attempts to toggle mute on the currently playing media app's own session.
    /// Returns `Some(new_muted)` if a matching session existed.
    pub(crate) fn toggle_current_media_mute(&self) -> Option<bool> {
        let group_id = self.lock_state().current_group_id?;
        self.toggle_app_mute(group_id)
    }

    /// Sets volume (`0..=100`) for a specific audio mixer application group.
    pub(crate) fn set_app_volume_percent(&self, group_id: u64, percent: u8) -> bool {
        let scalar = f32::from(percent.min(100)) / 100.0;
        let updated = {
            let mut st = self.lock_state();
            if !st.mixer.lines().iter().any(|l| l.group_id == group_id) {
                return false;
            }
            st.mixer.set_optimistic_volume(group_id, scalar);
            if let Some(ref watcher) = st.watcher {
                watcher.set_volume(group_id, scalar);
            }
            true
        };
        if updated {
            self.notify_sessions_changed();
        }
        updated
    }

    /// Toggles mute for a specific audio mixer application group and returns the new state.
    pub(crate) fn toggle_app_mute(&self, group_id: u64) -> Option<bool> {
        let next_muted = {
            let mut st = self.lock_state();
            let cur = st
                .mixer
                .lines()
                .iter()
                .find(|l| l.group_id == group_id)?
                .muted;
            let next = !cur;
            st.mixer.set_optimistic_muted(group_id, next);
            if let Some(ref watcher) = st.watcher {
                watcher.set_muted(group_id, next);
            }
            next
        };
        self.notify_sessions_changed();
        Some(next_muted)
    }

    /// Stops watcher, loopback capture, and 30 Hz feeder cleanly.
    pub(crate) fn stop_all(&self) {
        self.stop_spectrum_feeder();
        let watcher = {
            let mut st = self.lock_state();
            st.visualizer.follow(None);
            st.mixer.clear();
            st.current_aumid.clear();
            st.current_pid = None;
            st.current_group_id = None;
            st.playing = false;
            st.watcher.take()
        };
        drop(watcher);
        self.push_live_levels(None);
    }

    fn apply_raw_sessions(&self, sessions: Vec<IslandAudioSessionSnapshot>) {
        {
            let mut st = self.lock_state();
            st.mixer.update(&sessions);
            let pid = st.current_pid;
            let aumid = st.current_aumid.clone();
            st.current_group_id = resolve_current_group_id(st.mixer.lines(), pid, &aumid);
        }
        self.notify_sessions_changed();
    }

    fn notify_sessions_changed(&self) {
        let cb = self
            .on_sessions_changed
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    fn ensure_spectrum_feeder(self: &Arc<Self>) {
        if self.feeder_running.swap(true, Ordering::AcqRel) {
            return;
        }
        let weak = Arc::downgrade(self);
        let running = Arc::clone(&self.feeder_running);
        let spawned = thread::Builder::new()
            .name("nanodock-island-fft-feed".to_owned())
            .spawn(move || {
                while running.load(Ordering::Acquire) {
                    let Some(bridge) = weak.upgrade() else {
                        break;
                    };
                    let (still_capturing, levels) = {
                        let st = bridge.lock_state();
                        (st.visualizer.is_capturing(), st.visualizer.live_levels())
                    };
                    if !still_capturing {
                        bridge.push_live_levels(None);
                        break;
                    }
                    bridge.push_live_levels(levels);
                    thread::sleep(SPECTRUM_PUSH_INTERVAL);
                }
                running.store(false, Ordering::Release);
            });
        match spawned {
            Ok(handle) => {
                *self
                    .feeder_worker
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(handle);
            }
            Err(_) => self.feeder_running.store(false, Ordering::Release),
        }
    }

    fn stop_spectrum_feeder(&self) {
        self.feeder_running.store(false, Ordering::Release);
        if let Some(handle) = self
            .feeder_worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            let _ = handle.join();
        }
    }

    fn push_live_levels(&self, levels: Option<[f32; 4]>) {
        let handle = self
            .island_handle
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(h) = handle {
            h.update_if(move |ui_state, tx| {
                if ui_state.set_live_audio_levels(levels) {
                    tx.wake_after(Duration::ZERO);
                    true
                } else {
                    false
                }
            });
        }
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, AudioBridgeState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for IslandAudioBridge {
    fn drop(&mut self) {
        self.stop_all();
    }
}

fn resolve_current_group_id(
    lines: &[IslandAudioSessionSnapshot],
    pid: Option<u32>,
    aumid: &str,
) -> Option<u64> {
    if let Some(target_pid) = pid
        && let Some(hit) = lines.iter().find(|l| l.pids.contains(&target_pid))
    {
        return Some(hit.group_id);
    }
    let low = aumid.trim().to_ascii_lowercase();
    if low.is_empty() {
        return None;
    }
    let leaf = low.rsplit(['\\', '/', '!']).next().unwrap_or(&low);
    let stem = leaf.strip_suffix(".exe").unwrap_or(leaf);
    if stem.is_empty() {
        return None;
    }
    lines
        .iter()
        .find(|l| {
            let exe_low = l.exe_path.to_ascii_lowercase();
            exe_low.contains(stem) || l.display_name.to_ascii_lowercase().contains(stem)
        })
        .map(|l| l.group_id)
}
