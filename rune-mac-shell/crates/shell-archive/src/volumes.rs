//! Multi-volume archive discovery, concatenated `Read + Seek` reader, and streaming `SplitWriter`.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::model::{ArchiveError, ArchiveResult};

/// Discovers ordered volume parts for split archives (`.001`/`.002`, `.z01`+`.zip`, `.part1.rar`).
///
/// Returns `ArchiveError::MissingVolume` whenever any part in the sequence is absent.
pub fn discover_volumes(path: &Path) -> ArchiveResult<Vec<PathBuf>> {
    let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
        return Ok(vec![path.to_path_buf()]);
    };
    let parent = path.parent().unwrap_or_else(|| Path::new("."));

    if let Some((base, width)) = parse_numeric_split(file_name) {
        return discover_numeric_sequence(parent, &base, width);
    }
    if let Some((base, width)) = parse_part_rar(file_name) {
        return discover_part_rar_sequence(parent, &base, width);
    }
    if let Some(base) = parse_z_split_zip(file_name) {
        return discover_z_zip_sequence(parent, &base);
    }
    if let Some(base) = strip_ci_suffix(file_name, ".zip")
        && parent.join(format!("{base}.z01")).is_file()
    {
        return discover_z_zip_sequence(parent, base);
    }
    Ok(vec![path.to_path_buf()])
}

struct VolumePart {
    path: PathBuf,
    start_offset: u64,
    len: u64,
}

/// Logical `Read + Seek` stream concatenating ordered multi-volume archive parts seamlessly.
pub struct MultiVolumeReader {
    parts: Vec<VolumePart>,
    total_len: u64,
    pos: u64,
    active_idx: Option<usize>,
    active_file: Option<File>,
}

impl MultiVolumeReader {
    /// Opens an explicit ordered list of volume part files.
    pub fn open(paths: Vec<PathBuf>) -> ArchiveResult<Self> {
        if paths.is_empty() {
            return Err(ArchiveError::Other("no volume paths provided".to_string()));
        }
        let mut parts = Vec::with_capacity(paths.len());
        let mut offset = 0u64;
        for path in paths {
            let len = fs::metadata(&path)?.len();
            parts.push(VolumePart {
                path,
                start_offset: offset,
                len,
            });
            offset = offset.saturating_add(len);
        }
        Ok(Self {
            parts,
            total_len: offset,
            pos: 0,
            active_idx: None,
            active_file: None,
        })
    }

    /// Discovers volumes starting from `path` and opens a concatenated reader.
    pub fn open_discovered(path: &Path) -> ArchiveResult<(Self, Vec<PathBuf>)> {
        let paths = discover_volumes(path)?;
        let reader = Self::open(paths.clone())?;
        Ok((reader, paths))
    }

    /// Returns total combined byte length across all volume parts.
    #[must_use]
    pub const fn total_len(&self) -> u64 {
        self.total_len
    }

    fn locate_part(&self, pos: u64) -> Option<(usize, u64)> {
        if pos >= self.total_len {
            return None;
        }
        let idx = self
            .parts
            .partition_point(|p| p.start_offset.saturating_add(p.len) <= pos);
        let part = self.parts.get(idx)?;
        Some((idx, pos - part.start_offset))
    }

    fn ensure_part_handle(&mut self, idx: usize, local_offset: u64) -> io::Result<&mut File> {
        if self.active_idx != Some(idx) {
            self.active_file = Some(File::open(&self.parts[idx].path)?);
            self.active_idx = Some(idx);
        }
        let file = self
            .active_file
            .as_mut()
            .ok_or_else(|| io::Error::other("missing active volume handle"))?;
        file.seek(SeekFrom::Start(local_offset))?;
        Ok(file)
    }
}

impl Read for MultiVolumeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.total_len {
            return Ok(0);
        }
        let mut total_read = 0usize;
        while total_read < buf.len() && self.pos < self.total_len {
            let Some((idx, local_offset)) = self.locate_part(self.pos) else {
                break;
            };
            let to_read = (buf.len() - total_read).min((self.parts[idx].len - local_offset) as usize);
            let file = self.ensure_part_handle(idx, local_offset)?;
            let n = file.read(&mut buf[total_read..total_read + to_read])?;
            if n == 0 {
                break;
            }
            total_read += n;
            self.pos += n as u64;
        }
        Ok(total_read)
    }
}

impl Seek for MultiVolumeReader {
    fn seek(&mut self, style: SeekFrom) -> io::Result<u64> {
        self.pos = compute_seek_pos(self.pos, self.total_len, style)?;
        Ok(self.pos)
    }
}

