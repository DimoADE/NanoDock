//! Zero-dependency 256-color GIF89a LZW animation encoder & recording configuration ported from
//! RustPin (`rustpin-recorder/src/lib.rs`).

use std::cell::RefCell;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

const LZW_TABLE_SIZE: usize = 8192;
const LZW_TABLE_MASK: usize = LZW_TABLE_SIZE - 1;
const STREAM_WRITER_CAPACITY: usize = 256 * 1024;
static NEXT_GIF_STREAM_ID: AtomicU64 = AtomicU64::new(1);

/// Region screen-recording output format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RecordFormat {
    #[default]
    Mp4,
    Gif,
}

impl RecordFormat {
    pub const ALL: [Self; 2] = [Self::Mp4, Self::Gif];

    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Gif => "gif",
        }
    }
}

/// Recording frame rate, countdown delay, and GIF memory cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordConfig {
    pub fps: u32,
    pub delay_secs: u32,
    pub max_frames: usize,
}

impl Default for RecordConfig {
    fn default() -> Self {
        Self {
            fps: 30,
            delay_secs: 0,
            max_frames: 900,
        }
    }
}

struct CompressedFrame {
    lzw_subblocks: Vec<u8>,
    delay_cs: u16,
}

/// Where encoded GIF frames live between `push_bgra_frame` and `save_gif`/`encode_gif`.
///
/// Primary path streams each encoded frame straight to a temporary file so a 900-frame 1080p
/// recording never pins 45–180 MB in RAM; the in-memory variant is only a fallback when the
/// temp file cannot be created.
enum FrameBacking {
    File {
        path: PathBuf,
        writer: RefCell<Option<BufWriter<File>>>,
        frame_byte_lens: Vec<usize>,
    },
    Memory(Vec<CompressedFrame>),
}

impl FrameBacking {
    fn frame_count(&self) -> usize {
        match self {
            Self::File { frame_byte_lens, .. } => frame_byte_lens.len(),
            Self::Memory(frames) => frames.len(),
        }
    }

    fn frame_byte_len(&self, index: usize) -> Option<usize> {
        match self {
            Self::File { frame_byte_lens, .. } => frame_byte_lens.get(index).copied(),
            Self::Memory(frames) => frames.get(index).map(|f| f.lzw_subblocks.len()),
        }
    }
}

/// Fixed-size open-addressing LZW dictionary (`(key, code, generation)`) supporting O(1) clear.
struct LzwTable {
    entries: Box<[(u32, u16, u16); LZW_TABLE_SIZE]>,
    generation: u16,
}

impl LzwTable {
    fn new() -> Self {
        let entries = vec![(0u32, 0u16, 0u16); LZW_TABLE_SIZE]
            .into_boxed_slice()
            .try_into()
            .expect("LZW table size must be 8192");
        Self {
            entries,
            generation: 1,
        }
    }

    #[inline]
    fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.entries.fill((0, 0, 0));
            self.generation = 1;
        }
    }

    #[inline]
    fn lookup_or_slot(&self, key: u32) -> (Option<u16>, usize) {
        let mut slot = (key.wrapping_mul(2_654_435_761) >> 19) as usize & LZW_TABLE_MASK;
        loop {
            let (entry_key, entry_code, entry_gen) = self.entries[slot];
            if entry_gen != self.generation {
                return (None, slot);
            }
            if entry_key == key {
                return (Some(entry_code), slot);
            }
            slot = (slot + 1) & LZW_TABLE_MASK;
        }
    }

    #[inline]
    fn insert_at(&mut self, slot: usize, key: u32, code: u16) {
        self.entries[slot] = (key, code, self.generation);
    }
}

/// Zero-dependency 256-color quantized GIF89a loop encoder.
pub struct GifRecorder {
    width: u16,
    height: u16,
    config: RecordConfig,
    backing: FrameBacking,
    lzw_table: LzwTable,
    scratch_subblocks: Vec<u8>,
}

fn write_gif_header<W: Write>(w: &mut W, width: u16, height: u16) -> io::Result<()> {
    w.write_all(b"GIF89a")?;
    w.write_all(&width.to_le_bytes())?;
    w.write_all(&height.to_le_bytes())?;
    w.write_all(&[0xF7, 0x00, 0x00])?;
    let palette = build_global_palette();
    w.write_all(&palette)?;
    // NETSCAPE2.0 infinite-loop application extension.
    w.write_all(&[
        0x21, 0xFF, 0x0B, b'N', b'E', b'T', b'S', b'C', b'A', b'P', b'E', b'2', b'.', b'0',
        0x03, 0x01, 0x00, 0x00, 0x00,
    ])
}

