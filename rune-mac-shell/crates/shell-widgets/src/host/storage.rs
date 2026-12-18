use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rune_script::runtime::{VmError, VmResult};
use rune_script::{ContextError, Module};

use crate::host::context::{HostExecSlot, current_exec_ctx};

/// Hard storage limit per widget (`128 KB`).
pub const WIDGET_KV_MAX_BYTES: usize = 128 * 1024;
/// Hard size limit for any single JSON value (`16 KB`).
pub const WIDGET_KV_VALUE_MAX_BYTES: usize = 16 * 1024;
const KV_WRITE_DEBOUNCE: Duration = Duration::from_millis(250);
const MAX_RETRY_BACKOFF_SHIFT: u32 = 6;

#[derive(Default)]
struct KvInner {
    root_dir: Option<PathBuf>,
    maps: BTreeMap<String, BTreeMap<String, String>>,
    byte_sizes: BTreeMap<String, usize>,
    versions: BTreeMap<String, u64>,
    dirty: HashSet<String>,
    last_dirty_at: Option<Instant>,
    next_retry_at: Option<Instant>,
    consecutive_failures: u32,
}

/// Thread-safe per-widget persistent JSON KV store with `128 KB` quota & `250 ms` atomic writes.
pub struct WidgetKvStore {
    inner: Mutex<KvInner>,
}

impl Default for WidgetKvStore {
    fn default() -> Self {
        Self::in_memory()
    }
}

impl WidgetKvStore {
    /// Creates an in-memory KV store (for tests and offline CLI).
    pub fn in_memory() -> Self {
        Self {
            inner: Mutex::new(KvInner::default()),
        }
    }

    /// Creates a persistent KV store rooted at `dir`.
    pub fn with_dir(dir: impl AsRef<Path>) -> Self {
        let root = dir.as_ref().to_path_buf();
        let _ = fs::create_dir_all(&root);
        Self {
            inner: Mutex::new(KvInner {
                root_dir: Some(root),
                ..KvInner::default()
            }),
        }
    }

    /// Reads a UTF-8 JSON value string for `(widget_id, key)`.
    pub fn get_value(&self, widget_id: &str, key: &str) -> Option<String> {
        let mut inner = self.inner.lock().ok()?;
        ensure_loaded(&mut inner, widget_id);
        inner.maps.get(widget_id).and_then(|m| m.get(key)).cloned()
    }

    /// Writes a JSON/string value respecting the `16 KB` value cap and `128 KB` widget quota.
    pub fn set_value(&self, widget_id: &str, key: &str, val: &str) -> Result<(), String> {
        if key.is_empty() || key.len() > 128 {
            return Err("KV key length must be 1..=128 bytes".to_string());
        }
        if val.len() > WIDGET_KV_VALUE_MAX_BYTES {
            return Err(format!("KV value exceeds {WIDGET_KV_VALUE_MAX_BYTES} byte limit"));
        }
        let mut inner = self.inner.lock().map_err(|_| "KV lock poisoned")?;
        ensure_loaded(&mut inner, widget_id);

        let cur_bytes = inner.byte_sizes.get(widget_id).copied().unwrap_or(0);
        let (was_empty, existing_val_len) = match inner.maps.get(widget_id) {
            Some(map) => {
                if let Some(existing) = map.get(key) {
                    if existing == val {
                        return Ok(());
                    }
                    (false, Some(json_escaped_str_len(existing)))
                } else {
                    (map.is_empty(), None)
                }
            }
            None => (true, None),
        };

        let new_val_len = json_escaped_str_len(val);
        let next_bytes = match existing_val_len {
            Some(old_val_len) => cur_bytes.saturating_sub(old_val_len).saturating_add(new_val_len),
            None => {
                let entry_len = json_escaped_str_len(key) + 1 + new_val_len;
                if was_empty {
                    2 + entry_len
                } else {
                    cur_bytes + 1 + entry_len
                }
            }
        };
        if next_bytes > WIDGET_KV_MAX_BYTES {
            return Err(format!("widget `{widget_id}` KV exceeded {WIDGET_KV_MAX_BYTES} byte cap"));
        }

        let map = inner.maps.entry(widget_id.to_string()).or_default();
        map.insert(key.to_string(), val.to_string());
        inner.byte_sizes.insert(widget_id.to_string(), next_bytes);
        bump_dirty(&mut inner, widget_id);
        Ok(())
    }

