//! Zero-polling per-application CoreAudio session watcher & volume/mute mixer.
//!
//! Owns a dedicated MTA thread that registers [`IAudioSessionNotification`] on the default
//! render endpoint's [`IAudioSessionManager2`] plus [`IAudioSessionEvents`] on every active
//! non-system session. Callbacks only push lightweight commands to avoid CoreAudio re-entrancy
//! deadlocks; reading and mutating [`ISimpleAudioVolume`] strictly happen on the worker thread.
//!
//! Adapted from ReUI (`MIT OR Apache-2.0`) for NanoDock's zero-`tokio` architecture.

use std::collections::HashMap;
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use windows::Win32::Media::Audio::{
    AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateActive,
    AudioSessionStateExpired, IAudioSessionControl, IAudioSessionControl2, IAudioSessionEvents,
    IAudioSessionEvents_Impl, IAudioSessionManager2, IAudioSessionNotification,
    IAudioSessionNotification_Impl, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
    eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::core::{BOOL, GUID, Interface, PCWSTR, PWSTR, Ref, implement};

use super::process::{exe_display_name, query_process_exe_path};
use crate::os_services::raii_handles::is_process_shutting_down;
use crate::os_services::thread_pool::MtaComGuard;

/// Distinct CoreAudio event context GUID so NanoDock writes are identifiable.
const NANODOCK_AUDIO_MIXER_CTX: GUID = GUID::from_u128(0x9a42_3e01_7b6c_4d1a_8e52_6c1a_3f09_b2d1);

/// Aggregated per-application audio session entry emitted by [`AudioSessionWatcher`].
#[derive(Debug, Clone, PartialEq)]
pub struct AudioSessionSnapshot {
    /// Stable FNV-1a 64-bit hash of the lower-cased executable path.
    pub group_id: u64,
    /// Full Win32 executable path.
    pub exe_path: String,
    /// User-facing display label (e.g. `"Spotify"`, `"Chrome"`, `"网易云音乐"`).
    pub display_name: String,
    /// Loudest session scalar volume (`0.0..=1.0`).
    pub volume_01: f32,
    /// `true` only when every session for this app is muted.
    pub muted: bool,
    /// `true` when at least one session is currently `AudioSessionStateActive`.
    pub active: bool,
    /// Known process IDs belonging to this app's sessions.
    pub pids: Vec<u32>,
}

/// Computes a stable case-insensitive FNV-1a 64-bit group key for an executable path.
pub fn app_group_id(exe_path: &str) -> u64 {
    exe_path
        .to_ascii_lowercase()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// Groups raw `(exe_path, pid, volume, muted, active)` session rows per application.
pub(crate) fn group_sessions(
    rows: impl IntoIterator<Item = (String, u32, f32, bool, bool)>,
) -> Vec<AudioSessionSnapshot> {
    let mut out: Vec<AudioSessionSnapshot> = Vec::new();
    for (exe_path, pid, volume, muted, active) in rows {
        let group_id = app_group_id(&exe_path);
        let safe_vol = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if let Some(existing) = out.iter_mut().find(|a| a.group_id == group_id) {
            existing.volume_01 = existing.volume_01.max(safe_vol);
            existing.muted &= muted;
            existing.active |= active;
            if pid != 0 && !existing.pids.contains(&pid) {
                existing.pids.push(pid);
            }
        } else {
            let display_name = exe_display_name(&exe_path);
            let pids = if pid != 0 { vec![pid] } else { Vec::new() };
            out.push(AudioSessionSnapshot {
                group_id,
                exe_path,
                display_name,
                volume_01: safe_vol,
                muted,
                active,
                pids,
            });
        }
    }
    out
}

fn is_own_process_exe(exe_path: &str) -> bool {
    let leaf = exe_path
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(exe_path)
        .to_ascii_lowercase();
    leaf == "shell-app.exe" || leaf == "nanodock.exe" || leaf == "nanodock-bridge.exe"
}

/// Pure UI-stable mixer state: apps that stop playing keep their row position while the mixer
/// is open (preventing lines from jumping under the cursor), and only disappear once their
/// audio session expires.
#[derive(Debug, Default, Clone)]
pub struct AudioMixerState {
    lines: Vec<AudioSessionSnapshot>,
}

impl AudioMixerState {
    /// Reconciles live session rows into stable UI order.
    pub fn update(&mut self, sessions: &[AudioSessionSnapshot]) {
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
        // Append newly active apps (or inactive ones if the list would otherwise be empty).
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

    /// Applies an optimistic volume change immediately so slider dragging feels instantaneous.
    pub fn set_optimistic_volume(&mut self, group_id: u64, volume_01: f32) {
        if let Some(line) = self.lines.iter_mut().find(|l| l.group_id == group_id) {
            line.volume_01 = volume_01.clamp(0.0, 1.0);
            if volume_01 > 0.0 {
                line.muted = false;
            }
        }
    }

    /// Applies an optimistic mute toggle immediately.
    pub fn set_optimistic_muted(&mut self, group_id: u64, muted: bool) {
        if let Some(line) = self.lines.iter_mut().find(|l| l.group_id == group_id) {
            line.muted = muted;
        }
    }

    pub fn lines(&self) -> &[AudioSessionSnapshot] {
        &self.lines
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }
}

enum MixerCmd {
    Changed,
    SetVolume(u64, f32),
    SetMuted(u64, bool),
    Rebind,
    Stop,
}

#[implement(IAudioSessionNotification)]
struct SessionCreatedCallback {
    cmd: mpsc::Sender<MixerCmd>,
}

impl IAudioSessionNotification_Impl for SessionCreatedCallback_Impl {
    fn OnSessionCreated(&self, _: Ref<'_, IAudioSessionControl>) -> windows::core::Result<()> {
        let _ = self.cmd.send(MixerCmd::Changed);
        Ok(())
    }
}

#[implement(IAudioSessionEvents)]
struct SessionEventsCallback {
    cmd: mpsc::Sender<MixerCmd>,
}

impl IAudioSessionEvents_Impl for SessionEventsCallback_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> windows::core::Result<()> {
        let _ = self.cmd.send(MixerCmd::Changed);
        Ok(())
    }
    fn OnChannelVolumeChanged(
        &self,
        _: u32,
        _: *const f32,
        _: u32,
        _: *const GUID,
    ) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnStateChanged(&self, _: AudioSessionState) -> windows::core::Result<()> {
        let _ = self.cmd.send(MixerCmd::Changed);
        Ok(())
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> windows::core::Result<()> {
        let _ = self.cmd.send(MixerCmd::Changed);
        Ok(())
    }
}

struct WatchedSession {
    control: IAudioSessionControl,
    events: IAudioSessionEvents,
    volume: ISimpleAudioVolume,
    exe_path: String,
    pid: u32,
}

fn take_pwstr(ptr: PWSTR) -> Option<String> {
    if ptr.0.is_null() {
        return None;
    }
    let text = unsafe { ptr.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(ptr.0.cast())) };
    text
}

fn acquire_session_manager() -> Option<IAudioSessionManager2> {
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.ok()?;
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole) }.ok()?;
    unsafe { device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) }.ok()
}

