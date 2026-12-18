use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    let hlsl_path = manifest_dir.join("src").join("genie").join("genie.hlsl");
    println!("cargo:rerun-if-changed={}", hlsl_path.display());

    let shaders = [
        ("vs", "vs_4_0", "genie_vs.dxbc"),
        ("ps", "ps_4_0", "genie_ps.dxbc"),
    ];

    if target_os != "windows" {
        for (_, _, out_name) in shaders {
            let out_path = out_dir.join(out_name);
            fs::write(&out_path, []).unwrap_or_else(|e| {
                panic!("failed to write stub DXBC to {}: {e}", out_path.display())
            });
        }
        return;
    }

    let fxc_exe = find_windows_fxc_exe().expect(
        "Windows SDK fxc.exe not found in PATH or C:\\Program Files (x86)\\Windows Kits\\10\\bin\\<ver>\\x64\\fxc.exe",
    );

    for (entry, profile, out_name) in shaders {
        compile_hlsl_to_dxbc(&fxc_exe, &hlsl_path, entry, profile, &out_dir.join(out_name));
    }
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
