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
/// Adjacent next-page lookahead window (48 tiles immediately after the visible page) decoded right
/// after the visible page so flipping to the next page hits already-hydrated icons.
const APPS_LAUNCHER_NEXT_PAGE_LOOKAHEAD_ITEMS: usize = 48;
/// Enter animation protection window (~160ms Launchpad enter spring + 20ms buffer): offscreen
/// hydration flushes defer past this window and visible flushes coalesce so enter frames stay smooth.
pub(super) const APPS_LAUNCHER_ENTER_ANIM_WINDOW: Duration = Duration::from_millis(180);
/// Visible-page flush batch / interval during the enter animation window.
const APPS_LAUNCHER_ANIM_VISIBLE_FLUSH_BATCH: usize = 16;
const APPS_LAUNCHER_ANIM_VISIBLE_FLUSH_INTERVAL: Duration = Duration::from_millis(80);
/// Disk-cache fast pass priority flush batch / interval during the enter animation window.
const APPS_LAUNCHER_ANIM_DISK_FLUSH_BATCH: usize = 24;
const APPS_LAUNCHER_ANIM_DISK_FLUSH_INTERVAL: Duration = Duration::from_millis(60);
/// Post-animation steady-state priority flush batch / interval.
const APPS_LAUNCHER_STEADY_VISIBLE_FLUSH_BATCH: usize = 8;
const APPS_LAUNCHER_STEADY_VISIBLE_FLUSH_INTERVAL: Duration = Duration::from_millis(45);
/// Maximum number of decoded offscreen icons batched into a single UI state update.
const APPS_LAUNCHER_OFFSCREEN_FLUSH_BATCH: usize = 24;
const APPS_LAUNCHER_OFFSCREEN_FLUSH_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FlushDecision {
    Hold,
    FlushNow,
}

/// Decides whether accumulated decoded icons should flush to the UI thread now or keep coalescing.
/// During the ~180ms enter animation window, offscreen / next-page batches strictly hold so they
/// never trigger mid-animation tree rebuilds, while visible-page batches coalesce into larger bursts.
pub(super) fn decide_hydration_flush(
    queue_empty: bool,
    batch_len: usize,
    batch_has_priority: bool,
    since_open: Duration,
    since_last_flush: Duration,
    is_disk_pass: bool,
) -> FlushDecision {
    if batch_len == 0 {
        return FlushDecision::Hold;
    }
    if since_open < APPS_LAUNCHER_ENTER_ANIM_WINDOW {
        if !batch_has_priority {
            return FlushDecision::Hold;
        }
        let (max_batch, max_interval) = if is_disk_pass {
            (
                APPS_LAUNCHER_ANIM_DISK_FLUSH_BATCH,
                APPS_LAUNCHER_ANIM_DISK_FLUSH_INTERVAL,
            )
        } else {
            (
                APPS_LAUNCHER_ANIM_VISIBLE_FLUSH_BATCH,
                APPS_LAUNCHER_ANIM_VISIBLE_FLUSH_INTERVAL,
            )
        };
        if queue_empty || batch_len >= max_batch || since_last_flush >= max_interval {
            FlushDecision::FlushNow
        } else {
            FlushDecision::Hold
        }
    } else if queue_empty {
        FlushDecision::FlushNow
    } else if batch_has_priority {
        let max_batch = if is_disk_pass {
            APPS_LAUNCHER_ANIM_DISK_FLUSH_BATCH
        } else {
            APPS_LAUNCHER_STEADY_VISIBLE_FLUSH_BATCH
        };
        if batch_len >= max_batch || since_last_flush >= APPS_LAUNCHER_STEADY_VISIBLE_FLUSH_INTERVAL
        {
            FlushDecision::FlushNow
        } else {
            FlushDecision::Hold
        }
    } else if batch_len >= APPS_LAUNCHER_OFFSCREEN_FLUSH_BATCH
        || since_last_flush >= APPS_LAUNCHER_OFFSCREEN_FLUSH_INTERVAL
    {
        FlushDecision::FlushNow
    } else {
        FlushDecision::Hold
    }
}

