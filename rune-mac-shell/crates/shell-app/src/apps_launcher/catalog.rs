// Apps Launcher catalog filtering, pin matching, session GPU icon cache, and item builders.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Mutex;

use shell_ui::apps_launcher_classic::Tile;
use shell_ui::{
    AppsLauncherCategory, AppsLauncherItem, AppsLauncherState, LauncherSortMode, MipmapIconHandle,
    UiLocale,
};
use shell_win32::dock_store::launchpad_layout::{FILE_NAME as LAYOUT_FILE_NAME, Layout};
use shell_win32::{AppCategory, AppsRecentRecord, SpotlightEntry, filter_and_rank_apps};

use crate::state::ShellRuntime;

use super::hydration::LauncherIconMiss;

/// Per-open-session `app_id -> MipmapIconHandle` map shared by the UI thread and icon hydrators.
/// Handles wrap CPU mips cached in `UiIconStore` (built once on decoder workers), so building
/// 100s of tiles costs O(1) per tile; retaining the priority handles across window release keeps
/// their `icon_id` alive in `SharedOpticalCache` for zero-upload reopens.
pub(super) type SessionIconHandles = std::sync::Arc<Mutex<HashMap<String, MipmapIconHandle>>>;

/// Maximum number of highest-priority GPU icon handles kept warm across close/reopen so
/// Page 1 + Page 2 tiles (2 × 35 = 70) plus common folder preview icons and recents hit
/// `SharedOpticalCache` in O(1) without synchronous DX12 texture uploads on Frame 0.
pub(super) const APPS_LAUNCHER_WARM_GPU_ICONS: usize = 80;

/// Gentle GPU icon handle retention target after the 60s idle trim fires: keeps full Page 1
/// (35 tiles) plus folder preview icons hot in `SharedOpticalCache` (~3.4 MB VRAM) while
/// releasing offscreen pages.
pub(super) const APPS_LAUNCHER_IDLE_WARM_GPU_ICONS: usize = 40;

/// Version/fingerprint snapshot identifying all inputs that affect the merged Launchpad catalog,
/// prebuilt `AppsLauncherItem` templates (`search_blob_lower`), and reconciled `Layout`/`Tile`s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OpenCatalogFingerprint {
    pub(super) source: u32,
    pub(super) locale: UiLocale,
    pub(super) indexer_scan_gen: u64,
    pub(super) indexer_ready: bool,
    pub(super) indexer_app_count: usize,
    pub(super) uwp_complete: bool,
    pub(super) uwp_fingerprint: u64,
    pub(super) layout_path: PathBuf,
    pub(super) layout_epoch: u64,
    pub(super) per_page: usize,
}

/// Cached merged catalog, iconless `AppsLauncherItem` templates (with `search_blob_lower` already
/// constructed), and reconciled layout/tiles reused across warm `open()` calls when unchanged.
pub(super) struct CachedOpenCatalog {
    pub(super) fingerprint: OpenCatalogFingerprint,
    pub(super) catalog: Vec<SpotlightEntry>,
    pub(super) item_templates: Vec<AppsLauncherItem>,
    pub(super) layout_path: PathBuf,
    pub(super) per_page: usize,
    pub(super) layout: Layout,
    pub(super) tiles: Vec<Tile>,
    pub(super) sort_mode: LauncherSortMode,
    pub(super) scroll_mode: bool,
}

/// Computes a zero-clone fingerprint of all catalog + layout inputs for `open()` cache lookup.
pub(super) fn compute_open_catalog_fingerprint(
    runtime: &ShellRuntime,
    locale: UiLocale,
) -> OpenCatalogFingerprint {
    let (source, layout_path, per_page) = {
        let store = runtime
            .stores
            .settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let s = store.settings();
        let cols = s.launcher_columns.clamp(4, 10);
        let rows = s.launcher_rows.clamp(3, 8);
        (
            s.preferences.source,
            store.path().with_file_name(LAYOUT_FILE_NAME),
            (cols * rows) as usize,
        )
    };
    let (indexer_scan_gen, indexer_ready, indexer_app_count) = runtime
        .spotlight_indexer
        .as_ref()
        .map_or((0, false, 0), |idx| {
            (idx.scan_generation(), idx.is_ready(), idx.app_count())
        });
    let uwp_complete = runtime.uwp_discovery_complete();
    let uwp_fingerprint = {
        let guard = runtime
            .telemetry
            .discovered_uwp_apps
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let mut hasher = DefaultHasher::new();
        guard.len().hash(&mut hasher);
        for entry in guard.iter() {
            entry.aumid.hash(&mut hasher);
            entry.display_name.hash(&mut hasher);
        }
        hasher.finish()
    };
    OpenCatalogFingerprint {
        source,
        locale,
        indexer_scan_gen,
        indexer_ready,
        indexer_app_count,
        uwp_complete,
        uwp_fingerprint,
        layout_path,
        layout_epoch: crate::state::launchpad_layout_cache_epoch(),
        per_page,
    }
}

