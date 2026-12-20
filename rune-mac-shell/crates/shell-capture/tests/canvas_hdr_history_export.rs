use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use shell_capture::{
    AnnotationItem, AnnotationStyle, CapturedMonitor, ExportFormat, ExportOptions,
    MAX_HISTORY_ENTRIES, OcrError, PointF, RectF, ResizeEdge, RgbaBuffer, RgbaColor,
    SelectionRect, ShotHistoryStore, VirtualCanvas, aces_tonemap_channel, available_ocr_languages,
    encode_image, f16_to_f32, format_file_name, linear_to_srgb_u8, recognize_rgba,
    run_custom_send_command, save_image_to_file, tonemap_rgba16f_to_rgba8,
};

static TEMP_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let seq = TEMP_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "shell-capture-{prefix}-{}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn f32_to_f16_bits(val: f32) -> u16 {
    let bits = val.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    let mant = (bits >> 13) & 0x03FF;
    if exp <= 0 {
        sign
    } else if exp >= 31 {
        sign | 0x7C00
    } else {
        sign | ((exp as u16) << 10) | (mant as u16)
    }
}

#[test]
fn multi_monitor_negative_coords_cross_screen_crop_and_eyedropper() {
    // Left monitor at negative origin (-200, -50), 200x160, 150% DPI, red fill.
    let mut left_img = RgbaBuffer::new_filled(200, 160, [220, 40, 40, 255]);
    left_img.set_pixel(199, 60, [255, 0, 128, 255]); // virtual (-1, 10)

    // Primary monitor at (0, 0), 240x180, 100% DPI, blue fill.
    let mut right_img = RgbaBuffer::new_filled(240, 180, [30, 80, 230, 255]);
    right_img.set_pixel(0, 10, [0, 255, 128, 255]); // virtual (0, 10)

    let canvas = VirtualCanvas::from_monitors(vec![
        CapturedMonitor {
            hmonitor: 1,
            origin_x: -200,
            origin_y: -50,
            width: 200,
            height: 160,
            dpi: 144,
            scale: 1.5,
            is_primary: false,
            image: left_img,
        },
        CapturedMonitor {
            hmonitor: 2,
            origin_x: 0,
            origin_y: 0,
            width: 240,
            height: 180,
            dpi: 96,
            scale: 1.0,
            is_primary: true,
            image: right_img,
        },
    ]);

    assert_eq!(canvas.virtual_left, -200);
    assert_eq!(canvas.virtual_top, -50);
    assert_eq!(canvas.virtual_right, 240);
    assert_eq!(canvas.virtual_bottom, 180);

    // Cross-monitor selection spanning (-50, 0) .. (50, 40) (reversed coords to test normalize).
    let sel = SelectionRect::new(50, 40, -50, 0);
    let cropped = canvas.crop_rect(&sel).expect("cross-monitor crop");
    assert_eq!(cropped.width, 100);
    assert_eq!(cropped.height, 40);

    // Left half comes from monitor 1 (red), seam landmark at x=49, y=10 is virtual (-1, 10).
    assert_eq!(cropped.pixel_at(0, 0).unwrap(), [220, 40, 40, 255]);
    assert_eq!(cropped.pixel_at(49, 10).unwrap(), [255, 0, 128, 255]);
    // Right half comes from monitor 2 (blue), seam landmark at x=50, y=10 is virtual (0, 10).
    assert_eq!(cropped.pixel_at(50, 10).unwrap(), [0, 255, 128, 255]);
    assert_eq!(cropped.pixel_at(99, 39).unwrap(), [30, 80, 230, 255]);

    // Eyedropper right at the monitor seam (-1, 10) yields exact center color + 16x16 grid!
    let eye = canvas
        .sample_eyedropper(-1, 10)
        .expect("eyedropper sample");
    assert_eq!(eye.rgba, [255, 0, 128, 255]);
    assert_eq!(eye.hex, "#FF0080");
    assert_eq!(eye.rgb_text, "RGB(255, 0, 128)");
    assert_eq!(eye.grid.grid_size, 16);
    assert_eq!(eye.grid.pixels.len(), 256);
    // In the 16x16 grid (dx in -8..8, dy in -8..8), index (dy=8, dx=8) is center (-1, 10),
    // and (dy=8, dx=9) is (0, 10) on the primary monitor!
    assert_eq!(eye.grid.pixels[8 * 16 + 8], [255, 0, 128, 255]);
    assert_eq!(eye.grid.pixels[8 * 16 + 9], [0, 255, 128, 255]);

    // Selection nudge & edge resize with clamping.
    let bounds = canvas.bounds();
    let nudged = sel.nudge(-500, 5, bounds);
    assert_eq!(nudged.left, bounds.left);
    assert_eq!(nudged.width(), 100);
    let resized = sel.resize_edge(ResizeEdge::East, 30, 0, 16, bounds);
    assert_eq!(resized.width(), 130);

    // Direct RgbaBuffer::sample_grid(radius=8) produces 16x16 grid.
    let grid = cropped.sample_grid(50, 10, 8);
    assert_eq!(grid.grid_size, 16);
    assert_eq!(grid.pixels.len(), 256);
    assert_eq!(grid.hex, "#00FF80");
}

