//! Wave 2 Module 1 (FS) host integration for `FilesWindowController`:
//! - Windows Credential Manager adapter (`CallbackCredentialStore` + `WindowsCredentialVault`)
//! - Incremental IOCP delta patching (`DirDeltaApplied`) & offline SMB error banner / retry
//! - Encrypted archive password unlock & writable archive add / rename / delete
//! - Symlink target resolution, "Open Link Target Location", and symlink creation
//! - Remote server connections (`WebDAV` / `FTP` / `FTPS` / `SFTP`), MTP portable devices,
//!   color tags, Git/SVN VCS status overlays, and VFS OS-Shell path safety guards.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use nano_i18n::UiLocale;
use shell_files::archive::is_archive_writable;
use shell_files::fs_listing::{CompiledFilter, sort_entries_adaptive};
use shell_files::remote::{CallbackCredentialStore, RemoteCredentialStore, RemoteSecret};
use shell_files::{
    ArchiveUri, BrowseLocation, DirDeltaBatch, DirDeltaOp, FileTagDef, FilesEngine, FilesEvent,
    PortableUri, RemoteConnectionProfile, RemoteProtocol, RemoteUri, TagColor, VcsFileStatus,
    VolumeInfo,
};
use shell_ui::i18n::files::files_strings;
use shell_win32::foundation::credentials::WindowsCredentialVault;

use crate::ui::{
    FilesDialogState, FilesFileOpAction, FilesLoadErrorBanner, FilesNavAction, FilesRemoteProtocol,
    FilesSidebarEntry, FilesSidebarIcon, FilesSidebarSectionKind, FilesTagColor, FilesTagDef,
    NanoFilesState,
};

use super::controller::FilesWindowController;
use super::mapping::build_sidebar_entries;
use super::routing::to_engine_sort;
use super::transfer_sync::PendingSelect;
use super::workspace::normalize_win_path_key;

/// Internal sidebar navigation URI prefix for saved remote server profiles.
pub(super) const REMOTE_LOCATION_PREFIX: &str = "nanofiles:remote/";
const REMOTE_CRED_TARGET_PREFIX: &str = "NanoDock:NanoFiles:Remote:";

/// Builds a Windows Credential Manager / DPAPI-backed [`RemoteCredentialStore`] adapter for
/// `FilesEngine::set_remote_credential_store`.
#[must_use]
pub(super) fn build_windows_credential_store() -> Arc<dyn RemoteCredentialStore> {
    Arc::new(CallbackCredentialStore::new(
        |profile_id| {
            let target = format!("{REMOTE_CRED_TARGET_PREFIX}{profile_id}");
            WindowsCredentialVault::read_generic(&target)
                .map(|opt| opt.map(RemoteSecret::new))
                .map_err(|err| io::Error::other(err.to_string()))
        },
        |profile_id, secret| {
            let target = format!("{REMOTE_CRED_TARGET_PREFIX}{profile_id}");
            WindowsCredentialVault::write_generic(&target, "nanofiles", secret.as_str())
                .map_err(|err| io::Error::other(err.to_string()))
        },
        |profile_id| {
            let target = format!("{REMOTE_CRED_TARGET_PREFIX}{profile_id}");
            WindowsCredentialVault::delete_generic(&target)
                .map_err(|err| io::Error::other(err.to_string()))
        },
    ))
}

/// Converts `shell-files` tag definitions into localized UI [`FilesTagDef`] rows.
#[must_use]
pub(super) fn map_tag_defs(defs: &[FileTagDef], locale: UiLocale) -> Vec<FilesTagDef> {
    let s = files_strings(locale);
    defs.iter()
        .map(|def| {
            let color = match def.color {
                TagColor::Red => FilesTagColor::Red,
                TagColor::Orange => FilesTagColor::Orange,
                TagColor::Yellow => FilesTagColor::Yellow,
                TagColor::Green => FilesTagColor::Green,
                TagColor::Blue => FilesTagColor::Blue,
                TagColor::Purple => FilesTagColor::Purple,
                TagColor::Gray => FilesTagColor::Gray,
            };
            let localized_name = if def.id.eq_ignore_ascii_case("red") {
                s.tag_red
            } else if def.id.eq_ignore_ascii_case("orange") {
                s.tag_orange
            } else if def.id.eq_ignore_ascii_case("yellow") {
                s.tag_yellow
            } else if def.id.eq_ignore_ascii_case("green") {
                s.tag_green
            } else if def.id.eq_ignore_ascii_case("blue") {
                s.tag_blue
            } else if def.id.eq_ignore_ascii_case("purple") {
                s.tag_purple
            } else if def.id.eq_ignore_ascii_case("gray") {
                s.tag_gray
            } else {
                def.name.as_str()
            };
            FilesTagDef {
                id: def.id.clone(),
                name: localized_name.to_owned(),
                color,
            }
        })
        .collect()
}

