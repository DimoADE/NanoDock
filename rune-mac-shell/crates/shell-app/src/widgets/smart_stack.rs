//! Precompiled built-in widget template bytecode cache and Smart Stack relevance-driven
//! auto-rotation engine (`smart_rotate_enabled` + `smart_relevance_score`).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use shell_ui::UiLocale;
use shell_ui::widget_renderer::{DesktopWidgetsState, WidgetGalleryTemplate};
use shell_widget_ir::{WidgetManifest, WidgetSize, WidgetTree};
use shell_widgets::{
    BuiltinWidgetSpec, CompiledWidget, SandboxEvalRequest, builtin_widgets, compile_widget_source,
    eval_widget_sandboxed, find_builtin_source,
};

use super::controller::DesktopWidgetsController;

/// Minimum relevance score gain required before a Smart Stack auto-rotates to another page.
pub const SMART_ROTATE_MIN_SCORE_GAIN: f32 = 0.08;
/// Hold duration after manual user wheel/dot selection during which auto-rotation yields.
const MANUAL_STACK_HOLD_DURATION: Duration = Duration::from_secs(45);
/// Minimum cooldown between automatic rotations on the same Smart Stack card.
const AUTO_ROTATE_COOLDOWN_DURATION: Duration = Duration::from_secs(15);
/// Maximum number of decoded local photo textures retained in the widget photo LRU cache
/// (both controller-side tracking and each monitor's `DesktopWidgetsState.photo_cache`).
pub(crate) const MAX_WIDGET_PHOTO_CACHE_ENTRIES: usize = 12;

struct CachedBuiltinPreview {
    spec: BuiltinWidgetSpec,
    compiled: Option<(Arc<WidgetManifest>, Mutex<CompiledWidget>)>,
}

struct BuiltinPreviewCacheState {
    entries: Arc<[CachedBuiltinPreview]>,
    last_used: Instant,
}

static BUILTIN_PREVIEW_CACHE: OnceLock<Mutex<Option<BuiltinPreviewCacheState>>> = OnceLock::new();

fn builtin_preview_cache_slot() -> &'static Mutex<Option<BuiltinPreviewCacheState>> {
    BUILTIN_PREVIEW_CACHE.get_or_init(|| Mutex::new(None))
}

fn load_or_init_builtin_preview_cache() -> Arc<[CachedBuiltinPreview]> {
    {
        let mut guard = builtin_preview_cache_slot()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(state) = guard.as_mut() {
            state.last_used = Instant::now();
            return Arc::clone(&state.entries);
        }
    }

    // Compile all built-in preview bytecodes outside the cache mutex so concurrent readers
    // or clear calls never deadlock or block on Rune script compilation.
    let built: Arc<[CachedBuiltinPreview]> = builtin_widgets()
        .iter()
        .copied()
        .map(|spec| {
            let compiled =
                compile_widget_source(spec.filename, spec.id, spec.source, false, None)
                    .ok()
                    .map(|c| {
                        let manifest = Arc::clone(&c.manifest);
                        (manifest, Mutex::new(c))
                    });
            CachedBuiltinPreview { spec, compiled }
        })
        .collect::<Vec<_>>()
        .into();

    let mut guard = builtin_preview_cache_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if let Some(existing) = guard.as_mut() {
        existing.last_used = now;
        Arc::clone(&existing.entries)
    } else {
        *guard = Some(BuiltinPreviewCacheState {
            entries: Arc::clone(&built),
            last_used: now,
        });
        built
    }
}

