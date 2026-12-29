//! Zero-external-CLI Subversion (`.svn/wc.db`) status reader powered by dynamically loaded
//! Windows system `winsqlite3.dll` (`LoadLibraryExW(LOAD_LIBRARY_SEARCH_SYSTEM32)` +
//! `GetProcAddress`, zero `#[link]`, zero `svn.exe` spawning).
//!
//! Read-only safety:
//! - Only opens existing `.svn/wc.db` files on safe non-UNC local paths.
//! - Immediately applies `PRAGMA query_only = ON;` and `sqlite3_busy_timeout(50)` so the working
//!   copy database is never mutated or blocked.
//! - Gracefully degrades to `None` if `winsqlite3.dll` is unavailable on the host OS.

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::OnceLock;

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{PCSTR, PCWSTR};

use crate::model::{FileEntry, VcsFileStatus, VcsKind, VcsRepoSummary};
use crate::win_shell::is_online_only_path;

use super::git::{VcsDirectoryStatus, is_unsafe_vcs_path};

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_BUSY_TIMEOUT_MS: c_int = 50;

type FnSqliteOpen = unsafe extern "C" fn(*const c_char, *mut *mut c_void) -> c_int;
type FnSqliteClose = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnSqliteBusyTimeout = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FnSqliteExec = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    *const c_void,
    *mut c_void,
    *mut *mut c_char,
) -> c_int;
type FnSqlitePrepareV2 = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    c_int,
    *mut *mut c_void,
    *mut *const c_char,
) -> c_int;
type FnSqliteStep = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnSqliteFinalize = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnSqliteColumnText = unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char;
type FnSqliteColumnInt64 = unsafe extern "C" fn(*mut c_void, c_int) -> i64;

struct WinSqliteHandle {
    module: HMODULE,
    open: FnSqliteOpen,
    close: FnSqliteClose,
    busy_timeout: FnSqliteBusyTimeout,
    exec: FnSqliteExec,
    prepare_v2: FnSqlitePrepareV2,
    step: FnSqliteStep,
    finalize: FnSqliteFinalize,
    column_text: FnSqliteColumnText,
    column_int64: FnSqliteColumnInt64,
}

// SAFETY: `winsqlite3.dll` function pointers and module handle are process-global immutable addresses.
unsafe impl Send for WinSqliteHandle {}
unsafe impl Sync for WinSqliteHandle {}

impl Drop for WinSqliteHandle {
    fn drop(&mut self) {
        if !self.module.is_invalid() {
            // SAFETY: Releases the loaded module handle on process teardown.
            unsafe {
                let _ = FreeLibrary(self.module);
            }
        }
    }
}

static WINSQLITE_ONCE: OnceLock<Option<WinSqliteHandle>> = OnceLock::new();

fn load_winsqlite() -> Option<&'static WinSqliteHandle> {
    WINSQLITE_ONCE
        .get_or_init(|| {
            let dll_name: Vec<u16> = "winsqlite3.dll\0".encode_utf16().collect();
            // SAFETY: `dll_name` is a NUL-terminated UTF-16 system DLL name loaded strictly from System32.
            let module = unsafe {
                LoadLibraryExW(
                    PCWSTR(dll_name.as_ptr()),
                    None,
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            }
            .ok()?;
            let api = load_symbols(module);
            if api.is_none() {
                unsafe {
                    let _ = FreeLibrary(module);
                }
            }
            api
        })
        .as_ref()
}

fn load_symbols(module: HMODULE) -> Option<WinSqliteHandle> {
    unsafe {
        let open: FnSqliteOpen = resolve_symbol(module, c"sqlite3_open")?;
        let close: FnSqliteClose = resolve_symbol(module, c"sqlite3_close")?;
        let busy_timeout: FnSqliteBusyTimeout = resolve_symbol(module, c"sqlite3_busy_timeout")?;
        let exec: FnSqliteExec = resolve_symbol(module, c"sqlite3_exec")?;
        let prepare_v2: FnSqlitePrepareV2 = resolve_symbol(module, c"sqlite3_prepare_v2")?;
        let step: FnSqliteStep = resolve_symbol(module, c"sqlite3_step")?;
        let finalize: FnSqliteFinalize = resolve_symbol(module, c"sqlite3_finalize")?;
        let column_text: FnSqliteColumnText = resolve_symbol(module, c"sqlite3_column_text")?;
        let column_int64: FnSqliteColumnInt64 = resolve_symbol(module, c"sqlite3_column_int64")?;
        Some(WinSqliteHandle {
            module,
            open,
            close,
            busy_timeout,
            exec,
            prepare_v2,
            step,
            finalize,
            column_text,
            column_int64,
        })
    }
}