fn read_sessions(
    manager: &IAudioSessionManager2,
    watched: &mut HashMap<String, WatchedSession>,
    cmd: &mpsc::Sender<MixerCmd>,
) -> Vec<AudioSessionSnapshot> {
    let mut seen = Vec::new();
    let mut rows = Vec::new();
    if let Ok(list) = unsafe { manager.GetSessionEnumerator() } {
        let count = unsafe { list.GetCount() }.unwrap_or(0);
        for idx in 0..count {
            let Ok(control) = (unsafe { list.GetSession(idx) }) else {
                continue;
            };
            let Ok(control2) = control.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let state = unsafe { control.GetState() }.unwrap_or(AudioSessionStateExpired);
            if state == AudioSessionStateExpired
                || unsafe { control2.IsSystemSoundsSession() }.0 == 0
            {
                continue;
            }
            let Some(id) = unsafe { control2.GetSessionInstanceIdentifier() }
                .ok()
                .and_then(take_pwstr)
            else {
                continue;
            };
            if !watched.contains_key(&id) {
                let pid = unsafe { control2.GetProcessId() }.unwrap_or(0);
                let Some(exe_path) = query_process_exe_path(pid).filter(|p| !is_own_process_exe(p))
                else {
                    continue;
                };
                let Ok(volume) = control.cast::<ISimpleAudioVolume>() else {
                    continue;
                };
                let events: IAudioSessionEvents =
                    SessionEventsCallback { cmd: cmd.clone() }.into();
                if unsafe { control.RegisterAudioSessionNotification(&events) }.is_err() {
                    continue;
                }
                watched.insert(
                    id.clone(),
                    WatchedSession {
                        control,
                        events,
                        volume,
                        exe_path,
                        pid,
                    },
                );
            }
            let Some(w) = watched.get(&id) else {
                continue;
            };
            let volume = unsafe { w.volume.GetMasterVolume() }.unwrap_or(1.0);
            let muted = unsafe { w.volume.GetMute() }.is_ok_and(|m| m.as_bool());
            rows.push((
                w.exe_path.clone(),
                w.pid,
                volume,
                muted,
                state == AudioSessionStateActive,
            ));
            seen.push(id);
        }
    }
    watched.retain(|id, w| {
        let keep = seen.contains(id);
        if !keep && !is_process_shutting_down() {
            let _ = unsafe { w.control.UnregisterAudioSessionNotification(&w.events) };
        }
        keep
    });
    group_sessions(rows)
}

