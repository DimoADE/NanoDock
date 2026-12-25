//! Host bridge wiring `shell-widgets` Workshop & DIY engine into `DesktopWidgetsController`
//! and `shell-ui::popover::gallery_workshop` via [`WidgetsHostBridge`].

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use nano_i18n::{AppUserError, UiLocale};
use shell_ui::popover::gallery_workshop::{
    CustomWidgetStatusView, WorkshopAction, WorkshopCatalogItemView, WorkshopPendingReview,
    WorkshopState, WorkshopSyncResult,
};
use shell_widget_ir::{WidgetCategory, WidgetSize, WidgetTree};
use shell_widgets::{
    DEFAULT_WORKSHOP_REGISTRY_URL, HostLogBuffer, SandboxEvalRequest, SwrNetService,
    WidgetCommand, WidgetKvStore, WorkshopCatalogEntry, WorkshopTemplateKind,
    bundled_workshop_catalog, compile_widget_source, create_starter_widget, delete_custom_widget,
    eval_widget_sandboxed, fetch_workshop_registry, fetch_workshop_script, inspect_widget_source,
    install_widget_source, is_builtin_widget_id, scan_custom_widgets,
};
use shell_win32::open_path_safely;

use crate::ui::WidgetGalleryTemplate;

use super::bridge::WidgetsHostBridge;
use super::controller::DesktopWidgetsController;
use super::layout_store::{ensure_builtin_scripts_seeded, script_path_for};
use super::scenes::sample_scene_telemetry_for_locale;
use super::smart_stack::{collect_cached_builtin_templates, evaluate_cached_preview_tree};

fn workshop_catalog_cache() -> &'static Mutex<Vec<WorkshopCatalogEntry>> {
    static CACHE: OnceLock<Mutex<Vec<WorkshopCatalogEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(bundled_workshop_catalog()))
}

fn catalog_views(scripts_dir: &Path, locale: UiLocale) -> Vec<WorkshopCatalogItemView> {
    let installed_ids: HashSet<String> = scan_custom_widgets(scripts_dir)
        .into_iter()
        .map(|e| e.widget_id)
        .collect();
    let entries = workshop_catalog_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let is_zh = locale.is_chinese();
    entries
        .into_iter()
        .map(|entry| {
            let name = if is_zh || entry.name_en.trim().is_empty() {
                entry.name.clone()
            } else {
                entry.name_en.clone()
            };
            let description = if is_zh || entry.description_en.trim().is_empty() {
                entry.description.clone()
            } else {
                entry.description_en.clone()
            };
            let sizes = entry
                .sizes
                .iter()
                .filter_map(|s| WidgetSize::from_str_id(s))
                .collect::<Vec<_>>();
            let installed = installed_ids.contains(&entry.id);
            WorkshopCatalogItemView {
                id: entry.id,
                name,
                description,
                author: entry.author,
                version: entry.version,
                permissions: entry.permissions,
                allow_domains: entry.allow_domains,
                sizes: if sizes.is_empty() {
                    vec![WidgetSize::Small, WidgetSize::Medium]
                } else {
                    sizes
                },
                installed,
                script_url: entry.script_url,
            }
        })
        .collect()
}

fn custom_status_views(scripts_dir: &Path, locale: UiLocale) -> Vec<CustomWidgetStatusView> {
    scan_custom_widgets(scripts_dir)
        .into_iter()
        .map(|entry| {
            let compile_error = entry.compile_errors.first().map(|e| {
                AppUserError::WorkshopCompileError {
                    line: e.line,
                    col: e.col,
                    message: e.message.clone(),
                }
                .localize(locale)
            });
            if let Some(m) = entry.manifest {
                CustomWidgetStatusView {
                    widget_id: entry.widget_id,
                    display_name: m.name,
                    description: m.description,
                    sizes: m.supported_sizes,
                    permissions: m.permissions,
                    compile_error,
                }
            } else {
                CustomWidgetStatusView {
                    widget_id: entry.widget_id.clone(),
                    display_name: entry.widget_id,
                    description: String::new(),
                    sizes: vec![WidgetSize::Small],
                    permissions: Vec::new(),
                    compile_error,
                }
            }
        })
        .collect()
}