    /// Deletes a key from `(widget_id)`.
    pub fn remove_key(&self, widget_id: &str, key: &str) {
        if let Ok(mut inner) = self.inner.lock() {
            ensure_loaded(&mut inner, widget_id);
            let removed = inner.maps.get_mut(widget_id).and_then(|m| {
                let old = m.remove(key)?;
                Some((old, m.is_empty()))
            });
            let Some((old_val, now_empty)) = removed else {
                return;
            };
            let new_size = if now_empty {
                0
            } else {
                let cur = inner.byte_sizes.get(widget_id).copied().unwrap_or(0);
                let delta = 1 + json_escaped_str_len(key) + 1 + json_escaped_str_len(&old_val);
                cur.saturating_sub(delta)
            };
            inner.byte_sizes.insert(widget_id.to_string(), new_size);
            bump_dirty(&mut inner, widget_id);
        }
    }

    /// Clears all persisted KV entries for `widget_id` (used by Dev Mode `Clear KV`).
    pub fn clear_widget(&self, widget_id: &str) {
        let remove_path = if let Ok(mut inner) = self.inner.lock() {
            inner.maps.insert(widget_id.to_string(), BTreeMap::new());
            inner.byte_sizes.insert(widget_id.to_string(), 0);
            let ver = inner.versions.entry(widget_id.to_string()).or_insert(0);
            *ver = ver.wrapping_add(1);
            inner.dirty.remove(widget_id);
            if inner.dirty.is_empty() {
                inner.last_dirty_at = None;
                inner.next_retry_at = None;
                inner.consecutive_failures = 0;
            }
            kv_file_path(inner.root_dir.as_deref(), widget_id)
        } else {
            None
        };
        if let Some(path) = remove_path {
            let _ = fs::remove_file(path);
        }
    }

    /// Current serialized byte footprint for `widget_id`.
    pub fn bytes_used(&self, widget_id: &str) -> usize {
        if let Ok(mut inner) = self.inner.lock() {
            ensure_loaded(&mut inner, widget_id);
            return inner.byte_sizes.get(widget_id).copied().unwrap_or(0);
        }
        0
    }

    /// Returns remaining debounce/backoff time if any dirty KV entries are queued for flush.
    pub fn pending_flush_delay(&self) -> Option<Duration> {
        let inner = self.inner.lock().ok()?;
        if inner.dirty.is_empty() {
            return None;
        }
        let now = Instant::now();
        let debounce_rem = inner
            .last_dirty_at
            .map_or(Duration::ZERO, |t| KV_WRITE_DEBOUNCE.saturating_sub(t.elapsed()));
        let retry_rem = inner
            .next_retry_at
            .map_or(Duration::ZERO, |t| t.saturating_duration_since(now));
        Some(debounce_rem.max(retry_rem))
    }