/// Builds iconless `AppsLauncherItem` templates once per catalog revision so repeated `open()`
/// calls reuse pre-lowercased `search_blob_lower` without reallocating search strings.
pub(super) fn build_item_templates(entries: &[SpotlightEntry]) -> Vec<AppsLauncherItem> {
    entries
        .iter()
        .map(|entry| {
            AppsLauncherItem::new_with_subtitle(
                entry.id.clone(),
                entry.title.clone(),
                entry.subtitle.clone(),
                map_win32_category(entry.category),
            )
        })
        .collect()
}

pub(super) struct ResolvedOpenCatalog {
    pub(super) catalog: Vec<SpotlightEntry>,
    pub(super) all_items: Vec<AppsLauncherItem>,
    pub(super) grid_misses: Vec<LauncherIconMiss>,
    pub(super) tiles: Vec<Tile>,
    pub(super) edit: shell_ui::apps_launcher_classic::EditHandler,
    pub(super) sort_mode: LauncherSortMode,
    pub(super) scroll_mode: bool,
    pub(super) waiting: bool,
}

/// Resolves the merged Launchpad catalog, prebuilt `AppsLauncherItem` list, and reconciled
/// layout/tiles from `cache` when the zero-clone [`OpenCatalogFingerprint`] matches, falling back
/// to a single merge + reconcile pass only when sources or layout actually changed.
pub(super) fn resolve_cached_or_build_open_catalog(
    cache: &mut Option<CachedOpenCatalog>,
    runtime: &std::sync::Arc<ShellRuntime>,
    fullscreen: bool,
    locale: UiLocale,
    pinned_ids: &HashSet<String>,
    session: &Mutex<HashMap<String, MipmapIconHandle>>,
) -> ResolvedOpenCatalog {
    runtime.ensure_uwp_discovery_started();
    let waiting = runtime.spotlight_indexer.as_ref().map_or(fullscreen, |idx| {
        idx.ensure_scan_started();
        !idx.is_ready() || !runtime.uwp_discovery_complete()
    });
    let mut fp = compute_open_catalog_fingerprint(runtime, locale);
    if !waiting
        && let Some(cached) = cache.as_ref()
        && cached.fingerprint == fp
    {
        let (all_items, grid_misses) = build_apps_launcher_items_from_templates(
            &cached.item_templates,
            &cached.catalog,
            pinned_ids,
            runtime,
            session,
        );
        let edit = super::classic::edit_handler(
            cached.layout.clone(),
            cached.layout_path.clone(),
            cached.per_page,
        );
        return ResolvedOpenCatalog {
            catalog: cached.catalog.clone(),
            all_items,
            grid_misses,
            tiles: cached.tiles.clone(),
            edit,
            sort_mode: cached.sort_mode,
            scroll_mode: cached.scroll_mode,
            waiting: false,
        };
    }

    let mut catalog = runtime.merged_launcher_catalog(Vec::new());
    let (path, per_page, doc) = super::classic::load_layout_and_merge_catalog(runtime, &mut catalog);
    let item_templates = build_item_templates(&catalog);
    let (all_items, grid_misses) = build_apps_launcher_items_from_templates(
        &item_templates,
        &catalog,
        pinned_ids,
        runtime,
        session,
    );
    let (tiles, edit, final_layout) = super::classic::prepare_tiles_and_handler(
        path.clone(),
        per_page,
        doc,
        &catalog,
        &all_items,
        locale,
        !waiting,
    );
    let sort_mode = super::classic::map_store_sort(final_layout.sort_mode());
    let scroll_mode = final_layout.scroll_mode();
    if !waiting {
        // Refresh layout_epoch after `prepare_tiles_and_handler` in case reconcile saved a layout update.
        fp.layout_epoch = crate::state::launchpad_layout_cache_epoch();
        *cache = Some(CachedOpenCatalog {
            fingerprint: fp,
            catalog: catalog.clone(),
            item_templates,
            layout_path: path,
            per_page,
            layout: final_layout,
            tiles: tiles.clone(),
            sort_mode,
            scroll_mode,
        });
    }
    ResolvedOpenCatalog {
        catalog,
        all_items,
        grid_misses,
        tiles,
        edit,
        sort_mode,
        scroll_mode,
        waiting,
    }
}