/// Evaluates a preview tree for either a built-in widget or a custom disk `.rn` script.
pub(super) fn evaluate_preview_tree_with_disk(
    scripts_dir: &Path,
    widget_id: &str,
    size: WidgetSize,
    locale: UiLocale,
) -> Option<WidgetTree> {
    if is_builtin_widget_id(widget_id) {
        return evaluate_cached_preview_tree(widget_id, size, locale);
    }
    let path = script_path_for(scripts_dir, widget_id);
    let src = fs::read_to_string(&path).ok()?;
    let log_buf = HostLogBuffer::new(false);
    let compiled = compile_widget_source(
        &format!("{widget_id}.rn"),
        widget_id,
        &src,
        false,
        Some(&log_buf),
    )
    .ok()?;
    eval_widget_sandboxed(SandboxEvalRequest {
        compiled: &compiled,
        instance_id: 99_998,
        generation: 1,
        size,
        dev_mode: false,
        stress_once: None,
        telemetry: Arc::new(sample_scene_telemetry_for_locale(locale)),
        settings: Arc::new(BTreeMap::new()),
        kv_store: Arc::new(WidgetKvStore::in_memory()),
        net_service: Arc::new(SwrNetService::new_headless()),
        logs: log_buf,
        action_slot: None,
    })
    .tree
}

fn collect_all_preview_trees(
    scripts_dir: &Path,
    templates: &[WidgetGalleryTemplate],
    locale: UiLocale,
) -> BTreeMap<(String, WidgetSize), WidgetTree> {
    let mut trees = BTreeMap::new();
    for t in templates {
        for &size in &t.supported_sizes {
            if let Some(tree) =
                evaluate_preview_tree_with_disk(scripts_dir, &t.widget_id, size, locale)
            {
                trees.insert((t.widget_id.clone(), size), tree);
            }
        }
    }
    trees
}

fn review_workshop_source(
    src: &str,
    hint: &str,
    source_ref: &str,
    is_url: bool,
    locale: UiLocale,
) -> Result<WorkshopSyncResult, String> {
    let report = inspect_widget_source(src, hint).map_err(|errs| {
        let err = match (is_url, errs.first()) {
            (true, Some(e)) => AppUserError::WorkshopRemoteCompileFailedAt {
                line: e.line,
                col: e.col,
                message: e.message.clone(),
            },
            (true, None) => AppUserError::WorkshopRemoteCompileFailed,
            (false, Some(e)) => AppUserError::WorkshopPreflightFailedAt {
                line: e.line,
                col: e.col,
                message: e.message.clone(),
            },
            (false, None) => AppUserError::WorkshopPreflightFailed,
        };
        err.localize(locale)
    })?;
    Ok(WorkshopSyncResult {
        pending_review: Some(WorkshopPendingReview {
            widget_id: report.widget_id,
            display_name: report.manifest.name,
            author: report.manifest.author,
            description: report.manifest.description,
            permissions: report.manifest.permissions,
            allow_domains: report.manifest.allow_domains,
            source_ref: source_ref.to_owned(),
            is_url,
        }),
        notice: None,
        ..Default::default()
    })
}

fn resolve_catalog_script_source(catalog_id: &str, locale: UiLocale) -> Result<String, String> {
    let entry = workshop_catalog_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|e| e.id == catalog_id)
        .cloned()
        .ok_or_else(|| {
            AppUserError::WorkshopCatalogItemNotFound(catalog_id.to_owned()).localize(locale)
        })?;
    if let Some(bundled) = entry.bundled_source.filter(|s| !s.trim().is_empty()) {
        return Ok(bundled);
    }
    if !entry.script_url.trim().is_empty() {
        return fetch_workshop_script(&entry.script_url);
    }
    Err(AppUserError::WorkshopCatalogMissingScriptUrl(catalog_id.to_owned()).localize(locale))
}

impl DesktopWidgetsController {
    /// Merges the built-in widget templates with valid user-authored `.rn` widgets on disk.
    pub(super) fn collect_merged_templates(&self, locale: UiLocale) -> Vec<WidgetGalleryTemplate> {
        let mut templates = collect_cached_builtin_templates(locale);
        for disk in scan_custom_widgets(&self.scripts_dir) {
            let Some(manifest) = disk.manifest else {
                continue;
            };
            let sizes = if manifest.supported_sizes.is_empty() {
                vec![WidgetSize::Small, WidgetSize::Medium]
            } else {
                manifest.supported_sizes.clone()
            };
            let default_size = sizes.first().copied().unwrap_or(WidgetSize::Small);
            templates.push(WidgetGalleryTemplate {
                widget_id: disk.widget_id,
                display_name: manifest.name,
                description: manifest.description,
                category: if manifest.category == WidgetCategory::Utilities {
                    WidgetCategory::Utilities
                } else {
                    manifest.category
                },
                supported_sizes: sizes,
                default_size,
                builtin: false,
            });
        }
        templates
    }