    /// Flushes dirty KV files atomically (`tmp + rename`) outside the Mutex once debounce elapses,
    /// applying exponential backoff across consecutive disk write failures.
    pub fn flush_if_due(&self, force: bool) {
        let jobs = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            if inner.dirty.is_empty() {
                return;
            }
            let now = Instant::now();
            if !force {
                if let Some(ts) = inner.last_dirty_at
                    && ts.elapsed() < KV_WRITE_DEBOUNCE
                {
                    return;
                }
                if let Some(retry_at) = inner.next_retry_at
                    && now < retry_at
                {
                    return;
                }
            }
            let dirty_ids: Vec<String> = inner.dirty.iter().cloned().collect();
            let mut snapshot = Vec::with_capacity(dirty_ids.len());
            for wid in dirty_ids {
                let Some(path) = kv_file_path(inner.root_dir.as_deref(), &wid) else {
                    inner.dirty.remove(&wid);
                    continue;
                };
                let Some(map) = inner.maps.get(&wid) else {
                    inner.dirty.remove(&wid);
                    continue;
                };
                let ver = inner.versions.get(&wid).copied().unwrap_or(0);
                snapshot.push((wid, ver, path, map.clone()));
            }
            if inner.dirty.is_empty() {
                inner.last_dirty_at = None;
                inner.next_retry_at = None;
                inner.consecutive_failures = 0;
                return;
            }
            snapshot
        };

        let mut succeeded: Vec<(String, u64)> = Vec::with_capacity(jobs.len());
        let mut failed_any = false;
        for (wid, ver, path, map) in jobs {
            let Ok(bytes) = serde_json::to_vec_pretty(&map) else {
                succeeded.push((wid, ver));
                continue;
            };
            let tmp = path.with_extension("json.tmp");
            match fs::write(&tmp, &bytes).and_then(|()| fs::rename(&tmp, &path)) {
                Ok(()) => succeeded.push((wid, ver)),
                Err(err) => {
                    eprintln!(
                        "[shell-widgets] failed to flush KV store `{}`: {err}",
                        path.display()
                    );
                    let _ = fs::remove_file(&tmp);
                    failed_any = true;
                }
            }
        }

        if let Ok(mut inner) = self.inner.lock() {
            for (wid, ver) in succeeded {
                if inner.versions.get(&wid).copied().unwrap_or(0) == ver {
                    inner.dirty.remove(&wid);
                }
            }
            if inner.dirty.is_empty() {
                inner.last_dirty_at = None;
                inner.next_retry_at = None;
                inner.consecutive_failures = 0;
            } else if failed_any {
                inner.consecutive_failures = inner.consecutive_failures.saturating_add(1);
                let shift = inner.consecutive_failures.min(MAX_RETRY_BACKOFF_SHIFT);
                let backoff = KV_WRITE_DEBOUNCE.saturating_mul(1u32 << shift);
                inner.next_retry_at = Some(Instant::now() + backoff);
            }
        }
    }
}

fn bump_dirty(inner: &mut KvInner, widget_id: &str) {
    let ver = inner.versions.entry(widget_id.to_string()).or_insert(0);
    *ver = ver.wrapping_add(1);
    inner.dirty.insert(widget_id.to_string());
    inner.last_dirty_at = Some(Instant::now());
}

/// Exact UTF-8 JSON-encoded byte length of `s` (including surrounding quotes) matching `serde_json`.
#[inline]
fn json_escaped_str_len(s: &str) -> usize {
    let mut len = 2;
    for &b in s.as_bytes() {
        len += match b {
            b'"' | b'\\' | 0x08 | 0x09 | 0x0A | 0x0C | 0x0D => 2,
            0x00..=0x1F => 6,
            _ => 1,
        };
    }
    len
}

fn map_json_byte_len(map: &BTreeMap<String, String>) -> usize {
    if map.is_empty() {
        return 0;
    }
    let mut total = 2 + map.len().saturating_sub(1);
    for (k, v) in map {
        total += json_escaped_str_len(k) + 1 + json_escaped_str_len(v);
    }
    total
}

fn kv_file_path(root: Option<&Path>, widget_id: &str) -> Option<PathBuf> {
    let dir = root?;
    let safe: String = widget_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    Some(dir.join(format!("{safe}.json")))
}

fn ensure_loaded(inner: &mut KvInner, widget_id: &str) {
    if inner.maps.contains_key(widget_id) {
        return;
    }
    let Some(path) = kv_file_path(inner.root_dir.as_deref(), widget_id) else {
        inner.maps.insert(widget_id.to_string(), BTreeMap::new());
        inner.byte_sizes.insert(widget_id.to_string(), 0);
        return;
    };
    let parsed: BTreeMap<String, String> = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let size = map_json_byte_len(&parsed);
    inner.maps.insert(widget_id.to_string(), parsed);
    inner.byte_sizes.insert(widget_id.to_string(), size);
}

