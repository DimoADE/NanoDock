// Viewport-prioritized STA/MTA icon hydration for the Apps Launcher grid and recents strip.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use shell_ui::apps_launcher_classic::Tile;
use shell_ui::MipmapIconHandle;
use shell_win32::{AppsRecentRecord, ComGuard};

use crate::state::{ShellRuntime, resolve_uwp_aumid, should_load_uwp_logo_on_mta};

use super::catalog::{SessionIconHandles, session_icon_handle};

/// Viewport lookahead window (48 tiles: covers a full 7x5 or 8x6 fullscreen Launchpad page)
/// prioritized ahead of offscreen icons whenever the user opens, pages, or scrolls.
const APPS_LAUNCHER_VISIBLE_WINDOW_ITEMS: usize = 48;
/// Maximum number of decoded offscreen icons batched into a single UI state update.
const APPS_LAUNCHER_OFFSCREEN_FLUSH_BATCH: usize = 12;

/// Remaps each grid miss's `grid_idx` from catalog order to its actual visual tile slot in
/// `tiles` (assigning folder preview members their parent folder's slot index), so Page 1 icons
/// and Page 1 folder previews always hydrate first in fullscreen Launchpad.
pub(super) fn remap_misses_to_tile_order(misses: &mut [LauncherIconMiss], tiles: &[Tile]) {
    if tiles.is_empty() || misses.is_empty() {
        return;
    }
    let mut slot_by_id: HashMap<&str, usize> = HashMap::with_capacity(tiles.len() * 2);
    for (slot_idx, tile) in tiles.iter().enumerate() {
        match tile {
            Tile::App(id) => {
                slot_by_id.entry(id.as_str()).or_insert(slot_idx);
            }
            Tile::Folder { members, .. } => {
                for id in members {
                    slot_by_id.entry(id.as_str()).or_insert(slot_idx);
                }
            }
        }
    }
    let fallback_base = tiles.len();
    for miss in misses.iter_mut() {
        if let Some(orig) = miss.grid_idx {
            miss.grid_idx = Some(
                slot_by_id
                    .get(miss.app_id.as_str())
                    .copied()
                    .unwrap_or(fallback_base + orig),
            );
        }
    }
    misses.sort_by_key(|m| m.grid_idx);
}

/// Builds the display-priority list of app IDs (recents + visual tile order including folder
/// preview members) so the in-memory LRU protects Page 1 icons from ever evicting ahead of tail pages.
pub(super) fn ordered_priority_app_ids(tiles: &[Tile], recents: &[AppsRecentRecord]) -> Vec<String> {
    let mut out = Vec::with_capacity(recents.len() + tiles.len());
    for rec in recents {
        out.push(rec.id.clone());
    }
    for tile in tiles {
        match tile {
            Tile::App(id) => out.push(id.clone()),
            Tile::Folder { members, .. } => {
                for id in members.iter().take(9) {
                    out.push(id.clone());
                }
            }
        }
    }
    out
}

/// Pending Apps Launcher icon decode request carrying both `icon_path` and `launch_path` so
/// Explorer's shortcut fallback (`extract_icon_for_shortcut`) can resolve `.lnk` / `.url` / `.ico`.
#[derive(Debug, Clone)]
pub(super) struct LauncherIconMiss {
    /// `None` marks a tile in the top "Recently Launched" strip (highest priority); `Some(idx)` is
    /// the tile's 0-based index in the currently visible grid.
    pub(super) grid_idx: Option<usize>,
    pub(super) app_id: String,
    pub(super) icon_path: Option<PathBuf>,
    pub(super) launch_path: Option<PathBuf>,
    pub(super) aumid: Option<String>,
}

/// Picks the next icon to decode with strict viewport priority:
/// 1. Any pending tile in the top Recently Launched strip (`grid_idx.is_none()`),
/// 2. Any pending grid tile inside `[visible_start .. visible_start + 30]`,
/// 3. Otherwise the next remaining offscreen tile in catalog order.
///
/// Returns `(index_in_pending, is_priority_visible)`.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn pick_next_hydration_index(
    pending: &[LauncherIconMiss],
    visible_start: usize,
) -> Option<(usize, bool)> {
    if pending.is_empty() {
        return None;
    }
    if let Some(pos) = pending.iter().position(|m| m.grid_idx.is_none()) {
        return Some((pos, true));
    }
    let vis_end = visible_start.saturating_add(APPS_LAUNCHER_VISIBLE_WINDOW_ITEMS);
    if let Some(pos) = pending
        .iter()
        .position(|m| m.grid_idx.is_some_and(|idx| idx >= visible_start && idx < vis_end))
    {
        return Some((pos, true));
    }
    Some((0, false))
}

