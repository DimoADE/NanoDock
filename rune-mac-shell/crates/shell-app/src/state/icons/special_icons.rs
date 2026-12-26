//! Downloads Stack and Recycle Bin Dock utility slot icon caching and async hot-swap.

use std::path::Path;
use std::time::{Duration, Instant};

use rune::Pixels;
use shell_ui::{DownloadsStackViewState, MipmapIconHandle, RecycleBinViewState, UiLocale};
use shell_win32::{
    AsyncDockIconLoader, DockIconLookup, RecycleBinStatus, StraightIconRgba,
    extract_icon_from_path,
};

use super::store::{
    CachedSpecialIcon, DOCK_ICON_RETRY_BACKOFF_MS, DockIconLoadState, UiIconStore,
};

fn record_special_icon_failure(slot: &mut CachedSpecialIcon, label: &str, now: Instant) {
    if slot.load_state == DockIconLoadState::Resolved {
        return;
    }
    slot.load_state = DockIconLoadState::Failed;
    if slot.failed_attempts == 0 {
        shell_win32::log_warn(format!("{label} icon async resolution failed"));
    }
    let idx = (slot.failed_attempts as usize).min(DOCK_ICON_RETRY_BACKOFF_MS.len() - 1);
    slot.next_retry = Some(now + Duration::from_millis(DOCK_ICON_RETRY_BACKOFF_MS[idx]));
    slot.failed_attempts = slot.failed_attempts.saturating_add(1);
}

fn apply_ready_special_slot(
    store: &UiIconStore,
    slot: &mut CachedSpecialIcon,
    icon: Option<StraightIconRgba>,
    label: &str,
    now: Instant,
) -> bool {
    match icon {
        Some(straight) => {
            if store.update_dock_gpu_icon(
                &slot.pixels,
                &slot.gpu_icon,
                straight.width,
                straight.height,
                straight.pixels,
            ) {
                slot.has_icon = true;
                slot.load_state = DockIconLoadState::Resolved;
                slot.next_retry = None;
                slot.failed_attempts = 0;
                return true;
            }
            record_special_icon_failure(slot, label, now);
            false
        }
        None => {
            record_special_icon_failure(slot, label, now);
            false
        }
    }
}

fn apply_lookup_to_existing_special(
    store: &UiIconStore,
    slot: &mut CachedSpecialIcon,
    lookup: DockIconLookup,
    target_px: u32,
    tier_changed: bool,
) {
    match lookup {
        DockIconLookup::Hit(straight) => {
            let ok = store.update_dock_gpu_icon(
                &slot.pixels,
                &slot.gpu_icon,
                straight.width,
                straight.height,
                straight.pixels,
            );
            slot.has_icon = ok;
            if ok {
                slot.load_state = DockIconLoadState::Resolved;
                slot.next_retry = None;
                slot.failed_attempts = 0;
            }
        }
        DockIconLookup::Pending(placeholder) => {
            if tier_changed || !slot.has_icon {
                slot.has_icon = store.update_dock_gpu_icon(
                    &slot.pixels,
                    &slot.gpu_icon,
                    placeholder.width,
                    placeholder.height,
                    placeholder.pixels,
                );
            }
            slot.load_state = DockIconLoadState::Pending;
        }
    }
    slot.target_px = target_px;
}

fn create_special_from_lookup(
    store: &UiIconStore,
    lookup: DockIconLookup,
    target_px: u32,
) -> CachedSpecialIcon {
    let (pixels, gpu_icon, has_icon, load_state) = match lookup {
        DockIconLookup::Hit(straight) => {
            let (pixels, gpu_icon, ok) =
                store.create_dock_gpu_icon(straight.width, straight.height, straight.pixels);
            (
                pixels,
                gpu_icon,
                ok,
                if ok {
                    DockIconLoadState::Resolved
                } else {
                    DockIconLoadState::Failed
                },
            )
        }
        DockIconLookup::Pending(placeholder) => {
            let (pixels, gpu_icon, ok) = store.create_dock_gpu_icon(
                placeholder.width,
                placeholder.height,
                placeholder.pixels,
            );
            (pixels, gpu_icon, ok, DockIconLoadState::Pending)
        }
    };
    CachedSpecialIcon {
        pixels,
        gpu_icon,
        has_icon,
        load_state,
        target_px,
        next_retry: None,
        failed_attempts: 0,
    }
}

