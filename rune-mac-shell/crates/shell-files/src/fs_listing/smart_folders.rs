//! Persisted saved dynamic search Smart Folders (`SR-P2-02`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::model::{FilterSpec, SearchCategoryFilter, SearchScope, SmartFolderDef};

use super::search::SearchOptions;

/// Atomically persisted JSON store managing user-saved dynamic Smart Folders (`SR-P2-02`).
#[derive(Debug, Clone)]
pub struct SmartFolderStore {
    path: PathBuf,
    folders: Vec<SmartFolderDef>,
}

impl SmartFolderStore {
    /// Loads saved Smart Folders from `path`, initializing an empty store if the file does not exist.
    pub fn load(path: PathBuf) -> io::Result<Self> {
        if !path.exists() {
            return Ok(Self {
                path,
                folders: Vec::new(),
            });
        }
        let raw = fs::read_to_string(&path)?;
        let folders: Vec<SmartFolderDef> = if raw.trim().is_empty() {
            Vec::new()
        } else {
            serde_json::from_str(&raw).map_err(|err| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid smart folders JSON: {err}"),
                )
            })?
        };
        Ok(Self { path, folders })
    }

    /// Creates an empty in-memory store bound to `path` without touching disk until [`Self::save`].
    #[must_use]
    pub fn empty(path: PathBuf) -> Self {
        Self {
            path,
            folders: Vec::new(),
        }
    }

    /// Returns built-in starter Smart Folder presets that users can optionally pin to the sidebar.
    #[must_use]
    pub fn default_presets() -> Vec<SmartFolderDef> {
        vec![
            SmartFolderDef {
                id: "preset-recent-docs".to_string(),
                name: "Recent Documents".to_string(),
                query: "dm:7d type:document".to_string(),
                root: None,
                scope: SearchScope::Global,
                category: SearchCategoryFilter::Document,
                use_regex: false,
                match_case: false,
            },
            SmartFolderDef {
                id: "preset-large-files".to_string(),
                name: "Large Files (>100 MB)".to_string(),
                query: "size:>100mb".to_string(),
                root: None,
                scope: SearchScope::Global,
                category: SearchCategoryFilter::All,
                use_regex: false,
                match_case: false,
            },
            SmartFolderDef {
                id: "preset-images".to_string(),
                name: "All Images".to_string(),
                query: "type:image".to_string(),
                root: None,
                scope: SearchScope::Global,
                category: SearchCategoryFilter::Picture,
                use_regex: false,
                match_case: false,
            },
        ]
    }

    /// Returns all persisted Smart Folder definitions in insertion order.
    #[must_use]
    pub fn list(&self) -> &[SmartFolderDef] {
        &self.folders
    }

    /// Finds a Smart Folder by its stable `id`.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&SmartFolderDef> {
        self.folders.iter().find(|item| item.id == id)
    }

    /// Inserts or updates `def` by `def.id` and atomically persists the store to disk.
    pub fn upsert(&mut self, def: SmartFolderDef) -> io::Result<()> {
        if def.id.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "smart folder id cannot be empty",
            ));
        }
        if let Some(existing) = self.folders.iter_mut().find(|item| item.id == def.id) {
            *existing = def;
        } else {
            self.folders.push(def);
        }
        self.save()
    }

    /// Removes the Smart Folder with `id` and persists the store, returning `true` if removed.
    pub fn remove(&mut self, id: &str) -> io::Result<bool> {
        let before = self.folders.len();
        self.folders.retain(|item| item.id != id);
        if self.folders.len() == before {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    /// Atomically persists the Smart Folder list via a sibling `.tmp` file + `rename`.
    pub fn save(&self) -> io::Result<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let payload = serde_json::to_string_pretty(&self.folders).map_err(|err| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("failed to serialize smart folders: {err}"),
            )
        })?;
        let tmp_path = sibling_tmp_path(&self.path);
        fs::write(&tmp_path, payload)?;
        if fs::rename(&tmp_path, &self.path).is_err() {
            if self.path.exists() {
                fs::remove_file(&self.path)?;
            }
            fs::rename(&tmp_path, &self.path)?;
        }
        Ok(())
    }

    /// Converts a [`SmartFolderDef`] into executable [`SearchOptions`].
    #[must_use]
    pub fn to_search_options(def: &SmartFolderDef) -> SearchOptions {
        SearchOptions {
            filter: FilterSpec {
                query: def.query.clone(),
                ..FilterSpec::default()
            },
            scope: def.scope,
            category: def.category,
            match_case: def.match_case,
            use_regex: def.use_regex,
            ..SearchOptions::default()
        }
    }
}

fn sibling_tmp_path(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}