fn write_gif_frame<W: Write>(
    w: &mut W,
    width: u16,
    height: u16,
    delay_cs: u16,
    lzw_subblocks: &[u8],
) -> io::Result<()> {
    w.write_all(&[0x21, 0xF9, 0x04, 0x04])?;
    w.write_all(&delay_cs.to_le_bytes())?;
    w.write_all(&[0x00, 0x00])?;
    w.write_all(&[0x2C])?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&0u16.to_le_bytes())?;
    w.write_all(&width.to_le_bytes())?;
    w.write_all(&height.to_le_bytes())?;
    w.write_all(&[0x00])?;
    w.write_all(&[8u8])?;
    w.write_all(lzw_subblocks)?;
    w.write_all(&[0x00])
}

fn create_stream_backing(width: u16, height: u16) -> Option<FrameBacking> {
    let id = NEXT_GIF_STREAM_ID.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "nanoshot_gif_stream_{}_{}.tmp",
        std::process::id(),
        id
    ));
    let file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .read(true)
        .write(true)
        .open(&path)
        .ok()?;
    let mut writer = BufWriter::with_capacity(STREAM_WRITER_CAPACITY, file);
    if write_gif_header(&mut writer, width, height).is_err() || writer.flush().is_err() {
        let _ = fs::remove_file(&path);
        return None;
    }
    Some(FrameBacking::File {
        path,
        writer: RefCell::new(Some(writer)),
        frame_byte_lens: Vec::new(),
    })
}

impl GifRecorder {
    #[must_use]
    pub fn new(width: u32, height: u32, config: RecordConfig) -> Self {
        let width = width.min(u32::from(u16::MAX)) as u16;
        let height = height.min(u32::from(u16::MAX)) as u16;
        let backing = create_stream_backing(width, height)
            .unwrap_or_else(|| FrameBacking::Memory(Vec::new()));
        Self {
            width,
            height,
            config,
            backing,
            lzw_table: LzwTable::new(),
            scratch_subblocks: Vec::new(),
        }
    }

    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.backing.frame_count()
    }

    /// Returns the encoded LZW subblock byte length of the `index`-th buffered frame (for tests
    /// and diagnostics without holding the compressed frames in memory).
    #[must_use]
    pub fn encoded_frame_len(&self, index: usize) -> Option<usize> {
        self.backing.frame_byte_len(index)
    }

    /// Quantizes and LZW-compresses one top-down BGRA8 frame; returns `false` once `max_frames` is reached.
    pub fn push_bgra_frame(&mut self, bgra: &[u8], width: u32, height: u32, delay_ms: u32) -> bool {
        if self.backing.frame_count() >= self.config.max_frames {
            return false;
        }
        if width as u16 != self.width || height as u16 != self.height {
            return false;
        }
        let pixel_count = (self.width as usize) * (self.height as usize);
        if bgra.len() < pixel_count * 4 {
            return false;
        }

        let mut lzw_subblocks = std::mem::take(&mut self.scratch_subblocks);
        lzw_subblocks.clear();
        lzw_subblocks.reserve((pixel_count / 8).clamp(256, 65_536));
        encode_lzw_subblocks_bgra(
            &mut lzw_subblocks,
            &bgra[..pixel_count * 4],
            &mut self.lzw_table,
        );

        let delay_cs = ((delay_ms + 5) / 10).clamp(2, 600) as u16;
        let frame_len = lzw_subblocks.len();
        let pushed = match &mut self.backing {
            FrameBacking::File {
                writer,
                frame_byte_lens,
                ..
            } => {
                let write_res = writer.borrow_mut().as_mut().map_or(Err(()), |w| {
                    write_gif_frame(w, self.width, self.height, delay_cs, &lzw_subblocks)
                        .map_err(|_| ())
                });
                if write_res.is_ok() {
                    frame_byte_lens.push(frame_len);
                    true
                } else {
                    false
                }
            }
            FrameBacking::Memory(frames) => {
                let mut stored = lzw_subblocks.clone();
                stored.shrink_to_fit();
                frames.push(CompressedFrame {
                    lzw_subblocks: stored,
                    delay_cs,
                });
                true
            }
        };
        self.scratch_subblocks = lzw_subblocks;
        pushed
    }

    /// Saves all buffered frames as a looping GIF89a file.
    pub fn save_gif(&self, path: &Path) -> io::Result<()> {
        let file = File::create(path)?;
        let mut writer = BufWriter::new(file);
        self.encode_gif(&mut writer)?;
        writer.flush()
    }

    /// Encodes all buffered frames to GIF89a bytes.
    pub fn encode_gif<W: Write>(&self, w: &mut W) -> io::Result<()> {
        match &self.backing {
            FrameBacking::File { path, writer, .. } => {
                let flush_res = {
                    let mut guard = writer.borrow_mut();
                    match guard.as_mut() {
                        Some(buf_writer) => buf_writer.flush(),
                        None => Ok(()),
                    }
                };
                flush_res?;
                let mut file = File::open(path)?;
                let mut buf = vec![0u8; 64 * 1024];
                loop {
                    let n = file.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    w.write_all(&buf[..n])?;
                }
                w.write_all(&[0x3B])?;
                Ok(())
            }
            FrameBacking::Memory(frames) => {
                write_gif_header(w, self.width, self.height)?;
                for frame in frames {
                    write_gif_frame(
                        w,
                        self.width,
                        self.height,
                        frame.delay_cs,
                        &frame.lzw_subblocks,
                    )?;
                }
                w.write_all(&[0x3B])?;
                Ok(())
            }
        }
    }
}

