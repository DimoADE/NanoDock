//! Polymorphic Rune [`TxHandler`] dispatchers shared by NanoIsland v2 pages so the exact same
//! page renderers work interactively inside the main island ([`NanoIslandState`]), standalone
//! detached full cards ([`DetachedIslandState`]), and Widget Library previews.

use std::time::Duration;

use rune::{Tx, TxHandler};
use shell_island_core::IslandAction;

use crate::island::detached::DetachedIslandState;
use crate::island::state::NanoIslandState;

/// Dispatches an [`IslandAction`] on whichever island state owns the active window
/// ([`NanoIslandState`] in the main island, [`DetachedIslandState`] in detached floating cards,
/// or a safe no-op inside Widget Library gallery previews).
pub(crate) fn press_hub_action(action: IslandAction) -> TxHandler {
    TxHandler::from_erased(move |mut sa, tx: &mut Tx| {
        if let Some(state) = sa.reborrow().cast::<NanoIslandState>() {
            state.dispatch_hub_action(action.clone());
            tx.wake_after(Duration::ZERO);
        } else if let Some(det) = sa.reborrow().cast::<DetachedIslandState>() {
            det.dispatch_hub_action(action.clone());
            tx.wake_after(Duration::ZERO);
        }
    })
}

/// Dynamic variant of [`press_hub_action`] for actions computed lazily at click time.
pub(crate) fn press_hub_action_with<F>(make: F) -> TxHandler
where
    F: Fn() -> IslandAction + 'static,
{
    TxHandler::from_erased(move |mut sa, tx: &mut Tx| {
        let action = make();
        if let Some(state) = sa.reborrow().cast::<NanoIslandState>() {
            state.dispatch_hub_action(action);
            tx.wake_after(Duration::ZERO);
        } else if let Some(det) = sa.reborrow().cast::<DetachedIslandState>() {
            det.dispatch_hub_action(action);
            tx.wake_after(Duration::ZERO);
        }
    })
}

pub(crate) fn press_media_prev() -> TxHandler {
    TxHandler::from_erased(|mut sa, tx: &mut Tx| {
        if let Some(state) = sa.reborrow().cast::<NanoIslandState>() {
            if let Some(cb) = &state.callbacks.on_media_prev {
                cb();
            }
            tx.wake_after(Duration::ZERO);
        } else if let Some(det) = sa.reborrow().cast::<DetachedIslandState>() {
            if let Some(cb) = &det.callbacks.on_media_prev {
                cb();
            }
            tx.wake_after(Duration::ZERO);
        }
    })
}

pub(crate) fn press_media_play_pause() -> TxHandler {
    TxHandler::from_erased(|mut sa, tx: &mut Tx| {
        if let Some(state) = sa.reborrow().cast::<NanoIslandState>() {
            if let Some(m) = &mut state.media {
                m.playing = !m.playing;
            }
            if let Some(cb) = &state.callbacks.on_media_play_pause {
                cb();
            }
            tx.wake_after(Duration::ZERO);
        } else if let Some(det) = sa.reborrow().cast::<DetachedIslandState>() {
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
        if let Some(state) = sa.reborrow().cast::<NanoIslandState>() {
            if let Some(cb) = &state.callbacks.on_media_next {
                cb();
            }
            tx.wake_after(Duration::ZERO);
        } else if let Some(det) = sa.reborrow().cast::<DetachedIslandState>() {
            if let Some(cb) = &det.callbacks.on_media_next {
                cb();
            }
            tx.wake_after(Duration::ZERO);
        }
    })
}

pub(crate) fn press_toggle_lyrics() -> TxHandler {
    TxHandler::from_erased(|mut sa, tx: &mut Tx| {
        if let Some(state) = sa.reborrow().cast::<NanoIslandState>() {
            state.show_lyrics_panel = !state.show_lyrics_panel;
            tx.wake_after(Duration::ZERO);
        } else if let Some(det) = sa.reborrow().cast::<DetachedIslandState>() {
            det.show_lyrics_panel = !det.show_lyrics_panel;
            tx.wake_after(Duration::ZERO);
        }
    })
}