fn to_engine_protocol(protocol: FilesRemoteProtocol) -> RemoteProtocol {
    match protocol {
        FilesRemoteProtocol::WebDav => RemoteProtocol::WebDav,
        FilesRemoteProtocol::Ftp => RemoteProtocol::Ftp,
        FilesRemoteProtocol::Ftps => RemoteProtocol::Ftps,
        FilesRemoteProtocol::Sftp => RemoteProtocol::Sftp,
    }
}

fn protocol_badge_label(protocol: RemoteProtocol) -> &'static str {
    match protocol {
        RemoteProtocol::WebDav => "WebDAV",
        RemoteProtocol::Ftp => "FTP",
        RemoteProtocol::Ftps => "FTPS",
        RemoteProtocol::Sftp => "SFTP",
    }
}

fn make_remote_profile_id(
    protocol: RemoteProtocol,
    host: &str,
    port: u16,
    username: &str,
) -> String {
    let clean_host: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    if username.is_empty() {
        format!("{}-{clean_host}-{port}", protocol.scheme())
    } else {
        let clean_user: String = username
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        format!("{}-{clean_user}-{clean_host}-{port}", protocol.scheme())
    }
}

fn extract_archive_inner_path(archive_path: &Path, entry_path: &Path) -> Option<String> {
    if let Some(uri) = ArchiveUri::parse_penetration_path(entry_path)
        && normalize_win_path_key(&uri.archive_path) == normalize_win_path_key(archive_path)
        && !uri.inner_path.is_empty()
    {
        return Some(uri.inner_path);
    }
    let rel = entry_path.strip_prefix(archive_path).ok()?;
    let normalized = rel
        .to_string_lossy()
        .replace('\\', "/")
        .trim_matches('/')
        .to_owned();
    (!normalized.is_empty()).then_some(normalized)
}

impl FilesWindowController {
    /// Wires Windows Credential Vault, initial remote/tag metadata, and MTP discovery on a newly
    /// started [`FilesEngine`].
    pub(super) fn init_engine_fs_v2(&mut self, engine: &mut FilesEngine) {
        engine.set_remote_credential_store(build_windows_credential_store());
        engine.refresh_portable_devices();
        self.remote_connections = engine.remote_connections();
        self.tag_defs = engine.tag_defs();
    }

    /// Builds the full sidebar item list merging known folders, local/WSL/MTP volumes, custom
    /// bookmarks, and saved remote server connections.
    pub(super) fn build_full_sidebar_entries(&self) -> Vec<FilesSidebarEntry> {
        let mut combined_volumes: Vec<VolumeInfo> = self.volumes.clone();
        let mut seen_ids: HashSet<String> =
            combined_volumes.iter().map(|v| v.id.clone()).collect();
        for dev in &self.portable_devices {
            if seen_ids.insert(dev.id.clone()) {
                combined_volumes.push(dev.clone());
            }
        }
        let mut items = build_sidebar_entries(
            &self.known_folders,
            &combined_volumes,
            &self.prefs.custom_bookmarks,
            self.locale,
        );
        for profile in &self.remote_connections {
            items.push(FilesSidebarEntry {
                id: format!("remote-{}", profile.id),
                path: format!("{REMOTE_LOCATION_PREFIX}{}", profile.id),
                label: profile.name.clone(),
                icon: FilesSidebarIcon::RemoteServer,
                section: FilesSidebarSectionKind::Network,
                badge: Some(protocol_badge_label(profile.protocol).to_owned()),
                disk_usage: None,
            });
        }
        items
    }

