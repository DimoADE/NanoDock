//! Headless GPU snapshot verification for NanoArchive compress wizard
//! (relocated from `shell-ui/tests/snapshots/widget_gallery.rs` in Wave 4).

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use feat_archive::ui::{
    ArchiveFormatPreset, CompressWizardWindowState, WizardSourceItem, compress_wizard_window_view,
};
use nano_i18n::UiLocale;
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Env, Runtime};

fn snapshot_output_dir(subdir: &str) -> PathBuf {
    std::env::var("SHELL_UI_SNAPSHOT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("windowsex-test-artifacts").join(subdir))
}

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("create snapshot output dir");
    }
    let file = File::create(path).expect("create png file");
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder.write_header().expect("write png header");
    png_writer.write_image_data(rgba).expect("write png pixels");
}

#[test]
fn snapshot_archive_wizard_7z_modes() {
    let Some(gpu) = Gpu::test_headless() else {
        eprintln!("skipping archive wizard snapshots: no headless GPU adapter");
        return;
    };
    let dir = snapshot_output_dir("feat-archive-snapshots");
    let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let wiz_size = (460.0f32, 420.0f32);

    for (tag, dark, reduced) in [
        ("light", false, false),
        ("dark", true, false),
        ("rt", true, true),
    ] {
        let mut wiz = CompressWizardWindowState {
            dark,
            reduce_transparency: reduced,
            locale: UiLocale::ZhCn,
            window_active: true,
            ..CompressWizardWindowState::default()
        };
        wiz.wizard.format = ArchiveFormatPreset::SevenZ;
        wiz.wizard.output_name = rune::TextEdit::new("Release_v0.2.7");
        wiz.wizard.output_dir = r"D:\Exports".to_owned();
        wiz.wizard.source_paths = vec![r"D:\Work\NanoDock".to_owned()];
        wiz.wizard.source_total_bytes = 24 * 1024 * 1024;
        wiz.wizard.preview_items = vec![WizardSourceItem {
            path: r"D:\Work\NanoDock".to_owned(),
            name: "NanoDock".to_owned(),
            is_dir: true,
            size_bytes: 24 * 1024 * 1024,
        }];
        let mut wrt = Runtime::new(wiz, compress_wizard_window_view, wiz_size, Env::new(dark, 1.0));
        wrt.set_transparent(true);
        wrt.frame(0.0);
        let wtarget = Offscreen::new(&gpu.device, wiz_size.0 as u32, wiz_size.1 as u32);
        macos_optical::render_runtime_to_offscreen(
            &mut renderer,
            &gpu.device,
            &gpu.queue,
            &wtarget,
            &mut wrt,
        );
        let pixels = wtarget.read(&gpu.device);
        assert!(
            pixels.iter().any(|&b| b != 0),
            "archive wizard snapshot `{tag}` produced an all-zero buffer"
        );
        write_png(
            &dir.join(format!("archive_wizard_7z_{tag}.png")),
            wiz_size.0 as u32,
            wiz_size.1 as u32,
            &pixels,
        );
    }
}