/// Amortized O(1) viewport-prioritized queue eliminating O(N^2) `Vec::remove` shifts while
/// preserving exact `pick_next_hydration_index` ordering (1. recents `grid_idx.is_none()`,
/// 2. visible window `[vis .. vis + 48)`, 3. remaining items in catalog order).
pub(super) struct HydrationQueue {
    recents: VecDeque<LauncherIconMiss>,
    grid: Vec<Option<LauncherIconMiss>>,
    head: usize,
    grid_remaining: usize,
    last_vis_start: Option<usize>,
    vis_cursor: usize,
}

impl HydrationQueue {
    pub(super) fn from_misses(misses: Vec<LauncherIconMiss>) -> Self {
        let mut recents = VecDeque::new();
        let mut grid = Vec::with_capacity(misses.len());
        for miss in misses {
            if miss.grid_idx.is_none() {
                recents.push_back(miss);
            } else {
                grid.push(Some(miss));
            }
        }
        let grid_remaining = grid.len();
        Self {
            recents,
            grid,
            head: 0,
            grid_remaining,
            last_vis_start: None,
            vis_cursor: 0,
        }
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.recents.is_empty() && self.grid_remaining == 0
    }

    #[inline]
    fn advance_head(&mut self) {
        while self.head < self.grid.len() && self.grid[self.head].is_none() {
            self.head += 1;
        }
    }

    pub(super) fn pop_next(&mut self, visible_start: usize) -> Option<(LauncherIconMiss, bool)> {
        if let Some(miss) = self.recents.pop_front() {
            return Some((miss, true));
        }
        if self.grid_remaining == 0 {
            return None;
        }
        self.advance_head();
        if self.head >= self.grid.len() {
            self.grid_remaining = 0;
            return None;
        }
        if self.last_vis_start != Some(visible_start) {
            self.last_vis_start = Some(visible_start);
            self.vis_cursor = self.head;
        } else if self.vis_cursor < self.head {
            self.vis_cursor = self.head;
        }
        let vis_end = visible_start.saturating_add(APPS_LAUNCHER_VISIBLE_WINDOW_ITEMS);
        while self.vis_cursor < self.grid.len() {
            let pos = self.vis_cursor;
            self.vis_cursor += 1;
            let in_window = self.grid[pos]
                .as_ref()
                .and_then(|m| m.grid_idx)
                .is_some_and(|idx| idx >= visible_start && idx < vis_end);
            if in_window && let Some(taken) = self.grid[pos].take() {
                self.grid_remaining -= 1;
                if pos == self.head {
                    self.advance_head();
                }
                return Some((taken, true));
            }
        }
        let taken = self.grid[self.head].take()?;
        self.grid_remaining -= 1;
        self.advance_head();
        Some((taken, false))
    }
}

/// Partitions icon misses into `(uwp_mta_misses, sta_shortcut_misses)` enforcing the strict
/// **MTA vs STA** COM apartment boundary: WinRT `GetLogo` runs ONLY on the MTA thread pool,
/// while `IShellItemImageFactory` / `.lnk` extraction runs ONLY on the dedicated STA thread.
pub(super) fn partition_launcher_misses(
    misses: Vec<LauncherIconMiss>,
) -> (Vec<LauncherIconMiss>, Vec<LauncherIconMiss>) {
    let mut uwp_mta = Vec::new();
    let mut sta_shortcut = Vec::new();
    for miss in misses {
        if should_load_uwp_logo_on_mta(
            miss.aumid.as_deref(),
            miss.icon_path.as_deref(),
            miss.launch_path.as_deref(),
        ) {
            uwp_mta.push(miss);
        } else {
            sta_shortcut.push(miss);
        }
    }
    (uwp_mta, sta_shortcut)
}

