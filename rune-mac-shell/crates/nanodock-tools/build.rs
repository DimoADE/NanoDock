//! Windows PE manifest (`PerMonitorV2` DPI awareness), application icon (`nanodock.ico`), and
//! `VERSIONINFO` resource embedding for the standalone `nanodock-tools` multi-tool binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    let dpi_manifest = manifest_dir
        .parent()
        .expect("crates dir above nanodock-tools")
        .join("shell-app")
        .join("shell-app.manifest");
    println!("cargo:rerun-if-changed={}", dpi_manifest.display());

    if target_os == "windows" && target_env == "msvc" {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            dpi_manifest.display()
        );
        compile_and_link_windows_resources(&manifest_dir, &out_dir);
    }
}

fn find_windows_rc_exe() -> Option<PathBuf> {
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let candidate = dir.join("rc.exe");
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
        let candidate = ver_dir.join("x64").join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let direct = kits_bin.join("x64").join("rc.exe");
    direct.is_file().then_some(direct)
}

fn parse_pkg_version_quad() -> (u16, u16, u16, u16) {
    let raw = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_string());
    let core = raw.split('-').next().unwrap_or(&raw);
    let mut parts = core.split('.').map(|seg| seg.parse::<u16>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn write_if_changed(dest: &Path, bytes: &[u8]) {
    if let Ok(existing) = fs::read(dest)
        && existing == bytes
    {
        return;
    }
    fs::write(dest, bytes)
        .unwrap_or_else(|e| panic!("failed to write resource script {}: {e}", dest.display()));
}

fn compile_and_link_windows_resources(manifest_dir: &Path, out_dir: &Path) {
    let repo_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent);
    let icon_path = repo_root
        .map(|r| {
            r.join("packaging")
                .join("windows")
                .join("assets")
                .join("nanodock.ico")
        })
        .filter(|p| p.is_file());
    if let Some(ref ico) = icon_path {
        println!("cargo:rerun-if-changed={}", ico.display());
    }
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");

    let Some(rc_exe) = find_windows_rc_exe() else {
        println!(
            "cargo:warning=Windows SDK rc.exe not found; skipping NanoDock Tools icon/version resource embedding"
        );
        return;
    };

    let (maj, min, pat, rev) = parse_pkg_version_quad();
    let ver_str =
        std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| format!("{maj}.{min}.{pat}"));
    let icon_line = icon_path.as_ref().map_or_else(String::new, |p| {
        let escaped = p.display().to_string().replace('\\', "/");
        format!("1 ICON \"{escaped}\"\n")
    });

    let rc_content = format!(
        "{icon_line}1 VERSIONINFO\n\
FILEVERSION {maj},{min},{pat},{rev}\n\
PRODUCTVERSION {maj},{min},{pat},{rev}\n\
FILEFLAGSMASK 0x3fL\n\
FILEFLAGS 0x0L\n\
FILEOS 0x40004L\n\
FILETYPE 0x1L\n\
FILESUBTYPE 0x0L\n\
BEGIN\n\
    BLOCK \"StringFileInfo\"\n\
    BEGIN\n\
        BLOCK \"040904b0\"\n\
        BEGIN\n\
            VALUE \"CompanyName\", \"NanoDock\"\n\
            VALUE \"FileDescription\", \"NanoDock Standalone Tools\"\n\
            VALUE \"FileVersion\", \"{ver_str}\"\n\
            VALUE \"InternalName\", \"NanoDockTools\"\n\
            VALUE \"LegalCopyright\", \"GPL-3.0-only - NanoDock\"\n\
            VALUE \"OriginalFilename\", \"nanodock-tools.exe\"\n\
            VALUE \"ProductName\", \"NanoDock\"\n\
            VALUE \"ProductVersion\", \"{ver_str}\"\n\
        END\n\
    END\n\
    BLOCK \"VarFileInfo\"\n\
    BEGIN\n\
        VALUE \"Translation\", 0x0409, 1200\n\
    END\n\
END\n"
    );

    let rc_path = out_dir.join("nanodock-tools.rc");
    let res_path = out_dir.join("nanodock-tools.res");
    write_if_changed(&rc_path, rc_content.as_bytes());

    let output = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/c65001")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .output();

    match output {
        Ok(out) if out.status.success() && res_path.is_file() => {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        }
        Ok(out) => {
            println!(
                "cargo:warning=rc.exe failed ({:?}): {} {}",
                out.status.code(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr),
            );
        }
        Err(err) => {
            println!("cargo:warning=failed to run rc.exe ({err}); skipping resource embedding");
        }
    }
}
