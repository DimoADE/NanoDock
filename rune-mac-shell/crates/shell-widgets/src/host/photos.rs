use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rune_script::ContextError;
use rune_script::Module;
use rune_script::ToValue;
use rune_script::runtime::{Object, VmError, VmResult};

use crate::host::context::{HostExecSlot, current_exec_ctx};
use crate::host::net::SwrNetService;

const PHOTO_SCAN_TTL: Duration = Duration::from_secs(10);
const MAX_SCRIPT_PHOTOS: usize = 64;

#[derive(Clone)]
struct CachedPhotoMeta {
    path: String,
    title: String,
    date: String,
}

#[derive(Clone)]
struct CachedPhotoDir {
    scanned_at: Instant,
    dir_mtime: Option<SystemTime>,
    items: Arc<Vec<CachedPhotoMeta>>,
    scanning: bool,
}

type PhotoScanCacheMap = HashMap<PathBuf, CachedPhotoDir>;

static PHOTO_SCAN_CACHE: OnceLock<Mutex<PhotoScanCacheMap>> = OnceLock::new();

/// Installs `::host::photos` exposing `list()` scoped strictly to the instance's configured
/// `"photo_dir"` setting when the widget manifest declares `"photos.folder"`.
pub fn install_photos_module(
    ctx: &mut rune_script::Context,
    exec_slot: HostExecSlot,
) -> Result<(), ContextError> {
    let mut m = Module::with_crate_item("host", ["photos"])?;

    m.function("list", move || -> VmResult<rune_script::runtime::Vec> {
        let Some(host) = current_exec_ctx(&exec_slot) else {
            return VmResult::Ok(rune_script::runtime::Vec::new());
        };
        if let Err(err) = host.require_permission("photos.folder") {
            return VmResult::Err(VmError::panic(err));
        }
        let dir_raw = host
            .settings
            .get("photo_dir")
            .map(String::as_str)
            .unwrap_or("")
            .trim();
        let mut out = rune_script::runtime::Vec::new();
        if dir_raw.is_empty() {
            return VmResult::Ok(out);
        }
        let items = scan_photo_dir_cached(dir_raw, host.instance_id, &host.net_service);
        for item in items.iter() {
            let mut obj = Object::new();
            if let Ok(k) = rune_script::alloc::String::try_from("path")
                && let Ok(v) = item.path.as_str().to_value()
            {
                let _ = obj.insert(k, v);
            }
            if let Ok(k) = rune_script::alloc::String::try_from("title")
                && let Ok(v) = item.title.as_str().to_value()
            {
                let _ = obj.insert(k, v);
            }
            if let Ok(k) = rune_script::alloc::String::try_from("date")
                && let Ok(v) = item.date.as_str().to_value()
            {
                let _ = obj.insert(k, v);
            }
            if let Ok(v) = obj.to_value() {
                let _ = out.push(v);
            }
        }
        VmResult::Ok(out)
    })
    .build()?;

    ctx.install(m)
}

fn scan_photo_dir_cached(
    dir_raw: &str,
    instance_id: u64,
    net_service: &Arc<SwrNetService>,
) -> Arc<Vec<CachedPhotoMeta>> {
    let Ok(canon) = fs::canonicalize(Path::new(dir_raw)) else {
        return Arc::new(Vec::new());
    };
    let Ok(dir_meta) = fs::metadata(&canon) else {
        return Arc::new(Vec::new());
    };
    if !dir_meta.is_dir() {
        return Arc::new(Vec::new());
    }
    let dir_mtime = dir_meta.modified().ok();
    let cache = PHOTO_SCAN_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let now = Instant::now();

    let mut need_async_rescan = false;
    if let Ok(mut guard) = cache.lock()
        && let Some(entry) = guard.get_mut(&canon)
    {
        if now.duration_since(entry.scanned_at) < PHOTO_SCAN_TTL {
            return Arc::clone(&entry.items);
        }
        if dir_mtime.is_some() && entry.dir_mtime == dir_mtime {
            entry.scanned_at = now;
            return Arc::clone(&entry.items);
        }
        if !entry.scanning && net_service.is_live() {
            entry.scanning = true;
            need_async_rescan = true;
        }
        if net_service.is_live() {
            let stale = Arc::clone(&entry.items);
            drop(guard);
            if need_async_rescan {
                spawn_async_photo_scan(canon, dir_mtime, instance_id, Arc::clone(net_service));
            }
            return stale;
        }
    } else if net_service.is_live() {
        if let Ok(mut guard) = cache.lock() {
            if guard.len() >= 16 {
                guard.clear();
            }
            guard.insert(
                canon.clone(),
                CachedPhotoDir {
                    scanned_at: now,
                    dir_mtime: None,
                    items: Arc::new(Vec::new()),
                    scanning: true,
                },
            );
        }
        spawn_async_photo_scan(canon, dir_mtime, instance_id, Arc::clone(net_service));
        return Arc::new(Vec::new());
    }

    let fresh = Arc::new(scan_photo_dir_uncached(&canon));
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 16 {
            guard.clear();
        }
        guard.insert(
            canon,
            CachedPhotoDir {
                scanned_at: now,
                dir_mtime,
                items: Arc::clone(&fresh),
                scanning: false,
            },
        );
    }
    fresh
}

