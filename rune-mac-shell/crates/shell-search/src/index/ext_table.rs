//! Interned lowercase file extension table for O(1) `ext:` and category filtering.

use rustc_hash::FxHashMap;

/// Extension ID reserved for directories and extensionless files.
pub const EXT_NONE: u16 = 0;

/// Bitmask flags describing built-in media/file categories for an extension.
pub mod cat_mask {
    pub const DOCUMENT: u8 = 1 << 0;
    pub const PICTURE: u8 = 1 << 1;
    pub const VIDEO: u8 = 1 << 2;
    pub const AUDIO: u8 = 1 << 3;
    pub const ARCHIVE: u8 = 1 << 4;
    pub const APPLICATION: u8 = 1 << 5;
}

/// Per-volume extension interning table mapping lowercase extensions to compact `u16` IDs.
#[derive(Debug, Clone)]
pub struct ExtTable {
    entries: Vec<String>,
    cat_masks: Vec<u8>,
    lookup: FxHashMap<String, u16>,
}

impl Default for ExtTable {
    fn default() -> Self {
        Self::new()
    }
}

impl ExtTable {
    pub fn new() -> Self {
        Self {
            entries: vec![String::new()],
            cat_masks: vec![0],
            lookup: FxHashMap::default(),
        }
    }

    /// Reconstructs an extension table from persisted lowercase extension strings.
    pub fn from_entries(mut entries: Vec<String>) -> Self {
        if entries.is_empty() || !entries[0].is_empty() {
            entries.insert(0, String::new());
        }
        let mut cat_masks = Vec::with_capacity(entries.len());
        let mut lookup = FxHashMap::with_capacity_and_hasher(entries.len(), Default::default());
        for (idx, ext) in entries.iter().enumerate() {
            cat_masks.push(classify_ext_lower(ext));
            if idx > 0
                && let Ok(id) = u16::try_from(idx)
            {
                lookup.insert(ext.clone(), id);
            }
        }
        Self {
            entries,
            cat_masks,
            lookup,
        }
    }

    /// Interns a lowercase extension (without leading dot) and returns its `u16` ID.
    pub fn intern_lower(&mut self, ext_lower: &str) -> u16 {
        if ext_lower.is_empty() {
            return EXT_NONE;
        }
        if let Some(&id) = self.lookup.get(ext_lower) {
            return id;
        }
        let Ok(id) = u16::try_from(self.entries.len()) else {
            return EXT_NONE;
        };
        let owned = ext_lower.to_string();
        let mask = classify_ext_lower(&owned);
        self.entries.push(owned.clone());
        self.cat_masks.push(mask);
        self.lookup.insert(owned, id);
        id
    }

    /// Interns the extension extracted from a lowercased filename (returns `EXT_NONE` for dirs).
    #[inline]
    pub fn intern_from_lower_name(&mut self, lower_name: &str, is_dir: bool) -> u16 {
        if is_dir {
            return EXT_NONE;
        }
        match extract_ext_from_name(lower_name) {
            Some(ext) => self.intern_lower(ext),
            None => EXT_NONE,
        }
    }

    /// Resolves a lowercase extension string to its ID if present in this volume.
    #[inline]
    pub fn find_id(&self, ext_lower: &str) -> Option<u16> {
        let trimmed = ext_lower.trim_start_matches('.');
        if trimmed.is_empty() {
            return Some(EXT_NONE);
        }
        self.lookup.get(trimmed).copied()
    }

    /// Resolves an extension ID back to its lowercase string (empty for `EXT_NONE`).
    #[inline]
    pub fn resolve(&self, id: u16) -> &str {
        self.entries.get(id as usize).map_or("", String::as_str)
    }

    /// Returns the precomputed category bitmask for `id` in O(1).
    #[inline]
    pub fn category_mask(&self, id: u16) -> u8 {
        self.cat_masks.get(id as usize).copied().unwrap_or(0)
    }

    #[inline]
    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    pub fn estimated_bytes(&self) -> usize {
        let str_bytes: usize = self.entries.iter().map(|s| s.capacity() + 24).sum();
        str_bytes + self.cat_masks.capacity() + self.lookup.capacity() * 32
    }
}

/// Extracts the file extension (after the final `.`) if present and non-empty.
/// Leading dotfiles like `.gitignore` have no extension.
#[inline]
pub fn extract_ext_from_name(name: &str) -> Option<&str> {
    let dot = name.rfind('.')?;
    if dot == 0 || dot + 1 >= name.len() {
        return None;
    }
    let ext = &name[dot + 1..];
    if ext.len() > 24 {
        return None;
    }
    Some(ext)
}

/// Classifies a lowercase extension string into built-in NanoSearch category bitmasks.
pub fn classify_ext_lower(ext: &str) -> u8 {
    match ext {
        // Documents & code/text
        "doc" | "docx" | "pdf" | "txt" | "md" | "markdown" | "rtf" | "odt" | "xls" | "xlsx"
        | "csv" | "tsv" | "ppt" | "pptx" | "wps" | "et" | "dps" | "epub" | "mobi" | "azw3"
        | "json" | "toml" | "yaml" | "yml" | "xml" | "html" | "htm" | "css" | "js" | "ts"
        | "jsx" | "tsx" | "rs" | "py" | "c" | "h" | "cpp" | "hpp" | "cs" | "java" | "go"
        | "sql" | "sh" | "ps1" | "ini" | "cfg" | "log" | "tex" => cat_mask::DOCUMENT,
        // Pictures
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "ico" | "tif" | "tiff"
        | "heic" | "heif" | "avif" | "raw" | "cr2" | "nef" | "arw" | "dng" | "psd" | "ai"
        | "eps" | "tga" | "dds" => cat_mask::PICTURE,
        // Video
        "mp4" | "mkv" | "avi" | "mov" | "wmv" | "flv" | "webm" | "m4v" | "mpg" | "mpeg"
        | "ts_vid" | "m2ts" | "3gp" | "rmvb" | "vob" | "ogv" => cat_mask::VIDEO,
        // Audio
        "mp3" | "wav" | "flac" | "aac" | "ogg" | "oga" | "m4a" | "wma" | "opus" | "aiff"
        | "alac" | "mid" | "midi" | "ape" | "dsf" => cat_mask::AUDIO,
        // Archives
        "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "lz4" | "cab"
        | "iso" | "img" | "dmg" | "wim" | "jar" | "war" => cat_mask::ARCHIVE,
        // Applications / executables
        "exe" | "msi" | "msix" | "appx" | "bat" | "cmd" | "com" | "scr" | "lnk" | "cpl"
        | "msc" | "vbs" => cat_mask::APPLICATION,
        _ => 0,
    }
}