/// Installs `::host::storage::{get_str, set_str, remove, clear}` gated on `"storage.kv"`.
pub fn install_storage_module(
    ctx: &mut rune_script::Context,
    exec_slot: HostExecSlot,
) -> Result<(), ContextError> {
    let mut m = Module::with_crate_item("host", ["storage"])?;

    let c_get = exec_slot.clone();
    m.function("get_str", move |key: &str| -> VmResult<Option<String>> {
        let Some(host) = current_exec_ctx(&c_get) else {
            return VmResult::Ok(None);
        };
        if let Err(err) = host.require_permission("storage.kv") {
            return VmResult::Err(VmError::panic(err));
        }
        VmResult::Ok(host.kv_store.get_value(&host.manifest.id, key))
    })
    .build()?;

    let c_set = exec_slot.clone();
    m.function("set_str", move |key: &str, val: &str| -> VmResult<()> {
        let Some(host) = current_exec_ctx(&c_set) else {
            return VmResult::Ok(());
        };
        if let Err(err) = host.require_permission("storage.kv") {
            return VmResult::Err(VmError::panic(err));
        }
        if let Err(err) = host.kv_store.set_value(&host.manifest.id, key, val) {
            return VmResult::Err(VmError::panic(err));
        }
        VmResult::Ok(())
    })
    .build()?;

    let c_rm = exec_slot.clone();
    m.function("remove", move |key: &str| -> VmResult<()> {
        let Some(host) = current_exec_ctx(&c_rm) else {
            return VmResult::Ok(());
        };
        if let Err(err) = host.require_permission("storage.kv") {
            return VmResult::Err(VmError::panic(err));
        }
        host.kv_store.remove_key(&host.manifest.id, key);
        VmResult::Ok(())
    })
    .build()?;

    m.function("clear", move || -> VmResult<()> {
        let Some(host) = current_exec_ctx(&exec_slot) else {
            return VmResult::Ok(());
        };
        if let Err(err) = host.require_permission("storage.kv") {
            return VmResult::Err(VmError::panic(err));
        }
        host.kv_store.clear_widget(&host.manifest.id);
        VmResult::Ok(())
    })
    .build()?;

    ctx.install(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_byte_accounting_matches_serde_json_and_idempotent_writes_skip_dirty() {
        let store = WidgetKvStore::in_memory();
        let pairs = [
            ("k1", "hello \"world\"\nline2\t\\end\x01"),
            ("中文键", "你好，桌面组件"),
            ("k2", "simple"),
        ];
        let mut expected = BTreeMap::new();
        for (k, v) in pairs {
            store.set_value("w1", k, v).unwrap();
            expected.insert(k.to_string(), v.to_string());
            assert_eq!(
                store.bytes_used("w1"),
                serde_json::to_vec(&expected).unwrap().len()
            );
        }
        // Overwrite with identical value must be idempotent and not re-dirty after flush.
        store.flush_if_due(true);
        assert!(store.pending_flush_delay().is_none());
        store.set_value("w1", "k2", "simple").unwrap();
        assert!(store.pending_flush_delay().is_none());

        // Overwrite with new value updates exact byte count.
        store.set_value("w1", "k2", "longer_value_\n_with_escape").unwrap();
        expected.insert("k2".to_string(), "longer_value_\n_with_escape".to_string());
        assert_eq!(
            store.bytes_used("w1"),
            serde_json::to_vec(&expected).unwrap().len()
        );

        // Remove key updates exact byte count.
        store.remove_key("w1", "k1");
        expected.remove("k1");
        assert_eq!(
            store.bytes_used("w1"),
            serde_json::to_vec(&expected).unwrap().len()
        );
    }
}