fn wait_for_enter_anim_window(
    open_started: Instant,
    expected_gen: u64,
    gen_ref: &AtomicU64,
    open_ref: &AtomicBool,
) -> bool {
    loop {
        if gen_ref.load(Ordering::Acquire) != expected_gen || !open_ref.load(Ordering::Acquire) {
            return false;
        }
        let elapsed = open_started.elapsed();
        if elapsed >= APPS_LAUNCHER_ENTER_ANIM_WINDOW {
            return true;
        }
        let rem = APPS_LAUNCHER_ENTER_ANIM_WINDOW.saturating_sub(elapsed);
        std::thread::sleep(rem.min(Duration::from_millis(20)));
    }
}

struct HydrationBatch {
    ready: Vec<(String, MipmapIconHandle)>,
    has_priority: bool,
    last_flush: Instant,
    open_started: Instant,
}

impl HydrationBatch {
    fn new(open_started: Instant) -> Self {
        Self {
            ready: Vec::new(),
            has_priority: false,
            last_flush: Instant::now(),
            open_started,
        }
    }

    fn flush_now(&mut self, rt: &Arc<ShellRuntime>) {
        if self.ready.is_empty() {
            return;
        }
        let updates = std::mem::take(&mut self.ready);
        self.has_priority = false;
        rt.update_apps_launcher(move |state| {
            let _ = state.update_app_icon_handles_batch(updates);
        });
        self.last_flush = Instant::now();
    }

    fn push_and_maybe_flush(
        &mut self,
        app_id: String,
        handle: MipmapIconHandle,
        is_priority: bool,
        queue_empty: bool,
        is_disk_pass: bool,
        rt: &Arc<ShellRuntime>,
    ) {
        self.ready.push((app_id, handle));
        self.has_priority |= is_priority;
        if decide_hydration_flush(
            queue_empty,
            self.ready.len(),
            self.has_priority,
            self.open_started.elapsed(),
            self.last_flush.elapsed(),
            is_disk_pass,
        ) == FlushDecision::FlushNow
        {
            self.flush_now(rt);
        }
    }

    fn flush_end(
        &mut self,
        expected_gen: u64,
        gen_ref: &AtomicU64,
        open_ref: &AtomicBool,
        rt: &Arc<ShellRuntime>,
    ) {
        if self.ready.is_empty() {
            return;
        }
        if !self.has_priority
            && !wait_for_enter_anim_window(self.open_started, expected_gen, gen_ref, open_ref)
        {
            self.ready.clear();
            return;
        }
        if gen_ref.load(Ordering::Acquire) == expected_gen && open_ref.load(Ordering::Acquire) {
            self.flush_now(rt);
        } else {
            self.ready.clear();
        }
    }
}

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

/// Picks the next icon to decode with strict viewport + next-page priority:
/// 1. Any pending tile in the top Recently Launched strip (`grid_idx.is_none()`),
/// 2. Any pending grid tile inside `[visible_start .. visible_start + 48)` (current visible page),
/// 3. Any pending grid tile inside `[visible_start + 48 .. visible_start + 96)` (adjacent next page),
/// 4. Otherwise the next remaining offscreen tile in visual tile order.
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
    let next_end = vis_end.saturating_add(APPS_LAUNCHER_NEXT_PAGE_LOOKAHEAD_ITEMS);
    if let Some(pos) = pending
        .iter()
        .position(|m| m.grid_idx.is_some_and(|idx| idx >= vis_end && idx < next_end))
    {
        return Some((pos, false));
    }
    Some((0, false))
}

