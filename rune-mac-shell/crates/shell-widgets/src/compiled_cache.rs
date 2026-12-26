//! Bounded LRU cache for compiled widget bytecode retaining all entries currently referenced by
//! mounted worker slots so unmounted / hot-reloaded scripts never accumulate unbounded bytecode.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use shell_widget_ir::WidgetCompileError;

use crate::builtins::find_builtin_source;
use crate::compiler::{CompiledWidget, compile_widget_source};
use crate::host::HostLogBuffer;

/// Maximum number of cached compiled widget scripts before least-recently-used unreferenced
/// entries are evicted. Mounted slots' entries are always retained even if > cap are mounted.
pub(crate) const MAX_COMPILED_CACHE_ENTRIES: usize = 16;

pub(crate) type CompiledCacheKey = (String, PathBuf, u64, bool);

#[derive(Default)]
pub(crate) struct CompiledCache {
    entries: HashMap<CompiledCacheKey, (Arc<CompiledWidget>, u64)>,
    access_seq: u64,
}

impl CompiledCache {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn contains_key(&self, key: &CompiledCacheKey) -> bool {
        self.entries.contains_key(key)
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    fn next_seq(&mut self) -> u64 {
        self.access_seq = self.access_seq.wrapping_add(1);
        self.access_seq
    }

    pub(crate) fn get(&mut self, key: &CompiledCacheKey) -> Option<Arc<CompiledWidget>> {
        let seq = self.next_seq();
        let entry = self.entries.get_mut(key)?;
        entry.1 = seq;
        Some(Arc::clone(&entry.0))
    }

    pub(crate) fn insert(
        &mut self,
        key: CompiledCacheKey,
        compiled: Arc<CompiledWidget>,
        protected_keys: &HashSet<CompiledCacheKey>,
    ) {
        let seq = self.next_seq();
        self.entries.insert(key.clone(), (compiled, seq));
        self.prune_unprotected(protected_keys, Some(&key));
    }

    pub(crate) fn prune_unprotected(
        &mut self,
        protected_keys: &HashSet<CompiledCacheKey>,
        keep_key: Option<&CompiledCacheKey>,
    ) {
        while self.entries.len() > MAX_COMPILED_CACHE_ENTRIES {
            let victim = self
                .entries
                .iter()
                .filter(|(k, _)| !protected_keys.contains(*k) && keep_key != Some(*k))
                .min_by_key(|(_, (_, seq))| *seq)
                .map(|(k, _)| k.clone());
            let Some(victim_key) = victim else {
                break;
            };
            self.entries.remove(&victim_key);
        }
    }

    pub(crate) fn invalidate_paths(&mut self, changed_paths: &[PathBuf]) {
        self.entries.retain(|(_, cached_path, _, _), _| {
            !changed_paths.iter().any(|p| paths_match(cached_path, p))
        });
    }
}

pub(crate) fn paths_match(slot_path: &Path, changed: &Path) -> bool {
    slot_path == changed
        || slot_path
            .file_name()
            .zip(changed.file_name())
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
}

fn hash_source_text(src: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    src.hash(&mut hasher);
    hasher.finish()
}

pub(crate) struct ResolvedCompilation {
    pub(crate) compiled: Arc<CompiledWidget>,
    pub(crate) cache_key: CompiledCacheKey,
    pub(crate) kv_source_dir: Option<PathBuf>,
}

pub(crate) fn resolve_or_compile_widget(
    widget_id: &str,
    script_path: &Path,
    dev_mode: bool,
    logs: &HostLogBuffer,
    cache: &mut CompiledCache,
    protected_keys: &HashSet<CompiledCacheKey>,
) -> Result<ResolvedCompilation, Vec<WidgetCompileError>> {
    let source_text = fs::read_to_string(script_path)
        .ok()
        .or_else(|| find_builtin_source(widget_id).map(str::to_string));
    let Some(src) = source_text else {
        return Err(vec![WidgetCompileError {
            file: script_path.display().to_string(),
            line: 1,
            col: 1,
            message: format!("widget script not found: `{widget_id}`"),
            snippet_lines: Vec::new(),
        }]);
    };

    let is_builtin = find_builtin_source(widget_id).is_some_and(|b| b == src);
    let kv_source_dir = if is_builtin {
        None
    } else {
        script_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
    };
    let cache_key = (
        widget_id.to_string(),
        script_path.to_path_buf(),
        hash_source_text(&src),
        dev_mode,
    );
    if let Some(compiled) = cache.get(&cache_key) {
        return Ok(ResolvedCompilation {
            compiled,
            cache_key,
            kv_source_dir,
        });
    }

    let name = script_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(widget_id)
        .to_string();
    let compiled = Arc::new(compile_widget_source(&name, widget_id, &src, dev_mode, Some(logs))?);
    cache.insert(cache_key.clone(), Arc::clone(&compiled), protected_keys);
    Ok(ResolvedCompilation {
        compiled,
        cache_key,
        kv_source_dir,
    })
}