fn spawn_async_photo_scan(
    canon: PathBuf,
    dir_mtime: Option<SystemTime>,
    instance_id: u64,
    net_service: Arc<SwrNetService>,
) {
    let _ = thread::Builder::new()
        .name("widget-photo-scan".to_string())
        .spawn(move || {
            let fresh = Arc::new(scan_photo_dir_uncached(&canon));
            let cache = PHOTO_SCAN_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
            if let Ok(mut guard) = cache.lock() {
                if guard.len() >= 16 && !guard.contains_key(&canon) {
                    guard.clear();
                }
                guard.insert(
                    canon,
                    CachedPhotoDir {
                        scanned_at: Instant::now(),
                        dir_mtime,
                        items: fresh,
                        scanning: false,
                    },
                );
            }
            net_service.notify_instance(instance_id);
        });
}

fn scan_photo_dir_uncached(canon: &Path) -> Vec<CachedPhotoMeta> {
    let Ok(entries) = fs::read_dir(canon) else {
        return Vec::new();
    };
    const FILE_ATTR_HIDDEN: u32 = 0x2;
    const FILE_ATTR_SYSTEM: u32 = 0x4;

    let mut scored: Vec<(u128, CachedPhotoMeta)> = Vec::new();
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if name.is_empty()
            || name.starts_with('.')
            || name.eq_ignore_ascii_case("desktop.ini")
        {
            continue;
        }
        let path = canon.join(&file_name);
        if !is_supported_photo(&path) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() || (meta.file_attributes() & (FILE_ATTR_HIDDEN | FILE_ATTR_SYSTEM)) != 0
        {
            continue;
        }
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let ctime_ns = meta
            .created()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let eff_ns = mtime_ns.max(ctime_ns);
        let secs = (eff_ns / 1_000_000_000) as u64;
        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&name)
            .to_string();
        let path_str = path.to_string_lossy().into_owned();
        scored.push((
            eff_ns,
            CachedPhotoMeta {
                path: path_str,
                title,
                date: format_unix_date(secs),
            },
        ));
    }

    scored.sort_by(|(ts_a, a), (ts_b, b)| {
        ts_b.cmp(ts_a)
            .then_with(|| cmp_ascii_case_insensitive(&a.title, &b.title))
    });
    scored.truncate(MAX_SCRIPT_PHOTOS);
    scored.into_iter().map(|(_, m)| m).collect()
}

#[inline]
fn cmp_ascii_case_insensitive(a: &str, b: &str) -> Ordering {
    for (ba, bb) in a.bytes().zip(b.bytes()) {
        let ord = ba.to_ascii_lowercase().cmp(&bb.to_ascii_lowercase());
        if ord != Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

fn is_supported_photo(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
        ext.eq_ignore_ascii_case("jpg")
            || ext.eq_ignore_ascii_case("jpeg")
            || ext.eq_ignore_ascii_case("png")
            || ext.eq_ignore_ascii_case("webp")
            || ext.eq_ignore_ascii_case("bmp")
            || ext.eq_ignore_ascii_case("gif")
    })
}

fn format_unix_date(secs: u64) -> String {
    if secs == 0 {
        return "本地影集".to_string();
    }
    let z = (secs / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = y + i64::from(m <= 2);
    format!("{yr:04}-{m:02}-{d:02}")
}
