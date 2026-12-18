# NanoSearch Cross-Crate Contracts & Ownership Boundaries (Frozen at Wave 0)

All Wave 1 and Wave 2 agents MUST strictly respect these public types, module paths,
and file ownership boundaries so that parallel work integrates with zero merge conflicts
and zero `architecture_lints` violations.

---

## 0. Mandatory NanoDock Engineering Redlines (Every Agent Must Verify)

1. **Cargo**: ALWAYS use `cargo gc <subcommand>` (`check`, `clippy`, `test`, `build`). NEVER run `cargo clean`.
2. **Processes**: NEVER kill `explorer.exe`, `shell-app.exe`, or `macos-kit-studio.exe`.
3. **Pure UI Crates** (`shell-ui`, `macos-kit`): `#![forbid(unsafe_code)]`, ZERO `windows*` deps, ZERO `srgb_rgba(` outside `shell-ui/src/colors/`, ZERO `Spring::new(` outside `shell-ui/src/motion*.rs`.
4. **Windows Version**: ALL `windows*` dependencies in every `Cargo.toml` MUST use `{ workspace = true }`.
5. **No Zero-Arg `.get()`**: `architecture_lints/win32_safety.rs` scans ALL production `.rs` files in `crates/` for the substring `.get()`. NEVER write `.get()` (e.g. `OnceLock::get()`, `Cell::get()`). Use `.get(key)` (with argument), `OnceLock::get_or_init(...)`, `Atomic*::load(...)`, or `.borrow()` instead!
6. **No `SendMessageW(` / `TerminateProcess` / `OpenProcess` / `GetIconInfo` / `VirtualAllocEx`**.
7. **Size Budget**:
   - Every production `.rs` file <= 1,000 lines (target <= 450 lines).
   - Every module root (`mod.rs` or `foo.rs` with sibling `foo/` dir containing production `.rs` files) <= 200 lines AND MUST NOT contain any `fn` bodies or `impl` blocks.
   - Inline `#[cfg(test)] mod ...` <= 200 lines; put larger test suites in dedicated `tests.rs` (<= 1,500 lines).
   - NO numbered filenames (`part_1.rs`, `chunk_2.rs`, etc.) or meaningless stems (`misc.rs`, `other.rs`, `temp.rs`).
   - ZERO `#[allow(clippy::too_many_lines)]`.

---

## 1. `shell-search` Public Contracts (Owned by Agent A + Agent B)

### 1.1 `shell-search::usn` (Owned by Agent A — also compiled without `engine` feature for `nanosearch-svc`)

```rust
pub struct Fid(pub u128); // 64-bit NTFS zero-extended or 128-bit ReFS
pub type Usn = i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VolumeFsKind { Ntfs, Refs, FallbackWalk }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeDescriptor {
    pub mount_point: String,       // e.g. "C:\\"
    pub volume_guid: String,       // e.g. "\\\\?\\Volume{...}\\"
    pub label: String,
    pub fs_kind: VolumeFsKind,
    pub is_removable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsnJournalInfo {
    pub usn_journal_id: u64,
    pub first_usn: i64,
    pub next_usn: i64,
    pub lowest_valid_usn: i64,
    pub max_usn: i64,
    pub min_supported_major_version: u16,
    pub max_supported_major_version: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawUsnRecordRef<'a> {
    pub fid: Fid,
    pub parent_fid: Fid,
    pub usn: i64,
    pub timestamp_100ns: i64,
    pub reason: u32,
    pub file_attributes: u32,
    pub name_utf16: &'a [u16],
}

pub fn list_local_volumes(include_removable: bool) -> std::io::Result<Vec<VolumeDescriptor>>;
pub fn is_process_elevated() -> bool;
pub struct VolumeHandle { /* Overlapped RAII handle + CancelIoEx */ }
// Methods on VolumeHandle:
// - open_read_only(volume_guid_or_mount: &str) -> io::Result<Self>
// - query_usn_journal(&self) -> io::Result<UsnJournalInfo>
// - create_usn_journal(&self, max_size: u64, alloc_delta: u64) -> io::Result<()>
// - cancel_io(&self) -> io::Result<()>
// - for_each_mft_record<F: FnMut(RawUsnRecordRef<'_>)>(&self, cancel: &AtomicBool, visitor: F) -> io::Result<i64>
// - read_usn_journal_batch<F: FnMut(RawUsnRecordRef<'_>)>(&self, journal_id: u64, start_usn: i64, wait_for_data: bool, cancel: &AtomicBool, visitor: F) -> io::Result<i64>
```

### 1.2 `shell-search::ipc` (Owned by Agent B — also compiled without `engine` feature)