/// Returns the session GPU icon handle for `app_id`, wrapping the cached mip payload on first use.
pub(super) fn session_icon_handle(
    session: &Mutex<HashMap<String, MipmapIconHandle>>,
    runtime: &ShellRuntime,
    app_id: &str,
) -> Option<MipmapIconHandle> {
    let mut map = session.lock().unwrap_or_else(|e| e.into_inner());
    session_icon_handle_locked(&mut map, runtime, app_id)
}

fn session_icon_handle_locked(
    map: &mut HashMap<String, MipmapIconHandle>,
    runtime: &ShellRuntime,
    app_id: &str,
) -> Option<MipmapIconHandle> {
    if let Some(handle) = map.get(app_id) {
        return Some(handle.clone());
    }
    let payload = runtime.icon_store.get_cached_launcher_icon_mips(app_id)?;
    let handle = MipmapIconHandle::from_payload(payload);
    map.insert(app_id.to_string(), handle.clone());
    Some(handle)
}

/// Retains up to `max_retain` highest-priority GPU icon handles (Page 1 + Page 2 tiles, folder
/// previews, and recents) while releasing offscreen pages so VRAM stays bounded and reopens stay
/// instant. Returns the number of evicted handles.
pub(super) fn retain_warm_session_icons(
    session: &Mutex<HashMap<String, MipmapIconHandle>>,
    priority_ids: &[String],
    max_retain: usize,
) -> usize {
    let mut map = session.lock().unwrap_or_else(|e| e.into_inner());
    let before = map.len();
    if before <= max_retain {
        return 0;
    }
    if max_retain == 0 {
        map.clear();
        map.shrink_to_fit();
        return before;
    }
    let mut keep: HashSet<String> = HashSet::with_capacity(max_retain);
    for id in priority_ids {
        if keep.len() >= max_retain {
            break;
        }
        if map.contains_key(id.as_str()) {
            keep.insert(id.clone());
        }
    }
    if keep.len() < max_retain {
        for id in map.keys() {
            if keep.len() >= max_retain {
                break;
            }
            keep.insert(id.clone());
        }
    }
    map.retain(|id, _| keep.contains(id));
    map.shrink_to_fit();
    before.saturating_sub(map.len())
}

/// Maps `shell_win32::AppCategory` to `shell_ui::AppsLauncherCategory`.
#[inline]
pub const fn map_win32_category(cat: AppCategory) -> AppsLauncherCategory {
    match cat {
        AppCategory::All => AppsLauncherCategory::All,
        AppCategory::Productivity => AppsLauncherCategory::Productivity,
        AppCategory::Utilities => AppsLauncherCategory::Utilities,
        AppCategory::Developer => AppsLauncherCategory::Developer,
        AppCategory::Media => AppsLauncherCategory::Media,
        AppCategory::Social => AppsLauncherCategory::Social,
        AppCategory::Games => AppsLauncherCategory::Games,
        AppCategory::System => AppsLauncherCategory::System,
    }
}

/// Maps `shell_ui::AppsLauncherCategory` to `shell_win32::AppCategory`.
#[inline]
pub const fn map_ui_category(cat: AppsLauncherCategory) -> AppCategory {
    match cat {
        AppsLauncherCategory::All => AppCategory::All,
        AppsLauncherCategory::Productivity => AppCategory::Productivity,
        AppsLauncherCategory::Utilities => AppCategory::Utilities,
        AppsLauncherCategory::Developer => AppCategory::Developer,
        AppsLauncherCategory::Media => AppCategory::Media,
        AppsLauncherCategory::Social => AppCategory::Social,
        AppsLauncherCategory::Games => AppCategory::Games,
        AppsLauncherCategory::System => AppCategory::System,
    }
}