/// Fast zero-COM, zero-WinRT pass that loads every disk-cached (`RNICON01`) icon in `pending`
/// straight into `UiIconStore` and flushes them to the UI in batches (visible page first),
/// returning only the true cold misses that still require Shell/WinRT extraction.
fn warm_misses_from_disk_cache(
    pending: Vec<LauncherIconMiss>,
    expected_gen: u64,
    gen_ref: &AtomicU64,
    open_ref: &AtomicBool,
    vis_ref: &AtomicUsize,
    rt: &Arc<ShellRuntime>,
    session: &SessionIconHandles,
) -> Vec<LauncherIconMiss> {
    if pending.is_empty() {
        return pending;
    }
    let mut remaining = Vec::with_capacity(pending.len());
    let mut queue = HydrationQueue::from_misses(pending);
    let mut ready_batch: Vec<(String, MipmapIconHandle)> = Vec::new();
    let mut last_flush = Instant::now();

    let flush_batch = |batch: &mut Vec<(String, MipmapIconHandle)>, last: &mut Instant| {
        if batch.is_empty() {
            return;
        }
        let updates = std::mem::take(batch);
        rt.update_apps_launcher(move |state| {
            let _ = state.update_app_icon_handles_batch(updates);
        });
        *last = Instant::now();
    };

    while let Some((miss, is_priority)) = queue.pop_next(vis_ref.load(Ordering::Relaxed)) {
        if gen_ref.load(Ordering::Acquire) != expected_gen || !open_ref.load(Ordering::Acquire) {
            return Vec::new();
        }
        let resolved_aumid =
            resolve_uwp_aumid(miss.aumid.as_deref(), miss.launch_path.as_deref());
        if rt.icon_store.try_warm_launcher_icon_from_disk(
            &miss.app_id,
            miss.icon_path.as_deref(),
            miss.launch_path.as_deref(),
            resolved_aumid.as_deref(),
        ) {
            if let Some(handle) = session_icon_handle(session, rt, &miss.app_id) {
                ready_batch.push((miss.app_id, handle));
            }
            let should_flush = queue.is_empty()
                || (is_priority
                    && (ready_batch.len() >= 12
                        || last_flush.elapsed() >= Duration::from_millis(16)))
                || ready_batch.len() >= 24
                || last_flush.elapsed() >= Duration::from_millis(40);
            if should_flush {
                flush_batch(&mut ready_batch, &mut last_flush);
            }
        } else {
            remaining.push(miss);
        }
    }

    if gen_ref.load(Ordering::Acquire) == expected_gen && open_ref.load(Ordering::Acquire) {
        flush_batch(&mut ready_batch, &mut last_flush);
    }
    remaining
}

/// Hydrates packaged UWP/MSIX Apps Launcher tile icons strictly on the **MTA** thread pool via
/// WinRT `AppDisplayInfo::GetLogo(256)` + `normalize_icon_to_square` + `apply_squircle_tile`.
pub(super) fn hydrate_uwp_launcher_misses_on_mta(
    misses: Vec<LauncherIconMiss>,
    expected_gen: u64,
    gen_ref: &AtomicU64,
    open_ref: &AtomicBool,
    vis_ref: &AtomicUsize,
    rt: &Arc<ShellRuntime>,
    session: &SessionIconHandles,
) {
    if misses.is_empty() {
        return;
    }
    let pending =
        warm_misses_from_disk_cache(misses, expected_gen, gen_ref, open_ref, vis_ref, rt, session);
    if pending.is_empty() {
        return;
    }
    let mut queue = HydrationQueue::from_misses(pending);
    let mut ready_batch: Vec<(String, MipmapIconHandle)> = Vec::new();
    let mut last_flush = Instant::now();

    let flush_batch = |batch: &mut Vec<(String, MipmapIconHandle)>, last: &mut Instant| {
        if batch.is_empty() {
            return;
        }
        let updates = std::mem::take(batch);
        rt.update_apps_launcher(move |state| {
            let _ = state.update_app_icon_handles_batch(updates);
        });
        *last = Instant::now();
    };

    while let Some((miss, is_priority)) = queue.pop_next(vis_ref.load(Ordering::Relaxed)) {
        if gen_ref.load(Ordering::Acquire) != expected_gen || !open_ref.load(Ordering::Acquire) {
            break;
        }
        let Some(aumid) =
            resolve_uwp_aumid(miss.aumid.as_deref(), miss.launch_path.as_deref())
        else {
            continue;
        };
        if rt
            .icon_store
            .cache_launcher_uwp_logo_on_mta(&miss.app_id, &aumid)
            .is_some()
        {
            if gen_ref.load(Ordering::Acquire) != expected_gen || !open_ref.load(Ordering::Acquire)
            {
                break;
            }
            if let Some(handle) = session_icon_handle(session, rt, &miss.app_id) {
                ready_batch.push((miss.app_id, handle));
            }
            let should_flush = queue.is_empty()
                || (is_priority
                    && (ready_batch.len() >= 2
                        || last_flush.elapsed() >= Duration::from_millis(20)))
                || ready_batch.len() >= APPS_LAUNCHER_OFFSCREEN_FLUSH_BATCH
                || last_flush.elapsed() >= Duration::from_millis(50);
            if should_flush {
                flush_batch(&mut ready_batch, &mut last_flush);
            }
        }
    }

    if gen_ref.load(Ordering::Acquire) == expected_gen && open_ref.load(Ordering::Acquire) {
        flush_batch(&mut ready_batch, &mut last_flush);
    }
}

