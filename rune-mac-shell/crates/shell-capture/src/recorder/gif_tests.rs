use super::*;

/// Minimal GIF89a LZW decoder verifying header, palette, subblocks, and exact index recovery.
fn decode_gif89a_frames(bytes: &[u8]) -> (u16, u16, [u8; 768], Vec<Vec<u8>>) {
    assert!(bytes.starts_with(b"GIF89a"));
    assert_eq!(*bytes.last().unwrap(), 0x3B);
    let width = u16::from_le_bytes([bytes[6], bytes[7]]);
    let height = u16::from_le_bytes([bytes[8], bytes[9]]);
    let mut palette = [0u8; 768];
    palette.copy_from_slice(&bytes[13..13 + 768]);

    let mut pos = 13 + 768;
    let mut frames = Vec::new();
    while pos < bytes.len() {
        match bytes[pos] {
            0x3B => break,
            0x21 => {
                // Extension block: label + subblocks until 0x00.
                pos += 2;
                while pos < bytes.len() {
                    let sub_len = bytes[pos] as usize;
                    pos += 1;
                    if sub_len == 0 {
                        break;
                    }
                    pos += sub_len;
                }
            }
            0x2C => {
                // Image descriptor (10 bytes including 0x2C).
                pos += 10;
                let min_code_size = bytes[pos];
                assert_eq!(min_code_size, 8);
                pos += 1;

                let mut lzw_stream = Vec::new();
                while pos < bytes.len() {
                    let sub_len = bytes[pos] as usize;
                    pos += 1;
                    if sub_len == 0 {
                        break;
                    }
                    lzw_stream.extend_from_slice(&bytes[pos..pos + sub_len]);
                    pos += sub_len;
                }
                frames.push(decode_lzw_8bit(&lzw_stream));
            }
            other => panic!("unexpected GIF block marker 0x{other:02X} at {pos}"),
        }
    }
    (width, height, palette, frames)
}

fn decode_lzw_8bit(stream: &[u8]) -> Vec<u8> {
    const CLEAR: u16 = 256;
    const EOI: u16 = 257;

    let mut bit_pos = 0usize;
    let read_code = |bit_pos: &mut usize, code_size: usize| -> u16 {
        let mut val = 0u32;
        for b in 0..code_size {
            let byte_idx = (*bit_pos + b) / 8;
            let bit_idx = (*bit_pos + b) % 8;
            let bit = (u32::from(stream[byte_idx]) >> bit_idx) & 1;
            val |= bit << b;
        }
        *bit_pos += code_size;
        val as u16
    };

    let mut dict: Vec<Vec<u8>> = Vec::with_capacity(4096);
    let reset_dict = |dict: &mut Vec<Vec<u8>>| {
        dict.clear();
        for i in 0u16..=255 {
            dict.push(vec![i as u8]);
        }
        dict.push(Vec::new()); // 256 CLEAR
        dict.push(Vec::new()); // 257 EOI
    };
    reset_dict(&mut dict);

    let mut code_size = 9usize;
    let mut out = Vec::new();
    let mut prev: Option<Vec<u8>> = None;

    while bit_pos + code_size <= stream.len() * 8 {
        let code = read_code(&mut bit_pos, code_size);
        if code == CLEAR {
            reset_dict(&mut dict);
            code_size = 9;
            prev = None;
            continue;
        }
        if code == EOI {
            break;
        }

        let entry = if (code as usize) < dict.len() {
            dict[code as usize].clone()
        } else if code as usize == dict.len() {
            let mut e = prev.as_ref().expect("KwKwK requires prev").clone();
            e.push(e[0]);
            e
        } else {
            panic!("invalid LZW code {code} (dict len {})", dict.len());
        };

        out.extend_from_slice(&entry);
        if let Some(mut p) = prev {
            p.push(entry[0]);
            if dict.len() < 4096 {
                dict.push(p);
                if dict.len() == (1usize << code_size) && code_size < 12 {
                    code_size += 1;
                }
            }
        }
        prev = Some(entry);
    }
    out
}

#[test]
fn encodes_valid_gif89a_animation() {
    let w = 32u32;
    let h = 24u32;
    let mut rec = GifRecorder::new(w, h, RecordConfig::default());
    for i in 0..3u8 {
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        for px in bgra.as_chunks_mut::<4>().0 {
            px[0] = i * 80;
            px[1] = 120;
            px[2] = 200u8.saturating_sub(i * 50);
            px[3] = 255;
        }
        assert!(rec.push_bgra_frame(&bgra, w, h, 66));
    }

    let mut bytes = Vec::new();
    rec.encode_gif(&mut bytes).unwrap();
    assert!(bytes.starts_with(b"GIF89a"));
    assert_eq!(*bytes.last().unwrap(), 0x3B);
    assert!(bytes.len() > 800);
}

#[test]
fn lzw_open_addressing_roundtrips_high_entropy_and_compresses_desktop_frames() {
    let w = 128u32;
    let h = 96u32;
    let mut rec = GifRecorder::new(w, h, RecordConfig::default());
    let mut expected_frames = Vec::new();

    // Frame 0: desktop-like solid bands (tests high compression & low stored memory).
    let mut frame0 = vec![0u8; (w * h * 4) as usize];
    for y in 0..h as usize {
        for x in 0..w as usize {
            let off = (y * w as usize + x) * 4;
            frame0[off] = if y < 32 { 240 } else { 40 };
            frame0[off + 1] = if x < 64 { 200 } else { 80 };
            frame0[off + 2] = 120;
            frame0[off + 3] = 255;
        }
    }
    expected_frames.push(
        frame0
            .as_chunks::<4>()
            .0
            .iter()
            .map(|px| rgb_to_palette_index(px[2], px[1], px[0]))
            .collect::<Vec<u8>>(),
    );
    assert!(rec.push_bgra_frame(&frame0, w, h, 33));
    // Compressed desktop-like frame should be far smaller than raw 12288-byte index frame.
    assert!(rec.encoded_frame_len(0).is_some_and(|len| len < (w * h) as usize / 8));

    // Frame 1: pseudo-random high-entropy frame forcing multiple LZW dictionary clears (>4096 codes).
    let mut frame1 = vec![0u8; (w * h * 4) as usize];
    let mut rng = 0xDEAD_BEEFu32;
    for px in frame1.as_chunks_mut::<4>().0 {
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        px[0] = (rng >> 24) as u8;
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        px[1] = (rng >> 24) as u8;
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        px[2] = (rng >> 24) as u8;
        px[3] = 255;
    }
    expected_frames.push(
        frame1
            .as_chunks::<4>()
            .0
            .iter()
            .map(|px| rgb_to_palette_index(px[2], px[1], px[0]))
            .collect::<Vec<u8>>(),
    );
    assert!(rec.push_bgra_frame(&frame1, w, h, 50));

    let mut gif_bytes = Vec::new();
    rec.encode_gif(&mut gif_bytes).unwrap();
    let (dw, dh, _pal, decoded) = decode_gif89a_frames(&gif_bytes);
    assert_eq!((dw, dh), (w as u16, h as u16));
    assert_eq!(decoded.len(), 2);
    assert_eq!(decoded[0], expected_frames[0]);
    assert_eq!(decoded[1], expected_frames[1]);
}
