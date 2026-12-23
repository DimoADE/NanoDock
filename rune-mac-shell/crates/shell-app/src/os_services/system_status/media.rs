//! Event-driven WinRT GSMTC (`GlobalSystemMediaTransportControlsSessionManager`) watcher and
//! asynchronous playback transport controls (with 300 ms post-action recalibration).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    CurrentSessionChangedEventArgs, GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus, MediaPropertiesChangedEventArgs,
    PlaybackInfoChangedEventArgs, TimelinePropertiesChangedEventArgs,
};

use super::super::MediaPlaybackSnapshot;
use super::super::app_discovery::decode_winrt_stream_to_rgba;
use super::super::raii_handles::is_process_shutting_down;
use super::super::thread_pool::{MtaComGuard, submit_mta};

/// Delay (ms) before re-reading GSMTC `GetCurrentSession` after a transport button click so
/// asynchronous music apps finish reporting their new track title and playback status.
pub const SMTC_POST_ACTION_RECALIBRATE_MS: u64 = 300;

/// Maximum edge dimension (in pixels) for decoded GSMTC album-art thumbnails.
const GSMTC_THUMBNAIL_MAX_DIM_PX: u32 = 128;

/// Playback transport command dispatched asynchronously to the active GSMTC session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaTransportAction {
    TogglePlayPause,
    SkipNext,
    SkipPrevious,
    SeekPositionMs(u64),
}

/// Milliseconds between Windows FILETIME / WinRT epoch (1601-01-01) and Unix epoch (1970-01-01).
const WINRT_TO_UNIX_EPOCH_MS: i64 = 11_644_473_600_000;

fn current_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

fn winrt_universal_time_to_unix_ms(universal_time: i64) -> i64 {
    if universal_time <= 0 {
        return 0;
    }
    (universal_time / 10_000)
        .saturating_sub(WINRT_TO_UNIX_EPOCH_MS)
        .max(0)
}

fn read_session_timeline_on_mta(
    session: &GlobalSystemMediaTransportControlsSession,
) -> (u64, u64, i64) {
    let Ok(tl) = session.GetTimelineProperties() else {
        return (0, 0, 0);
    };
    let start_ticks = tl.StartTime().map(|t| t.Duration.max(0)).unwrap_or(0);
    let end_ticks = tl.EndTime().map(|t| t.Duration.max(0)).unwrap_or(0);
    let pos_ticks = tl.Position().map(|t| t.Duration.max(0)).unwrap_or(0);
    let duration_ms = (end_ticks.saturating_sub(start_ticks).max(0) as u64) / 10_000;
    let raw_pos_ms = (pos_ticks.saturating_sub(start_ticks).max(0) as u64) / 10_000;
    let position_ms = if duration_ms > 0 {
        raw_pos_ms.min(duration_ms)
    } else {
        raw_pos_ms
    };
    let raw_updated = tl.LastUpdatedTime().map(|dt| dt.UniversalTime).unwrap_or(0);
    let updated_unix_ms = if raw_updated > 0 {
        winrt_universal_time_to_unix_ms(raw_updated)
    } else if duration_ms > 0 || position_ms > 0 {
        current_unix_ms()
    } else {
        0
    };
    (position_ms, duration_ms, updated_unix_ms)
}