/// Hydrates pending Apps Launcher tile icons on a dedicated STA COM worker thread using the
/// 4-tier High-DPI icon pipeline (`extract_icon_for_shortcut` -> `normalize_icon_to_square` ->
/// `apply_squircle_tile`), prioritizing Recently Launched and currently visible viewport rows.
pub(super) fn hydrate_launcher_misses_on_sta(
    misses: Vec<LauncherIconMiss>,
    expected_gen: u64,
    gen_ref: &AtomicU64,
    open_ref: &AtomicBool,
    vis_ref: &AtomicUsize,
    rt: &Arc<ShellRuntime>,
    session: &SessionIconHandles,
) {
    if misses.is_empty() {
        return;
    }
    let pending =
        warm_misses_from_disk_cache(misses, expected_gen, gen_ref, open_ref, vis_ref, rt, session);
    if pending.is_empty() {
        return;
    }
    let mut queue = HydrationQueue::from_misses(pending);
    let _com = ComGuard::init_sta();
    let mut mta_fallbacks: Vec<LauncherIconMiss> = Vec::new();
    let mut ready_batch: Vec<(String, MipmapIconHandle)> = Vec::new();
    let mut last_flush = Instant::now();

    let flush_batch = |batch: &mut Vec<(String, MipmapIconHandle)>, last: &mut Instant| {
        if batch.is_empty() {
            return;
        }
        let updates = std::mem::take(batch);
        rt.update_apps_launcher(move |state| {
            let _ = state.update_app_icon_handles_batch(updates);
        });
        *last = Instant::now();
    };

    while let Some((miss, is_priority)) = queue.pop_next(vis_ref.load(Ordering::Relaxed)) {
        if gen_ref.load(Ordering::Acquire) != expected_gen || !open_ref.load(Ordering::Acquire) {
            break;
        }
        if rt
            .icon_store
            .extract_and_cache_launcher_icon_for_paths(
                &miss.app_id,
                miss.icon_path.as_deref(),
                miss.launch_path.as_deref(),
            )
            .is_some()
        {
            if gen_ref.load(Ordering::Acquire) != expected_gen || !open_ref.load(Ordering::Acquire)
            {
                break;
            }
            if let Some(handle) = session_icon_handle(session, rt, &miss.app_id) {
                ready_batch.push((miss.app_id, handle));
            }
            let should_flush = queue.is_empty()
                || (is_priority
                    && (ready_batch.len() >= 2
                        || last_flush.elapsed() >= Duration::from_millis(20)))
                || ready_batch.len() >= APPS_LAUNCHER_OFFSCREEN_FLUSH_BATCH
                || last_flush.elapsed() >= Duration::from_millis(50);
            if should_flush {
                flush_batch(&mut ready_batch, &mut last_flush);
            }
        } else if miss.aumid.is_some() {
            // Hybrid `.lnk` merged with a UWP AUMID whose shortcut icon failed: offload WinRT
            // `GetLogo` strictly to the MTA thread pool after STA loop finishes.
            mta_fallbacks.push(miss);
        } else {
            shell_win32::log_warn(format!(
                "apps launcher icon unresolved id='{}' icon={:?} launch={:?}",
                miss.app_id, miss.icon_path, miss.launch_path
            ));
        }
    }

    if gen_ref.load(Ordering::Acquire) == expected_gen && open_ref.load(Ordering::Acquire) {
        flush_batch(&mut ready_batch, &mut last_flush);
        if !mta_fallbacks.is_empty() {
            let rt_fb = Arc::clone(rt);
            let session_fb = Arc::clone(session);
            crate::os_services::thread_pool::submit_mta(move || {
                let mut updates = Vec::new();
                for miss in mta_fallbacks {
                    if let Some(aumid) =
                        resolve_uwp_aumid(miss.aumid.as_deref(), miss.launch_path.as_deref())
                        && rt_fb
                            .icon_store
                            .cache_launcher_uwp_logo_on_mta(&miss.app_id, &aumid)
                            .is_some()
                        && let Some(handle) = session_icon_handle(&session_fb, &rt_fb, &miss.app_id)
                    {
                        updates.push((miss.app_id, handle));
                    }
                }
                if !updates.is_empty() {
                    rt_fb.update_apps_launcher(move |state| {
                        let _ = state.update_app_icon_handles_batch(updates);
                    });
                }
            });
        }
    }
}