    /// Returns `true` only when `path` is safe to pass directly to native Windows Shell APIs
    /// (`IContextMenu`, `SHMultiFileProperties`, `ShellExecuteExW`, OLE file transfer).
    pub(super) fn is_path_os_shell_safe(&self, path: &Path) -> bool {
        let raw = path.to_string_lossy();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return false;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("nanofiles:")
            || lower.starts_with("shell:")
            || lower.starts_with("webdav://")
            || lower.starts_with("ftp://")
            || lower.starts_with("ftps://")
            || lower.starts_with("sftp://")
            || lower.starts_with("mtp://")
            || lower.starts_with("search:")
        {
            return false;
        }
        if let Some(tab) = self.panes[self.active_pane].current()
            && !tab.location.is_os_shell_safe()
            && !matches!(
                tab.location,
                BrowseLocation::Home | BrowseLocation::SearchResults { .. } | BrowseLocation::TagFilter { .. }
            )
        {
            return false;
        }
        BrowseLocation::from_user_path(path.to_path_buf(), false).is_os_shell_safe()
    }

    /// Handles Module 1 (FS) events emitted by [`FilesEngine`].
    pub(super) fn handle_fs_v2_event(
        &mut self,
        event: FilesEvent,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        match event {
            FilesEvent::DirDeltaApplied(batch) => {
                self.apply_dir_delta_batch(batch, state, self_weak);
            }
            FilesEvent::ArchivePasswordRequired {
                generation,
                uri,
                reason,
            } => {
                self.clear_loading_for_generation(generation, state);
                state.dialog = FilesDialogState::ArchivePassword {
                    archive_path: uri.archive_path.to_string_lossy().into_owned(),
                    inner_path: uri.inner_path,
                    reason,
                };
                state.sync_dialog_edits();
            }
            FilesEvent::VcsStatusesUpdated {
                dir,
                statuses,
                summary,
            } => {
                self.apply_vcs_statuses(&dir, &statuses, summary.map(|s| s.branch), state);
            }
            FilesEvent::TagsUpdated { tags } => {
                self.tag_defs = tags;
                state.tag_defs = map_tag_defs(&self.tag_defs, self.locale);
                self.refresh_entry_tags_in_open_tabs(state);
            }
            FilesEvent::RemoteConnectionsUpdated(profiles) => {
                self.remote_connections = profiles;
                state.sidebar_items = self.build_full_sidebar_entries();
            }
            FilesEvent::PortableDevicesUpdated(devices) => {
                self.portable_devices = devices;
                state.sidebar_items = self.build_full_sidebar_entries();
            }
            _ => {}
        }
    }

    /// Records a directory load failure (`FilesEvent::DirLoadError`) as a readable inline banner
    /// with optional offline host metadata for one-click retry (`FS-P0-03`).
    pub(super) fn record_dir_load_error(
        &mut self,
        generation: u64,
        location: BrowseLocation,
        error: String,
        state: &mut NanoFilesState,
    ) {
        if self
            .pending_open
            .as_ref()
            .is_some_and(|r| r.generation == generation)
        {
            self.reject_shell_folder();
            return;
        }
        let host = match &location {
            BrowseLocation::Local(p) => shell_files::win_shell::extract_unc_host(p),
            BrowseLocation::Remote(uri) => Some(uri.host.clone()),
            _ => None,
        };
        let lower_err = error.to_ascii_lowercase();
        let is_network_offline = host.is_some()
            || matches!(location, BrowseLocation::Network | BrowseLocation::Remote(_))
            || lower_err.contains("offline")
            || lower_err.contains("unreachable")
            || lower_err.contains("timed out")
            || lower_err.contains("timeout");
        let banner = FilesLoadErrorBanner {
            location: location.to_string(),
            host,
            message: error,
            is_network_offline,
        };
        self.maybe_show_acl_takeover_banner(&location, &banner.message, state);
        for pane_idx in 0..self.panes.len() {
            if let Some(tab) = self.panes[pane_idx].current_mut()
                && tab.generation == generation
            {
                tab.loading = false;
                tab.is_streaming_partial = false;
                tab.load_error = Some(banner.clone());
                self.sync_pane_into_ui(pane_idx, state);
            }
        }
    }