fn read_session_snapshot_on_mta(
    session: &GlobalSystemMediaTransportControlsSession,
) -> MediaPlaybackSnapshot {
    let app_id = session
        .SourceAppUserModelId()
        .map(|s| s.to_string())
        .unwrap_or_default();

    let (is_playing, can_prev, can_next, can_toggle) = match session.GetPlaybackInfo() {
        Ok(info) => {
            let playing = info
                .PlaybackStatus()
                .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
                .unwrap_or(false);
            let (prev, next, toggle) = info
                .Controls()
                .map(|c| {
                    let can_prev = c.IsPreviousEnabled().unwrap_or(false);
                    let can_next = c.IsNextEnabled().unwrap_or(false);
                    let can_toggle = c.IsPlayPauseToggleEnabled().unwrap_or(false)
                        || c.IsPlayEnabled().unwrap_or(false)
                        || c.IsPauseEnabled().unwrap_or(false);
                    (can_prev, can_next, can_toggle)
                })
                .unwrap_or((false, false, false));
            (playing, prev, next, toggle)
        }
        Err(_) => (false, false, false, false),
    };

    let (title, artist, album, thumbnail_rgba) = match session.TryGetMediaPropertiesAsync() {
        Ok(op) => match op.join() {
            Ok(props) => {
                let title = props.Title().map(|s| s.to_string()).unwrap_or_default();
                let artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
                let album = props
                    .AlbumTitle()
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                let thumb = props
                    .Thumbnail()
                    .ok()
                    .and_then(|tref| tref.OpenReadAsync().ok())
                    .and_then(|open_op| open_op.join().ok())
                    .and_then(|stream| {
                        let decoded =
                            decode_winrt_stream_to_rgba(&stream, Some(GSMTC_THUMBNAIL_MAX_DIM_PX));
                        let _ = stream.Close();
                        decoded.map(|ic| (ic.width, ic.height, ic.pixels))
                    });
                (title, artist, album, thumb)
            }
            Err(_) => (String::new(), String::new(), String::new(), None),
        },
        Err(_) => (String::new(), String::new(), String::new(), None),
    };

    let (position_ms, duration_ms, timeline_updated_unix_ms) =
        read_session_timeline_on_mta(session);

    MediaPlaybackSnapshot {
        active: true,
        is_playing,
        title,
        artist,
        album,
        app_id,
        can_prev,
        can_next,
        can_toggle,
        thumbnail_rgba,
        position_ms,
        duration_ms,
        timeline_updated_unix_ms,
    }
}

struct ActiveMediaSessionBinding {
    session: GlobalSystemMediaTransportControlsSession,
    playback_token: Option<i64>,
    properties_token: Option<i64>,
    timeline_token: Option<i64>,
}

impl ActiveMediaSessionBinding {
    fn unregister(self) {
        if is_process_shutting_down() {
            return;
        }
        if let Some(tok) = self.playback_token {
            let _ = self.session.RemovePlaybackInfoChanged(tok);
        }
        if let Some(tok) = self.properties_token {
            let _ = self.session.RemoveMediaPropertiesChanged(tok);
        }
        if let Some(tok) = self.timeline_token {
            let _ = self.session.RemoveTimelinePropertiesChanged(tok);
        }
    }
}

#[derive(Default)]
struct MediaWatcherState {
    manager: Option<GlobalSystemMediaTransportControlsSessionManager>,
    manager_token: Option<i64>,
    current: Option<ActiveMediaSessionBinding>,
}

struct MediaWatcherInner {
    stopped: Arc<AtomicBool>,
    rebind_gen: AtomicU64,
    emit: Arc<dyn Fn(MediaPlaybackSnapshot) + Send + Sync>,
    state: Mutex<MediaWatcherState>,
}

impl MediaWatcherInner {
    fn init_on_mta(self: &Arc<Self>) {
        if self.stopped.load(Ordering::Acquire) || is_process_shutting_down() {
            return;
        }
        let Some(manager) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .ok()
            .and_then(|op| op.join().ok())
        else {
            if !self.stopped.load(Ordering::Acquire) {
                (self.emit)(MediaPlaybackSnapshot::default());
            }
            return;
        };

        let weak = Arc::downgrade(self);
        let handler = TypedEventHandler::<
            GlobalSystemMediaTransportControlsSessionManager,
            CurrentSessionChangedEventArgs,
        >::new(move |_sender, _args| {
            if let Some(inner) = weak.upgrade() {
                inner.schedule_rebind_current_session();
            }
            Ok(())
        });
        let manager_token = manager.CurrentSessionChanged(&handler).ok();

        let abandoned = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if self.stopped.load(Ordering::Acquire) {
                Some((manager, manager_token))
            } else {
                guard.manager = Some(manager);
                guard.manager_token = manager_token;
                None
            }
        };
        if let Some((stale_mgr, stale_tok)) = abandoned {
            if let Some(tok) = stale_tok
                && !is_process_shutting_down()
            {
                let _ = stale_mgr.RemoveCurrentSessionChanged(tok);
            }
            return;
        }

