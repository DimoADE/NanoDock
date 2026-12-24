//! Polymorphic Rune handlers shared by all 14 NanoIsland v3 pages so the exact same page
//! renderers work interactively inside the main island ([`NanoIslandState`]), standalone
//! detached full cards ([`DetachedIslandState`]), and Widget Library previews.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rune::{Drag, DragHandler, EditLens, Phase, TextEdit, Tx, TxHandler, WheelEvent, WheelHandler};
use shell_island_core::{DailyAction, IslandAction, TodoRepeatRule};

use crate::island::detached::DetachedIslandState;
use crate::island::host_handlers::with_island_mut;
use crate::island::state::NanoIslandState;
use crate::popover::gallery_window::Gallery;

/// Dispatches an [`IslandAction`] on whichever island state owns the active window.
pub(crate) fn press_hub_action(action: IslandAction) -> TxHandler {
    TxHandler::from_erased(move |mut sa, tx: &mut Tx| {
        if with_island_mut(sa.reborrow(), |state| {
            state.dispatch_hub_action(action.clone());
            tx.wake_after(Duration::ZERO);
        })
        .is_some()
        {
            return;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            det.dispatch_hub_action(action.clone());
            tx.wake_after(Duration::ZERO);
        }
    })
}

/// Dynamic variant of [`press_hub_action`] for actions computed lazily at click time.
#[allow(dead_code)]
pub(crate) fn press_hub_action_with<F>(make: F) -> TxHandler
where
    F: Fn() -> IslandAction + 'static,
{
    TxHandler::from_erased(move |mut sa, tx: &mut Tx| {
        let action = make();
        if with_island_mut(sa.reborrow(), |state| {
            state.dispatch_hub_action(action.clone());
            tx.wake_after(Duration::ZERO);
        })
        .is_some()
        {
            return;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            det.dispatch_hub_action(action);
            tx.wake_after(Duration::ZERO);
        }
    })
}

pub(crate) fn press_media_prev() -> TxHandler {
    TxHandler::from_erased(|mut sa, tx: &mut Tx| {
        if with_island_mut(sa.reborrow(), |state| {
            if let Some(cb) = &state.callbacks.on_media_prev {
                cb();
            } else if let Some(m) = &mut state.media {
                m.progress_01 = 0.0;
                m.elapsed_secs = 0;
            }
            tx.wake_after(Duration::ZERO);
        })
        .is_some()
        {
            return;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            if let Some(cb) = &det.callbacks.on_media_prev {
                cb();
            }
            tx.wake_after(Duration::ZERO);
        }
    })
}

pub(crate) fn press_media_play_pause() -> TxHandler {
    TxHandler::from_erased(|mut sa, tx: &mut Tx| {
        if with_island_mut(sa.reborrow(), |state| {
            if let Some(m) = &mut state.media {
                m.playing = !m.playing;
            }
            if let Some(cb) = &state.callbacks.on_media_play_pause {
                cb();
            }
            tx.wake_after(Duration::ZERO);
        })
        .is_some()
        {
            return;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            if let Some(m) = &mut det.media_fallback {
                m.playing = !m.playing;
            }
            if let Some(cb) = &det.callbacks.on_media_play_pause {
                cb();
            }
            tx.wake_after(Duration::ZERO);
        }
    })
}

pub(crate) fn press_media_next() -> TxHandler {
    TxHandler::from_erased(|mut sa, tx: &mut Tx| {
        if with_island_mut(sa.reborrow(), |state| {
            if let Some(cb) = &state.callbacks.on_media_next {
                cb();
            } else if let Some(m) = &mut state.media {
                m.progress_01 = 0.0;
                m.elapsed_secs = 0;
            }
            tx.wake_after(Duration::ZERO);
        })
        .is_some()
        {
            return;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            if let Some(cb) = &det.callbacks.on_media_next {
                cb();
            }
            tx.wake_after(Duration::ZERO);
        }
    })
}

pub(crate) fn press_toggle_lyrics() -> TxHandler {
    press_hub_action(IslandAction::MediaToggleLyricsPanel)
}

pub(crate) fn press_toggle_media_volume() -> TxHandler {
    TxHandler::from_erased(|mut sa, tx: &mut Tx| {
        if with_island_mut(sa.reborrow(), |state| {
            state.media_volume_open = !state.media_volume_open;
            tx.wake_after(Duration::ZERO);
        })
        .is_some()
        {
            return;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            det.media_volume_open = !det.media_volume_open;
            tx.wake_after(Duration::ZERO);
        }
    })
}