impl Drop for GifRecorder {
    fn drop(&mut self) {
        if let FrameBacking::File { path, writer, .. } = &self.backing {
            if let Ok(mut guard) = writer.try_borrow_mut()
                && let Some(mut buf_writer) = guard.take()
            {
                let _ = buf_writer.flush();
            }
            let _ = fs::remove_file(path);
        }
    }
}

fn build_global_palette() -> [u8; 768] {
    let mut pal = [0u8; 768];
    let mut idx = 0usize;
    for r in 0..6u8 {
        for g in 0..7u8 {
            for b in 0..6u8 {
                pal[idx * 3] = (u16::from(r) * 255 / 5) as u8;
                pal[idx * 3 + 1] = (u16::from(g) * 255 / 6) as u8;
                pal[idx * 3 + 2] = (u16::from(b) * 255 / 5) as u8;
                idx += 1;
            }
        }
    }
    for &g in &[32u8, 96, 160, 224] {
        pal[idx * 3] = g;
        pal[idx * 3 + 1] = g;
        pal[idx * 3 + 2] = g;
        idx += 1;
    }
    pal
}

#[inline]
fn rgb_to_palette_index(r: u8, g: u8, b: u8) -> u8 {
    let ri = ((u16::from(r) * 5 + 127) / 255) as u8;
    let gi = ((u16::from(g) * 6 + 127) / 255) as u8;
    let bi = ((u16::from(b) * 5 + 127) / 255) as u8;
    ri * 42 + gi * 6 + bi
}

fn encode_lzw_subblocks_bgra(out: &mut Vec<u8>, bgra: &[u8], table: &mut LzwTable) {
    const CLEAR_CODE: u16 = 256;
    const EOI_CODE: u16 = 257;
    const MAX_CODE: u16 = 4095;

    let mut bit_buf: u32 = 0;
    let mut bit_count: u8 = 0;
    let mut block = [0u8; 255];
    let mut block_len: usize = 0;

    let flush_block = |out: &mut Vec<u8>, block: &[u8; 255], block_len: &mut usize| {
        if *block_len > 0 {
            out.push(*block_len as u8);
            out.extend_from_slice(&block[..*block_len]);
            *block_len = 0;
        }
    };

    let mut emit = |out: &mut Vec<u8>, code: u16, code_size: u8| {
        bit_buf |= u32::from(code) << bit_count;
        bit_count += code_size;
        while bit_count >= 8 {
            block[block_len] = (bit_buf & 0xFF) as u8;
            block_len += 1;
            bit_buf >>= 8;
            bit_count -= 8;
            if block_len == 255 {
                flush_block(out, &block, &mut block_len);
            }
        }
    };

    table.clear();
    let mut next_code: u16 = 258;
    let mut code_size: u8 = 9;

    emit(out, CLEAR_CODE, code_size);

    let (pixels, _) = bgra.as_chunks::<4>();
    if let Some((first_px, rest)) = pixels.split_first() {
        let mut prefix = u16::from(rgb_to_palette_index(
            first_px[2],
            first_px[1],
            first_px[0],
        ));
        for px in rest {
            let byte = rgb_to_palette_index(px[2], px[1], px[0]);
            let key = (u32::from(prefix) << 8) | u32::from(byte);
            let (found, slot) = table.lookup_or_slot(key);
            if let Some(code) = found {
                prefix = code;
            } else {
                emit(out, prefix, code_size);
                if next_code <= MAX_CODE {
                    table.insert_at(slot, key, next_code);
                    if next_code == (1u16 << code_size) && code_size < 12 {
                        code_size += 1;
                    }
                    next_code += 1;
                } else {
                    emit(out, CLEAR_CODE, code_size);
                    table.clear();
                    next_code = 258;
                    code_size = 9;
                }
                prefix = u16::from(byte);
            }
        }
        emit(out, prefix, code_size);
    }

    emit(out, EOI_CODE, code_size);
    if bit_count > 0 {
        block[block_len] = (bit_buf & 0xFF) as u8;
        block_len += 1;
    }
    flush_block(out, &block, &mut block_len);
}

#[cfg(test)]
#[path = "gif_tests.rs"]
mod tests;