/// Streaming `Write + Seek` split writer emitting fixed-size `.001`, `.002`, ... part files.
pub struct SplitWriter {
    base_path: PathBuf,
    part_size: u64,
    pos: u64,
    total_len: u64,
    part_paths: Vec<PathBuf>,
    active_idx: Option<usize>,
    active_file: Option<File>,
}

impl SplitWriter {
    /// Creates a streaming split writer producing `<base_path>.001`, `.002`, ... parts.
    pub fn new(base_path: PathBuf, part_size: u64) -> ArchiveResult<Self> {
        if part_size == 0 {
            return Err(ArchiveError::Other(
                "split volume size must be greater than zero".to_string(),
            ));
        }
        if let Some(parent) = base_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let mut writer = Self {
            base_path: strip_existing_001(&base_path),
            part_size,
            pos: 0,
            total_len: 0,
            part_paths: Vec::new(),
            active_idx: None,
            active_file: None,
        };
        writer.ensure_part_exists(0)?;
        Ok(writer)
    }

    #[must_use]
    pub fn part_paths(&self) -> &[PathBuf] {
        &self.part_paths
    }

    /// Flushes and closes the active volume part, returning all generated part paths.
    pub fn finish(mut self) -> io::Result<Vec<PathBuf>> {
        self.flush()?;
        self.active_file = None;
        self.active_idx = None;
        Ok(self.part_paths)
    }

    fn path_for_index(&self, idx: usize) -> PathBuf {
        let mut os = self.base_path.as_os_str().to_os_string();
        os.push(format!(".{:03}", idx + 1));
        PathBuf::from(os)
    }

    fn ensure_part_exists(&mut self, idx: usize) -> io::Result<()> {
        while self.part_paths.len() <= idx {
            let p = self.path_for_index(self.part_paths.len());
            OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(true)
                .open(&p)?;
            self.part_paths.push(p);
        }
        Ok(())
    }

    fn open_part_for_write(&mut self, idx: usize, local_offset: u64) -> io::Result<&mut File> {
        self.ensure_part_exists(idx)?;
        if self.active_idx != Some(idx) {
            if let Some(prev) = self.active_file.as_mut() {
                prev.flush()?;
            }
            self.active_file = Some(
                OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&self.part_paths[idx])?,
            );
            self.active_idx = Some(idx);
        }
        let file = self
            .active_file
            .as_mut()
            .ok_or_else(|| io::Error::other("missing active split writer file"))?;
        file.seek(SeekFrom::Start(local_offset))?;
        Ok(file)
    }
}

impl Write for SplitWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut written = 0usize;
        while written < buf.len() {
            let idx = (self.pos / self.part_size) as usize;
            let local_offset = self.pos % self.part_size;
            let chunk = (buf.len() - written).min((self.part_size - local_offset) as usize);
            let file = self.open_part_for_write(idx, local_offset)?;
            file.write_all(&buf[written..written + chunk])?;
            written += chunk;
            self.pos += chunk as u64;
            self.total_len = self.total_len.max(self.pos);
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(file) = self.active_file.as_mut() {
            file.flush()?;
        }
        Ok(())
    }
}

impl Seek for SplitWriter {
    fn seek(&mut self, style: SeekFrom) -> io::Result<u64> {
        self.pos = compute_seek_pos(self.pos, self.total_len, style)?;
        Ok(self.pos)
    }
}

fn compute_seek_pos(pos: u64, total_len: u64, style: SeekFrom) -> io::Result<u64> {
    let next = match style {
        SeekFrom::Start(o) => i128::from(o),
        SeekFrom::Current(d) => i128::from(pos) + i128::from(d),
        SeekFrom::End(d) => i128::from(total_len) + i128::from(d),
    };
    if next < 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cannot seek before start of volume stream",
        ));
    }
    Ok(u64::try_from(next).unwrap_or(u64::MAX))
}

fn strip_existing_001(path: &Path) -> PathBuf {
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(parse_numeric_split)
        .map_or_else(|| path.to_path_buf(), |(base, _)| path.with_file_name(base))
}

fn parse_numeric_split(name: &str) -> Option<(String, usize)> {
    let dot = name.rfind('.')?;
    let ext = &name[dot + 1..];
    (ext.len() >= 3 && ext.bytes().all(|b| b.is_ascii_digit()))
        .then(|| (name[..dot].to_string(), ext.len()))
}

