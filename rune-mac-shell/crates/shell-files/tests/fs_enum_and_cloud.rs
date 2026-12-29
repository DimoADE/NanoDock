//! Unit and integration tests for:
//! - `FS-P0-02`: Extended Win32 path normalization (`\\?\` / `\\?\UNC\`) and >260 char I/O
//! - `FS-P0-04`: Cloud placeholder safety (`OnlineOnly` attribute detection & preview guard)
//! - `FS-P1-01`: Local handle direct bulk enumeration (`GetFileInformationByHandleEx`),
//!   multi-thread conversion pipeline, progressive streaming (`FS-P0-01`), and parallel merge sort
//! - `FS-P1-04`: `cldapi.dll` metadata probing, `FSCTL_GET_REPARSE_POINT` target resolution,
//!   and symlink creation

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_PINNED,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_UNPINNED,
    SetFileAttributesW,
};
use windows::core::PCWSTR;

use shell_files::fs_listing::win32_handle_enum::{
    can_use_handle_enum, list_directory_handle, list_directory_progressive, sort_entries_adaptive,
};
use shell_files::fs_listing::{enumerate_raw_dir, list_directory, sort_entries};
use shell_files::model::path_ext::{
    EXTENDED_PATH_THRESHOLD, encode_wide_extended_path, needs_extended_prefix,
    strip_extended_prefix, to_extended_win32_path,
};
use shell_files::ops::{copy_items, move_items, permanent_delete};
use shell_files::win_shell::cloud::{
    IO_REPARSE_TAG_MOUNT_POINT, IO_REPARSE_TAG_SYMLINK, cloud_state_from_attributes,
    create_symlink, is_in_cloud_sync_root, is_online_only_path, parse_reparse_data_buffer,
    probe_cloud_file_state, read_reparse_target,
};
use shell_files::{
    CancelToken, CloudFileState, ConflictPolicy, FileEntry, FilterSpec, PreviewContent,
    SortColumn, SortOrder, SortSpec, load_archive_preview_metadata, load_preview,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nanofiles-a1-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let ext = to_extended_win32_path(&dir);
        let _ = fs::remove_dir_all(&ext);
        fs::create_dir_all(&ext).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(to_extended_win32_path(&self.0));
    }
}