    /// Applies an incremental IOCP [`DirDeltaBatch`] directly onto matching open tabs without
    /// triggering a full directory rescan or list flicker (`FS-P1-02`).
    pub(super) fn apply_dir_delta_batch(
        &mut self,
        batch: DirDeltaBatch,
        state: &mut NanoFilesState,
        self_weak: &Weak<Mutex<Self>>,
    ) {
        if batch.requires_rescan {
            self.apply_directory_changes(&[batch.dir], false, state, self_weak, false);
            return;
        }
        let dir_key = normalize_win_path_key(&batch.dir);
        if dir_key.is_empty() {
            return;
        }
        let sort = to_engine_sort(self.sort_field, self.sort_dir, self.folders_first);
        let filter = self.current_filter();
        let compiled = CompiledFilter::new(&filter);
        let mut dirty_tabs = Vec::new();

        for (pane_idx, pane) in self.panes.iter_mut().enumerate() {
            for (tab_idx, tab) in pane.tabs.iter_mut().enumerate() {
                if tab
                    .location
                    .local_path()
                    .is_some_and(|p| normalize_win_path_key(p) == dir_key)
                {
                    if apply_delta_ops_to_vec(&mut tab.raw_entries, &batch.ops, &compiled) {
                        sort_entries_adaptive(&mut tab.raw_entries, sort);
                        let _ = tab.reconcile_selection(None, false);
                        dirty_tabs.push((pane_idx, tab_idx));
                    }
                    continue;
                }
                if let Some(children) = tab.expanded_children.get_mut(&batch.dir)
                    && apply_delta_ops_to_vec(children, &batch.ops, &compiled)
                {
                    sort_entries_adaptive(children, sort);
                    dirty_tabs.push((pane_idx, tab_idx));
                }
            }
        }

        for (pane_idx, tab_idx) in dirty_tabs {
            self.sync_pane_tab_into_ui(pane_idx, tab_idx, state);
        }
    }

    fn apply_vcs_statuses(
        &mut self,
        dir: &Path,
        statuses: &HashMap<PathBuf, VcsFileStatus>,
        branch: Option<String>,
        state: &mut NanoFilesState,
    ) {
        let dir_key = normalize_win_path_key(dir);
        if dir_key.is_empty() {
            return;
        }
        let normalized_map: HashMap<String, VcsFileStatus> = statuses
            .iter()
            .map(|(p, &st)| (normalize_win_path_key(p), st))
            .collect();
        let mut dirty_tabs = Vec::new();

        for (pane_idx, pane) in self.panes.iter_mut().enumerate() {
            for (tab_idx, tab) in pane.tabs.iter_mut().enumerate() {
                if !tab
                    .location
                    .local_path()
                    .is_some_and(|p| normalize_win_path_key(p) == dir_key)
                {
                    continue;
                }
                tab.vcs_branch.clone_from(&branch);
                for entry in &mut tab.raw_entries {
                    let key = normalize_win_path_key(&entry.path);
                    entry.vcs_status = normalized_map
                        .get(&key)
                        .copied()
                        .unwrap_or(VcsFileStatus::None);
                }
                dirty_tabs.push((pane_idx, tab_idx));
            }
        }

        for (pane_idx, tab_idx) in dirty_tabs {
            self.sync_pane_tab_into_ui(pane_idx, tab_idx, state);
        }
    }

    fn refresh_entry_tags_in_open_tabs(&mut self, state: &mut NanoFilesState) {
        let mut needs_tag_filter_reload = false;
        let mut dirty_tabs = Vec::new();
        if let Some(eng) = self.engine.as_ref() {
            for (pane_idx, pane) in self.panes.iter_mut().enumerate() {
                for (tab_idx, tab) in pane.tabs.iter_mut().enumerate() {
                    if matches!(tab.location, BrowseLocation::TagFilter { .. }) {
                        needs_tag_filter_reload = true;
                        continue;
                    }
                    let mut changed = false;
                    for entry in &mut tab.raw_entries {
                        let next_tags = eng.file_tags_for_path(&entry.path);
                        if entry.tags != next_tags {
                            entry.tags = next_tags;
                            changed = true;
                        }
                    }
                    if changed {
                        dirty_tabs.push((pane_idx, tab_idx));
                    }
                }
            }
        }
        for (pane_idx, tab_idx) in dirty_tabs {
            self.sync_pane_tab_into_ui(pane_idx, tab_idx, state);
        }
        if needs_tag_filter_reload {
            self.reload_active_pane(self.active_pane);
        }
    }