        let generation = self.rebind_gen.load(Ordering::Acquire);
        self.rebind_current_session_on_mta(generation);
    }

    fn schedule_rebind_current_session(self: &Arc<Self>) {
        if self.stopped.load(Ordering::Acquire) || is_process_shutting_down() {
            return;
        }
        let generation = self.rebind_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let inner = Arc::clone(self);
        submit_mta(move || {
            inner.rebind_current_session_on_mta(generation);
        });
    }

    fn schedule_snapshot_refresh(self: &Arc<Self>) {
        if self.stopped.load(Ordering::Acquire) || is_process_shutting_down() {
            return;
        }
        let expected_gen = self.rebind_gen.load(Ordering::Acquire);
        let inner = Arc::clone(self);
        submit_mta(move || {
            if inner.stopped.load(Ordering::Acquire)
                || is_process_shutting_down()
                || inner.rebind_gen.load(Ordering::Acquire) != expected_gen
            {
                return;
            }
            let session = {
                let guard = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                guard.current.as_ref().map(|c| c.session.clone())
            };
            let snap = match session {
                Some(s) => read_session_snapshot_on_mta(&s),
                None => MediaPlaybackSnapshot::default(),
            };
            if !inner.stopped.load(Ordering::Acquire) {
                (inner.emit)(snap);
            }
        });
    }

    fn rebind_current_session_on_mta(self: &Arc<Self>, expected_gen: u64) {
        if self.stopped.load(Ordering::Acquire)
            || is_process_shutting_down()
            || self.rebind_gen.load(Ordering::Acquire) != expected_gen
        {
            return;
        }

        let (manager, prev_session) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (guard.manager.clone(), guard.current.take())
        };
        if let Some(prev) = prev_session {
            prev.unregister();
        }
        let Some(manager) = manager else {
            return;
        };

        let Ok(session) = manager.GetCurrentSession() else {
            if !self.stopped.load(Ordering::Acquire) {
                (self.emit)(MediaPlaybackSnapshot::default());
            }
            return;
        };

        let weak_play = Arc::downgrade(self);
        let playback_handler = TypedEventHandler::<
            GlobalSystemMediaTransportControlsSession,
            PlaybackInfoChangedEventArgs,
        >::new(move |_sender, _args| {
            if let Some(inner) = weak_play.upgrade() {
                inner.schedule_snapshot_refresh();
            }
            Ok(())
        });

        let weak_props = Arc::downgrade(self);
        let props_handler = TypedEventHandler::<
            GlobalSystemMediaTransportControlsSession,
            MediaPropertiesChangedEventArgs,
        >::new(move |_sender, _args| {
            if let Some(inner) = weak_props.upgrade() {
                inner.schedule_snapshot_refresh();
            }
            Ok(())
        });

        let weak_timeline = Arc::downgrade(self);
        let timeline_handler = TypedEventHandler::<
            GlobalSystemMediaTransportControlsSession,
            TimelinePropertiesChangedEventArgs,
        >::new(move |_sender, _args| {
            if let Some(inner) = weak_timeline.upgrade() {
                inner.schedule_snapshot_refresh();
            }
            Ok(())
        });

        let playback_token = session.PlaybackInfoChanged(&playback_handler).ok();
        let properties_token = session.MediaPropertiesChanged(&props_handler).ok();
        let timeline_token = session.TimelinePropertiesChanged(&timeline_handler).ok();
        let snap = read_session_snapshot_on_mta(&session);

        let binding = ActiveMediaSessionBinding {
            session,
            playback_token,
            properties_token,
            timeline_token,
        };
        let abandoned = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if self.stopped.load(Ordering::Acquire)
                || self.rebind_gen.load(Ordering::Acquire) != expected_gen
            {
                Some(binding)
            } else {
                guard.current = Some(binding);
                None
            }
        };
        if let Some(stale) = abandoned {
            stale.unregister();
            return;
        }

        if !self.stopped.load(Ordering::Acquire) {
            (self.emit)(snap);
        }
    }

    fn dispatch_transport(self: &Arc<Self>, action: MediaTransportAction) {
        if self.stopped.load(Ordering::Acquire) || is_process_shutting_down() {
            return;
        }
        let inner = Arc::clone(self);
        submit_mta(move || {
            let _com = MtaComGuard::enter();
            let session = {
                let guard = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                guard
                    .current
                    .as_ref()
                    .map(|c| c.session.clone())
                    .or_else(|| {
                        guard
                            .manager
                            .as_ref()
                            .and_then(|m| m.GetCurrentSession().ok())
                    })
            };
            let session = match session {
                Some(s) => Some(s),
                None => GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                    .ok()
                    .and_then(|op| op.join().ok())
                    .and_then(|mgr| mgr.GetCurrentSession().ok()),
            };
            if let Some(s) = session {
                let _ = execute_media_transport_on_session(&s, action);
            }

            // Delayed 300ms secondary readback: media apps report updated track title and
            // PlaybackStatus asynchronously after TryTogglePlayPause/TrySkip*, so re-reading
            // GetCurrentSession eliminates UI state desynchronization.
            std::thread::sleep(Duration::from_millis(SMTC_POST_ACTION_RECALIBRATE_MS));
            if inner.stopped.load(Ordering::Acquire) || is_process_shutting_down() {
                return;
            }
            let refreshed_session = {
                let guard = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                guard
                    .manager
                    .as_ref()
                    .and_then(|m| m.GetCurrentSession().ok())
                    .or_else(|| guard.current.as_ref().map(|c| c.session.clone()))
            }
            .or_else(|| {
                GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                    .ok()
                    .and_then(|op| op.join().ok())
                    .and_then(|mgr| mgr.GetCurrentSession().ok())
            });

            let snap = match refreshed_session {
                Some(s) => read_session_snapshot_on_mta(&s),
                None => MediaPlaybackSnapshot::default(),
            };
            if !inner.stopped.load(Ordering::Acquire) {
                (inner.emit)(snap);
            }
        });
    }

    fn teardown_on_mta(&self) {
        let (prev_session, manager, manager_token) = {
            let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
            (
                guard.current.take(),
                guard.manager.take(),
                guard.manager_token.take(),
            )
        };
        if let Some(prev) = prev_session {
            prev.unregister();
        }
        if let (Some(mgr), Some(tok)) = (manager, manager_token)
            && !is_process_shutting_down()
        {
            let _ = mgr.RemoveCurrentSessionChanged(tok);
        }
    }
}