/// Clickable / draggable seek handler computing normalized basis points (`0..=10000`).
pub(crate) fn drag_media_seek() -> DragHandler {
    DragHandler::from_erased(|mut sa, d: &mut Drag, tx: &mut Tx| {
        if d.phase == Phase::Up && d.cancelled() {
            return;
        }
        let w = d.w.max(1.0);
        let frac = (d.x / w).clamp(0.0, 1.0);
        let bps = (frac * 10_000.0).round().clamp(0.0, 10_000.0) as u16;
        if with_island_mut(sa.reborrow(), |state| {
            if let Some(m) = &mut state.media {
                m.progress_01 = frac;
                if m.duration_secs > 0 {
                    m.elapsed_secs = (m.duration_secs as f32 * frac).round() as u32;
                }
            }
            if matches!(d.phase, Phase::Down | Phase::Up) {
                state.dispatch_hub_action(IslandAction::MediaSeekBps(bps));
            }
            tx.wake_after(Duration::ZERO);
        })
        .is_some()
        {
            return;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            if let Some(m) = &mut det.media_fallback {
                m.progress_01 = frac;
                if m.duration_secs > 0 {
                    m.elapsed_secs = (m.duration_secs as f32 * frac).round() as u32;
                }
            }
            if matches!(d.phase, Phase::Down | Phase::Up) {
                det.dispatch_hub_action(IslandAction::MediaSeekBps(bps));
            }
            tx.wake_after(Duration::ZERO);
        }
    })
}

/// Clickable / draggable volume slider handler emitting `MediaSetVolumePercent(0..=100)`.
pub(crate) fn drag_media_volume() -> DragHandler {
    DragHandler::from_erased(|mut sa, d: &mut Drag, tx: &mut Tx| {
        if d.phase == Phase::Up && d.cancelled() {
            return;
        }
        let frac = (d.x / d.w.max(1.0)).clamp(0.0, 1.0);
        let pct = (frac * 100.0).round().clamp(0.0, 100.0) as u8;
        if with_island_mut(sa.reborrow(), |state| {
            state.dispatch_hub_action(IslandAction::MediaSetVolumePercent(pct));
            tx.wake_after(Duration::ZERO);
        })
        .is_some()
        {
            return;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            det.dispatch_hub_action(IslandAction::MediaSetVolumePercent(pct));
            tx.wake_after(Duration::ZERO);
        }
    })
}

/// Mouse-wheel volume stepper (`±5%`) attached to the volume button / inline strip.
pub(crate) fn wheel_media_volume() -> WheelHandler {
    WheelHandler::from_erased(|mut sa, ev: WheelEvent, tx: &mut Tx| {
        if !ev.dy.is_finite() || ev.dy.abs() < 0.05 {
            return false;
        }
        let delta: i16 = if ev.dy > 0.0 { 5 } else { -5 };
        if with_island_mut(sa.reborrow(), |state| {
            let cur = state.media.as_ref().map_or(70.0, |m| m.volume_01 * 100.0).round() as i16;
            let next = (cur + delta).clamp(0, 100) as u8;
            state.dispatch_hub_action(IslandAction::MediaSetVolumePercent(next));
            tx.wake_after(Duration::ZERO);
        })
        .is_some()
        {
            return true;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            let cur = det.media_fallback.as_ref().map_or(70.0, |m| m.volume_01 * 100.0).round() as i16;
            let next = (cur + delta).clamp(0, 100) as u8;
            det.dispatch_hub_action(IslandAction::MediaSetVolumePercent(next));
            tx.wake_after(Duration::ZERO);
            return true;
        }
        false
    })
}

/// Draggable per-app volume slider emitting `MediaSetAppVolume { group_id, percent }`.
pub(crate) fn drag_app_volume(group_id: u64) -> DragHandler {
    DragHandler::from_erased(move |mut sa, d: &mut Drag, tx: &mut Tx| {
        if d.phase == Phase::Up && d.cancelled() {
            return;
        }
        let frac = (d.x / d.w.max(1.0)).clamp(0.0, 1.0);
        let pct = (frac * 100.0).round().clamp(0.0, 100.0) as u8;
        if with_island_mut(sa.reborrow(), |state| {
            state.dispatch_hub_action(IslandAction::MediaSetAppVolume {
                group_id,
                percent: pct,
            });
            tx.wake_after(Duration::ZERO);
        })
        .is_some()
        {
            return;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            det.dispatch_hub_action(IslandAction::MediaSetAppVolume {
                group_id,
                percent: pct,
            });
            tx.wake_after(Duration::ZERO);
        }
    })
}

/// Mouse-wheel per-app volume stepper (`±5%`) emitting `MediaSetAppVolume`.
pub(crate) fn wheel_app_volume(group_id: u64, current_vol_01: f32) -> WheelHandler {
    WheelHandler::from_erased(move |mut sa, ev: WheelEvent, tx: &mut Tx| {
        if !ev.dy.is_finite() || ev.dy.abs() < 0.05 {
            return false;
        }
        let delta: i16 = if ev.dy > 0.0 { 5 } else { -5 };
        let cur = (current_vol_01.clamp(0.0, 1.0) * 100.0).round() as i16;
        let next = (cur + delta).clamp(0, 100) as u8;
        let action = IslandAction::MediaSetAppVolume {
            group_id,
            percent: next,
        };
        if with_island_mut(sa.reborrow(), |state| {
            state.dispatch_hub_action(action.clone());
            tx.wake_after(Duration::ZERO);
        })
        .is_some()
        {
            return true;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            det.dispatch_hub_action(action);
            tx.wake_after(Duration::ZERO);
            return true;
        }
        false
    })
}