fn build_folder_slot(
    store: &UiIconStore,
    loader_opt: Option<&AsyncDockIconLoader>,
    path_str: &str,
    folder_path: Option<&Path>,
    target_px: u32,
) -> CachedSpecialIcon {
    if let Some(loader) = loader_opt {
        if let Some(fp) = folder_path {
            let lookup = loader.resolve_or_enqueue_folder(path_str.to_string(), fp, target_px);
            return create_special_from_lookup(store, lookup, target_px);
        }
        return CachedSpecialIcon {
            pixels: Pixels::new(),
            gpu_icon: MipmapIconHandle::new(),
            has_icon: false,
            load_state: DockIconLoadState::Failed,
            target_px,
            next_retry: None,
            failed_attempts: 0,
        };
    }

    let (pixels, gpu_icon, ok) = folder_path
        .filter(|p| p.exists())
        .and_then(|p| extract_icon_from_path(p, target_px).ok())
        .map_or_else(
            || (Pixels::new(), MipmapIconHandle::new(), false),
            |icon| store.create_dock_gpu_icon(icon.width, icon.height, icon.to_straight_rgba()),
        );
    CachedSpecialIcon {
        pixels,
        gpu_icon,
        has_icon: ok,
        load_state: if ok {
            DockIconLoadState::Resolved
        } else {
            DockIconLoadState::Failed
        },
        target_px,
        next_retry: None,
        failed_attempts: 0,
    }
}

fn build_recycle_slot(
    store: &UiIconStore,
    loader_opt: Option<&AsyncDockIconLoader>,
    is_empty: bool,
    target_px: u32,
) -> CachedSpecialIcon {
    if let Some(loader) = loader_opt {
        let lookup = loader.resolve_or_enqueue_recycle_bin(is_empty, target_px);
        return create_special_from_lookup(store, lookup, target_px);
    }
    let icon = shell_win32::icons::dock_art::wastebasket(target_px, is_empty);
    let (pixels, gpu_icon, ok) =
        store.create_dock_gpu_icon(icon.width, icon.height, icon.to_straight_rgba());
    CachedSpecialIcon {
        pixels,
        gpu_icon,
        has_icon: ok,
        load_state: if ok {
            DockIconLoadState::Resolved
        } else {
            DockIconLoadState::Failed
        },
        target_px,
        next_retry: None,
        failed_attempts: 0,
    }
}

impl UiIconStore {
    pub fn set_utility_icons(&self, overrides: &shell_win32::IconOverrideStore) {
        let target_px = self.dock_icon_target_px();
        let mut icons = std::collections::HashMap::new();
        for id in ["rune:downloads", "rune:trash"] {
            if let Some(path) = overrides.get(id)
                && let Ok(image) = shell_win32::load_custom_icon_from_path(path, target_px)
            {
                let (pixels, gpu, ok) = self.create_dock_gpu_icon(
                    image.width,
                    image.height,
                    image.to_straight_rgba(),
                );
                if ok {
                    icons.insert(id, (pixels, gpu));
                }
            }
        }
        *self.utility_icons.lock().unwrap_or_else(|e| e.into_inner()) = icons;
    }

    fn utility_icon(&self, id: &str) -> Option<(Pixels, MipmapIconHandle)> {
        self.utility_icons
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
    }

    pub(super) fn apply_ready_recycle_icon(
        &self,
        is_empty: bool,
        icon: Option<StraightIconRgba>,
        now: Instant,
    ) -> bool {
        let slot_lock = if is_empty {
            &self.recycle_empty
        } else {
            &self.recycle_full
        };
        let mut guard = slot_lock.lock().unwrap_or_else(|e| e.into_inner());
        let Some(slot) = guard.as_mut() else {
            return false;
        };
        let label = if is_empty {
            "recycle_bin(empty)"
        } else {
            "recycle_bin(full)"
        };
        apply_ready_special_slot(self, slot, icon, label, now)
    }

    pub(super) fn apply_ready_folder_icon(
        &self,
        key: String,
        icon: Option<StraightIconRgba>,
        now: Instant,
    ) -> bool {
        let mut guard = self
            .downloads_folder_icon
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some((cached_key, slot)) = guard.as_mut() else {
            return false;
        };
        if cached_key != &key {
            return false;
        }
        apply_ready_special_slot(self, slot, icon, &format!("downloads_folder({key})"), now)
    }

