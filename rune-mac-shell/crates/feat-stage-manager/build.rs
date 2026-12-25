use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    compile_stage_manager_shaders(&manifest_dir, &out_dir, &target_os);
}

fn find_windows_fxc_exe() -> Option<PathBuf> {
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let candidate = dir.join("fxc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let kits_bin = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = fs::read_dir(&kits_bin).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    for ver_dir in versions.into_iter().rev() {
        let candidate = ver_dir.join("x64").join("fxc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let direct = kits_bin.join("x64").join("fxc.exe");
    direct.is_file().then_some(direct)
}

fn write_if_changed(dest: &Path, bytes: &[u8]) {
    if let Ok(existing) = fs::read(dest)
        && existing == bytes
    {
        return;
    }
    fs::write(dest, bytes)
        .unwrap_or_else(|e| panic!("failed to write shader output {}: {e}", dest.display()));
}

fn compile_stage_manager_shaders(manifest_dir: &Path, out_dir: &Path, target_os: &str) {
    let shader_dir = manifest_dir
        .join("src")
        .join("host")
        .join("shaders");
    let shaders = [
        ("card_3d.hlsl", "stage_card_3d_vs.dxbc", "stage_card_3d_ps.dxbc"),
        (
            "badge_icon.hlsl",
            "stage_badge_icon_vs.dxbc",
            "stage_badge_icon_ps.dxbc",
        ),
        (
            "downsample_blit.hlsl",
            "stage_downsample_blit_vs.dxbc",
            "stage_downsample_blit_ps.dxbc",
        ),
        (
            "solid_rect.hlsl",
            "stage_solid_rect_vs.dxbc",
            "stage_solid_rect_ps.dxbc",
        ),
    ];

    for (hlsl_name, _, _) in shaders {
        println!(
            "cargo:rerun-if-changed={}",
            shader_dir.join(hlsl_name).display()
        );
    }

    if target_os != "windows" {
        for (_, vs_out, ps_out) in shaders {
            write_if_changed(&out_dir.join(vs_out), &[]);
            write_if_changed(&out_dir.join(ps_out), &[]);
        }
        return;
    }

    let fxc_exe = find_windows_fxc_exe().expect(
        "Windows SDK fxc.exe not found in PATH or C:\\Program Files (x86)\\Windows Kits\\10\\bin\\<ver>\\x64\\fxc.exe",
    );

    for (hlsl_name, vs_out, ps_out) in shaders {
        let src_path = shader_dir.join(hlsl_name);
        compile_hlsl_to_dxbc(&fxc_exe, &src_path, "vs_main", "vs_5_0", &out_dir.join(vs_out));
        compile_hlsl_to_dxbc(&fxc_exe, &src_path, "ps_main", "ps_5_0", &out_dir.join(ps_out));
    }
}

fn compile_hlsl_to_dxbc(
    fxc_exe: &Path,
    src_path: &Path,
    entry: &str,
    profile: &str,
    out_path: &Path,
) {
    let output = Command::new(fxc_exe)
        .arg("/nologo")
        .arg("/O3")
        .arg("/T")
        .arg(profile)
        .arg("/E")
        .arg(entry)
        .arg("/Fo")
        .arg(out_path)
        .arg(src_path)
        .output()
        .unwrap_or_else(|e| {
            panic!(
                "failed to spawn fxc.exe ({}) for {} ({entry}/{profile}): {e}",
                fxc_exe.display(),
                src_path.display()
            )
        });

    assert!(
        output.status.success(),
        "fxc.exe failed for {} ({entry}/{profile}, exit={:?}):\n--- stdout ---\n{}\n--- stderr ---\n{}",
        src_path.display(),
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );

    let bytes = fs::read(out_path).unwrap_or_else(|e| {
        panic!("missing compiled DXBC output at {}: {e}", out_path.display())
    });
    assert!(
        bytes.len() >= 4 && bytes.starts_with(b"DXBC"),
        "compiled shader at {} is not a valid DXBC container (len={})",
        out_path.display(),
        bytes.len()
    );
}