fn unregister_all(
    manager: &IAudioSessionManager2,
    notify: &IAudioSessionNotification,
    watched: &mut HashMap<String, WatchedSession>,
) {
    if is_process_shutting_down() {
        watched.clear();
        return;
    }
    for (_, w) in watched.drain() {
        let _ = unsafe { w.control.UnregisterAudioSessionNotification(&w.events) };
    }
    let _ = unsafe { manager.UnregisterSessionNotification(notify) };
}

fn worker_loop(
    on_sessions: Arc<dyn Fn(Vec<AudioSessionSnapshot>) + Send + Sync>,
    cmd: mpsc::Sender<MixerCmd>,
    cmd_rx: mpsc::Receiver<MixerCmd>,
) {
    let _com = MtaComGuard::enter();
    let mut manager_opt = acquire_session_manager();
    let mut notify_opt: Option<IAudioSessionNotification> = None;
    let mut watched: HashMap<String, WatchedSession> = HashMap::new();

    if let Some(ref mgr) = manager_opt {
        let notify: IAudioSessionNotification = SessionCreatedCallback { cmd: cmd.clone() }.into();
        if unsafe { mgr.RegisterSessionNotification(&notify) }.is_ok() {
            notify_opt = Some(notify);
            on_sessions(read_sessions(mgr, &mut watched, &cmd));
        } else {
            manager_opt = None;
        }
    }

    while let Ok(first) = cmd_rx.recv() {
        let mut changed = false;
        let mut rebind = false;
        for c in std::iter::once(first).chain(std::iter::from_fn(|| cmd_rx.try_recv().ok())) {
            match c {
                MixerCmd::Stop => {
                    if let (Some(mgr), Some(notify)) = (manager_opt.as_ref(), notify_opt.as_ref()) {
                        unregister_all(mgr, notify, &mut watched);
                    }
                    return;
                }
                MixerCmd::Changed => changed = true,
                MixerCmd::Rebind => rebind = true,
                MixerCmd::SetVolume(group_id, scalar) => {
                    for w in watched
                        .values()
                        .filter(|w| app_group_id(&w.exe_path) == group_id)
                    {
                        let _ = unsafe {
                            w.volume
                                .SetMasterVolume(scalar, &NANODOCK_AUDIO_MIXER_CTX)
                        };
                        if scalar > 0.0 {
                            let _ =
                                unsafe { w.volume.SetMute(false, &NANODOCK_AUDIO_MIXER_CTX) };
                        }
                    }
                }
                MixerCmd::SetMuted(group_id, muted) => {
                    for w in watched
                        .values()
                        .filter(|w| app_group_id(&w.exe_path) == group_id)
                    {
                        let _ = unsafe { w.volume.SetMute(muted, &NANODOCK_AUDIO_MIXER_CTX) };
                    }
                }
            }
        }
        if rebind {
            if let (Some(mgr), Some(notify)) = (manager_opt.as_ref(), notify_opt.as_ref()) {
                unregister_all(mgr, notify, &mut watched);
            }
            manager_opt = acquire_session_manager();
            notify_opt = None;
            if let Some(ref mgr) = manager_opt {
                let notify: IAudioSessionNotification =
                    SessionCreatedCallback { cmd: cmd.clone() }.into();
                if unsafe { mgr.RegisterSessionNotification(&notify) }.is_ok() {
                    notify_opt = Some(notify);
                    changed = true;
                } else {
                    manager_opt = None;
                }
            }
            if manager_opt.is_none() {
                on_sessions(Vec::new());
            }
        }
        if changed && let Some(ref mgr) = manager_opt {
            on_sessions(read_sessions(mgr, &mut watched, &cmd));
        }
    }
}