    /// Builds a localized [`DownloadsStackViewState`] caching the native Windows Downloads folder icon.
    pub fn build_downloads_stack_view(
        &self,
        enabled: bool,
        folder_path: Option<&Path>,
        locale: UiLocale,
    ) -> DownloadsStackViewState {
        if !enabled {
            return DownloadsStackViewState {
                enabled: false,
                locale,
                ..DownloadsStackViewState::default()
            };
        }
        let path_str = folder_path
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some((icon, gpu_icon)) = self.utility_icon("rune:downloads") {
            return DownloadsStackViewState {
                enabled,
                label: String::new(),
                folder_path: path_str,
                icon,
                gpu_icon,
                has_icon: true,
                locale,
            };
        }
        let target_px = self.dock_icon_target_px();
        let loader_opt = self.async_loader();
        let now = Instant::now();
        let mut guard = self
            .downloads_folder_icon
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (pixels, gpu_icon, has_icon) = match guard.as_mut() {
            Some((cached_path, slot)) if cached_path == &path_str => {
                let tier_changed = slot.target_px != target_px;
                let retry_due = slot.load_state == DockIconLoadState::Failed
                    && slot.next_retry.is_none_or(|due| now >= due);
                if tier_changed || retry_due {
                    if let (Some(loader), Some(fp)) = (&loader_opt, folder_path) {
                        let lookup =
                            loader.resolve_or_enqueue_folder(path_str.clone(), fp, target_px);
                        apply_lookup_to_existing_special(self, slot, lookup, target_px, tier_changed);
                    } else if tier_changed
                        && let Some(fp) = folder_path.filter(|p| p.exists())
                        && let Ok(icon) = extract_icon_from_path(fp, target_px)
                    {
                        let ok = self.update_dock_gpu_icon(
                            &slot.pixels,
                            &slot.gpu_icon,
                            icon.width,
                            icon.height,
                            icon.to_straight_rgba(),
                        );
                        slot.has_icon = ok;
                        slot.load_state = if ok {
                            DockIconLoadState::Resolved
                        } else {
                            DockIconLoadState::Failed
                        };
                        slot.target_px = target_px;
                    }
                }
                (slot.pixels.clone(), slot.gpu_icon.clone(), slot.has_icon)
            }
            _ => {
                let slot = build_folder_slot(
                    self,
                    loader_opt.as_deref(),
                    &path_str,
                    folder_path,
                    target_px,
                );
                let res = (slot.pixels.clone(), slot.gpu_icon.clone(), slot.has_icon);
                *guard = Some((path_str.clone(), slot));
                res
            }
        };
        DownloadsStackViewState {
            enabled: true,
            label: String::new(),
            folder_path: path_str,
            icon: pixels,
            gpu_icon,
            has_icon,
            locale,
        }
    }

    /// Builds a localized [`RecycleBinViewState`] using the DPI-tiered Recycle Bin icon.
    pub fn build_recycle_bin_view(
        &self,
        status: RecycleBinStatus,
        locale: UiLocale,
    ) -> RecycleBinViewState {
        if let Some((icon, gpu_icon)) = self.utility_icon("rune:trash") {
            return RecycleBinViewState {
                is_empty: status.is_empty,
                item_count: status.item_count,
                icon,
                gpu_icon,
                has_icon: true,
                locale,
            };
        }
        let target_px = self.dock_icon_target_px();
        let loader_opt = self.async_loader();
        let now = Instant::now();
        let slot = if status.is_empty {
            &self.recycle_empty
        } else {
            &self.recycle_full
        };
        let mut guard = slot.lock().unwrap_or_else(|e| e.into_inner());
        let (pixels, gpu_icon, has_icon) = match guard.as_mut() {
            Some(cached) => {
                let tier_changed = cached.target_px != target_px;
                let retry_due = cached.load_state == DockIconLoadState::Failed
                    && cached.next_retry.is_none_or(|due| now >= due);
                if tier_changed || retry_due {
                    if let Some(ref loader) = loader_opt {
                        let lookup =
                            loader.resolve_or_enqueue_recycle_bin(status.is_empty, target_px);
                        apply_lookup_to_existing_special(
                            self,
                            cached,
                            lookup,
                            target_px,
                            tier_changed,
                        );
                    } else if tier_changed {
                        let icon =
                            shell_win32::icons::dock_art::wastebasket(target_px, status.is_empty);
                        let ok = self.update_dock_gpu_icon(
                            &cached.pixels,
                            &cached.gpu_icon,
                            icon.width,
                            icon.height,
                            icon.to_straight_rgba(),
                        );
                        cached.has_icon = ok;
                        cached.load_state = if ok {
                            DockIconLoadState::Resolved
                        } else {
                            DockIconLoadState::Failed
                        };
                        cached.target_px = target_px;
                    }
                }
                (
                    cached.pixels.clone(),
                    cached.gpu_icon.clone(),
                    cached.has_icon,
                )
            }
            None => {
                let built =
                    build_recycle_slot(self, loader_opt.as_deref(), status.is_empty, target_px);
                let res = (built.pixels.clone(), built.gpu_icon.clone(), built.has_icon);
                *guard = Some(built);
                res
            }
        };

        RecycleBinViewState {
            is_empty: status.is_empty,
            item_count: status.item_count,
            icon: pixels,
            gpu_icon,
            has_icon,
            locale,
        }
    }
}