fn execute_media_transport_on_session(
    session: &GlobalSystemMediaTransportControlsSession,
    action: MediaTransportAction,
) -> Result<bool, String> {
    let op = match action {
        MediaTransportAction::TogglePlayPause => session.TryTogglePlayPauseAsync(),
        MediaTransportAction::SkipNext => session.TrySkipNextAsync(),
        MediaTransportAction::SkipPrevious => session.TrySkipPreviousAsync(),
        MediaTransportAction::SeekPositionMs(position_ms) => {
            let ticks = (position_ms.min(i64::MAX as u64 / 10_000) as i64).saturating_mul(10_000);
            session.TryChangePlaybackPositionAsync(ticks)
        }
    }
    .map_err(|e| format!("GSMTC {action:?} failed: {e}"))?;
    op.join()
        .map_err(|e| format!("GSMTC {action:?} join failed: {e}"))
}

/// Event-driven WinRT GSMTC watcher + non-blocking playback transport controller.
pub struct MediaWatcher {
    inner: Arc<MediaWatcherInner>,
}

impl MediaWatcher {
    /// Called from the status MTA only while a timed lyric is available.
    pub(in crate::os_services) fn playback_millis(&self) -> Option<u64> {
        let session = {
            let state = self.inner.state.lock().ok()?;
            state.current.as_ref()?.session.clone()
        };
        let timeline = session.GetTimelineProperties().ok()?;
        let position = timeline.Position().ok()?.Duration.max(0) as u64 / 10_000;
        let updated = timeline.LastUpdatedTime().ok()?.UniversalTime;
        let info = session.GetPlaybackInfo().ok()?;
        if updated <= 0 || info.PlaybackStatus().ok()? != GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing {
            return Some(position);
        }
        let rate = info.PlaybackRate().ok().and_then(|rate| rate.Value().ok()).unwrap_or(1.0);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
        let elapsed = (now + 11_644_473_600_000).saturating_sub(updated as u64 / 10_000);
        Some(position.saturating_add((elapsed as f64 * rate) as u64))
    }