- Pipe name: `pub const PIPE_NAME: &str = r"\\.\pipe\NanoDock.NanoSearch.v1";`
- Service name: `pub const SERVICE_NAME: &str = "NanoSearchService";`
- Strict SDDL: `pub const PIPE_SDDL: &str = "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)";`
- Protocol version: `pub const PROTOCOL_VERSION: u16 = 1;`
- Framed binary messages (`u32 le len + u8 op + payload`):
  - `ClientFrame`: `Hello { version: u16 }`, `ListVolumes { include_removable: bool }`, `EnumMft { volume_guid: String }`, `SubscribeUsn { volume_guid: String, journal_id: u64, start_usn: i64 }`, `Unsubscribe { volume_guid: String }`
  - `ServerFrame`: `HelloAck { version: u16, service_pid: u32 }`, `VolumeList(Vec<IpcVolumeInfo>)`, `MftChunk { volume_guid: String, records: Vec<PackedMftRecord> }`, `MftDone { volume_guid: String, journal_id: u64, next_usn: i64 }`, `UsnBatch { volume_guid: String, next_usn: i64, records: Vec<PackedUsnRecord> }`, `JournalInvalidated { volume_guid: String, reason: String }`, `VolumeRemoved { volume_guid: String }`, `Error { code: u32, message: String }`
- Service control (`service_ctl.rs`):
  - `pub enum ServiceStatus { NotInstalled, Stopped, Running, AccessDenied }`
  - `pub fn query_service_status() -> ServiceStatus`
  - `pub fn install_service_elevated(exe_path: &Path) -> io::Result<()>`
  - `pub fn uninstall_service_elevated() -> io::Result<()>`
- Pipe client (`client.rs`): `IpcClient::connect_default()`, `IpcClient::connect(pipe_name)`, `send(&mut self, &ClientFrame)`, `recv(&mut self) -> io::Result<ServerFrame>`.