fn parse_z_split_zip(name: &str) -> Option<String> {
    let dot = name.rfind('.')?;
    let lower = name[dot + 1..].to_ascii_lowercase();
    (lower.len() >= 3 && lower.starts_with('z') && lower[1..].bytes().all(|b| b.is_ascii_digit()))
        .then(|| name[..dot].to_string())
}

fn parse_part_rar(name: &str) -> Option<(String, usize)> {
    let without_rar = strip_ci_suffix(name, ".rar")?;
    let idx = without_rar.to_ascii_lowercase().rfind(".part")?;
    let digits = &without_rar[idx + 5..];
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| (without_rar[..idx].to_string(), digits.len()))
}

fn strip_ci_suffix<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    (s.len() >= suffix.len() && s[s.len() - suffix.len()..].eq_ignore_ascii_case(suffix))
        .then(|| &s[..s.len() - suffix.len()])
}

fn validate_contiguous(
    found: &BTreeMap<u32, PathBuf>,
    extra_found: usize,
    fmt_missing: impl Fn(u32) -> String,
) -> ArchiveResult<Vec<PathBuf>> {
    let max_num = found.keys().next_back().copied().unwrap_or(0);
    if max_num == 0 {
        return Err(ArchiveError::MissingVolume {
            missing_file: fmt_missing(1),
            found_count: extra_found,
        });
    }
    let mut ordered = Vec::with_capacity(max_num as usize);
    for idx in 1..=max_num {
        match found.get(&idx) {
            Some(p) => ordered.push(p.clone()),
            None => {
                return Err(ArchiveError::MissingVolume {
                    missing_file: fmt_missing(idx),
                    found_count: found.len() + extra_found,
                });
            }
        }
    }
    Ok(ordered)
}

fn discover_numeric_sequence(parent: &Path, base: &str, width: usize) -> ArchiveResult<Vec<PathBuf>> {
    let mut found = BTreeMap::new();
    let prefix = format!("{base}.");
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let fname = entry.file_name().to_string_lossy().into_owned();
        if fname.len() > prefix.len() && fname[..prefix.len()].eq_ignore_ascii_case(&prefix) {
            let ext = &fname[prefix.len()..];
            if ext.len() >= 3
                && ext.bytes().all(|b| b.is_ascii_digit())
                && let Ok(num) = ext.parse::<u32>()
                && num >= 1
            {
                found.insert(num, entry.path());
            }
        }
    }
    validate_contiguous(&found, 0, |i| format!("{base}.{i:0width$}"))
}

fn discover_z_zip_sequence(parent: &Path, base: &str) -> ArchiveResult<Vec<PathBuf>> {
    let mut found = BTreeMap::new();
    let prefix = format!("{base}.");
    let mut final_zip = None;
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let fname = entry.file_name().to_string_lossy().into_owned();
        if fname.eq_ignore_ascii_case(&format!("{base}.zip")) {
            final_zip = Some(entry.path());
        } else if fname.len() > prefix.len() && fname[..prefix.len()].eq_ignore_ascii_case(&prefix) {
            let ext = fname[prefix.len()..].to_ascii_lowercase();
            if ext.len() >= 3
                && ext.starts_with('z')
                && ext[1..].bytes().all(|b| b.is_ascii_digit())
                && let Ok(num) = ext[1..].parse::<u32>()
                && num >= 1
            {
                found.insert(num, entry.path());
            }
        }
    }
    let mut ordered = if found.is_empty() {
        Vec::new()
    } else {
        validate_contiguous(&found, usize::from(final_zip.is_some()), |i| {
            format!("{base}.z{i:02}")
        })?
    };
    let zip_path = final_zip.ok_or_else(|| ArchiveError::MissingVolume {
        missing_file: format!("{base}.zip"),
        found_count: found.len(),
    })?;
    ordered.push(zip_path);
    Ok(ordered)
}

fn discover_part_rar_sequence(parent: &Path, base: &str, width: usize) -> ArchiveResult<Vec<PathBuf>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let fname = entry.file_name().to_string_lossy().into_owned();
        if let Some((cand_base, _)) = parse_part_rar(&fname)
            && cand_base.eq_ignore_ascii_case(base)
        {
            let without_rar = strip_ci_suffix(&fname, ".rar").unwrap_or("");
            let idx = without_rar.to_ascii_lowercase().rfind(".part").unwrap_or(0);
            if let Ok(num) = without_rar[idx + 5..].parse::<u32>()
                && num >= 1
            {
                found.insert(num, entry.path());
            }
        }
    }
    validate_contiguous(&found, 0, |i| format!("{base}.part{i:0width$}.rar"))
}