pub(crate) fn edit_todo_draft() -> EditLens {
    EditLens::from_erased_opt(|mut sa| {
        if sa.reborrow().cast::<NanoIslandState>().is_some() {
            return sa.cast::<NanoIslandState>().map(|s| &mut s.todo_draft);
        }
        if sa.reborrow().cast::<Gallery>().is_some() {
            return sa
                .cast::<Gallery>()
                .map(|g| &mut g.island_studio.live_island.todo_draft);
        }
        sa.cast::<DetachedIslandState>().map(|d| &mut d.todo_draft)
    })
}

pub(crate) fn submit_todo_draft() -> TxHandler {
    TxHandler::from_erased(|mut sa, tx: &mut Tx| {
        if with_island_mut(sa.reborrow(), |state| {
            let title = state.todo_draft.text.trim().to_owned();
            if !title.is_empty() {
                state.todo_draft = TextEdit::default();
                state.dispatch_hub_action(IslandAction::Daily(DailyAction::AddTodo {
                    title,
                    repeat: TodoRepeatRule::Once,
                    remind_at_unix_secs: None,
                }));
                tx.wake_after(Duration::ZERO);
            }
        })
        .is_some()
        {
            return;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            let title = det.todo_draft.text.trim().to_owned();
            if !title.is_empty() {
                det.todo_draft = TextEdit::default();
                det.dispatch_hub_action(IslandAction::Daily(DailyAction::AddTodo {
                    title,
                    repeat: TodoRepeatRule::Once,
                    remind_at_unix_secs: None,
                }));
                tx.wake_after(Duration::ZERO);
            }
        }
    })
}

pub(crate) fn edit_calendar_draft() -> EditLens {
    EditLens::from_erased_opt(|mut sa| {
        if sa.reborrow().cast::<NanoIslandState>().is_some() {
            return sa.cast::<NanoIslandState>().map(|s| &mut s.calendar_draft);
        }
        if sa.reborrow().cast::<Gallery>().is_some() {
            return sa
                .cast::<Gallery>()
                .map(|g| &mut g.island_studio.live_island.calendar_draft);
        }
        sa.cast::<DetachedIslandState>()
            .map(|d| &mut d.calendar_draft)
    })
}

fn next_hour_unix_range() -> (i64, i64) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(1_766_383_200, |d| d.as_secs() as i64);
    let start = ((now / 3600) + 1) * 3600;
    (start, start + 3600)
}

pub(crate) fn submit_calendar_draft() -> TxHandler {
    TxHandler::from_erased(|mut sa, tx: &mut Tx| {
        let (start_unix_secs, end_unix_secs) = next_hour_unix_range();
        if with_island_mut(sa.reborrow(), |state| {
            let title = state.calendar_draft.text.trim().to_owned();
            if !title.is_empty() {
                state.calendar_draft = TextEdit::default();
                state.dispatch_hub_action(IslandAction::Daily(DailyAction::AddLocalEvent {
                    title,
                    start_unix_secs,
                    end_unix_secs,
                    all_day: false,
                }));
                tx.wake_after(Duration::ZERO);
            }
        })
        .is_some()
        {
            return;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            let title = det.calendar_draft.text.trim().to_owned();
            if !title.is_empty() {
                det.calendar_draft = TextEdit::default();
                det.dispatch_hub_action(IslandAction::Daily(DailyAction::AddLocalEvent {
                    title,
                    start_unix_secs,
                    end_unix_secs,
                    all_day: false,
                }));
                tx.wake_after(Duration::ZERO);
            }
        }
    })
}

#[allow(dead_code)]
pub(crate) fn press_select_ai_account(account_id: String) -> TxHandler {
    TxHandler::from_erased(move |mut sa, tx: &mut Tx| {
        if with_island_mut(sa.reborrow(), |state| {
            state.selected_ai_account_id = Some(account_id.clone());
            tx.wake_after(Duration::ZERO);
        })
        .is_some()
        {
            return;
        }
        if let Some(det) = sa.cast::<DetachedIslandState>() {
            det.selected_ai_account_id = Some(account_id.clone());
            tx.wake_after(Duration::ZERO);
        }
    })
}

/// Routes wheel gestures landing inside a scrollable island list directly to that list's
/// `ScrollSpec` viewport (preventing propagation to the outer island page-flip handler), unless
/// wheel page-switching is enabled and the user explicitly uses horizontal wheel or `Shift+Wheel`.
pub(crate) fn wheel_scroll_list(list_key: &'static str) -> WheelHandler {
    WheelHandler::from_erased(move |sa, ev: WheelEvent, tx: &mut Tx| {
        if with_island_mut(sa, |state| {
            state.config.wheel_switch_enabled && (ev.mods.shift || ev.dx.abs() > ev.dy.abs())
        })
        .unwrap_or(false)
        {
            return false;
        }
        tx.forward_wheel_to(list_key);
        false
    })
}
