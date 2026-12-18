//! Smart UI element & DWM window hierarchy snapping ported from RustPin (`rustpin-platform/src/window.rs`).
//!
//! Collects visible child UIA element bounding rectangles asynchronously on a background MTA
//! worker (capped at 550 ms / 8 top windows / 2,000 elements) so hover snapping detects buttons,
//! sidebars, and web cards, while wheel scrolling cycles parent/child hierarchy levels and `Tab`
//! toggles between smart UI element mode and top-level window mode.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTreeWalker,
};

use crate::model::SelectionRect;

const MAX_UIA_WINDOWS: usize = 8;
const MAX_ELEMENTS_PER_WINDOW: usize = 800;
const MAX_TOTAL_ELEMENTS: usize = 2_000;
const MAX_UIA_DEPTH: u8 = 16;
const MAX_UIA_BUDGET: Duration = Duration::from_millis(550);

/// Top-level visible window in Z-order together with asynchronously discovered UIA sub-elements.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapWindowEntry {
    pub hwnd: isize,
    pub title: String,
    pub bounds: SelectionRect,
    pub elements: Vec<SelectionRect>,
}

struct MtaComGuard(bool);

impl Drop for MtaComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// Asynchronously traverses visible child UI Automation elements inside up to 8 topmost windows.
///
/// Honors `cancel` immediately so ending a capture session aborts traversal cleanly.
pub fn collect_window_uia_elements(
    targets: &[(isize, SelectionRect)],
    cancel: &AtomicBool,
) -> Vec<Vec<SelectionRect>> {
    let mut results = vec![Vec::new(); targets.len()];
    if targets.is_empty() || cancel.load(Ordering::Relaxed) {
        return results;
    }

    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let _guard = MtaComGuard(com_ok);

    let Ok(automation): Result<IUIAutomation, _> =
        (unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) })
    else {
        return results;
    };
    let Ok(walker) = (unsafe { automation.ControlViewWalker() }) else {
        return results;
    };

    let deadline = Instant::now() + MAX_UIA_BUDGET;
    let mut total_collected = 0usize;

    for (idx, &(hwnd_raw, win_bounds)) in targets.iter().take(MAX_UIA_WINDOWS).enumerate() {
        if cancel.load(Ordering::Relaxed)
            || Instant::now() >= deadline
            || total_collected >= MAX_TOTAL_ELEMENTS
        {
            break;
        }
        let Ok(root) = (unsafe { automation.ElementFromHandle(HWND(hwnd_raw as *mut _)) }) else {
            continue;
        };
        let remaining = MAX_TOTAL_ELEMENTS - total_collected;
        let budget = remaining.min(MAX_ELEMENTS_PER_WINDOW);
        let rects = collect_bfs(&walker, root, win_bounds, budget, deadline, cancel);
        total_collected += rects.len();
        results[idx] = rects;
    }

    results
}

fn collect_bfs(
    walker: &IUIAutomationTreeWalker,
    root: IUIAutomationElement,
    win_bounds: SelectionRect,
    budget: usize,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Vec<SelectionRect> {
    let mut out = Vec::with_capacity(64);
    let mut queue: VecDeque<(IUIAutomationElement, SelectionRect, u8)> = VecDeque::with_capacity(64);
    queue.push_back((root, win_bounds, 0));

    while let Some((node, parent_rect, depth)) = queue.pop_front() {
        if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline || out.len() >= budget {
            break;
        }
        if depth >= MAX_UIA_DEPTH {
            continue;
        }

        let mut child_opt = unsafe { walker.GetFirstChildElement(&node) }.ok();
        while let Some(child) = child_opt {
            if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline || out.len() >= budget {
                break;
            }
            let next = unsafe { walker.GetNextSiblingElement(&child) }.ok();

            let offscreen = unsafe { child.CurrentIsOffscreen() }
                .map(|b| b.as_bool())
                .unwrap_or(false);
            if !offscreen {
                let mut child_rect = parent_rect;
                let mut should_descend = true;
                if let Ok(r) = unsafe { child.CurrentBoundingRectangle() } {
                    let left = r.left.max(win_bounds.left);
                    let top = r.top.max(win_bounds.top);
                    let right = r.right.min(win_bounds.right);
                    let bottom = r.bottom.min(win_bounds.bottom);
                    let w = right - left;
                    let h = bottom - top;

                    if w >= 12 && h >= 12 {
                        let rect = SelectionRect::new(left, top, right, bottom);
                        child_rect = rect;
                        if rect != win_bounds && rect != parent_rect {
                            out.push(rect);
                        }
                        should_descend = w >= 32 && h >= 32;
                    }
                }
                if should_descend {
                    queue.push_back((child, child_rect, depth + 1));
                }
            }
            child_opt = next;
        }
    }

    out
}

/// Computes the ordered hierarchy of snap rectangles under `(vx, vy)` from smallest (innermost UI
/// control) to largest (containing top-level window), deduplicated by rectangle.
///
/// When `element_mode` is `false`, returns only the topmost window bounding box.
#[must_use]
pub fn resolve_snap_hierarchy(
    windows: &[SnapWindowEntry],
    vx: i32,
    vy: i32,
    element_mode: bool,
) -> Option<(String, Vec<SelectionRect>)> {
    let win = windows
        .iter()
        .find(|w| !w.bounds.is_empty() && w.bounds.contains_point(vx, vy))?;

    if !element_mode {
        return Some((win.title.clone(), vec![win.bounds]));
    }

    let mut hits: Vec<SelectionRect> = win
        .elements
        .iter()
        .copied()
        .filter(|r| !r.is_empty() && r.contains_point(vx, vy))
        .collect();

    hits.sort_by_key(|r| u64::from(r.width()) * u64::from(r.height()));
    hits.dedup();
    if hits.last().copied() != Some(win.bounds) {
        hits.push(win.bounds);
    }
    Some((win.title.clone(), hits))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_hierarchy_orders_smallest_element_to_outer_window() {
        let win = SnapWindowEntry {
            hwnd: 1,
            title: "Browser".to_string(),
            bounds: SelectionRect::new(0, 0, 1000, 800),
            elements: vec![
                SelectionRect::new(10, 10, 400, 700),
                SelectionRect::new(20, 20, 120, 60),
                SelectionRect::new(20, 20, 120, 60),
            ],
        };
        let (title, levels) =
            resolve_snap_hierarchy(std::slice::from_ref(&win), 50, 40, true).expect("element hit");
        assert_eq!(title, "Browser");
        assert_eq!(levels.len(), 3);
        assert_eq!(levels[0], SelectionRect::new(20, 20, 120, 60));
        assert_eq!(levels[1], SelectionRect::new(10, 10, 400, 700));
        assert_eq!(levels[2], SelectionRect::new(0, 0, 1000, 800));

        let (_, win_only) =
            resolve_snap_hierarchy(&[win], 50, 40, false).expect("window only hit");
        assert_eq!(win_only, vec![SelectionRect::new(0, 0, 1000, 800)]);
    }
}