    /// Resolves remote server (`nanofiles:remote/<id>`, `webdav://`, `ftp://`, `ftps://`, `sftp://`)
    /// and portable device (`mtp://`) URIs into typed [`BrowseLocation`] values.
    pub(super) fn resolve_special_navigation(&self, raw_path: &str) -> Option<BrowseLocation> {
        let trimmed = raw_path.trim();
        if let Some(rest) = trimmed
            .get(..REMOTE_LOCATION_PREFIX.len())
            .filter(|p| p.eq_ignore_ascii_case(REMOTE_LOCATION_PREFIX))
            .map(|_| trimmed[REMOTE_LOCATION_PREFIX.len()..].trim())
            && !rest.is_empty()
            && let Some(profile) = self.remote_connections.iter().find(|p| p.id == rest)
        {
            return Some(BrowseLocation::Remote(RemoteUri::new(
                profile.id.clone(),
                profile.protocol,
                profile.host.clone(),
                profile.port,
                profile.root_path.clone(),
            )));
        }

        if let Some((scheme, rest)) = trimmed.split_once("://") {
            if scheme.eq_ignore_ascii_case("mtp") {
                return self.resolve_portable_uri(rest);
            }
            let protocol = if scheme.eq_ignore_ascii_case("webdav") {
                Some(RemoteProtocol::WebDav)
            } else if scheme.eq_ignore_ascii_case("ftp") {
                Some(RemoteProtocol::Ftp)
            } else if scheme.eq_ignore_ascii_case("ftps") {
                Some(RemoteProtocol::Ftps)
            } else if scheme.eq_ignore_ascii_case("sftp") {
                Some(RemoteProtocol::Sftp)
            } else {
                None
            };
            if let Some(proto) = protocol {
                let (authority, path_part) = match rest.find('/') {
                    Some(idx) => (&rest[..idx], &rest[idx..]),
                    None => (rest, "/"),
                };
                let (host, port) = match authority.rsplit_once(':') {
                    Some((h, p_str)) => match p_str.parse::<u16>() {
                        Ok(port) => (h, port),
                        Err(_) => (authority, proto.default_port()),
                    },
                    None => (authority, proto.default_port()),
                };
                let conn_id = self
                    .remote_connections
                    .iter()
                    .find(|p| {
                        p.protocol == proto
                            && p.host.eq_ignore_ascii_case(host)
                            && p.port == port
                    })
                    .map(|p| p.id.clone())
                    .or_else(|| {
                        self.panes[self.active_pane].current().and_then(|t| match &t.location {
                            BrowseLocation::Remote(u)
                                if u.protocol == proto && u.host.eq_ignore_ascii_case(host) =>
                            {
                                Some(u.connection_id.clone())
                            }
                            _ => None,
                        })
                    })
                    .unwrap_or_else(|| make_remote_profile_id(proto, host, port, ""));
                return Some(BrowseLocation::Remote(RemoteUri::new(
                    conn_id, proto, host, port, path_part,
                )));
            }
        }
        None
    }