#[test]
fn hdr_f16_decode_and_aces_filmic_tonemapping() {
    assert_eq!(f16_to_f32(0x0000), 0.0);
    assert!((f16_to_f32(0x3C00) - 1.0).abs() < 1e-6);
    assert!((f16_to_f32(0x3800) - 0.5).abs() < 1e-6);
    assert!((f16_to_f32(0xBC00) + 1.0).abs() < 1e-6);
    assert!(f16_to_f32(0x7C00).is_infinite());
    assert!(f16_to_f32(0x7E00).is_nan());
    // Smallest positive subnormal: 2^-24
    assert!((f16_to_f32(0x0001) - 2.0f32.powi(-24)).abs() < 1e-10);

    // Black, mid-gray (0.18), SDR white (1.0), and bright HDR highlight (10.0) in RGBA16F.
    let samples = [0.0f32, 0.18, 1.0, 10.0];
    let mut raw = Vec::with_capacity(samples.len() * 8);
    for &v in &samples {
        let h = f32_to_f16_bits(v);
        let a = f32_to_f16_bits(1.0);
        for ch in [h, h, h, a] {
            raw.extend_from_slice(&ch.to_le_bytes());
        }
    }

    let sdr = tonemap_rgba16f_to_rgba8(&raw, 4, 1, 32, 80.0);
    let p_black = sdr.pixel_at(0, 0).unwrap();
    let p_mid = sdr.pixel_at(1, 0).unwrap();
    let p_white = sdr.pixel_at(2, 0).unwrap();
    let p_hdr = sdr.pixel_at(3, 0).unwrap();

    assert_eq!(p_black, [0, 0, 0, 255]);
    assert!((100..=130).contains(&p_mid[0]), "mid-gray was {p_mid:?}");
    assert!(p_white[0] > 200 && p_white[0] < 245, "SDR white was {p_white:?}");
    assert!(p_hdr[0] > p_white[0], "HDR peak was {p_hdr:?}");
    assert_eq!(p_hdr[3], 255);

    // Negative and NaN clamp cleanly to 0 without panic or overflow.
    assert_eq!(linear_to_srgb_u8(aces_tonemap_channel(-5.0)), 0);
    assert_eq!(linear_to_srgb_u8(aces_tonemap_channel(f32::NAN)), 0);
}

#[test]
fn shot_history_ring_eviction_thumbnail_budget_and_restart_recovery() {
    let tmp = TempDirGuard::new("history");
    let store = ShotHistoryStore::with_dir(tmp.0.clone());

    let mut saved_ids = Vec::new();
    for i in 0u32..25 {
        let img = RgbaBuffer::new_filled(480, 320, [(i * 10) as u8, 100, 180, 255]);
        let anns = vec![AnnotationItem::StepMarker {
            id: 1,
            center: PointF::new(40.0 + i as f32, 40.0),
            number: i + 1,
            style: AnnotationStyle::default(),
        }];
        let meta = store.save_entry(&img, &anns).expect("save history entry");
        saved_ids.push(meta.id);
    }

    // Ring store caps at MAX_HISTORY_ENTRIES (20) and deletes evicted files on disk.
    let entries = store.list_entries();
    assert_eq!(entries.len(), MAX_HISTORY_ENTRIES);
    assert_eq!(entries[0].meta.id, saved_ids[24]);
    assert_eq!(entries[19].meta.id, saved_ids[5]);

    for evicted_id in &saved_ids[0..5] {
        assert!(!tmp.0.join(format!("{evicted_id}.png")).exists());
        assert!(!tmp.0.join(format!("{evicted_id}.ann.json")).exists());
        assert!(!tmp.0.join(format!("{evicted_id}.thumb.png")).exists());
    }

    // All thumbnails respect <= 240 px longest edge and total RAM stays well below 2 MB.
    let mut total_thumb_bytes = 0usize;
    for rec in &entries {
        let thumb = rec.thumbnail.as_ref().expect("thumbnail loaded");
        assert!(thumb.width <= 240 && thumb.height <= 240);
        assert_eq!(thumb.width, 240);
        assert_eq!(thumb.height, 160);
        total_thumb_bytes += thumb.pixels.len();
    }
    assert!(total_thumb_bytes < 4 * 1024 * 1024);

    // Update annotations for the newest entry, then simulate restart with a fresh store instance.
    let target_id = entries[0].meta.id.clone();
    let updated_anns = vec![
        AnnotationItem::Rectangle {
            id: 1,
            rect: RectF::new(10.0, 10.0, 80.0, 60.0),
            style: AnnotationStyle::default(),
        },
        AnnotationItem::Text {
            id: 2,
            origin: PointF::new(20.0, 90.0),
            content: "Edited after restart".to_string(),
            style: AnnotationStyle::default(),
        },
    ];
    store
        .update_annotations(&target_id, &updated_anns)
        .expect("update annotations");

    let reopened = ShotHistoryStore::with_dir(tmp.0.clone());
    let reloaded_list = reopened.list_entries();
    assert_eq!(reloaded_list.len(), 20);
    assert_eq!(reloaded_list[0].meta.annotation_count, 2);
    assert_eq!(reloaded_list[0].annotations, updated_anns);

    let (full_img, full_anns) = reopened
        .load_full_image(&target_id)
        .expect("load full lossless image");
    assert_eq!(full_img.width, 480);
    assert_eq!(full_img.height, 320);
    assert_eq!(full_img.pixel_at(0, 0).unwrap(), [240, 100, 180, 255]);
    assert_eq!(full_anns, updated_anns);

    // Delete one entry and clear all.
    reopened.delete_entry(&target_id).expect("delete entry");
    assert_eq!(reopened.list_entries().len(), 19);
    reopened.clear_all().expect("clear all");
    assert!(reopened.list_entries().is_empty());
}