unsafe fn resolve_symbol<T: Copy>(module: HMODULE, name: &CStr) -> Option<T> {
    // SAFETY: `module` is a valid loaded DLL handle and `name` is NUL-terminated ASCII.
    let proc = unsafe { GetProcAddress(module, PCSTR(name.as_ptr().cast())) }?;
    // SAFETY: Caller specifies the exact C ABI signature for the requested `winsqlite3.dll` export.
    Some(unsafe { std::mem::transmute_copy(&proc) })
}

/// Returns `true` when system `winsqlite3.dll` is present and exposes the required query symbols.
#[must_use]
pub fn is_winsqlite_available() -> bool {
    load_winsqlite().is_some()
}

/// Finds the enclosing SVN working copy `(wc_root, wc_db_path)` for `dir`, rejecting UNC paths.
#[must_use]
pub fn find_svn_root(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    if is_unsafe_vcs_path(dir) {
        return None;
    }
    let mut cursor = dir.to_path_buf();
    loop {
        if is_unsafe_vcs_path(&cursor) {
            return None;
        }
        let wc_db = cursor.join(".svn").join("wc.db");
        if wc_db.is_file() {
            return Some((cursor, wc_db));
        }
        let parent = cursor.parent()?;
        if parent == cursor {
            return None;
        }
        cursor = parent.to_path_buf();
    }
}

#[derive(Debug, Clone)]
struct SvnNodeRow {
    presence: String,
    op_depth: i64,
    recorded_size: Option<i64>,
    recorded_time_us: Option<i64>,
}

/// Queries Subversion working-copy file statuses from `.svn/wc.db` in read-only mode without
/// spawning `svn.exe`. Returns `None` if not in an SVN repo or if `winsqlite3.dll` is unavailable.
#[must_use]
pub fn query_svn_directory_status(dir: &Path, entries: &[FileEntry]) -> Option<VcsDirectoryStatus> {
    let (wc_root, wc_db) = find_svn_root(dir)?;
    if is_online_only_path(&wc_db) {
        return None;
    }
    let api = load_winsqlite()?;
    let c_path = CString::new(wc_db.to_string_lossy().as_bytes()).ok()?;

    let mut db: *mut c_void = ptr::null_mut();
    // SAFETY: `wc_db.is_file()` was verified above; `PRAGMA query_only = ON` enforces read-only access.
    let rc = unsafe { (api.open)(c_path.as_ptr(), &mut db) };
    if rc != SQLITE_OK || db.is_null() {
        if !db.is_null() {
            unsafe {
                (api.close)(db);
            }
        }
        return None;
    }

    let db_guard = SqliteDbGuard { api, db };
    unsafe {
        (api.busy_timeout)(db_guard.db, SQLITE_BUSY_TIMEOUT_MS);
        let ro_rc = (api.exec)(
            db_guard.db,
            c"PRAGMA query_only = ON;".as_ptr(),
            ptr::null(),
            ptr::null_mut(),
            ptr::null_mut(),
        );
        if ro_rc != SQLITE_OK {
            return None;
        }
    }

    let nodes = query_nodes_table(api, db_guard.db);
    let conflicts = query_actual_conflicts(api, db_guard.db);
    let branch = query_root_branch(api, db_guard.db).unwrap_or_else(|| "svn".to_owned());

    let mut statuses = HashMap::with_capacity(entries.len());
    let mut dirty_count = 0usize;

    for entry in entries {
        if entry.name == ".svn" {
            continue;
        }
        let Ok(rel_os) = entry.path.strip_prefix(&wc_root) else {
            continue;
        };
        let rel = rel_os.to_string_lossy().replace('\\', "/");
        if rel.is_empty() {
            continue;
        }
        let status = classify_svn_entry(entry, &rel, &nodes, &conflicts);
        if matches!(
            status,
            VcsFileStatus::Modified
                | VcsFileStatus::Added
                | VcsFileStatus::Untracked
                | VcsFileStatus::Deleted
                | VcsFileStatus::Conflict
        ) {
            dirty_count += 1;
        }
        statuses.insert(entry.path.clone(), status);
    }

    Some(VcsDirectoryStatus {
        summary: VcsRepoSummary {
            kind: VcsKind::Svn,
            root: wc_root,
            branch,
            dirty_count,
        },
        statuses,
    })
}