    fn resolve_portable_uri(&self, rest: &str) -> Option<BrowseLocation> {
        let (dev_segment, rel_path) = match rest.find('/') {
            Some(idx) => (&rest[..idx], &rest[idx..]),
            None => (rest, "/"),
        };
        if let Some(dev) = self.portable_devices.iter().find(|d| {
            d.id.eq_ignore_ascii_case(dev_segment)
                || d.label.eq_ignore_ascii_case(dev_segment)
                || d.path
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&format!("mtp://{rest}"))
        }) {
            return Some(BrowseLocation::Portable(PortableUri::device_root(
                dev.id.clone(),
                dev.label.clone(),
            )));
        }
        if let Some(tab) = self.panes[self.active_pane].current()
            && let BrowseLocation::Portable(cur) = &tab.location
        {
            let target_id = tab
                .raw_entries
                .iter()
                .find(|e| e.path.to_string_lossy().eq_ignore_ascii_case(&format!("mtp://{rest}")))
                .map(|e| e.id.clone())
                .unwrap_or_else(|| "DEVICE".to_owned());
            return Some(BrowseLocation::Portable(PortableUri {
                device_id: cur.device_id.clone(),
                device_name: cur.device_name.clone(),
                object_id: target_id,
                display_path: rel_path.to_owned(),
            }));
        }
        None
    }

    /// Handles FS v2 navigation actions (`RetryOfflineHost`, `UnlockArchive`, `SaveRemoteConnection`,
    /// `RemoveRemoteConnection`). Returns `true` if handled.
    pub(super) fn handle_fs_v2_nav_action(
        &mut self,
        action: &FilesNavAction,
        state: &mut NanoFilesState,
    ) -> bool {
        match action {
            FilesNavAction::RetryOfflineHost { pane, host } => {
                if let (Some(h), Some(eng)) = (host.as_deref(), self.engine.as_mut()) {
                    eng.retry_offline_host(h);
                }
                let idx = (*pane).min(self.panes.len() - 1);
                if let Some(tab) = self.panes[idx].current_mut() {
                    tab.load_error = None;
                }
                self.reload_active_pane(idx);
                self.sync_pane_into_ui(idx, state);
                true
            }
            FilesNavAction::UnlockArchive {
                pane,
                archive_path,
                inner_path,
                password,
            } => {
                let idx = (*pane).min(self.panes.len() - 1);
                let uri = ArchiveUri::new(PathBuf::from(archive_path), inner_path);
                let sort = to_engine_sort(self.sort_field, self.sort_dir, self.folders_first);
                let filter = self.current_filter();
                let gen_id = self
                    .engine
                    .as_mut()
                    .map_or(0, |eng| eng.unlock_archive(uri.clone(), password.clone(), sort, filter));
                if let Some(tab) = self.panes[idx].current_mut() {
                    tab.location = BrowseLocation::Archive(uri);
                    tab.generation = gen_id;
                    tab.loading = gen_id != 0;
                    tab.load_error = None;
                }
                self.sync_pane_into_ui(idx, state);
                true
            }
            FilesNavAction::SaveRemoteConnection {
                name,
                protocol,
                host,
                port,
                username,
                password,
                root_path,
                allow_insecure_plaintext,
            } => {
                let proto = to_engine_protocol(*protocol);
                let id = make_remote_profile_id(proto, host, *port, username);
                let profile = RemoteConnectionProfile {
                    id: id.clone(),
                    name: name.clone(),
                    protocol: proto,
                    host: host.clone(),
                    port: *port,
                    username: username.clone(),
                    root_path: root_path.clone(),
                    allow_insecure_plaintext: *allow_insecure_plaintext,
                    host_fingerprint: None,
                };
                let secret = (!password.is_empty()).then(|| RemoteSecret::new(password.clone()));
                if let Some(eng) = self.engine.as_mut() {
                    if let Err(err) = eng.save_remote_connection(profile.clone(), secret) {
                        eprintln!("[feat-files] save_remote_connection failed: {err}");
                        return true;
                    }
                    self.remote_connections = eng.remote_connections();
                } else {
                    self.remote_connections.retain(|p| p.id != id);
                    self.remote_connections.push(profile.clone());
                }
                state.sidebar_items = self.build_full_sidebar_entries();
                let pane = self.active_pane;
                let loc = BrowseLocation::Remote(RemoteUri::new(
                    profile.id,
                    profile.protocol,
                    profile.host,
                    profile.port,
                    profile.root_path,
                ));
                self.navigate_pane_internal(pane, loc, true);
                self.sync_pane_into_ui(pane, state);
                true
            }
            FilesNavAction::RemoveRemoteConnection(connection_id) => {
                if let Some(eng) = self.engine.as_mut() {
                    if let Err(err) = eng.remove_remote_connection(connection_id) {
                        eprintln!("[feat-files] remove_remote_connection failed: {err}");
                    }
                    self.remote_connections = eng.remote_connections();
                } else {
                    self.remote_connections.retain(|p| &p.id != connection_id);
                }
                state.sidebar_items = self.build_full_sidebar_entries();
                true
            }
            _ => false,
        }
    }

    /// Handles FS v2 file-op actions (`ToggleFileTag`, `OpenCreateSymlink`, `SubmitCreateSymlink`).
    pub(super) fn handle_fs_v2_file_op_action(
        &mut self,
        action: &FilesFileOpAction,
        state: &mut NanoFilesState,
    ) -> bool {
        match action {
            FilesFileOpAction::ToggleFileTag { paths, tag_id } => {
                self.toggle_file_tag(paths, tag_id, state);
                true
            }
            FilesFileOpAction::OpenCreateSymlink {
                parent_dir,
                target_hint,
            } => {
                let is_dir = target_hint
                    .as_deref()
                    .is_some_and(|p| Path::new(p).is_dir());
                state.dialog = FilesDialogState::CreateSymlink {
                    parent_dir: parent_dir.clone(),
                    is_dir,
                };
                state.sync_dialog_edits();
                if let Some(hint) = target_hint {
                    state.symlink_target_edit = rune::TextEdit::new(hint.clone());
                    if let Some(base) = Path::new(hint).file_name().and_then(|n| n.to_str()) {
                        state.symlink_name_edit = rune::TextEdit::new(format!("{base}-link"));
                    }
                }
                true
            }
            FilesFileOpAction::SubmitCreateSymlink {
                pane,
                parent_dir,
                link_name,
                target_path,
                is_dir,
            } => {
                let link_path = Path::new(parent_dir).join(link_name.trim());
                let target = Path::new(target_path.trim());
                let res = self
                    .engine
                    .as_ref()
                    .map(|eng| eng.create_symlink_entry(&link_path, target, *is_dir));
                match res {
                    Some(Ok(())) => {
                        self.pending_select = Some(PendingSelect::single(link_path));
                        self.reload_active_pane(*pane);
                    }
                    Some(Err(err)) => {
                        self.push_action_error_toast("create_symlink", &err.to_string(), state);
                    }
                    None => {}
                }
                true
            }
            _ => false,
        }
    }

    fn toggle_file_tag(&mut self, paths: &[String], tag_id: &str, state: &mut NanoFilesState) {
        if paths.is_empty() || tag_id.trim().is_empty() {
            return;
        }
        let Some(eng) = self.engine.as_ref() else {
            return;
        };
        let all_have_tag = paths.iter().all(|raw| {
            eng.file_tags_for_path(Path::new(raw))
                .iter()
                .any(|id| id.eq_ignore_ascii_case(tag_id))
        });
        for raw in paths {
            let p = Path::new(raw);
            let res = if all_have_tag {
                eng.remove_file_tag(p, tag_id)
            } else {
                eng.add_file_tag(p, tag_id)
            };
            if let Err(err) = res {
                eprintln!("[feat-files] toggle_file_tag({tag_id}) failed: {err}");
            }
        }
        self.refresh_entry_tags_in_open_tabs(state);
    }

    /// Resolves a symlink target via `FilesEngine::resolve_link_target` and navigates to its target
    /// folder (or enclosing folder with the target item highlighted).
    pub(super) fn open_symlink_target(
        &mut self,
        pane: usize,
        raw_path: &str,
        state: &mut NanoFilesState,
    ) {
        let link_path = Path::new(raw_path);
        let resolved_raw = self
            .engine
            .as_ref()
            .and_then(|eng| eng.resolve_link_target(link_path))
            .or_else(|| {
                self.panes[pane.min(self.panes.len() - 1)]
                    .current()
                    .and_then(|tab| {
                        tab.raw_entries
                            .iter()
                            .find(|e| e.path == link_path)
                            .and_then(|e| e.link_target.clone())
                    })
            });
        let Some(target_str) = resolved_raw else {
            return;
        };
        let candidate = PathBuf::from(&target_str);
        let target_path = if candidate.is_absolute() {
            candidate
        } else {
            link_path
                .parent()
                .map_or(candidate.clone(), |parent| parent.join(&candidate))
        };
        if target_path.is_dir() {
            self.navigate_pane_internal(pane, BrowseLocation::Local(target_path), true);
        } else if let Some(parent) = target_path.parent() {
            self.pending_select = Some(PendingSelect::single(target_path.clone()));
            self.navigate_pane_internal(pane, BrowseLocation::Local(parent.to_path_buf()), true);
        }
        self.sync_pane_into_ui(pane, state);
    }

    /// Returns the active tab's [`ArchiveUri`] when browsing a writable archive format.
    pub(super) fn active_writable_archive_uri(&self, pane: usize) -> Option<ArchiveUri> {
        let tab = self.panes.get(pane)?.current()?;
        match &tab.location {
            BrowseLocation::Archive(uri) if is_archive_writable(&uri.archive_path) => {
                Some(uri.clone())
            }
            _ => None,
        }
    }

    /// Adds dropped local files into the active writable archive directory (`FS-P1-03`).
    pub(super) fn try_add_files_to_active_archive(
        &mut self,
        pane: usize,
        local_paths: Vec<PathBuf>,
    ) -> bool {
        if local_paths.is_empty() {
            return false;
        }
        let Some(uri) = self.active_writable_archive_uri(pane) else {
            return false;
        };
        if let Some(eng) = self.engine.as_mut() {
            let _ = eng.add_paths_to_archive_async(uri.archive_path, uri.inner_path, local_paths);
            return true;
        }
        false
    }

    /// Deletes entries inside the active writable archive (`FS-P1-03`).
    pub(super) fn try_delete_in_active_archive(&mut self, pane: usize, paths: &[PathBuf]) -> bool {
        let Some(uri) = self.active_writable_archive_uri(pane) else {
            return false;
        };
        let inner_paths: Vec<String> = paths
            .iter()
            .filter_map(|p| extract_archive_inner_path(&uri.archive_path, p))
            .collect();
        if inner_paths.is_empty() {
            return false;
        }
        if let Some(eng) = self.engine.as_mut() {
            let _ = eng.delete_archive_entries_async(uri.archive_path, inner_paths);
            return true;
        }
        false
    }

    /// Renames a single entry inside the active writable archive (`FS-P1-03`).
    pub(super) fn try_rename_in_active_archive(
        &mut self,
        pane: usize,
        raw_path: &str,
        new_name: &str,
    ) -> bool {
        let Some(uri) = self.active_writable_archive_uri(pane) else {
            return false;
        };
        let Some(old_inner) = extract_archive_inner_path(&uri.archive_path, Path::new(raw_path))
        else {
            return false;
        };
        let new_inner = match old_inner.rsplit_once('/') {
            Some((dir, _)) => format!("{dir}/{new_name}"),
            None => new_name.to_owned(),
        };
        if old_inner == new_inner {
            return true;
        }
        if let Some(eng) = self.engine.as_mut() {
            let _ = eng.rename_archive_entry_async(uri.archive_path, old_inner, new_inner);
            return true;
        }
        false
    }
}