    /// Builds the initial [`WorkshopState`] snapshot and binds live host callbacks for `Gallery`.
    pub(super) fn build_workshop_state(
        &self,
        bridge: &Arc<dyn WidgetsHostBridge>,
    ) -> WorkshopState {
        let locale = bridge.locale();
        let weak_ctrl = Weak::clone(&self.self_weak);
        let weak_bridge = Arc::downgrade(bridge);
        WorkshopState {
            active: false,
            dev_mode: self.dev_mode,
            custom_widgets: custom_status_views(&self.scripts_dir, locale),
            catalog: catalog_views(&self.scripts_dir, locale),
            pending_review: None,
            notice: None,
            diy_name_input: Default::default(),
            url_input: Default::default(),
            on_action: Some(Arc::new(move |action| {
                let b = weak_bridge
                    .upgrade()
                    .ok_or_else(|| AppUserError::WorkshopRuntimeClosed.localize(locale))?;
                let widgets = weak_ctrl.upgrade().ok_or_else(|| {
                    AppUserError::WorkshopControllerUninitialized.localize(b.locale())
                })?;
                let mut ctrl = widgets.lock().unwrap_or_else(|e| e.into_inner());
                ctrl.handle_workshop_action(action, b.as_ref())
            })),
        }
    }

    fn full_workshop_sync(&self, locale: UiLocale, notice: Option<String>) -> WorkshopSyncResult {
        let templates = self.collect_merged_templates(locale);
        let trees = collect_all_preview_trees(&self.scripts_dir, &templates, locale);
        WorkshopSyncResult {
            templates: Some(templates),
            trees: Some(trees),
            custom_widgets: Some(custom_status_views(&self.scripts_dir, locale)),
            catalog: Some(catalog_views(&self.scripts_dir, locale)),
            pending_review: None,
            clear_review: true,
            dev_mode: Some(self.dev_mode),
            notice,
        }
    }

    fn create_starter_workshop_widget(
        &self,
        template_index: usize,
        custom_name: &str,
        locale: UiLocale,
    ) -> Result<WorkshopSyncResult, String> {
        let kind = WorkshopTemplateKind::ALL
            .get(template_index)
            .copied()
            .unwrap_or(WorkshopTemplateKind::Counter);
        let name_opt = (!custom_name.trim().is_empty()).then_some(custom_name);
        let created = create_starter_widget(&self.scripts_dir, kind, None, name_opt)?;
        if let Some(h) = &self.runtime_handle {
            h.send(WidgetCommand::ForceReloadAll);
        }
        let path = created.script_path.clone();
        std::thread::spawn(move || {
            let _ = open_path_safely(&path);
        });
        let msg = AppUserError::WorkshopStarterCreated(created.widget_id).localize(locale);
        Ok(self.full_workshop_sync(locale, Some(msg)))
    }

    fn confirm_install_workshop_widget(
        &self,
        source_ref: &str,
        is_url: bool,
        locale: UiLocale,
    ) -> Result<WorkshopSyncResult, String> {
        let (src, preferred_id) = if is_url {
            (fetch_workshop_script(source_ref)?, None)
        } else {
            (
                resolve_catalog_script_source(source_ref, locale)?,
                Some(source_ref),
            )
        };
        let installed = install_widget_source(&self.scripts_dir, &src, preferred_id, true)?;
        if let Some(h) = &self.runtime_handle {
            h.send(WidgetCommand::ForceReloadAll);
        }
        let msg = AppUserError::WorkshopInstalled(installed.widget_id).localize(locale);
        Ok(self.full_workshop_sync(locale, Some(msg)))
    }

