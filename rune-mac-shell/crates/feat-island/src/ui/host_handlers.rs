//! Polymorphic Rune event-handler constructors for [`NanoIslandState`] chrome so the exact
//! same declarative [`super::nano_island_view`] tree works interactively inside both the live
//! desktop NanoIsland window (`NanoIslandState`) and the Widget Gallery live preview (`Gallery`).
#![forbid(unsafe_code)]

use rune::{
    BoolHandler, Drag, DragHandler, KeyEvent, KeyHandler, PointerEvent, PointerHandler,
    StateAccess, Tx, TxHandler, WheelEvent, WheelHandler,
};

use shell_ui::popover::gallery_window::Gallery;

use super::capsule::dispatch_main_island_drag;
use super::gallery::pane::with_gallery_live_preview_mut;
use super::gallery::preview::handle_preview_capsule_drag;
use super::state::NanoIslandState;

/// Resolves `&mut NanoIslandState` from either a standalone NanoIsland window or an embedded
/// Widget Gallery live preview stage.
#[inline]
pub(crate) fn with_island_mut<R>(
    mut sa: StateAccess<'_>,
    f: impl FnOnce(&mut NanoIslandState) -> R,
) -> Option<R> {
    if let Some(state) = sa.reborrow().cast::<NanoIslandState>() {
        return Some(f(state));
    }
    if let Some(gallery) = sa.cast::<Gallery>() {
        return Some(with_gallery_live_preview_mut(gallery, |live| {
            f(&mut live.live_island)
        }));
    }
    None
}

#[inline]
pub(crate) fn island_press(f: impl Fn(&mut NanoIslandState, &mut Tx) + 'static) -> TxHandler {
    TxHandler::from_erased(move |sa, tx: &mut Tx| {
        let _ = with_island_mut(sa, |state| f(state, tx));
    })
}

#[inline]
pub(crate) fn island_hover(
    f: impl Fn(&mut NanoIslandState, bool, &mut Tx) + 'static,
) -> BoolHandler {
    BoolHandler::from_erased(move |sa, inside: bool, tx: &mut Tx| {
        let _ = with_island_mut(sa, |state| f(state, inside, tx));
    })
}

#[inline]
pub(crate) fn island_pointer_move(
    f: impl Fn(&mut NanoIslandState, PointerEvent, &mut Tx) + 'static,
) -> PointerHandler {
    PointerHandler::from_erased(move |sa, ev: PointerEvent, tx: &mut Tx| {
        let _ = with_island_mut(sa, |state| f(state, ev, tx));
    })
}

#[inline]
pub(crate) fn island_drag(
    f: impl Fn(&mut NanoIslandState, &mut Drag, &mut Tx) + 'static,
) -> DragHandler {
    DragHandler::from_erased(move |sa, d: &mut Drag, tx: &mut Tx| {
        let _ = with_island_mut(sa, |state| f(state, d, tx));
    })
}

/// Main-capsule drag handler: forwards Win32 edge-snapping drags on standalone desktop NanoIsland,
/// and supports live pull-down liquid-bridge detachment inside the Widget Gallery preview stage.
#[inline]
pub(crate) fn island_main_drag() -> DragHandler {
    DragHandler::from_erased(|mut sa, d: &mut Drag, tx: &mut Tx| {
        if let Some(state) = sa.reborrow().cast::<NanoIslandState>() {
            dispatch_main_island_drag(state, d, tx);
        } else if let Some(gallery) = sa.cast::<Gallery>() {
            handle_preview_capsule_drag(gallery, d, tx);
        }
    })
}

#[inline]
pub(crate) fn island_wheel(
    f: impl Fn(&mut NanoIslandState, WheelEvent, &mut Tx) -> bool + 'static,
) -> WheelHandler {
    WheelHandler::from_erased(move |sa, ev: WheelEvent, tx: &mut Tx| {
        with_island_mut(sa, |state| f(state, ev, tx)).unwrap_or(false)
    })
}

#[inline]
pub(crate) fn island_key(
    f: impl Fn(&mut NanoIslandState, &KeyEvent, &mut Tx) -> bool + 'static,
) -> KeyHandler {
    KeyHandler::from_erased(move |sa, ev: &KeyEvent, tx: &mut Tx| {
        with_island_mut(sa, |state| f(state, ev, tx)).unwrap_or(false)
    })
}
