//! Polymorphic Rune handlers shared by all 14 NanoIsland v3 pages so the exact same page
//! renderers work interactively inside the main island ([`NanoIslandState`]), standalone
//! detached full cards ([`DetachedIslandState`]), and Widget Library previews.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use macos_kit::icons::MacIcon;
use rune::{
    Color, Drag, DragHandler, EditLens, El, Phase, TextEdit, TextStyle, Tx, TxHandler, WheelEvent,
    WheelHandler, icon, row, text,
};
use shell_island_core::{DailyAction, IslandAction, TodoRepeatRule};
use shell_ui::colors::IslandPalette;

use crate::ui::detached::DetachedIslandState;
use crate::ui::gallery::pane::gallery_live_island_mut;
use crate::ui::host_handlers::with_island_mut;
use crate::ui::state::NanoIslandState;
use shell_ui::popover::gallery_window::Gallery;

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
                .map(|g| &mut gallery_live_island_mut(g).todo_draft);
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
                .map(|g| &mut gallery_live_island_mut(g).calendar_draft);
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

/// Opens the Component Library directly on the NanoIsland configuration tab for `page_id`
/// (falling back to general NanoIsland settings when the workshop callback is unavailable).
pub(crate) fn press_open_module_config(page_id: &'static str) -> TxHandler {
    TxHandler::from_erased(move |sa, tx: &mut Tx| {
        let _ = with_island_mut(sa, |state| {
            if let Some(cb) = &state.callbacks.on_open_module_config {
                cb(page_id.to_owned());
            } else if let Some(cb) = &state.callbacks.on_open_settings {
                cb();
            }
            tx.wake_after(Duration::ZERO);
        });
    })
}

/// Renders a crisp Daozai-aligned quick-configuration capsule CTA button inside unconfigured
/// island empty states so users can jump straight to account / source setup in one click.
pub(crate) fn render_quick_config_cta(
    key: &'static str,
    label: &'static str,
    page_id: &'static str,
    accent: Color,
    palette: &IslandPalette,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .h(26.0)
        .px(11.0)
        .gap(5.0)
        .radius(13.0)
        .fill(accent.alpha(0.18))
        .hover(accent.alpha(0.28))
        .border(0.75, accent.alpha(0.36))
        .center_y()
        .hit()
        .on_press(press_open_module_config(page_id))
        .child(icon(&MacIcon::GEAR, 11.0).color(accent))
        .child(
            text(label)
                .font(TextStyle::new(11.0, 620.0))
                .color(palette.text_primary),
        )
        .child(icon(&MacIcon::CHEVRON_RIGHT, 9.5).color(accent.alpha(0.9)))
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
