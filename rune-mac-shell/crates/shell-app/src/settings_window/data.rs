use crate::state::ShellRuntime;
use shell_win32::icon_cache::DiskIconCache;

impl ShellRuntime {
    pub(in crate::state) fn tray_launchers(&self, paths: &[String]) -> Vec<(String, rune::Pixels)> {
        let mut cache = self
            .icon_store
            .tray_launchers
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !cache.iter().map(|(path, _)| path).eq(paths.iter()) {
            *cache = paths
                .iter()
                .filter_map(|path| {
                    let raw = shell_win32::extract_icon_for_shortcut(
                        None,
                        Some(std::path::Path::new(path)),
                        32,
                    )
                    .ok()?;
                    let icon = shell_win32::StraightIconRgba::from_premultiplied(&raw);
                    Some((
                        path.clone(),
                        rune::Pixels::from_rgba(icon.width, icon.height, icon.pixels),
                    ))
                })
                .collect();
        }
        cache.clone()
    }

    pub(super) fn clear_icon_cache(&self) -> Result<(), String> {
        if let Some(dir) = DiskIconCache::default_dir().filter(|p| p.is_dir()) {
            clear_cached_icons(&dir).map_err(|e| e.to_string())?;
        }
        self.icon_store
            .tray_launchers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.icon_store.invalidate_all_dock_icons();
        self.rebuild_and_push_dock_items();
        Ok(())
    }

    pub(super) fn clear_app_data(&self) -> Result<(), String> {
        use shell_win32::dock_store::launchpad_layout::{FILE_NAME, Layout};
        self.close_apps_launcher();
        let layout_path = self
            .stores.settings_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .path()
            .with_file_name(FILE_NAME);
        Layout::default()
            .save(&layout_path, 35)
            .map_err(|e| e.to_string())?;
        {
            let mut tray = self
                .stores.tray_layout_store
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            tray.set_config(Default::default());
            tray.save_sync().map_err(|e| e.to_string())?;
        }
        self.stores.recent_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear()
            .map_err(|e| e.to_string())?;
        self.stores.apps_recent_store
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear()
            .map_err(|e| e.to_string())?;
        {
            let mut overrides = self
                .stores.icon_override_store
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            for id in overrides.entries().keys().cloned().collect::<Vec<_>>() {
                overrides.remove_override(&id).map_err(|e| e.to_string())?;
            }
            self.icon_store.set_utility_icons(&overrides);
        }
        {
            let mut pins = self.stores.pin_store.lock().unwrap_or_else(|e| e.into_inner());
            for pin in pins.pins().to_vec() {
                if !shell_ui::is_virtual_apps_launcher_id(&pin.app_id) {
                    pins.unpin_app(&pin.app_id).map_err(|e| e.to_string())?;
                }
            }
        }
        self.sync_raw_apps_from_pins();
        self.clear_icon_cache()
    }
}

fn clear_cached_icons(dir: &std::path::Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "rgba")
            && path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            std::fs::remove_file(path)?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_icon_cache_only_removes_cache_keys_and_can_be_retried() {
        let dir = std::env::temp_dir().join(format!(
            "nanodock-cache-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let icon = dir.join("0123456789abcdef0123456789abcdef.rgba");
        let other = dir.join("personal.rgba");
        std::fs::write(&icon, b"test").unwrap();
        std::fs::write(&other, b"keep").unwrap();
        clear_cached_icons(&dir).unwrap();
        clear_cached_icons(&dir).unwrap();
        assert!(!icon.exists());
        assert_eq!(std::fs::read(&other).unwrap(), b"keep");
        std::fs::remove_file(other).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