    fn handle_workshop_action(
        &mut self,
        action: WorkshopAction,
        bridge: &dyn WidgetsHostBridge,
    ) -> Result<WorkshopSyncResult, String> {
        let locale = bridge.locale();
        match action {
            WorkshopAction::CreateStarter {
                template_index,
                custom_name,
            } => self.create_starter_workshop_widget(template_index, &custom_name, locale),
            WorkshopAction::ReviewCatalogItem { catalog_id } => {
                let src = resolve_catalog_script_source(&catalog_id, locale)?;
                review_workshop_source(&src, &catalog_id, &catalog_id, false, locale)
            }
            WorkshopAction::ReviewUrl { url } => {
                let src = fetch_workshop_script(&url)?;
                let hint = url
                    .rsplit('/')
                    .next()
                    .unwrap_or("diy_remote")
                    .split('?')
                    .next()
                    .unwrap_or("diy_remote");
                review_workshop_source(&src, hint, &url, true, locale)
            }
            WorkshopAction::ConfirmInstall { source_ref, is_url } => {
                self.confirm_install_workshop_widget(&source_ref, is_url, locale)
            }
            WorkshopAction::DeleteCustom { widget_id } => {
                self.unmount_all_instances_of_widget(&widget_id, bridge);
                delete_custom_widget(&self.scripts_dir, &widget_id)?;
                let msg = AppUserError::WorkshopDeleted(widget_id).localize(locale);
                Ok(self.full_workshop_sync(locale, Some(msg)))
            }
            WorkshopAction::EditCustom { widget_id } => {
                let path = script_path_for(&self.scripts_dir, &widget_id);
                if !path.is_file() {
                    return Err(
                        AppUserError::WorkshopScriptNotFound(path.display().to_string())
                            .localize(locale),
                    );
                }
                std::thread::spawn(move || {
                    let _ = open_path_safely(&path);
                });
                Ok(WorkshopSyncResult {
                    notice: Some(AppUserError::WorkshopOpenedForEdit(widget_id).localize(locale)),
                    ..Default::default()
                })
            }
            WorkshopAction::OpenScriptsFolder => {
                let dir = self.scripts_dir.clone();
                ensure_builtin_scripts_seeded(&dir);
                if !bridge.files_enabled() || !bridge.open_files(dir.clone()) {
                    std::thread::spawn(move || {
                        let _ = open_path_safely(&dir);
                    });
                }
                Ok(WorkshopSyncResult {
                    notice: Some(AppUserError::WorkshopScriptsFolderOpened.localize(locale)),
                    ..Default::default()
                })
            }
            WorkshopAction::RefreshCatalog { remote } => {
                let note = if remote {
                    let (entries, warn) = fetch_workshop_registry(DEFAULT_WORKSHOP_REGISTRY_URL);
                    *workshop_catalog_cache()
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = entries;
                    warn.or_else(|| Some(AppUserError::WorkshopCatalogSynced.localize(locale)))
                } else {
                    Some(AppUserError::WorkshopLocalScriptsRefreshed.localize(locale))
                };
                if let Some(h) = &self.runtime_handle {
                    h.send(WidgetCommand::ForceReloadAll);
                }
                Ok(self.full_workshop_sync(locale, note))
            }
            WorkshopAction::ToggleDevMode => {
                let next = !self.dev_mode;
                self.set_dev_mode(next, bridge);
                Ok(WorkshopSyncResult {
                    dev_mode: Some(next),
                    notice: Some(
                        if next {
                            AppUserError::WorkshopDevModeEnabled
                        } else {
                            AppUserError::WorkshopDevModeDisabled
                        }
                        .localize(locale),
                    ),
                    ..Default::default()
                })
            }
        }
    }

    fn unmount_all_instances_of_widget(
        &mut self,
        widget_id: &str,
        bridge: &dyn WidgetsHostBridge,
    ) {
        let mut removed_ids = Vec::new();
        for card in &mut self.layout.cards {
            card.entries.retain(|entry| {
                if entry.widget_id == widget_id {
                    removed_ids.push(entry.instance_id);
                    false
                } else {
                    true
                }
            });
        }
        self.layout.cards.retain(|c| !c.entries.is_empty());
        self.layout.accessory_slots.retain(|slot| {
            if slot.widget_id == widget_id {
                removed_ids.push(slot.instance_id);
                false
            } else {
                true
            }
        });
        if !removed_ids.is_empty() {
            if let Some(h) = &self.runtime_handle {
                for id in removed_ids {
                    h.send(WidgetCommand::Unmount(id));
                }
            }
            self.rebuild_views_from_layout();
            self.persist_layout();
            self.sync_runtime_summary(bridge);
            self.sync_ui_and_surface();
        }
    }
}