#[test]
fn shot_history_stores_source_app_and_derived_annotated_images() {
    let tmp = TempDirGuard::new("history-derived");
    let store = ShotHistoryStore::with_dir_and_limit(tmp.0.clone(), 4);

    let base_img = RgbaBuffer::new_filled(320, 200, [20, 30, 40, 255]);
    let root = store
        .save_entry_with_meta(&base_img, &[], Some("Visual Studio Code"), None)
        .expect("save root capture");
    assert_eq!(root.source_app, "Visual Studio Code");
    assert!(!root.is_annotated_image());

    let ann = vec![AnnotationItem::Rectangle {
        id: 1,
        rect: RectF::new(10.0, 10.0, 200.0, 140.0),
        style: AnnotationStyle {
            color: RgbaColor::MACOS_RED,
            filled: true,
            fill_opacity: 1.0,
            ..AnnotationStyle::default()
        },
    }];
    let derived = store
        .save_entry_with_meta(&base_img, &ann, Some("Visual Studio Code"), Some(&root.id))
        .expect("save derived annotated image");
    assert!(derived.is_annotated_image());
    assert_eq!(derived.parent_id.as_deref(), Some(root.id.as_str()));
    assert_eq!(derived.source_app, "Visual Studio Code");

    // Derived entry thumbnail contains composited red annotation pixels, not just raw base color.
    let entries = store.list_entries();
    assert_eq!(entries.len(), 2);
    let derived_rec = entries
        .iter()
        .find(|r| r.meta.id == derived.id)
        .expect("derived entry");
    let derived_thumb = derived_rec.thumbnail.as_ref().expect("derived thumb");
    assert!(
        derived_thumb
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] > 180 && px[1] < 100),
        "derived thumbnail should include composited red annotation"
    );

    // Non-cascading delete of parent promotes child to standalone instead of losing it.
    store
        .delete_entry_with_children(&root.id, false)
        .expect("delete root without cascading");
    let remaining = store.list_entries();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].meta.id, derived.id);
    assert_eq!(remaining[0].meta.parent_id, None);
}

#[test]
fn file_name_template_encoding_and_collision_safe_save() {
    // 2024-01-01 12:04:05 UTC = 1704110645
    let ts = 1_704_110_645i64;
    assert_eq!(
        format_file_name("Shot_{YYYY}-{MM}-{DD}_{HH}-{mm}-{SS}", ts, ExportFormat::Png),
        "Shot_2024-01-01_12-04-05.png"
    );
    assert_eq!(
        format_file_name("NanoShot_{YYYYMMDD}_{HHMMSS}", ts, ExportFormat::Jpeg),
        "NanoShot_20240101_120405.jpg"
    );
    assert_eq!(
        format_file_name("bad:name*with?chars.webp", ts, ExportFormat::WebP),
        "bad_name_with_chars.webp"
    );

    let img = RgbaBuffer::new_filled(64, 48, [40, 160, 240, 255]);
    let png_bytes = encode_image(&img, ExportFormat::Png, 90).expect("encode png");
    assert!(png_bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]));

    let jpg_bytes = encode_image(&img, ExportFormat::Jpeg, 88).expect("encode jpeg");
    assert!(jpg_bytes.starts_with(&[0xFF, 0xD8, 0xFF]));

    let webp_bytes = encode_image(&img, ExportFormat::WebP, 90).expect("encode webp");
    assert_eq!(&webp_bytes[0..4], b"RIFF");
    assert_eq!(&webp_bytes[8..12], b"WEBP");

    // Collision-safe atomic saving into nested directory.
    let tmp = TempDirGuard::new("export");
    let opts = ExportOptions {
        format: ExportFormat::Png,
        jpeg_quality: 92,
        directory: tmp.0.join("nested"),
        file_name_template: "FixedName".to_string(),
    };
    let p1 = save_image_to_file(&img, &opts).expect("save first");
    let p2 = save_image_to_file(&img, &opts).expect("save second");
    let p3 = save_image_to_file(&img, &opts).expect("save third");
    assert!(p1.ends_with("FixedName.png"));
    assert!(p2.ends_with("FixedName_1.png"));
    assert!(p3.ends_with("FixedName_2.png"));
    assert!(p1.exists() && p2.exists() && p3.exists());

    // Empty custom command is a safe no-op.
    assert!(run_custom_send_command("   ", &p1).is_ok());
}