/// Amortized O(1) viewport-prioritized queue eliminating O(N^2) `Vec::remove` shifts while
/// preserving exact `pick_next_hydration_index` ordering (1. recents `grid_idx.is_none()`,
/// 2. visible window `[vis .. vis + 48)`, 3. adjacent next page `[vis + 48 .. vis + 96)`,
/// 4. remaining items in visual tile order).
pub(super) struct HydrationQueue {
    recents: VecDeque<LauncherIconMiss>,
    grid: Vec<Option<LauncherIconMiss>>,
    head: usize,
    grid_remaining: usize,
    last_vis_start: Option<usize>,
    vis_cursor: usize,
    next_page_cursor: usize,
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
            next_page_cursor: 0,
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
            self.next_page_cursor = self.head;
        } else {
            if self.vis_cursor < self.head {
                self.vis_cursor = self.head;
            }
            if self.next_page_cursor < self.head {
                self.next_page_cursor = self.head;
            }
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
        let next_end = vis_end.saturating_add(APPS_LAUNCHER_NEXT_PAGE_LOOKAHEAD_ITEMS);
        while self.next_page_cursor < self.grid.len() {
            let pos = self.next_page_cursor;
            self.next_page_cursor += 1;
            let in_next_page = self.grid[pos]
                .as_ref()
                .and_then(|m| m.grid_idx)
                .is_some_and(|idx| idx >= vis_end && idx < next_end);
            if in_next_page && let Some(taken) = self.grid[pos].take() {
                self.grid_remaining -= 1;
                if pos == self.head {
                    self.advance_head();
                }
                return Some((taken, false));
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
/// straight into `UiIconStore` and flushes them to the UI in animation-aware batches (visible
/// page first), returning only the true cold misses that still require Shell/WinRT extraction.
fn warm_misses_from_disk_cache(
    pending: Vec<LauncherIconMiss>,
    ctx: &HydrationContext,
    batch: &mut HydrationBatch,
) -> Vec<LauncherIconMiss> {
    if pending.is_empty() {
        return pending;
    }
    let mut remaining = Vec::with_capacity(pending.len());
    let mut queue = HydrationQueue::from_misses(pending);

    while let Some((miss, is_priority)) = queue.pop_next(ctx.vis_ref.load(Ordering::Relaxed)) {
        if ctx.is_cancelled() {
            batch.ready.clear();
            return Vec::new();
        }
        let resolved_aumid =
            resolve_uwp_aumid(miss.aumid.as_deref(), miss.launch_path.as_deref());
        if ctx.rt.icon_store.try_warm_launcher_icon_from_disk(
            &miss.app_id,
            miss.icon_path.as_deref(),
            miss.launch_path.as_deref(),
            resolved_aumid.as_deref(),
        ) {
            if let Some(handle) = session_icon_handle(&ctx.session, &ctx.rt, &miss.app_id) {
                batch.push_and_maybe_flush(
                    miss.app_id,
                    handle,
                    is_priority,
                    queue.is_empty(),
                    true,
                    &ctx.rt,
                );
            }
        } else {
            remaining.push(miss);
        }
    }

    // Flush any remaining visible-page disk hits immediately before slow COM/WinRT extraction
    // starts; offscreen disk hits stay coalesced in `batch` until past the 180ms enter window.
    if batch.has_priority && !ctx.is_cancelled() {
        batch.flush_now(&ctx.rt);
    }
    remaining
}

/// Hydrates packaged UWP/MSIX Apps Launcher tile icons strictly on the **MTA** thread pool via
/// WinRT `AppDisplayInfo::GetLogo(256)` + `normalize_icon_to_square` + `apply_squircle_tile`.
fn hydrate_uwp_launcher_misses_on_mta(misses: Vec<LauncherIconMiss>, ctx: &HydrationContext) {
    if misses.is_empty() {
        return;
    }
    let mut batch = HydrationBatch::new(ctx.open_started);
    let pending = warm_misses_from_disk_cache(misses, ctx, &mut batch);
    if pending.is_empty() {
        batch.flush_end(ctx.expected_gen, &ctx.gen_ref, &ctx.open_ref, &ctx.rt);
        return;
    }
    let mut queue = HydrationQueue::from_misses(pending);

    while let Some((miss, is_priority)) = queue.pop_next(ctx.vis_ref.load(Ordering::Relaxed)) {
        if ctx.is_cancelled() {
            break;
        }
        let Some(aumid) =
            resolve_uwp_aumid(miss.aumid.as_deref(), miss.launch_path.as_deref())
        else {
            continue;
        };
        if ctx
            .rt
            .icon_store
            .cache_launcher_uwp_logo_on_mta(&miss.app_id, &aumid)
            .is_some()
        {
            if ctx.is_cancelled() {
                break;
            }
            if let Some(handle) = session_icon_handle(&ctx.session, &ctx.rt, &miss.app_id) {
                batch.push_and_maybe_flush(
                    miss.app_id,
                    handle,
                    is_priority,
                    queue.is_empty(),
                    false,
                    &ctx.rt,
                );
            }
        }
    }

    batch.flush_end(ctx.expected_gen, &ctx.gen_ref, &ctx.open_ref, &ctx.rt);
}

/// Shared cancellation, viewport tracking, and session icon state for a hydration pass.
#[derive(Clone)]
pub(super) struct HydrationContext {
    pub(super) expected_gen: u64,
    pub(super) gen_ref: Arc<AtomicU64>,
    pub(super) open_ref: Arc<AtomicBool>,
    pub(super) vis_ref: Arc<AtomicUsize>,
    pub(super) rt: Arc<ShellRuntime>,
    pub(super) session: SessionIconHandles,
    pub(super) open_started: Instant,
}

impl HydrationContext {
    #[inline]
    fn is_cancelled(&self) -> bool {
        self.gen_ref.load(Ordering::Acquire) != self.expected_gen
            || !self.open_ref.load(Ordering::Acquire)
    }
}

/// Dispatches UWP misses to the MTA thread pool and runs shortcut misses on the caller's STA
/// worker thread (or spawns a dedicated STA thread when `spawn_sta_thread` is `true`).
pub(super) fn dispatch_launcher_icon_hydration(
    misses: Vec<LauncherIconMiss>,
    ctx: HydrationContext,
    spawn_sta_thread: bool,
) {
    if misses.is_empty() {
        return;
    }
    let (uwp_misses, sta_misses) = partition_launcher_misses(misses);
    if !uwp_misses.is_empty() {
        let mta = ctx.clone();
        crate::os_services::thread_pool::submit_mta(move || {
            hydrate_uwp_launcher_misses_on_mta(uwp_misses, &mta);
        });
    }
    if sta_misses.is_empty() {
        return;
    }
    if spawn_sta_thread {
        let _ = std::thread::Builder::new()
            .name("shell-apps-launcher-icons".into())
            .spawn(move || {
                hydrate_launcher_misses_on_sta(sta_misses, &ctx);
            });
    } else {
        hydrate_launcher_misses_on_sta(sta_misses, &ctx);
    }
}

fn submit_sta_mta_fallbacks(mta_fallbacks: Vec<LauncherIconMiss>, ctx: &HydrationContext) {
    let rt_fb = Arc::clone(&ctx.rt);
    let session_fb = Arc::clone(&ctx.session);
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

/// Hydrates pending Apps Launcher tile icons on a dedicated STA COM worker thread using the
/// 4-tier High-DPI icon pipeline (`extract_icon_for_shortcut` -> `normalize_icon_to_square` ->
/// `apply_squircle_tile`), prioritizing Recently Launched, visible viewport, and next page.
fn hydrate_launcher_misses_on_sta(misses: Vec<LauncherIconMiss>, ctx: &HydrationContext) {
    if misses.is_empty() {
        return;
    }
    let mut batch = HydrationBatch::new(ctx.open_started);
    let pending = warm_misses_from_disk_cache(misses, ctx, &mut batch);
    if pending.is_empty() {
        batch.flush_end(ctx.expected_gen, &ctx.gen_ref, &ctx.open_ref, &ctx.rt);
        return;
    }
    let mut queue = HydrationQueue::from_misses(pending);
    let _com = ComGuard::init_sta();
    let mut mta_fallbacks: Vec<LauncherIconMiss> = Vec::new();

    while let Some((miss, is_priority)) = queue.pop_next(ctx.vis_ref.load(Ordering::Relaxed)) {
        if ctx.is_cancelled() {
            break;
        }
        if ctx
            .rt
            .icon_store
            .extract_and_cache_launcher_icon_for_paths(
                &miss.app_id,
                miss.icon_path.as_deref(),
                miss.launch_path.as_deref(),
            )
            .is_some()
        {
            if ctx.is_cancelled() {
                break;
            }
            if let Some(handle) = session_icon_handle(&ctx.session, &ctx.rt, &miss.app_id) {
                batch.push_and_maybe_flush(
                    miss.app_id,
                    handle,
                    is_priority,
                    queue.is_empty(),
                    false,
                    &ctx.rt,
                );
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

    batch.flush_end(ctx.expected_gen, &ctx.gen_ref, &ctx.open_ref, &ctx.rt);
    if !ctx.is_cancelled() && !mta_fallbacks.is_empty() {
        submit_sta_mta_fallbacks(mta_fallbacks, ctx);
    }
}