/// Releases all cached precompiled built-in widget preview bytecodes (`11` `CompiledWidget`s)
/// so closed/idle Gallery sessions do not permanently pin duplicate Rune bytecode in memory.
pub fn clear_builtin_preview_cache() {
    if let Some(slot) = OnceLock::get(&BUILTIN_PREVIEW_CACHE) {
        slot.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

/// Releases the built-in preview cache when it has not been accessed for at least `max_idle`.
pub(crate) fn clear_builtin_preview_cache_if_idle(max_idle: Duration) {
    let Some(slot) = OnceLock::get(&BUILTIN_PREVIEW_CACHE) else {
        return;
    };
    let Ok(mut guard) = slot.try_lock() else {
        return;
    };
    if guard
        .as_ref()
        .is_some_and(|state| state.last_used.elapsed() >= max_idle)
    {
        guard.take();
    }
}

#[cfg(test)]
fn builtin_preview_cache_is_populated() -> bool {
    OnceLock::get(&BUILTIN_PREVIEW_CACHE)
        .and_then(|slot| slot.lock().ok())
        .is_some_and(|guard| guard.is_some())
}

pub(super) fn collect_cached_builtin_templates(locale: UiLocale) -> Vec<WidgetGalleryTemplate> {
    let loc_tag = locale.code();
    let cache = load_or_init_builtin_preview_cache();
    cache
        .iter()
        .map(|entry| {
            let spec = entry.spec;
            if let Some((manifest, _)) = &entry.compiled {
                let supported = if manifest.supported_sizes.is_empty() {
                    vec![spec.default_size]
                } else {
                    manifest.supported_sizes.clone()
                };
                let default_sz = supported.first().copied().unwrap_or(spec.default_size);
                let (display_name, description) =
                    match shell_widgets::localize_builtin_widget_meta(spec.id, loc_tag) {
                        Some((n, d)) => (n.to_string(), d.to_string()),
                        None => (manifest.name.clone(), manifest.description.clone()),
                    };
                WidgetGalleryTemplate {
                    widget_id: spec.id.to_string(),
                    display_name,
                    description,
                    category: manifest.category,
                    supported_sizes: supported,
                    default_size: default_sz,
                    builtin: true,
                }
            } else {
                WidgetGalleryTemplate {
                    widget_id: spec.id.to_string(),
                    display_name: spec.id.to_string(),
                    description: String::new(),
                    category: shell_widget_ir::WidgetCategory::Utilities,
                    supported_sizes: vec![spec.default_size],
                    default_size: spec.default_size,
                    builtin: true,
                }
            }
        })
        .collect()
}

pub(super) fn evaluate_cached_preview_tree(
    widget_id: &str,
    size: WidgetSize,
    locale: UiLocale,
) -> Option<WidgetTree> {
    let key = widget_id.trim().trim_end_matches(".rn");
    let log_buf = shell_widgets::HostLogBuffer::new(false);
    let kv = Arc::new(shell_widgets::WidgetKvStore::in_memory());
    let net = Arc::new(shell_widgets::SwrNetService::new_headless());
    let tel = Arc::new(super::window_wire::sample_scene_telemetry_for_locale(locale));
    let cache = load_or_init_builtin_preview_cache();
    if let Some((_, compiled_mtx)) = cache
        .iter()
        .find(|e| e.spec.id == key)
        .and_then(|e| e.compiled.as_ref())
        && let Ok(compiled) = compiled_mtx.lock()
    {
        return eval_widget_sandboxed(SandboxEvalRequest {
            compiled: &compiled,
            instance_id: 99_999,
            generation: 1,
            size,
            dev_mode: false,
            stress_once: None,
            telemetry: tel,
            settings: Arc::new(BTreeMap::new()),
            kv_store: kv,
            net_service: net,
            logs: log_buf,
            action_slot: None,
        })
        .tree;
    }
    let src = find_builtin_source(widget_id)?;
    let compiled = compile_widget_source(widget_id, widget_id, src, false, Some(&log_buf)).ok()?;
    eval_widget_sandboxed(SandboxEvalRequest {
        compiled: &compiled,
        instance_id: 99_999,
        generation: 1,
        size,
        dev_mode: false,
        stress_once: None,
        telemetry: tel,
        settings: Arc::new(BTreeMap::new()),
        kv_store: kv,
        net_service: net,
        logs: log_buf,
        action_slot: None,
    })
    .tree
}

pub(super) fn widget_health_visually_changed(
    old: &shell_widget_ir::WidgetHealthState,
    new: &shell_widget_ir::WidgetHealthState,
    dev_mode: bool,
) -> bool {
    use shell_widget_ir::WidgetHealthState;
    if dev_mode {
        return old != new;
    }
    match (old, new) {
        (WidgetHealthState::Ok { .. }, WidgetHealthState::Ok { .. }) => false,
        _ => old != new,
    }
}

impl DesktopWidgetsController {
    /// Applies a single `WidgetInstanceUpdate` diff onto `self.cards` and `self.accessory_items`,
    /// returning `(visual_dirty_cards, touched_accessory)` while also evaluating Smart Stack
    /// auto-rotation on any card whose background or foreground entry changed.
    pub(super) fn diff_worker_update_into_views(
        &mut self,
        instance_id: u64,
        disp_name: Option<&String>,
        tree: &Option<WidgetTree>,
        health: &shell_widget_ir::WidgetHealthState,
    ) -> (Vec<u64>, bool) {
        let dev_mode = self.dev_mode;
        let mut candidate_cards: Vec<u64> = Vec::new();
        let mut visual_dirty_cards: Vec<u64> = Vec::new();

        for card in &mut self.cards {
            let active_idx = card.effective_active_index();
            for (idx, entry) in card.entries.iter_mut().enumerate() {
                if entry.instance_id != instance_id {
                    continue;
                }
                let mut changed = false;
                if let Some(name) = disp_name
                    && &entry.display_name != name
                {
                    entry.display_name = name.clone();
                    changed = true;
                }
                if &entry.tree != tree {
                    entry.tree = tree.clone();
                    changed = true;
                }
                if widget_health_visually_changed(&entry.health, health, dev_mode) {
                    changed = true;
                }
                entry.health = health.clone();

                if changed {
                    if !candidate_cards.contains(&card.card_id) {
                        candidate_cards.push(card.card_id);
                    }
                    if active_idx == Some(idx) && !visual_dirty_cards.contains(&card.card_id) {
                        visual_dirty_cards.push(card.card_id);
                    }
                }
            }
        }

        let mut touched_accessory = false;
        for acc in &mut self.accessory_items {
            if acc.instance_id != instance_id {
                continue;
            }
            if let Some(name) = disp_name
                && &acc.display_name != name
            {
                acc.display_name = name.clone();
                touched_accessory = true;
            }
            if &acc.tree != tree {
                acc.tree = tree.clone();
                touched_accessory = true;
            }
            if widget_health_visually_changed(&acc.health, health, dev_mode) {
                touched_accessory = true;
            }
            acc.health = health.clone();
        }

        if self.island_plugins.mounted_instances.contains_key(&instance_id) {
            let changed = match tree {
                Some(next_tree) => {
                    if self.island_plugins.trees.get(&instance_id) != Some(next_tree) {
                        self.island_plugins.trees.insert(instance_id, next_tree.clone());
                        true
                    } else {
                        false
                    }
                }
                None => self.island_plugins.trees.remove(&instance_id).is_some(),
            };
            if changed {
                self.island_plugins.dirty = true;
            }
        }

        for rotated_card_id in self.evaluate_smart_stack_auto_rotations(&candidate_cards) {
            if !visual_dirty_cards.contains(&rotated_card_id) {
                visual_dirty_cards.push(rotated_card_id);
            }
        }

        (visual_dirty_cards, touched_accessory)
    }

    /// Records a manual Smart Stack page switch so automatic relevance rotation yields for 45s.
    pub(crate) fn record_manual_stack_selection(&mut self, card_id: u64) {
        self.stack_manual_hold_until
            .insert(card_id, Instant::now() + MANUAL_STACK_HOLD_DURATION);
    }

    /// Evaluates Smart Stacks touched by `candidate_cards` and rotates any `smart_rotate_enabled`
    /// stack whose highest-scoring enabled widget beats the active page by `>= SMART_ROTATE_MIN_SCORE_GAIN`.
    pub fn evaluate_smart_stack_auto_rotations(&mut self, candidate_cards: &[u64]) -> Vec<u64> {
        if candidate_cards.is_empty() {
            return Vec::new();
        }
        let now = Instant::now();
        let mut rotated = Vec::new();

        for &card_id in candidate_cards {
            if self
                .stack_manual_hold_until
                .get(&card_id)
                .is_some_and(|&until| now < until)
            {
                continue;
            }
            if self
                .stack_last_auto_rotate_at
                .get(&card_id)
                .is_some_and(|&last| now.duration_since(last) < AUTO_ROTATE_COOLDOWN_DURATION)
            {
                continue;
            }
            let Some(card_view) = self.cards.iter().find(|c| c.card_id == card_id) else {
                continue;
            };
            if !card_view.smart_rotate_enabled || !card_view.has_multiple_enabled_pages() {
                continue;
            }
            let enabled = card_view.enabled_entry_indices();
            let Some(cur_idx) = card_view.effective_active_index() else {
                continue;
            };
            let cur_score = card_view
                .entries
                .get(cur_idx)
                .and_then(|e| e.tree.as_ref())
                .map_or(0.0, |t| t.smart_relevance_score);

            let mut best_idx = cur_idx;
            let mut best_score = cur_score;
            for &idx in &enabled {
                if let Some(tree) = card_view.entries.get(idx).and_then(|e| e.tree.as_ref())
                    && !tree.skeleton_loading
                    && tree.smart_relevance_score > best_score
                {
                    best_score = tree.smart_relevance_score;
                    best_idx = idx;
                }
            }

            if best_idx != cur_idx && best_score >= cur_score + SMART_ROTATE_MIN_SCORE_GAIN {
                if let Some(pcard) = self.layout.cards.iter_mut().find(|c| c.card_id == card_id) {
                    pcard.active_index = best_idx;
                }
                if let Some(c_mut) = self.cards.iter_mut().find(|c| c.card_id == card_id) {
                    c_mut.active_index = best_idx;
                }
                self.stack_last_auto_rotate_at.insert(card_id, now);
                rotated.push(card_id);
            }
        }

        if !rotated.is_empty() {
            self.persist_layout();
        }
        rotated
    }

    /// Promotes `path` to the most-recently-used slot in `decoded_photo_order`.
    pub(super) fn touch_decoded_photo_path(&mut self, path: &str) {
        self.decoded_photo_order.retain(|p| p != path);
        self.decoded_photo_order.push_back(path.to_string());
    }

    /// Records a newly decoded local photo path in a true bounded LRU (`MAX_WIDGET_PHOTO_CACHE_ENTRIES`),
    /// evicting only the oldest entry instead of wiping the entire set.
    pub(super) fn record_decoded_photo_path(&mut self, path: &str) {
        if path.is_empty() {
            return;
        }
        self.decoded_photo_paths.insert(path.to_string());
        self.touch_decoded_photo_path(path);
        while self.decoded_photo_order.len() > MAX_WIDGET_PHOTO_CACHE_ENTRIES {
            if let Some(evicted) = self.decoded_photo_order.pop_front() {
                self.decoded_photo_paths.remove(&evicted);
            }
        }
    }

    /// Publishes a decoded local photo texture to primary and all secondary desktop widget surfaces,
    /// sharing one `rune::Pixels` handle (`Arc`-backed O(1) clone) across monitors and capping each
    /// surface's `photo_cache` at [`MAX_WIDGET_PHOTO_CACHE_ENTRIES`].
    pub(super) fn publish_decoded_photo_to_surfaces(
        &self,
        path: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    ) {
        if path.is_empty() || width == 0 || height == 0 {
            return;
        }
        if self.secondary_surfaces.is_empty() {
            self.broadcast_decoded_photo(path, width, height, rgba);
            if let Some(app) = &self.app_handle {
                app.update(|st, _| trim_surface_photo_cache(st, MAX_WIDGET_PHOTO_CACHE_ENTRIES));
            }
            return;
        }
        let shared = rune::Pixels::new();
        if !shell_ui::load_straight_rgba(&shared, width, height, rgba) {
            return;
        }
        if let Some(app) = &self.app_handle {
            let p = path.clone();
            let px = shared.clone();
            app.update(move |st, tx| {
                insert_shared_photo_into_state(st, p, px);
                tx.wake_after(Duration::ZERO);
            });
        }
        for sec in self.secondary_surfaces.values() {
            let p = path.clone();
            let px = shared.clone();
            sec.app_handle.update(move |st, tx| {
                insert_shared_photo_into_state(st, p, px);
                tx.wake_after(Duration::ZERO);
            });
        }
    }
}

fn trim_surface_photo_cache(st: &mut DesktopWidgetsState, max_entries: usize) {
    while st.photo_cache_order.len() > max_entries {
        if let Some(evicted) = st.photo_cache_order.pop_front() {
            st.photo_cache.remove(&evicted);
        }
    }
}

fn insert_shared_photo_into_state(st: &mut DesktopWidgetsState, path: String, px: rune::Pixels) {
    st.photo_cache.insert(path.clone(), px);
    st.photo_cache_order.retain(|existing| existing != &path);
    st.photo_cache_order.push_back(path);
    trim_surface_photo_cache(st, MAX_WIDGET_PHOTO_CACHE_ENTRIES);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_builtin_preview_cache_releases_and_rebuilds_cleanly() {
        let handle = std::thread::Builder::new()
            .name("test-builtin-preview-cache".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                clear_builtin_preview_cache();
                assert!(!builtin_preview_cache_is_populated());

                let templates = collect_cached_builtin_templates(UiLocale::EnUs);
                assert!(!templates.is_empty());
                assert!(builtin_preview_cache_is_populated());

                let first_id = templates[0].widget_id.clone();
                let first_size = templates[0].default_size;
                assert!(
                    evaluate_cached_preview_tree(&first_id, first_size, UiLocale::EnUs).is_some()
                );

                clear_builtin_preview_cache();
                assert!(
                    !builtin_preview_cache_is_populated(),
                    "clear_builtin_preview_cache must drop cached compiled preview bytecodes"
                );

                let rebuilt = collect_cached_builtin_templates(UiLocale::ZhCn);
                assert_eq!(rebuilt.len(), templates.len());
                assert!(builtin_preview_cache_is_populated());
                assert!(
                    evaluate_cached_preview_tree(&first_id, first_size, UiLocale::ZhCn).is_some()
                );
                clear_builtin_preview_cache();
            })
            .expect("spawn 8 MiB stack test thread");
        handle.join().expect("preview cache test panicked");
    }

    #[test]
    fn widget_photo_cache_uses_bounded_12_entry_lru_without_full_table_wipe() {
        assert_eq!(MAX_WIDGET_PHOTO_CACHE_ENTRIES, 12);
        let mut ctrl = DesktopWidgetsController::new(
            true,
            false,
            [0.0, 0.0, 1920.0, 1080.0],
            (0, 0),
            1.0,
            true,
            false,
        );
        for i in 0..MAX_WIDGET_PHOTO_CACHE_ENTRIES {
            ctrl.record_decoded_photo_path(&format!("C:/photos/{i}.jpg"));
        }
        assert_eq!(ctrl.decoded_photo_paths.len(), 12);
        assert_eq!(ctrl.decoded_photo_order.len(), 12);

        // Touch photo 0 so photo 1 becomes the oldest entry.
        ctrl.touch_decoded_photo_path("C:/photos/0.jpg");
        ctrl.record_decoded_photo_path("C:/photos/12.jpg");

        assert_eq!(ctrl.decoded_photo_paths.len(), 12);
        assert_eq!(ctrl.decoded_photo_order.len(), 12);
        assert!(ctrl.decoded_photo_paths.contains("C:/photos/0.jpg"));
        assert!(!ctrl.decoded_photo_paths.contains("C:/photos/1.jpg"));
        assert!(ctrl.decoded_photo_paths.contains("C:/photos/12.jpg"));

        // Verify surface-side shared Pixels insertion enforces the same 12-entry cap.
        let mut st = DesktopWidgetsState::new([0.0, 0.0, 1920.0, 1080.0], true, false);
        let shared = rune::Pixels::new();
        for i in 0..15 {
            insert_shared_photo_into_state(&mut st, format!("C:/photos/{i}.jpg"), shared.clone());
        }
        assert_eq!(st.photo_cache.len(), 12);
        assert_eq!(st.photo_cache_order.len(), 12);
        assert!(!st.photo_cache.contains_key("C:/photos/0.jpg"));
        assert!(st.photo_cache.contains_key("C:/photos/14.jpg"));
    }
}