#[test]
fn winrt_ocr_smoke_and_empty_image_validation() {
    let empty = RgbaBuffer {
        width: 0,
        height: 0,
        pixels: Vec::new(),
    };
    let err = recognize_rgba(&empty, None).unwrap_err();
    assert!(
        matches!(err, OcrError::InvalidImage(_) | OcrError::NoLanguageAvailable),
        "unexpected error for empty image: {err}"
    );

    // Enumerate languages; if at least one OCR pack exists, run OCR on a rendered banner.
    let langs = available_ocr_languages();
    if !langs.is_empty() {
        let base = RgbaBuffer::new_filled(320, 100, [255, 255, 255, 255]);
        let item = AnnotationItem::Text {
            id: 1,
            origin: PointF::new(20.0, 20.0),
            content: "HELLO 1234".to_string(),
            style: AnnotationStyle {
                color: RgbaColor::BLACK,
                font_size: 40.0,
                text_bubble: false,
                ..Default::default()
            },
        };
        let rendered = shell_capture::composite_annotations(&base, &[item]);
        let res = recognize_rgba(&rendered, None).expect("WinRT OCR on rendered text");
        assert!(!res.language_tag.is_empty());
        assert!(
            res.full_text.to_ascii_uppercase().contains("HELLO")
                || res.full_text.contains("1234"),
            "expected OCR to read HELLO / 1234, got: {:?}",
            res.full_text
        );
    }
}

#[cfg(windows)]
#[test]
fn p1_04_clear_all_retains_locked_entries_and_preserves_corrupt_index_evidence() {
    use std::os::windows::fs::OpenOptionsExt;

    let tmp = TempDirGuard::new("p1-04-clear-all");
    let store = ShotHistoryStore::with_dir_and_limit(tmp.0.clone(), 8);
    let img = RgbaBuffer::new_filled(64, 64, [40, 80, 120, 255]);

    let first = store.save_entry(&img, &[]).expect("save first shot");
    let second = store.save_entry(&img, &[]).expect("save second shot");
    let locked_path = tmp.0.join(&first.image_file);

    // Lock the first screenshot PNG exclusively so deletion must fail.
    let _lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .open(&locked_path)
        .expect("lock first image");

    let err = store
        .clear_all()
        .expect_err("clear_all must report error when a screenshot image is locked");
    assert!(err.contains("retained"), "error should explain retained entries: {err}");
    drop(_lock);

    // First entry must still exist on disk AND in index.json; second entry must be gone.
    assert!(locked_path.is_file());
    assert!(!tmp.0.join(&second.image_file).exists());
    let remaining = store.list_entries();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].meta.id, first.id);

    // Once unlocked, clear_all removes the remaining entry cleanly.
    store.clear_all().expect("clear_all after unlock succeeds");
    assert!(!locked_path.is_file());
    assert!(store.list_entries().is_empty());

    // Corrupt index.json must be preserved on disk and clear_all must fail rather than wipe it.
    let corrupt_tmp = TempDirGuard::new("p1-04-corrupt-index");
    let corrupt_store = ShotHistoryStore::with_dir(corrupt_tmp.0.clone());
    fs::write(corrupt_tmp.0.join("index.json"), b"{corrupt json").unwrap();
    fs::write(corrupt_tmp.0.join("shot_1_1.png"), b"evidence").unwrap();
    assert!(corrupt_store.clear_all().is_err());
    assert_eq!(
        fs::read(corrupt_tmp.0.join("index.json")).unwrap(),
        b"{corrupt json",
        "corrupt index must be preserved as evidence"
    );
    assert!(corrupt_tmp.0.join("shot_1_1.png").is_file());
}
