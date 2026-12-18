//! Zero-dependency 256-color GIF89a LZW animation encoder & recording configuration ported from
//! RustPin (`rustpin-recorder/src/lib.rs`).

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

const LZW_TABLE_SIZE: usize = 8192;
const LZW_TABLE_MASK: usize = LZW_TABLE_SIZE - 1;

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
    frames: Vec<CompressedFrame>,
    lzw_table: LzwTable,
}

impl GifRecorder {
    #[must_use]
    pub fn new(width: u32, height: u32, config: RecordConfig) -> Self {
        Self {
            width: width.min(u32::from(u16::MAX)) as u16,
            height: height.min(u32::from(u16::MAX)) as u16,
            config,
            frames: Vec::new(),
            lzw_table: LzwTable::new(),
        }
    }

    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Quantizes and LZW-compresses one top-down BGRA8 frame; returns `false` once `max_frames` is reached.
    pub fn push_bgra_frame(&mut self, bgra: &[u8], width: u32, height: u32, delay_ms: u32) -> bool {
        if self.frames.len() >= self.config.max_frames {
            return false;
        }
        if width as u16 != self.width || height as u16 != self.height {
            return false;
        }
        let pixel_count = (self.width as usize) * (self.height as usize);
        if bgra.len() < pixel_count * 4 {
            return false;
        }

        let mut lzw_subblocks = Vec::with_capacity((pixel_count / 8).clamp(256, 65_536));
        encode_lzw_subblocks_bgra(
            &mut lzw_subblocks,
            &bgra[..pixel_count * 4],
            &mut self.lzw_table,
        );
        lzw_subblocks.shrink_to_fit();

        let delay_cs = ((delay_ms + 5) / 10).clamp(2, 600) as u16;
        self.frames.push(CompressedFrame {
            lzw_subblocks,
            delay_cs,
        });
        true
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
        w.write_all(b"GIF89a")?;
        w.write_all(&self.width.to_le_bytes())?;
        w.write_all(&self.height.to_le_bytes())?;
        w.write_all(&[0xF7, 0x00, 0x00])?;

        let palette = build_global_palette();
        w.write_all(&palette)?;

        // NETSCAPE2.0 infinite-loop application extension.
        w.write_all(&[
            0x21, 0xFF, 0x0B, b'N', b'E', b'T', b'S', b'C', b'A', b'P', b'E', b'2', b'.', b'0',
            0x03, 0x01, 0x00, 0x00, 0x00,
        ])?;

        for frame in &self.frames {
            w.write_all(&[0x21, 0xF9, 0x04, 0x04])?;
            w.write_all(&frame.delay_cs.to_le_bytes())?;
            w.write_all(&[0x00, 0x00])?;

            w.write_all(&[0x2C])?;
            w.write_all(&0u16.to_le_bytes())?;
            w.write_all(&0u16.to_le_bytes())?;
            w.write_all(&self.width.to_le_bytes())?;
            w.write_all(&self.height.to_le_bytes())?;
            w.write_all(&[0x00])?;

            w.write_all(&[8u8])?;
            w.write_all(&frame.lzw_subblocks)?;
            w.write_all(&[0x00])?;
        }

        w.write_all(&[0x3B])?;
        Ok(())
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
