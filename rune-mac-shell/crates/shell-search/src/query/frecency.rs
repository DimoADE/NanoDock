//! Frecency (Run Count + recency decay) persistence store for smart result boosting.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::RwLock;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::index::tree_path::normalize_win_path_lower;

const MAX_FRECENCY_ENTRIES: usize = 8_192;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct FrecencyEntry {
    pub run_count: u32,
    pub last_opened_epoch: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PersistedFrecency {
    version: u32,
    entries: FxHashMap<String, FrecencyEntry>,
}

/// Thread-safe Run Count & recency store persisted to JSON (`search-frecency.json`).
#[derive(Debug, Default)]
pub struct FrecencyStore {
    entries: RwLock<FxHashMap<String, FrecencyEntry>>,
}

impl FrecencyStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads frecency records from `path`, returning an empty store on missing or corrupt files.
    pub fn load_from_file(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::new();
        };
        let Ok(parsed) = serde_json::from_str::<PersistedFrecency>(&raw) else {
            return Self::new();
        };
        Self {
            entries: RwLock::new(parsed.entries),
        }
    }

    /// Atomically persists the store to `path` as JSON.
    pub fn save_to_file(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let snapshot = PersistedFrecency {
            version: 1,
            entries: self.entries.read().clone(),
        };
        let json = serde_json::to_vec_pretty(&snapshot)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;

        let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
        fs::write(&tmp, &json)?;
        if fs::rename(&tmp, path).is_err() {
            let _ = fs::remove_file(path);
            fs::rename(&tmp, path)?;
        }
        Ok(())
    }

    /// Records a file open event, incrementing its Run Count and refreshing its timestamp.
    pub fn record_open(&self, full_path: &Path) {
        let key = normalize_win_path_lower(&full_path.to_string_lossy());
        if key.is_empty() {
            return;
        }
        let now = now_epoch_secs();
        let mut guard = self.entries.write();
        let entry = guard.entry(key).or_insert(FrecencyEntry {
            run_count: 0,
            last_opened_epoch: now,
        });
        entry.run_count = entry.run_count.saturating_add(1);
        entry.last_opened_epoch = now;

        if guard.len() > MAX_FRECENCY_ENTRIES {
            prune_oldest(&mut guard, MAX_FRECENCY_ENTRIES * 3 / 4);
        }
    }

    /// Returns `(run_count, score_bonus)` for a lowercased normalized path.
    pub fn lookup_bonus(&self, lower_full_path: &str, now: i64) -> (u32, i32) {
        let guard = self.entries.read();
        let Some(entry) = guard.get(lower_full_path) else {
            return (0, 0);
        };
        let count_bonus = ((entry.run_count as f64 + 1.0).log2() * 90.0) as i32;
        let age_days = (now - entry.last_opened_epoch).max(0) / 86_400;
        let recency_bonus = if age_days <= 1 {
            120
        } else if age_days <= 7 {
            70
        } else if age_days <= 30 {
            30
        } else {
            0
        };
        (entry.run_count, (count_bonus + recency_bonus).min(450))
    }

    /// Returns `true` when there are no recorded entries (fast-path skip during ranking).
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.read().is_empty()
    }

    /// Clears all frecency records.
    pub fn clear(&self) {
        self.entries.write().clear();
    }

    pub fn len(&self) -> usize {
        self.entries.read().len()
    }
}

fn prune_oldest(map: &mut FxHashMap<String, FrecencyEntry>, keep: usize) {
    let mut keys: Vec<(String, i64)> = map
        .iter()
        .map(|(k, v)| (k.clone(), v.last_opened_epoch))
        .collect();
    keys.sort_by_key(|(_, ts)| *ts);
    let drop_count = keys.len().saturating_sub(keep);
    for (k, _) in keys.into_iter().take(drop_count) {
        map.remove(&k);
    }
}

fn now_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