/// Filters and ranks installed applications for the Apps Launcher honoring the Batch 3 spec:
/// whenever `query` is non-empty (`!query.trim().is_empty()`), passes `AppCategory::All` so search
/// queries override any active category filter chip across all installed apps with zero disk I/O.
pub fn filter_apps_for_launcher(
    runtime: &ShellRuntime,
    fallback_catalog: &[SpotlightEntry],
    query: &str,
    category: AppsLauncherCategory,
    is_zh: bool,
) -> Vec<SpotlightEntry> {
    let has_query = !query.trim().is_empty();
    let effective_cat = if has_query {
        AppCategory::All
    } else {
        map_ui_category(category)
    };
    let mut merged = if has_query {
        if let Some(ref idx) = runtime.spotlight_indexer {
            idx.ensure_scan_started();
        }
        let mut full = runtime.full_app_catalog();
        let _ = super::classic::load_layout_and_merge_catalog(runtime, &mut full);
        if !fallback_catalog.is_empty() {
            let mut present: HashSet<String> = full
                .iter()
                .map(|e| e.id.trim().to_ascii_lowercase())
                .collect();
            for entry in fallback_catalog {
                if present.insert(entry.id.trim().to_ascii_lowercase()) {
                    full.push(entry.clone());
                }
            }
        }
        full
    } else {
        let raw = if let Some(ref idx) = runtime.spotlight_indexer {
            idx.ensure_scan_started();
            // `merged_launcher_catalog` reads directly from `runtime.spotlight_indexer`, so
            // passing `Vec::new()` avoids cloning all shortcut entries only to discard them.
            Vec::new()
        } else {
            fallback_catalog.to_vec()
        };
        runtime.merged_launcher_catalog(raw)
    };
    if merged.is_empty() && !fallback_catalog.is_empty() {
        merged = fallback_catalog.to_vec();
    }
    filter_and_rank_apps(&merged, query, effective_cat, is_zh)
}

/// Clears closed Apps Launcher UI lists and cached tile `Pixels` handles so hidden state retains
/// minimal heap/texture references (`open()` repopulates fresh items from `SpotlightIndexer`).
pub(super) fn clear_closed_launcher_state(state: &mut AppsLauncherState) {
    state.close();
    state.set_all_apps(Vec::new());
    state.set_recent_apps(Vec::new());
    state.filtered_apps = None;
    state.external_filtering = false;
}

/// Resolves the exact original-case item IDs from `catalog` and `recents` that match any entry in
/// `normalized_pinned` (case-insensitive `id` OR `launch_path`), so `AppsLauncherState::set_pinned_app_ids`
/// preserves pin badges on both mixed-case IDs and pre-existing Dock pins matched by `launch_path`.
pub fn resolve_pinned_launcher_item_ids(
    catalog: &[SpotlightEntry],
    recents: &[AppsRecentRecord],
    normalized_pinned: &HashSet<String>,
) -> HashSet<String> {
    let mut matched = HashSet::new();
    for entry in catalog {
        if entry_matches_pinned_set(entry, normalized_pinned) {
            matched.insert(entry.id.clone());
        }
    }
    for rec in recents {
        let id_match = normalized_pinned.contains(&rec.id.trim().to_ascii_lowercase());
        let path_match = rec.launch_path.as_ref().is_some_and(|lp| {
            normalized_pinned.contains(&lp.to_string_lossy().trim().to_ascii_lowercase())
        });
        if id_match || path_match {
            matched.insert(rec.id.clone());
        }
    }
    matched
}

fn entry_matches_pinned_set(entry: &SpotlightEntry, pinned_ids: &HashSet<String>) -> bool {
    if pinned_ids.contains(&entry.id.trim().to_ascii_lowercase()) {
        return true;
    }
    if let Some(ref lp) = entry.launch_path
        && pinned_ids.contains(&lp.to_string_lossy().trim().to_ascii_lowercase())
    {
        return true;
    }
    false
}

pub(super) fn build_apps_launcher_items_from_templates(
    templates: &[AppsLauncherItem],
    entries: &[SpotlightEntry],
    pinned_ids: &HashSet<String>,
    runtime: &ShellRuntime,
    session: &Mutex<HashMap<String, MipmapIconHandle>>,
) -> (Vec<AppsLauncherItem>, Vec<LauncherIconMiss>) {
    let mut items = Vec::with_capacity(entries.len());
    let mut misses = Vec::new();
    let mut session_map = session.lock().unwrap_or_else(|e| e.into_inner());
    for (grid_idx, (tmpl, entry)) in templates.iter().zip(entries.iter()).enumerate() {
        let mut item = tmpl.clone();
        item.is_pinned = entry_matches_pinned_set(entry, pinned_ids);
        if let Some(handle) = session_icon_handle_locked(&mut session_map, runtime, &entry.id) {
            item.set_gpu_icon(handle);
        } else if entry.icon_path.is_some() || entry.launch_path.is_some() || entry.aumid.is_some()
        {
            misses.push(LauncherIconMiss {
                grid_idx: Some(grid_idx),
                app_id: entry.id.clone(),
                icon_path: entry.icon_path.clone(),
                launch_path: entry.launch_path.clone(),
                aumid: entry.aumid.clone(),
            });
        }
        items.push(item);
    }
    (items, misses)
}