    /// Connects to `GlobalSystemMediaTransportControlsSessionManager` on the MTA pool, subscribes
    /// to `CurrentSessionChanged` / `PlaybackInfoChanged` / `MediaPropertiesChanged`, and emits
    /// the initial [`MediaPlaybackSnapshot`].
    pub fn start(emit: Arc<dyn Fn(MediaPlaybackSnapshot) + Send + Sync>) -> Self {
        let inner = Arc::new(MediaWatcherInner {
            stopped: Arc::new(AtomicBool::new(false)),
            rebind_gen: AtomicU64::new(0),
            emit,
            state: Mutex::new(MediaWatcherState::default()),
        });
        let init_inner = Arc::clone(&inner);
        submit_mta(move || {
            init_inner.init_on_mta();
        });
        Self { inner }
    }

    /// Asynchronously toggles play/pause on the active GSMTC session.
    pub fn toggle_play_pause(&self) {
        self.inner
            .dispatch_transport(MediaTransportAction::TogglePlayPause);
    }

    /// Asynchronously skips to the next track on the active GSMTC session.
    pub fn skip_next(&self) {
        self.inner.dispatch_transport(MediaTransportAction::SkipNext);
    }

    /// Asynchronously skips to the previous track on the active GSMTC session.
    pub fn skip_previous(&self) {
        self.inner
            .dispatch_transport(MediaTransportAction::SkipPrevious);
    }

    /// Asynchronously seeks the active GSMTC session to `position_ms` (in milliseconds).
    pub fn seek_position_ms(&self, position_ms: u64) {
        self.inner
            .dispatch_transport(MediaTransportAction::SeekPositionMs(position_ms));
    }
}

impl Drop for MediaWatcher {
    fn drop(&mut self) {
        self.inner.stopped.store(true, Ordering::Release);
        if is_process_shutting_down() {
            return;
        }
        let inner = Arc::clone(&self.inner);
        submit_mta(move || {
            inner.teardown_on_mta();
        });
    }
}

/// Standalone asynchronous helper toggling play/pause on the active GSMTC session.
pub fn toggle_play_pause() {
    dispatch_standalone_media_action(MediaTransportAction::TogglePlayPause);
}

/// Standalone asynchronous helper skipping to the next track on the active GSMTC session.
pub fn skip_next() {
    dispatch_standalone_media_action(MediaTransportAction::SkipNext);
}

/// Standalone asynchronous helper skipping to the previous track on the active GSMTC session.
pub fn skip_previous() {
    dispatch_standalone_media_action(MediaTransportAction::SkipPrevious);
}

/// Standalone asynchronous helper seeking the active GSMTC session to `position_ms`.
pub fn seek_position_ms(position_ms: u64) {
    dispatch_standalone_media_action(MediaTransportAction::SeekPositionMs(position_ms));
}

fn dispatch_standalone_media_action(action: MediaTransportAction) {
    submit_mta(move || {
        if let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            && let Ok(mgr) = op.join()
            && let Ok(session) = mgr.GetCurrentSession()
        {
            let _ = execute_media_transport_on_session(&session, action);
        }
    });
}
