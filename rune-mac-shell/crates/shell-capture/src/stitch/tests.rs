use super::*;
use crate::model::RgbaBuffer;

fn make_synthetic_page(w: u32, h: u32) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let stripe = ((y * 7 + (y * y / 19)) % 251) as u8;
            let wave = ((x * 3 + y * 5) % 239) as u8;
            px[idx] = stripe;
            px[idx + 1] = wave;
            px[idx + 2] = ((y * 11 + x) % 241) as u8;
            px[idx + 3] = 255;
        }
    }
    px
}

fn crop_vertical(page: &[u8], w: u32, y_offset: u32, win_h: u32) -> RgbaBuffer {
    let row_bytes = (w * 4) as usize;
    let start = y_offset as usize * row_bytes;
    let end = (y_offset + win_h) as usize * row_bytes;
    RgbaBuffer {
        width: w,
        height: win_h,
        pixels: page[start..end].to_vec(),
    }
}

fn crop_horizontal(page: &[u8], page_w: u32, page_h: u32, x_offset: u32, win_w: u32) -> RgbaBuffer {
    let mut pixels = vec![0u8; (win_w * page_h * 4) as usize];
    for y in 0..page_h as usize {
        let src_start = (y * page_w as usize + x_offset as usize) * 4;
        let dst_start = y * win_w as usize * 4;
        pixels[dst_start..dst_start + win_w as usize * 4]
            .copy_from_slice(&page[src_start..src_start + win_w as usize * 4]);
    }
    RgbaBuffer {
        width: win_w,
        height: page_h,
        pixels,
    }
}

#[test]
fn stitches_vertical_scrolling_frames_accurately() {
    let w = 120;
    let win_h = 100;
    let page = make_synthetic_page(w, 260);
    let f0 = crop_vertical(&page, w, 0, win_h);
    let f1 = crop_vertical(&page, w, 40, win_h);
    let f2 = crop_vertical(&page, w, 85, win_h);

    let mut stitcher = ScrollStitcher::new(&f0);
    assert_eq!(
        stitcher.add_frame(&f1),
        StitchUpdate::Appended {
            added_rows: 40,
            total_length: 140
        }
    );
    assert_eq!(
        stitcher.add_frame(&f2),
        StitchUpdate::Appended {
            added_rows: 45,
            total_length: 185
        }
    );

    let out = stitcher.snapshot();
    assert_eq!(out.width, w);
    assert_eq!(out.height, 185);
    assert_eq!(out.pixels, crop_vertical(&page, w, 0, 185).pixels);
}

#[test]
fn stitches_horizontal_frames_and_renders_thumbnail() {
    let page_w = 320u32;
    let h = 110u32;
    let win_w = 120u32;
    let page = make_synthetic_page(page_w, h);
    let f0 = crop_horizontal(&page, page_w, h, 0, win_w);
    let f1 = crop_horizontal(&page, page_w, h, 36, win_w);
    let f2 = crop_horizontal(&page, page_w, h, 78, win_w);

    let mut stitcher = ScrollStitcher::with_direction(&f0, StitchDirection::Horizontal);
    assert_eq!(
        stitcher.add_frame(&f1),
        StitchUpdate::Appended {
            added_rows: 36,
            total_length: 156
        }
    );
    assert_eq!(
        stitcher.add_frame(&f2),
        StitchUpdate::Appended {
            added_rows: 42,
            total_length: 198
        }
    );
    let out = stitcher.snapshot();
    assert_eq!(out.width, 198);
    assert_eq!(out.height, h);
    assert_eq!(out.pixels, crop_horizontal(&page, page_w, h, 0, 198).pixels);

    let thumb = stitcher.render_thumbnail(80, 44);
    assert!(thumb.width <= 80 && thumb.height <= 44);
    assert!(thumb.pixels.as_chunks::<4>().0.iter().all(|px| px[3] == 255));
}

#[test]
fn ignores_static_header_footer_and_local_blink() {
    let w = 120u32;
    let win_h = 100u32;
    let mut f0 = RgbaBuffer::new_filled(w, win_h, [30, 30, 30, 255]);
    for line in [15u32, 35, 55, 75] {
        for x in 16..80 {
            f0.set_pixel(x, line, [210, 200, 190, 255]);
        }
    }
    let mut f1 = f0.clone();
    for y in 40..52 {
        for x in 30..45 {
            f1.set_pixel(x, y, [255, 255, 255, 255]);
        }
    }
    let mut stitcher = ScrollStitcher::new(&f0);
    assert_eq!(stitcher.add_frame(&f1), StitchUpdate::Unchanged);
    assert_eq!(stitcher.total_height(), win_h);
}