fn build_synthetic_reparse_buffer(
    tag: u32,
    substitute_name: &str,
    print_name: &str,
) -> Vec<u8> {
    let sub_utf16: Vec<u16> = substitute_name.encode_utf16().collect();
    let print_utf16: Vec<u16> = print_name.encode_utf16().collect();
    let sub_bytes = sub_utf16.len() * 2;
    let print_bytes = print_utf16.len() * 2;

    let path_buf_offset = if tag == IO_REPARSE_TAG_SYMLINK {
        20usize
    } else {
        16usize
    };
    let data_len = (path_buf_offset - 8) + sub_bytes + print_bytes;
    let mut buf = Vec::with_capacity(8 + data_len);

    buf.extend_from_slice(&tag.to_le_bytes());
    buf.extend_from_slice(&(data_len as u16).to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
    // SubstituteNameOffset, SubstituteNameLength
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf.extend_from_slice(&(sub_bytes as u16).to_le_bytes());
    // PrintNameOffset, PrintNameLength
    buf.extend_from_slice(&(sub_bytes as u16).to_le_bytes());
    buf.extend_from_slice(&(print_bytes as u16).to_le_bytes());
    if tag == IO_REPARSE_TAG_SYMLINK {
        // Flags = 0 (absolute)
        buf.extend_from_slice(&0u32.to_le_bytes());
    }
    for unit in sub_utf16 {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    for unit in print_utf16 {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    buf
}

#[test]
fn path_ext_needs_extended_prefix_rules() {
    assert!(!needs_extended_prefix(Path::new(r"C:\Users\demo\report.txt")));
    assert!(!needs_extended_prefix(Path::new(r"C:\a\.\b\..\c.txt")));
    assert!(!needs_extended_prefix(Path::new(r"\\?\C:\already\extended")));
    assert!(!needs_extended_prefix(Path::new(r"\\.\PhysicalDrive0")));

    // Length boundary around 248 characters.
    let prefix = r"C:\";
    let below = format!("{prefix}{}", "a".repeat(EXTENDED_PATH_THRESHOLD - prefix.len() - 1));
    let exact = format!("{prefix}{}", "a".repeat(EXTENDED_PATH_THRESHOLD - prefix.len()));
    let huge = format!("{prefix}{}", "b".repeat(360));
    assert!(!needs_extended_prefix(Path::new(&below)));
    assert!(needs_extended_prefix(Path::new(&exact)));
    assert!(needs_extended_prefix(Path::new(&huge)));

    // Already prefixed long paths do not need another prefix.
    let already_long = format!(r"\\?\{huge}");
    assert!(!needs_extended_prefix(Path::new(&already_long)));

    // Trailing space / dot segments.
    assert!(needs_extended_prefix(Path::new(r"C:\dir\trailing.")));
    assert!(needs_extended_prefix(Path::new(r"C:\dir\trailing ")));
    assert!(needs_extended_prefix(Path::new(r"C:\dir.\child.txt")));

    // Reserved DOS device names.
    for reserved in [
        r"C:\dir\CON",
        r"C:\dir\prn.txt",
        r"C:\dir\AUX",
        r"C:\dir\nul.log",
        r"C:\dir\COM1",
        r"C:\dir\com9.rs",
        r"C:\dir\LPT1",
        r"C:\dir\lpt9 ",
    ] {
        assert!(
            needs_extended_prefix(Path::new(reserved)),
            "expected reserved path `{reserved}` to need extended prefix"
        );
    }

    // Non-reserved lookalikes.
    for normal in [
        r"C:\dir\console.txt",
        r"C:\dir\COM10.txt",
        r"C:\dir\LPT0.log",
        r"C:\dir\null.rs",
    ] {
        assert!(
            !needs_extended_prefix(Path::new(normal)),
            "did not expect `{normal}` to need extended prefix"
        );
    }
}

#[test]
fn path_ext_to_extended_strip_and_wide_encoding_roundtrip() {
    // Verbatim and device paths stay untouched.
    assert_eq!(
        to_extended_win32_path(Path::new(r"\\?\C:\foo\bar")),
        PathBuf::from(r"\\?\C:\foo\bar")
    );
    assert_eq!(
        to_extended_win32_path(Path::new(r"\\.\COM1")),
        PathBuf::from(r"\\.\COM1")
    );

    // Drive normalization: forward slashes, `.`, `..`, trailing dot/space preserved.
    assert_eq!(
        to_extended_win32_path(Path::new("C:/alpha/./beta/../gamma/file.")),
        PathBuf::from(r"\\?\C:\alpha\gamma\file.")
    );
    assert_eq!(
        to_extended_win32_path(Path::new(r"C:\")),
        PathBuf::from(r"\\?\C:\")
    );

    // UNC normalization.
    assert_eq!(
        to_extended_win32_path(Path::new(r"\\fileserver\share\dir\..\docs\readme.md")),
        PathBuf::from(r"\\?\UNC\fileserver\share\docs\readme.md")
    );
    assert_eq!(
        to_extended_win32_path(Path::new("//fileserver/share/a/b")),
        PathBuf::from(r"\\?\UNC\fileserver\share\a\b")
    );

    // Relative paths remain relative.
    assert_eq!(
        to_extended_win32_path(Path::new(r"rel\path.txt")),
        PathBuf::from(r"rel\path.txt")
    );

    // Display stripping.
    assert_eq!(
        strip_extended_prefix(Path::new(r"\\?\C:\Users\demo\a.txt")),
        PathBuf::from(r"C:\Users\demo\a.txt")
    );
    assert_eq!(
        strip_extended_prefix(Path::new(r"\\?\UNC\nas\media\clip.mp4")),
        PathBuf::from(r"\\nas\media\clip.mp4")
    );
    assert_eq!(
        strip_extended_prefix(Path::new(r"\\?\unc\nas\media")),
        PathBuf::from(r"\\nas\media")
    );
    assert_eq!(
        strip_extended_prefix(Path::new(r"\\.\pipe\demo")),
        PathBuf::from(r"\\.\pipe\demo")
    );

    // UTF-16 NUL-terminated encoding roundtrip.
    let src = Path::new("D:/work/sub/../item.rs");
    let wide = encode_wide_extended_path(src);
    assert_eq!(wide.last().copied(), Some(0));
    let decoded = OsString::from_wide(&wide[..wide.len() - 1]);
    assert_eq!(PathBuf::from(decoded), PathBuf::from(r"\\?\D:\work\item.rs"));
}

#[test]
fn long_path_350_plus_enumerate_preview_copy_move_and_delete() {
    let tmp = TempDir::new("long-path-350");
    let mut deep_src = tmp.path().to_path_buf();
    let mut deep_dst = tmp.path().join("dst_root");
    for level in 0..7 {
        let seg = format!("nested_segment_{level}_abcdefghijklmnopqrstuvwxyz_0123456789");
        deep_src.push(&seg);
        deep_dst.push(&seg);
    }
    let long_file = deep_src.join("long_document_payload.txt");
    assert!(
        long_file.to_string_lossy().len() > 350,
        "test path should exceed 350 chars, got {}",
        long_file.to_string_lossy().len()
    );
    assert!(needs_extended_prefix(&long_file));

    fs::create_dir_all(to_extended_win32_path(&deep_src)).expect("create 350+ char src dir");
    fs::create_dir_all(to_extended_win32_path(&deep_dst)).expect("create 350+ char dst dir");
    fs::write(to_extended_win32_path(&long_file), b"hello-from-350-char-path").expect("write long");

    // 1. Direct handle listing (`list_directory`), `FindFirstFileExW` (`enumerate_raw_dir`),
    //    and `list_directory_progressive` must all enumerate >350 char directories cleanly.
    let snap = list_directory(
        &deep_src,
        SortSpec::default(),
        &FilterSpec::default(),
        11,
        None,
    )
    .expect("list_directory on >350 char dir");
    assert_eq!(snap.entries.len(), 1);
    assert_eq!(snap.entries[0].name, "long_document_payload.txt");

    let raw = enumerate_raw_dir(&deep_src, None).expect("enumerate_raw_dir on >350 char dir");
    assert_eq!(raw.len(), 1);
    assert_eq!(raw[0].name, "long_document_payload.txt");

    let mut chunks = Vec::new();
    let prog = list_directory_progressive(
        &deep_src,
        SortSpec::default(),
        &FilterSpec::default(),
        12,
        None,
        |c| chunks.push(c),
    )
    .expect("list_directory_progressive on >350 char dir");
    assert_eq!(prog.entries.len(), 1);
    assert!(!chunks.last().expect("final chunk").is_partial);

    // 2. Preview reads >350 char text file cleanly.
    let preview = load_preview(&long_file).expect("load_preview on >350 char file");
    assert!(
        matches!(preview, PreviewContent::Text { ref text, .. } if text == "hello-from-350-char-path"),
        "unexpected preview: {preview:?}"
    );

    // 3. Copy, Move, and Permanent Delete all work end-to-end on >350 char paths.
    copy_items(
        1,
        std::slice::from_ref(&long_file),
        &deep_dst,
        ConflictPolicy::Ask,
        &CancelToken::new(),
        |_| {},
    )
    .expect("copy >350 char file");
    let copied = deep_dst.join("long_document_payload.txt");
    assert_eq!(
        fs::read(to_extended_win32_path(&copied)).expect("read copied long file"),
        b"hello-from-350-char-path"
    );

    let move_dst = deep_dst.join("moved_sub");
    fs::create_dir_all(to_extended_win32_path(&move_dst)).expect("create move_dst");
    move_items(
        2,
        std::slice::from_ref(&copied),
        &move_dst,
        ConflictPolicy::Ask,
        &CancelToken::new(),
        |_| {},
    )
    .expect("move >350 char file");
    let moved = move_dst.join("long_document_payload.txt");
    assert!(fs::symlink_metadata(to_extended_win32_path(&moved)).is_ok());

    let removed = permanent_delete(3, std::slice::from_ref(&moved), &CancelToken::new(), |_| {})
        .expect("permanent_delete >350 char file");
    assert_eq!(removed, 1);
    assert!(fs::symlink_metadata(to_extended_win32_path(&moved)).is_err());
}

#[test]
fn handle_enum_progressive_chunks_pipeline_and_cancellation() {
    let tmp = TempDir::new("progressive-1200");
    assert!(can_use_handle_enum(tmp.path()));
    assert!(!can_use_handle_enum(Path::new(r"\\fileserver\share\docs")));
    assert!(!can_use_handle_enum(Path::new(r"\\wsl.localhost\Ubuntu\home")));

    // 1,200 files with ~95-char filenames produce >280 KiB of `FILE_FULL_DIR_INFO` records
    // (>= 5 kernel 64 KiB chunks), exercising both progressive chunking (>= 256) and the
    // multi-threaded conversion pipeline (> 4 chunks).
    const FILE_COUNT: usize = 1_200;
    for idx in 0..FILE_COUNT {
        let name = format!(
            "progressive_pipeline_entry_{idx:04}_padded_for_multi_64kib_kernel_chunks_benchmark.txt"
        );
        fs::write(tmp.path().join(name), b"x").expect("seed file");
    }

    let mut emitted = Vec::new();
    let final_snap = list_directory_progressive(
        tmp.path(),
        SortSpec::default(),
        &FilterSpec::default(),
        77,
        None,
        |chunk| emitted.push(chunk),
    )
    .expect("progressive listing");

    assert_eq!(final_snap.generation, 77);
    assert!(!final_snap.is_partial);
    assert_eq!(final_snap.total_count, FILE_COUNT);
    assert_eq!(final_snap.entries.len(), FILE_COUNT);
    assert!(
        emitted.iter().any(|c| c.is_partial && c.total_count >= 256),
        "expected at least one partial chunk with >= 256 items, got {} chunks",
        emitted.len()
    );
    assert!(!emitted.last().expect("final emitted").is_partial);

    // Direct handle listing must produce identical sorted results.
    let direct_snap = list_directory_handle(
        tmp.path(),
        SortSpec::default(),
        &FilterSpec::default(),
        77,
        None,
    )
    .expect("direct handle listing");
    assert_eq!(direct_snap.entries, final_snap.entries);
    assert_eq!(
        direct_snap.entries[0].name,
        "progressive_pipeline_entry_0000_padded_for_multi_64kib_kernel_chunks_benchmark.txt"
    );
    assert_eq!(
        direct_snap.entries[FILE_COUNT - 1].name,
        "progressive_pipeline_entry_1199_padded_for_multi_64kib_kernel_chunks_benchmark.txt"
    );

    // Pre-cancelled token must abort with Interrupted.
    let cancel = CancelToken::new();
    cancel.cancel();
    let err = list_directory_progressive(
        tmp.path(),
        SortSpec::default(),
        &FilterSpec::default(),
        78,
        Some(&cancel),
        |_| {},
    )
    .expect_err("cancelled listing must error");
    assert_eq!(err.kind(), ErrorKind::Interrupted);
}

#[test]
fn adaptive_parallel_merge_sort_matches_single_threaded_sort_above_threshold() {
    const COUNT: usize = 10_000;
    let base: Vec<FileEntry> = (0..COUNT)
        .map(|i| {
            let n = (i.wrapping_mul(2_654_435_761)) % COUNT;
            let is_dir = n.is_multiple_of(17);
            let name = if is_dir {
                format!("Dir_{n}")
            } else if n.is_multiple_of(3) {
                format!("asset_{n}.png")
            } else {
                format!("doc_{n}.rs")
            };
            FileEntry::new(
                PathBuf::from(format!("C:\\virtual\\{name}")),
                name,
                is_dir,
                false,
                if is_dir { None } else { Some((n as u64) * 37) },
                1_700_000_000 + (n as i64),
                1_700_000_000,
                false,
                false,
                false,
            )
        })
        .collect();

    for spec in [
        SortSpec {
            column: SortColumn::Name,
            order: SortOrder::Asc,
            folders_first: true,
        },
        SortSpec {
            column: SortColumn::Size,
            order: SortOrder::Desc,
            folders_first: false,
        },
        SortSpec {
            column: SortColumn::Modified,
            order: SortOrder::Asc,
            folders_first: true,
        },
        SortSpec {
            column: SortColumn::Kind,
            order: SortOrder::Desc,
            folders_first: true,
        },
    ] {
        let mut single = base.clone();
        let mut parallel = base.clone();
        sort_entries(&mut single, spec);
        sort_entries_adaptive(&mut parallel, spec);
        assert_eq!(single, parallel, "mismatch for {spec:?}");
    }
}

#[test]
fn cloud_attribute_classification_and_preview_online_only_safety_guard() {
    // Pure Win32 attribute classification.
    assert_eq!(
        cloud_state_from_attributes(FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0),
        CloudFileState::OnlineOnly
    );
    assert_eq!(
        cloud_state_from_attributes(FILE_ATTRIBUTE_RECALL_ON_OPEN.0),
        CloudFileState::OnlineOnly
    );
    assert_eq!(
        cloud_state_from_attributes(FILE_ATTRIBUTE_OFFLINE.0),
        CloudFileState::OnlineOnly
    );
    assert_eq!(
        cloud_state_from_attributes(FILE_ATTRIBUTE_PINNED.0),
        CloudFileState::Pinned
    );
    assert_eq!(
        cloud_state_from_attributes(FILE_ATTRIBUTE_UNPINNED.0),
        CloudFileState::LocallyAvailable
    );
    // Recall bits take priority over Pinned so partially-hydrated files never trigger download.
    assert_eq!(
        cloud_state_from_attributes(
            FILE_ATTRIBUTE_PINNED.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
        ),
        CloudFileState::OnlineOnly
    );
    assert_eq!(
        cloud_state_from_attributes(FILE_ATTRIBUTE_ARCHIVE.0),
        CloudFileState::Local
    );

    // Real NTFS file tagged with `FILE_ATTRIBUTE_OFFLINE`.
    let tmp = TempDir::new("cloud-offline-guard");
    let offline_txt = tmp.path().join("cloud_video_notes.txt");
    let offline_zip = tmp.path().join("cloud_archive.zip");
    fs::write(&offline_txt, b"must never be opened by preview").expect("write txt");
    fs::write(&offline_zip, b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0").expect("write zip");

    for path in [&offline_txt, &offline_zip] {
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is a valid NUL-terminated UTF-16 path.
        unsafe { SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_OFFLINE) }
            .expect("set FILE_ATTRIBUTE_OFFLINE");
    }

    assert!(is_online_only_path(&offline_txt));
    assert!(!is_in_cloud_sync_root(tmp.path()));
    assert_eq!(
        probe_cloud_file_state(&offline_txt, FILE_ATTRIBUTE_OFFLINE.0, 0),
        CloudFileState::OnlineOnly
    );

    // Both handle listing and FindFirstFileExW must tag entries as `CloudFileState::OnlineOnly`.
    let snap = list_directory(
        tmp.path(),
        SortSpec::default(),
        &FilterSpec::default(),
        1,
        None,
    )
    .expect("list offline dir");
    assert_eq!(snap.entries.len(), 2);
    assert!(
        snap.entries
            .iter()
            .all(|e| e.cloud_state == CloudFileState::OnlineOnly)
    );

    let raw = enumerate_raw_dir(tmp.path(), None).expect("raw enum offline dir");
    assert!(
        raw.iter()
            .all(|e| e.cloud_state == CloudFileState::OnlineOnly)
    );

    // Quick Look preview MUST return `Unsupported` without reading file contents.
    let preview = load_preview(&offline_txt).expect("load_preview on OnlineOnly file");
    assert_eq!(
        preview,
        PreviewContent::Unsupported {
            extension: "txt".to_string(),
            size_bytes: b"must never be opened by preview".len() as u64,
        }
    );

    // Archive metadata preview MUST refuse OnlineOnly placeholders with `WouldBlock`.
    let archive_err = load_archive_preview_metadata(&offline_zip)
        .expect_err("OnlineOnly archive must not be opened");
    assert_eq!(archive_err.kind(), ErrorKind::WouldBlock);

    // Restore normal attributes before TempDir drops.
    for path in [&offline_txt, &offline_zip] {
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: `wide` is a valid NUL-terminated UTF-16 path.
        let _ = unsafe { SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_NORMAL) };
    }
}

#[test]
fn reparse_data_buffer_parsing_and_optional_live_symlink_roundtrip() {
    // 1. Symlink with PrintName preferred.
    let sym_print = build_synthetic_reparse_buffer(
        IO_REPARSE_TAG_SYMLINK,
        r"\??\C:\Target\app.exe",
        r"C:\Target\app.exe",
    );
    assert_eq!(
        parse_reparse_data_buffer(&sym_print).as_deref(),
        Some(r"C:\Target\app.exe")
    );

    // 2. Symlink with empty PrintName falls back to SubstituteName and strips `\??\`.
    let sym_sub = build_synthetic_reparse_buffer(
        IO_REPARSE_TAG_SYMLINK,
        r"\??\C:\Users\demo\doc.md",
        "",
    );
    assert_eq!(
        parse_reparse_data_buffer(&sym_sub).as_deref(),
        Some(r"C:\Users\demo\doc.md")
    );

    // 3. Mount point / Junction strips `\??\`.
    let junction = build_synthetic_reparse_buffer(
        IO_REPARSE_TAG_MOUNT_POINT,
        r"\??\D:\Data\Work",
        "",
    );
    assert_eq!(
        parse_reparse_data_buffer(&junction).as_deref(),
        Some(r"D:\Data\Work")
    );

    // 4. UNC SubstituteName converts `\??\UNC\` -> `\\`.
    let unc_sym = build_synthetic_reparse_buffer(
        IO_REPARSE_TAG_SYMLINK,
        r"\??\UNC\fileserver\share\repo",
        "",
    );
    assert_eq!(
        parse_reparse_data_buffer(&unc_sym).as_deref(),
        Some(r"\\fileserver\share\repo")
    );

    // 5. Unknown tag or truncated buffer returns None.
    assert_eq!(parse_reparse_data_buffer(&[0u8; 8]), None);
    let unknown_tag = build_synthetic_reparse_buffer(0x9000_001A, r"C:\x", r"C:\x");
    assert_eq!(parse_reparse_data_buffer(&unknown_tag), None);

    // 6. Live symlink creation + `FSCTL_GET_REPARSE_POINT` target resolution + cyclic guard.
    let tmp = TempDir::new("symlink-live");
    let target_file = tmp.path().join("real.txt");
    fs::write(&target_file, b"symlink-target").expect("write target");
    let link_file = tmp.path().join("link_to_real.txt");

    match create_symlink(&link_file, &target_file, false) {
        Ok(()) => {
            let resolved = read_reparse_target(&link_file).expect("read_reparse_target");
            assert_eq!(PathBuf::from(&resolved), target_file);

            let snap = list_directory(
                tmp.path(),
                SortSpec::default(),
                &FilterSpec::default(),
                1,
                None,
            )
            .expect("list dir containing symlink");
            let link_entry = snap
                .entries
                .iter()
                .find(|e| e.name == "link_to_real.txt")
                .expect("symlink entry listed");
            assert_eq!(
                link_entry.link_target.as_deref().map(PathBuf::from),
                Some(target_file.clone())
            );

            // Cyclic directory symlink must not hang `copy_items` (`measure_single` skips symlinks).
            let parent_dir = tmp.path().join("cyclic_root");
            fs::create_dir_all(&parent_dir).expect("create cyclic_root");
            let loop_link = parent_dir.join("loop_back");
            if create_symlink(&loop_link, &parent_dir, true).is_ok() {
                let dst = tmp.path().join("copy_out");
                fs::create_dir_all(&dst).expect("create copy_out");
                // Must terminate immediately (not infinite loop) and reject copying symlink dir.
                let res = copy_items(
                    99,
                    std::slice::from_ref(&parent_dir),
                    &dst,
                    ConflictPolicy::Ask,
                    &CancelToken::new(),
                    |_| {},
                );
                assert!(res.is_err());
                let _ = fs::remove_dir(&loop_link);
            }
        }
        Err(err) if err.raw_os_error() == Some(1314) => {
            // ERROR_PRIVILEGE_NOT_HELD when Windows Developer Mode is disabled on non-admin host.
        }
        Err(err) => panic!("unexpected create_symlink failure: {err}"),
    }
}