pub(super) fn apply_delta_ops_to_vec(
    entries: &mut Vec<shell_files::FileEntry>,
    ops: &[DirDeltaOp],
    compiled: &CompiledFilter,
) -> bool {
    if ops.is_empty() {
        return false;
    }
    let mut index: HashMap<String, usize> = HashMap::with_capacity(entries.len() + ops.len());
    for (idx, entry) in entries.iter().enumerate() {
        index.insert(normalize_win_path_key(&entry.path), idx);
    }

    let mut changed = false;
    for op in ops {
        match op {
            DirDeltaOp::Upsert(entry) => {
                let key = normalize_win_path_key(&entry.path);
                let matches = compiled.matches_entry(entry);
                if let Some(&pos) = index.get(&key) {
                    if matches {
                        entries[pos] = entry.clone();
                    } else {
                        remove_delta_entry_by_key(entries, &mut index, &key);
                    }
                    changed = true;
                } else if matches {
                    let pos = entries.len();
                    entries.push(entry.clone());
                    index.insert(key, pos);
                    changed = true;
                }
            }
            DirDeltaOp::Remove { path } => {
                let key = normalize_win_path_key(path);
                if remove_delta_entry_by_key(entries, &mut index, &key) {
                    changed = true;
                }
            }
            DirDeltaOp::Rename { from, to } => {
                let from_key = normalize_win_path_key(from);
                let to_key = normalize_win_path_key(&to.path);
                let removed_from = remove_delta_entry_by_key(entries, &mut index, &from_key);
                let matches = compiled.matches_entry(to);
                if let Some(&pos) = index.get(&to_key) {
                    if matches {
                        entries[pos] = to.clone();
                    } else {
                        remove_delta_entry_by_key(entries, &mut index, &to_key);
                    }
                    changed = true;
                } else if matches {
                    let pos = entries.len();
                    entries.push(to.clone());
                    index.insert(to_key, pos);
                    changed = true;
                } else if removed_from {
                    changed = true;
                }
            }
        }
    }
    changed
}

fn remove_delta_entry_by_key(
    entries: &mut Vec<shell_files::FileEntry>,
    index: &mut HashMap<String, usize>,
    key: &str,
) -> bool {
    let Some(pos) = index.remove(key) else {
        return false;
    };
    let last_idx = entries.len() - 1;
    entries.swap_remove(pos);
    if pos < last_idx {
        let moved_key = normalize_win_path_key(&entries[pos].path);
        index.insert(moved_key, pos);
    }
    true
}