pub(super) fn build_apps_launcher_items_cached_only(
    entries: &[SpotlightEntry],
    pinned_ids: &HashSet<String>,
    runtime: &ShellRuntime,
    session: &Mutex<HashMap<String, MipmapIconHandle>>,
) -> (Vec<AppsLauncherItem>, Vec<LauncherIconMiss>) {
    let mut items = Vec::with_capacity(entries.len());
    let mut misses = Vec::new();
    let mut session_map = session.lock().unwrap_or_else(|e| e.into_inner());
    for (grid_idx, entry) in entries.iter().enumerate() {
        let cat = map_win32_category(entry.category);
        let pinned = entry_matches_pinned_set(entry, pinned_ids);
        let mut item = AppsLauncherItem::new_with_subtitle(
            entry.id.clone(),
            entry.title.clone(),
            entry.subtitle.clone(),
            cat,
        )
        .with_pinned(pinned);
        if let Some(handle) = session_icon_handle_locked(&mut session_map, runtime, &entry.id) {
            item.set_gpu_icon(handle);
        } else if entry.icon_path.is_some() || entry.launch_path.is_some() || entry.aumid.is_some()
        {
            misses.push(LauncherIconMiss {
                grid_idx: Some(grid_idx),
                app_id: entry.id.clone(),
                icon_path: entry.icon_path.clone(),
                launch_path: entry.launch_path.clone(),
                aumid: entry.aumid.clone(),
            });
        }
        items.push(item);
    }
    (items, misses)
}

pub(super) fn build_recent_launcher_items_cached_only(
    recents: &[AppsRecentRecord],
    catalog: &[SpotlightEntry],
    pinned_ids: &HashSet<String>,
    runtime: &ShellRuntime,
    session: &Mutex<HashMap<String, MipmapIconHandle>>,
) -> (Vec<AppsLauncherItem>, Vec<LauncherIconMiss>) {
    let mut items = Vec::with_capacity(recents.len());
    let mut misses = Vec::new();
    let mut session_map = session.lock().unwrap_or_else(|e| e.into_inner());
    for rec in recents {
        let cat = catalog
            .iter()
            .find(|e| e.id == rec.id)
            .map(|e| map_win32_category(e.category))
            .unwrap_or(AppsLauncherCategory::All);
        let pinned = pinned_ids.contains(&rec.id.trim().to_ascii_lowercase())
            || rec.launch_path.as_ref().is_some_and(|lp| {
                pinned_ids.contains(&lp.to_string_lossy().trim().to_ascii_lowercase())
            });
        let mut item =
            AppsLauncherItem::new(rec.id.clone(), rec.title.clone(), cat).with_pinned(pinned);
        if let Some(handle) = session_icon_handle_locked(&mut session_map, runtime, &rec.id) {
            item.set_gpu_icon(handle);
        } else if rec.icon_path.is_some() || rec.launch_path.is_some() || rec.aumid.is_some() {
            misses.push(LauncherIconMiss {
                grid_idx: None,
                app_id: rec.id.clone(),
                icon_path: rec.icon_path.clone(),
                launch_path: rec.launch_path.clone(),
                aumid: rec.aumid.clone(),
            });
        }
        items.push(item);
    }
    (items, misses)
}

pub(super) fn collect_start_recents(
    pins: &[String],
    catalog: &[SpotlightEntry],
    pinned_ids: &HashSet<String>,
    runtime: &ShellRuntime,
    session: &Mutex<HashMap<String, MipmapIconHandle>>,
) -> (Vec<AppsRecentRecord>, Vec<AppsLauncherItem>, Vec<LauncherIconMiss>) {
    let mut recents: Vec<AppsRecentRecord> = Vec::new();
    let mut seen_recent: HashSet<String> = HashSet::new();
    for pin_id in pins {
        if let Some(entry) = catalog
            .iter()
            .find(|e| e.id.eq_ignore_ascii_case(pin_id))
            && seen_recent.insert(entry.id.to_ascii_lowercase())
        {
            recents.push(AppsRecentRecord {
                id: entry.id.clone(),
                title: entry.title.clone(),
                launch_path: entry.launch_path.clone(),
                icon_path: entry.icon_path.clone(),
                aumid: entry.aumid.clone(),
            });
        }
    }
    for rec in runtime.apps_recent_records() {
        if seen_recent.insert(rec.id.to_ascii_lowercase()) {
            recents.push(rec);
        }
    }
    let (recent_ui_items, misses) = build_recent_launcher_items_cached_only(
        &recents,
        catalog,
        pinned_ids,
        runtime,
        session,
    );
    (recents, recent_ui_items, misses)
}