fn classify_svn_entry(
    entry: &FileEntry,
    rel: &str,
    nodes: &HashMap<String, SvnNodeRow>,
    conflicts: &HashSet<String>,
) -> VcsFileStatus {
    if conflicts.contains(rel) {
        return VcsFileStatus::Conflict;
    }
    let Some(node) = nodes.get(rel) else {
        return VcsFileStatus::Untracked;
    };
    if node.presence == "base-deleted" || node.presence == "not-present" {
        return VcsFileStatus::Deleted;
    }
    if node.op_depth > 0 && node.presence == "normal" {
        return VcsFileStatus::Added;
    }
    if entry.is_dir {
        return VcsFileStatus::Clean;
    }
    let size_matches = match (entry.size_bytes, node.recorded_size) {
        (Some(actual), Some(recorded)) if recorded >= 0 => actual == recorded as u64,
        _ => true,
    };
    let time_matches = match node.recorded_time_us {
        Some(us) if us > 0 => (us / 1_000_000) == entry.modified_unix_secs,
        _ => true,
    };
    if size_matches && time_matches {
        VcsFileStatus::Clean
    } else {
        VcsFileStatus::Modified
    }
}

fn query_nodes_table(api: &WinSqliteHandle, db: *mut c_void) -> HashMap<String, SvnNodeRow> {
    let mut map: HashMap<String, SvnNodeRow> = HashMap::new();
    let sql = c"SELECT local_relpath, presence, op_depth, COALESCE(recorded_size, -1), COALESCE(recorded_time, 0) FROM NODES ORDER BY op_depth ASC";
    let mut stmt: *mut c_void = ptr::null_mut();
    unsafe {
        if (api.prepare_v2)(db, sql.as_ptr(), -1, &mut stmt, ptr::null_mut()) != SQLITE_OK
            || stmt.is_null()
        {
            return map;
        }
        while (api.step)(stmt) == SQLITE_ROW {
            let rel = read_col_text(api, stmt, 0);
            if rel.is_empty() {
                continue;
            }
            let presence = read_col_text(api, stmt, 1);
            let op_depth = (api.column_int64)(stmt, 2);
            let rec_size_raw = (api.column_int64)(stmt, 3);
            let rec_time_raw = (api.column_int64)(stmt, 4);
            map.insert(
                rel,
                SvnNodeRow {
                    presence,
                    op_depth,
                    recorded_size: (rec_size_raw >= 0).then_some(rec_size_raw),
                    recorded_time_us: (rec_time_raw > 0).then_some(rec_time_raw),
                },
            );
        }
        (api.finalize)(stmt);
    }
    map
}

fn query_actual_conflicts(api: &WinSqliteHandle, db: *mut c_void) -> HashSet<String> {
    let mut conflicts = HashSet::new();
    let sql = c"SELECT local_relpath FROM ACTUAL_NODE WHERE conflict_data IS NOT NULL AND length(conflict_data) > 0";
    let mut stmt: *mut c_void = ptr::null_mut();
    unsafe {
        if (api.prepare_v2)(db, sql.as_ptr(), -1, &mut stmt, ptr::null_mut()) != SQLITE_OK
            || stmt.is_null()
        {
            return conflicts;
        }
        while (api.step)(stmt) == SQLITE_ROW {
            let rel = read_col_text(api, stmt, 0);
            if !rel.is_empty() {
                conflicts.insert(rel);
            }
        }
        (api.finalize)(stmt);
    }
    conflicts
}

fn query_root_branch(api: &WinSqliteHandle, db: *mut c_void) -> Option<String> {
    let sql = c"SELECT repos_path FROM NODES WHERE local_relpath = '' AND op_depth = 0 LIMIT 1";
    let mut stmt: *mut c_void = ptr::null_mut();
    unsafe {
        if (api.prepare_v2)(db, sql.as_ptr(), -1, &mut stmt, ptr::null_mut()) != SQLITE_OK
            || stmt.is_null()
        {
            return None;
        }
        let branch = if (api.step)(stmt) == SQLITE_ROW {
            let rp = read_col_text(api, stmt, 0);
            let trimmed = rp.trim_matches('/');
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        } else {
            None
        };
        (api.finalize)(stmt);
        branch
    }
}

unsafe fn read_col_text(api: &WinSqliteHandle, stmt: *mut c_void, col: c_int) -> String {
    unsafe {
        let ptr = (api.column_text)(stmt, col);
        if ptr.is_null() {
            String::new()
        } else {
            CStr::from_ptr(ptr).to_string_lossy().into_owned()
        }
    }
}

struct SqliteDbGuard<'a> {
    api: &'a WinSqliteHandle,
    db: *mut c_void,
}

impl Drop for SqliteDbGuard<'_> {
    fn drop(&mut self) {
        if !self.db.is_null() {
            // SAFETY: Closes the SQLite handle opened in `query_svn_directory_status`.
            unsafe {
                (self.api.close)(self.db);
            }
        }
    }
}