### 1.3 `shell-search::service` High-Level Engine API (Owned by Agent A, wired with `ipc` in Wave 3 or via trait)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexBackendTier {
    TierANtfsService,
    TierBDirectUsn,
    TierCPortableFallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchCategory {
    All, Folder, Document, Picture, Video, Audio, Archive, Application,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchSortColumn {
    Relevance, Name, Path, Size, Modified,
}

#[derive(Debug, Clone)]
pub struct SearchEngineConfig {
    pub prefer_ntfs_service: bool,
    pub index_removable_ntfs: bool,
    pub match_pinyin_initials: bool,
    pub match_case_default: bool,
    pub match_path_default: bool,
    pub show_hidden_files: bool,
    pub track_run_frequency: bool,
    pub excluded_volumes: Vec<String>,
    pub excluded_patterns: Vec<String>,
    pub fallback_roots: Vec<String>,
    pub snapshot_path: Option<PathBuf>,
    pub frecency_path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct SearchQueryRequest {
    pub query: String,
    pub category: SearchCategory,
    pub match_case: bool,
    pub match_path: bool,
    pub use_regex: bool,
    pub show_hidden: bool,
    pub sort_by: SearchSortColumn,
    pub sort_asc: bool,
    pub limit: usize,
    pub timeout_ms: Option<u64>,
    pub parent_filter: Option<PathBuf>,
    pub max_depth: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchSpan { pub start: usize, pub end: usize } // UTF-8 byte offsets

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub node_id: u32,
    pub name: String,
    pub parent_path: String,
    pub full_path: PathBuf,
    pub extension: String,
    pub is_dir: bool,
    pub is_hidden: bool,
    pub size_bytes: Option<u64>,
    pub modified_epoch_secs: Option<i64>,
    pub score: i32,
    pub run_count: u32,
    pub name_spans: Vec<MatchSpan>,
    pub path_spans: Vec<MatchSpan>,
}

#[derive(Debug, Clone)]
pub struct SearchResponse {
    pub generation: u64,
    pub hits: Vec<SearchHit>,
    pub total_matched: usize,
    pub elapsed_us: u64,
    pub truncated: bool,
    pub needs_hydration: bool,
}

#[derive(Debug, Clone)]
pub struct IndexStatusSnapshot {
    pub tier: IndexBackendTier,
    pub volume_count: usize,
    pub total_entries: usize,
    pub indexed_bytes_estimate: usize,
    pub is_scanning: bool,
    pub last_error: Option<String>,
    pub volumes: Vec<VolumeStatusEntry>,
}

pub struct SearchEngine { ... }
// Methods:
// - SearchEngine::new(config: SearchEngineConfig) -> Arc<Self>
// - start_background_indexing(self: &Arc<Self>)
// - update_config(&self, config: SearchEngineConfig)
// - rebuild_index(self: &Arc<Self>)
// - query(&self, req: &SearchQueryRequest) -> SearchResponse
// - query_spotlight(&self, query: &str, limit: usize, timeout_ms: u64) -> SearchResponse
// - query_under_directory(&self, root: &Path, query: &str, max_results: usize, max_depth: usize, show_hidden: bool) -> Option<Vec<SearchHit>>
// - is_path_indexed(&self, path: &Path) -> bool
// - hydrate_paths(&self, node_ids: &[u32]) -> Vec<(u32, Option<u64>, Option<i64>)>
// - record_open(&self, full_path: &Path)
// - clear_frecency_and_snapshot(&self)
// - status(&self) -> IndexStatusSnapshot
// - save_snapshot_now(&self)
// - shutdown(&self)
```

---

## 2. `shell-ui::search` Public Contracts (Owned by Agent C)

- Colors centralized in `crates/shell-ui/src/colors/search.rs` (exported via `colors/mod.rs`).
- New `MacIcon` variants in `crates/macos-kit/src/icons/catalog.rs`:
  - `BoltCircle`
  - `Regex`
  - `CaseSensitive`
  - `QuestionCircle`
- `crates/shell-ui/src/search/` (pure Rune, `#![forbid(unsafe_code)]`, zero `windows*`):
  - `NanoSearchCategory` (`All`, `Folder`, `Document`, `Picture`, `Video`, `Audio`, `Archive`, `Application`)
  - `NanoSearchSortColumn` (`Relevance`, `Name`, `Path`, `Size`, `Modified`)
  - `NanoSearchTier` (`NtfsService`, `DirectUsn`, `PortableFallback`)
  - `NanoSearchSpan { pub start: usize, pub end: usize }`
  - `NanoSearchRowItem` (node_id, name, parent_path, full_path, extension, is_dir, is_hidden, size_bytes, modified_label, run_count, name_spans, path_spans, icon: Option<MipmapIconHandle>)
  - `NanoSearchState` (query, category, match_case, match_path, use_regex, sort_by, sort_asc, rows, selected_index, total_matched, elapsed_ms, tier, volume_count, total_indexed, memory_mb, is_scanning, inspector_open, syntax_popover_open, quicklook_open, quicklook_preview_text, compact_rows, column_widths, context_menu_open, context_menu_pos, dark, reduce_transparency, locale, dpi_scale, active)
  - `NanoSearchCallbacks` (on_query_change, on_toggle_option, on_category_change, on_sort_change, on_select_row, on_open_row, on_reveal_row, on_copy_path, on_open_terminal, on_trash_row, on_quicklook_toggle, on_inspector_toggle, on_open_settings, on_upgrade_service, on_request_viewport_hydrate, on_window_close, on_window_minimize, on_window_maximize, on_window_drag)
  - `pub fn nanosearch_view(cx: &mut Cx, state: &NanoSearchState, callbacks: &NanoSearchCallbacks) -> El`
  - `pub fn sample_nanosearch_state(dark: bool, reduce_transparency: bool, locale: UiLocale) -> NanoSearchState` (for `--snap` visual regression!)
- Constants:
  - `pub const NANOSEARCH_DEFAULT_WIDTH_DIP: f32 = 960.0;`
  - `pub const NANOSEARCH_DEFAULT_HEIGHT_DIP: f32 = 640.0;`

---

## 3. Preferences, Shortcuts, Settings & i18n Contracts (Owned by Agent D)

- `shell-win32::dock_store::preferences`: `pub struct NanoSearchPreferences` + `#[serde(default)] pub search: NanoSearchPreferences` on `Preferences`.
- `shell-win32::dock_store::shortcuts`:
  - `pub const DEFAULT_CHORD_OPEN_SEARCH: &str = "Alt+F";`
  - `pub const RADIAL_BUILTIN_SEARCH: &str = "builtin:search";`
  - `ShortcutAction::OpenSearch` (`SHORTCUT_ACTION_COUNT = 11`).
- `shell-ui::settings_window`:
  - `pub const PAGE_SEARCH_GENERAL: usize = 25;`
  - `pub const PAGE_SEARCH_INDEX: usize = 26;`
  - `PAGES: [Label; 27]`, `NAVIGATION: [(Label, &[usize]); 8]` (add `NanoSearch` group before `Other`).
  - Extract new NanoSearch settings page definitions into `crates/shell-ui/src/settings_pages/` so `settings_window.rs` stays well under `size_budget` (<= 1,000 lines!).
- `shell-ui::i18n`: all 4 locales (`zh_cn`, `zh_tw`, `zh_hk`, `en_us`) updated with `NanoSearch` settings & UI strings.
- `shell-app::settings_window`: bind `NanoSearchPreferences`, live-apply callback, and service install/uninstall/rebuild commands.

---

## 4. Tri-Surface Host Integration Contracts (Owned by Agent E)

- `shell-files::fs_listing::search`: add `pub trait IndexSearchProvider: Send + Sync` + `search_directory_with_provider(...)` + `search_directory_async_with_provider(...)` so existing signatures stay 100% backwards-compatible while allowing `shell-search` to accelerate indexed directories transparently.
- `shell-app::search_window`: lazy `HostBackdrop` window for NanoSearch (`Alt+F`), `SearchEngine` lifecycle, Quick Look preview reuse, STA context menu / reveal in NanoFiles, and `--snap --scene nanosearch` registration.
- `shell-app::spotlight::search`: when `prefs.search.integrate_spotlight` and `query.len() >= 2`, query `SearchEngine::query_spotlight` (limit `prefs.search.max_spotlight_results`, timeout 8ms), inject `SpotlightItemKind::File` results + "View all in NanoSearch" handoff row.
- `packaging/windows/NanoDock.iss` + build scripts: bundle `nanosearch-svc.exe`, optional install task `nanosearchsvc`, and clean `sc.exe stop` / `sc.exe delete` in `[UninstallRun]`.