/// Zero-polling live CoreAudio session watcher. Dropping stops the thread and unregisters all
/// COM session notifications cleanly.
pub struct AudioSessionWatcher {
    cmd: mpsc::Sender<MixerCmd>,
    worker: Option<JoinHandle<()>>,
}

impl AudioSessionWatcher {
    /// Spawns the event-driven CoreAudio session watcher thread.
    pub fn start(
        on_sessions: impl Fn(Vec<AudioSessionSnapshot>) + Send + Sync + 'static,
    ) -> Option<Self> {
        let (cmd, cmd_rx) = mpsc::channel();
        let worker_cmd = cmd.clone();
        let cb: Arc<dyn Fn(Vec<AudioSessionSnapshot>) + Send + Sync> = Arc::new(on_sessions);
        let worker = thread::Builder::new()
            .name("nanodock-audio-sessions".to_owned())
            .spawn(move || worker_loop(cb, worker_cmd, cmd_rx))
            .ok()?;
        Some(Self {
            cmd,
            worker: Some(worker),
        })
    }

    /// Sets volume (`0.0..=1.0`) for every active session belonging to `group_id`.
    pub fn set_volume(&self, group_id: u64, volume_01: f32) {
        if volume_01.is_finite() {
            let _ = self
                .cmd
                .send(MixerCmd::SetVolume(group_id, volume_01.clamp(0.0, 1.0)));
        }
    }

    /// Sets mute state for every active session belonging to `group_id`.
    pub fn set_muted(&self, group_id: u64, muted: bool) {
        let _ = self.cmd.send(MixerCmd::SetMuted(group_id, muted));
    }

    /// Rebinds session notifications when the system default render endpoint changes.
    pub fn rebind_default_endpoint(&self) {
        let _ = self.cmd.send(MixerCmd::Rebind);
    }
}

impl Drop for AudioSessionWatcher {
    fn drop(&mut self) {
        let _ = self.cmd.send(MixerCmd::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_sessions_merges_case_insensitively_and_preserves_stability() {
        let chrome = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
        let grouped = group_sessions([
            (chrome.to_owned(), 101, 0.4, true, false),
            (r"C:\Spotify\Spotify.exe".to_owned(), 202, 0.9, false, true),
            (chrome.to_uppercase(), 102, 0.8, false, true),
        ]);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].display_name, "Chrome");
        assert!((grouped[0].volume_01 - 0.8).abs() < 1e-5);
        assert!(!grouped[0].muted);
        assert!(grouped[0].active);
        assert_eq!(grouped[0].pids, vec![101, 102]);
        assert!(is_own_process_exe(r"D:\NanoDock\shell-app.exe"));
        assert!(!is_own_process_exe(chrome));

        let mut mixer = AudioMixerState::default();
        mixer.update(&grouped);
        assert_eq!(mixer.lines().len(), 2);
        mixer.set_optimistic_volume(grouped[0].group_id, 0.35);
        assert!((mixer.lines()[0].volume_01 - 0.35).abs() < 1e-5);
    }
}
