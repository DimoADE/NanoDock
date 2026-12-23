use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use shell_island_core::{
    ClipboardKind, IslandAction, IslandModuleId, IslandServiceProvider, ShelfAction, ShelfSubTab,
};
use uuid::Uuid;

use crate::clipboard_win::{
    ClipboardBackend, ClipboardReadOutcome, bmp_bytes_to_dib, build_hdrop_bytes,
    can_include_in_history_allows, dib_to_bmp_bytes, image_bytes_to_dib, is_sensitive_format_name,
    parse_hdrop_bytes, should_skip_clipboard_formats, should_skip_clipboard_metadata,
};
use crate::service::{ShelfEcosystemBridge, ShelfService};
use crate::store::{
    MAX_UNPINNED_CLIPS, ShelfStore, build_files_preview, build_text_preview, content_sha256_hex,
    is_image_extension, normalize_path_key,
};

struct TempWorkspace {
    root: PathBuf,
}

impl TempWorkspace {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "nanodock-island-shelf-{label}-{}-{}",
            std::process::id(),
            Uuid::new_v4()
        ));
        fs::create_dir_all(&root).expect("create temp workspace");
        Self { root }
    }

    fn write_file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.root.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(&path, bytes).expect("write test file");
        path
    }

    fn create_dir(&self, name: &str) -> PathBuf {
        let path = self.root.join(name);
        fs::create_dir_all(&path).expect("create test dir");
        path
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[derive(Debug)]
struct MockClipboardState {
    seq: u32,
    next_outcome: ClipboardReadOutcome,
    written_texts: Vec<String>,
    written_dibs: Vec<Vec<u8>>,
    written_files: Vec<Vec<String>>,
}

struct MockClipboard {
    state: Mutex<MockClipboardState>,
}

impl MockClipboard {
    fn new(initial_seq: u32) -> Self {
        Self {
            state: Mutex::new(MockClipboardState {
                seq: initial_seq,
                next_outcome: ClipboardReadOutcome::EmptyOrUnsupported,
                written_texts: Vec::new(),
                written_dibs: Vec::new(),
                written_files: Vec::new(),
            }),
        }
    }

    fn push_outcome(&self, outcome: ClipboardReadOutcome) {
        let mut st = self.state.lock().unwrap();
        st.seq = st.seq.wrapping_add(1);
        st.next_outcome = outcome;
    }

    fn written_texts(&self) -> Vec<String> {
        self.state.lock().unwrap().written_texts.clone()
    }

    fn written_dibs(&self) -> Vec<Vec<u8>> {
        self.state.lock().unwrap().written_dibs.clone()
    }

    fn written_files(&self) -> Vec<Vec<String>> {
        self.state.lock().unwrap().written_files.clone()
    }
}

impl ClipboardBackend for MockClipboard {
    fn sequence_number(&self) -> u32 {
        self.state.lock().unwrap().seq
    }

    fn read_text(&self) -> ClipboardReadOutcome {
        self.state.lock().unwrap().next_outcome.clone()
    }

    fn write_text(&self, text: &str) -> Result<(), String> {
        let mut st = self.state.lock().unwrap();
        st.seq = st.seq.wrapping_add(1);
        st.written_texts.push(text.to_owned());
        st.next_outcome = ClipboardReadOutcome::Text {
            text: text.to_owned(),
            source_app: "NanoIsland".to_owned(),
        };
        Ok(())
    }

    fn write_dib(&self, dib_bytes: &[u8]) -> Result<(), String> {
        let mut st = self.state.lock().unwrap();
        st.seq = st.seq.wrapping_add(1);
        st.written_dibs.push(dib_bytes.to_vec());
        Ok(())
    }

    fn write_files(&self, paths: &[String]) -> Result<(), String> {
        let mut st = self.state.lock().unwrap();
        st.seq = st.seq.wrapping_add(1);
        st.written_files.push(paths.to_vec());
        Ok(())
    }
}

#[derive(Debug, Default)]
struct MockBridge {
    calls: Mutex<Vec<String>>,
}

impl MockBridge {
    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn record(&self, entry: String) {
        self.calls.lock().unwrap().push(entry);
    }
}

impl ShelfEcosystemBridge for MockBridge {
    fn open_file(&self, path: &str) -> Result<String, String> {
        self.record(format!("open:{path}"));
        Ok(format!("已打开 {path}"))
    }

    fn reveal_in_nano_files(&self, path: &str) -> Result<String, String> {
        self.record(format!("reveal:{path}"));
        Ok(format!("已在 NanoFiles 定位 {path}"))
    }

    fn pack_files_archive(&self, paths: &[String], format: &str) -> Result<String, String> {
        self.record(format!("pack:{format}:{}", paths.len()));
        Ok(format!("已打包 {} 项为 {format}", paths.len()))
    }

    fn sync_to_nano_files_shelf(&self, paths: &[String]) -> Result<String, String> {
        self.record(format!("sync:{}", paths.len()));
        Ok(format!("已同步 {} 项到 NanoFiles 暂存架", paths.len()))
    }

    fn ocr_extract_text(&self, image_path: &str) -> Result<String, String> {
        self.record(format!("ocr:{image_path}"));
        Ok(format!("OCR 完成：{image_path}"))
    }

    fn pin_image_to_desktop(&self, image_path: &str) -> Result<String, String> {
        self.record(format!("pin:{image_path}"));
        Ok(format!("已贴图到桌面：{image_path}"))
    }
}

#[test]
fn shelf_file_dedup_image_detection_size_and_non_destructive_removal() {
    let ws = TempWorkspace::new("files");
    let png = ws.write_file("photo.PNG", &[1u8; 128]);
    let webp = ws.write_file("banner.webp", &[2u8; 64]);
    let note = ws.write_file("notes.txt", b"hello world");
    let folder = ws.create_dir("docs");

    let png_str = png.to_string_lossy().into_owned();
    let png_alt = png_str.replace('\\', "/").to_ascii_uppercase();
    let webp_str = webp.to_string_lossy().into_owned();
    let note_str = note.to_string_lossy().into_owned();
    let folder_str = folder.to_string_lossy().into_owned();

    let mut store = ShelfStore::new();
    let added = store.add_files_at(
        [
            png_str.as_str(),
            png_alt.as_str(),
            webp_str.as_str(),
            note_str.as_str(),
            folder_str.as_str(),
            "   ",
        ],
        1_000,
    );
    assert_eq!(added, 4);
    assert_eq!(store.files().len(), 4);

    let png_entry = store.find_file(&png_str).expect("png staged");
    assert!(png_entry.is_image);
    assert!(!png_entry.is_dir);
    assert_eq!(png_entry.extension, "png");
    assert_eq!(png_entry.size_bytes, 128);
    assert_eq!(png_entry.display_name, "photo.PNG");

    let webp_entry = store.find_file(&webp_str).expect("webp staged");
    assert!(webp_entry.is_image);
    assert_eq!(webp_entry.size_bytes, 64);

    let note_entry = store.find_file(&note_str).expect("txt staged");
    assert!(!note_entry.is_image);
    assert!(!note_entry.is_dir);
    assert_eq!(note_entry.size_bytes, 11);

    let dir_entry = store.find_file(&folder_str).expect("dir staged");
    assert!(dir_entry.is_dir);
    assert!(!dir_entry.is_image);
    assert_eq!(dir_entry.size_bytes, 0);

    for ext in ["png", "jpg", "jpeg", "webp", "bmp", "gif", ".JPG", "WebP"] {
        assert!(is_image_extension(ext), "expected {ext} to be image");
    }
    assert!(!is_image_extension("pdf"));
    assert!(!is_image_extension("rs"));
    assert_eq!(
        normalize_path_key("C:/Foo/Bar///"),
        normalize_path_key("c:\\foo\\bar\\")
    );

    let exported = store.export_drop_shelf_paths();
    assert_eq!(exported, vec![png_str.clone(), webp_str, note_str, folder_str]);

    let png_id = png_entry.id.clone();
    let removed = store.remove_file(&png_id).expect("removed png");
    assert_eq!(removed.path, png_str);
    assert!(png.exists(), "removing from shelf must never delete source file");

    let cleared = store.clear_files();
    assert_eq!(cleared, 3);
    assert!(store.files().is_empty());
    assert!(webp.exists());
    assert!(note.exists());
    assert!(folder.exists());
}

#[test]
fn clipboard_capacity_evicts_after_30_while_preserving_all_pinned_items() {
    let mut store = ShelfStore::new();
    let mut pinned_ids = Vec::new();

    for i in 1..=3 {
        let item = store
            .record_clipboard_text_at(&format!("pinned-{i}"), "Notes", i)
            .expect("record pinned seed");
        assert_eq!(store.toggle_pin_clip(&item.id), Some(true));
        pinned_ids.push(item.id);
    }

    for i in 1..=35 {
        let _ = store.record_clipboard_text_at(&format!("recent-{i}"), "Code", 100 + i);
    }

    let items = store.clipboard_items();
    assert_eq!(items.len(), MAX_UNPINNED_CLIPS + 3);

    // First 3 items are pinned, sorted newest pinned first.
    assert!(items[0].pinned);
    assert!(items[1].pinned);
    assert!(items[2].pinned);
    assert_eq!(items[0].payload, "pinned-3");
    assert_eq!(items[1].payload, "pinned-2");
    assert_eq!(items[2].payload, "pinned-1");

    // Remaining 30 items are the newest unpinned entries (`recent-35` down to `recent-6`).
    let unpinned: Vec<&str> = items[3..].iter().map(|c| c.payload.as_str()).collect();
    assert_eq!(unpinned.len(), MAX_UNPINNED_CLIPS);
    assert_eq!(unpinned.first().copied(), Some("recent-35"));
    assert_eq!(unpinned.last().copied(), Some("recent-6"));

    // Clearing unpinned preserves every pinned entry.
    let cleared = store.clear_unpinned_clips();
    assert_eq!(cleared, MAX_UNPINNED_CLIPS);
    let after = store.clipboard_items();
    assert_eq!(after.len(), 3);
    for id in pinned_ids {
        assert!(store.find_clip(&id).is_some());
    }
}

#[test]
fn clipboard_sha256_dedup_promotes_to_top_supports_mixed_media_and_toggle() {
    let mut store = ShelfStore::new();

    let a = store
        .record_clipboard_text_at("alpha", "Edge", 10)
        .expect("a");
    let _b = store
        .record_clipboard_text_at("beta", "Edge", 20)
        .expect("b");
    let _c = store
        .record_clipboard_text_at("gamma", "Edge", 30)
        .expect("c");

    // Re-recording "alpha" reuses its id and promotes it to top.
    let a_again = store
        .record_clipboard_text_at("alpha", "Terminal", 40)
        .expect("a again");
    assert_eq!(a_again.id, a.id);
    assert_eq!(a_again.source_app, "Terminal");

    let items = store.clipboard_items();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].payload, "alpha");
    assert_eq!(items[1].payload, "gamma");
    assert_eq!(items[2].payload, "beta");

    // Mixed media: an ImageThumb with the same payload string does not collide with Text.
    let img = store
        .record_clipboard_image_at("alpha", "1920x1080 PNG", "NanoShot", 50)
        .expect("image");
    assert_eq!(img.kind, ClipboardKind::ImageThumb);
    assert_eq!(img.preview, "1920x1080 PNG");
    assert_ne!(
        content_sha256_hex(ClipboardKind::Text, "alpha"),
        content_sha256_hex(ClipboardKind::ImageThumb, "alpha")
    );
    assert_eq!(store.clipboard_items().len(), 4);

    // Disabling clipboard recording ignores both text and image captures.
    store.set_clipboard_enabled(false);
    assert!(store.record_clipboard_text_at("ignored", "App", 60).is_none());
    assert!(
        store
            .record_clipboard_image_at("C:\\shot.png", "800x600 PNG", "NanoShot", 61)
            .is_none()
    );
    assert_eq!(store.clipboard_items().len(), 4);

    // Preview truncation collapses whitespace and preserves UTF-8 boundaries.
    let long_cn = "第一行\n\t第二行   第三行，这是一段用于测试多字节截断的长中文内容";
    let preview = build_text_preview(long_cn, 12);
    assert!(preview.ends_with('…'));
    assert!(preview.chars().count() <= 12);
    assert!(!preview.contains('\n'));
}

#[test]
fn sensitive_clipboard_format_filtering_blocks_password_managers_and_allows_normal_formats() {
    let sensitive_cases = [
        "ExcludeClipboardContentFromMonitorProcessing",
        "excludeclipboardcontentfrommonitorprocessing",
        "CanIncludeInClipboardHistory",
        "Clipboard Viewer Ignore",
        "org.nspasteboard.ConcealedType",
        "org.nspasteboard.TransientType",
        "com.agilebits.onepassword",
        "1Password",
        "KeePassXC-Secret",
        "KeePass",
        "Bitwarden",
    ];
    for fmt in sensitive_cases {
        assert!(
            is_sensitive_format_name(fmt),
            "expected sensitive format `{fmt}` to be blocked"
        );
    }

    assert!(!is_sensitive_format_name("CF_UNICODETEXT"));
    assert!(!is_sensitive_format_name("HTML Format"));
    assert!(!is_sensitive_format_name("PNG"));
    assert!(!is_sensitive_format_name("   "));

    assert!(should_skip_clipboard_formats([
        "HTML Format",
        "ExcludeClipboardContentFromMonitorProcessing",
    ]));
    assert!(!should_skip_clipboard_formats([
        "HTML Format",
        "Rich Text Format",
    ]));

    // `CanIncludeInClipboardHistory` DWORD semantics.
    assert!(!can_include_in_history_allows(None));
    assert!(!can_include_in_history_allows(Some(&[0, 0, 0, 0])));
    assert!(!can_include_in_history_allows(Some(&[1, 0])));
    assert!(can_include_in_history_allows(Some(&[1, 0, 0, 0])));
}

#[test]
fn store_atomic_json_persistence_round_trip_and_missing_file_fallback() {
    let ws = TempWorkspace::new("persist");
    let json_path = ws.root.join("nested").join("island_shelf.json");
    let sample_img = ws.write_file("cover.jpg", &[9u8; 42]);
    let sample_img_str = sample_img.to_string_lossy().into_owned();

    // Missing file yields clean default store.
    let empty = ShelfStore::load_from_file(&json_path).expect("load missing");
    assert!(empty.files().is_empty());
    assert!(empty.clipboard_items().is_empty());
    assert!(empty.clipboard_enabled());

    let mut store = ShelfStore::new();
    store.set_active_tab(ShelfSubTab::Clipboard);
    store.add_files_at([sample_img_str.as_str()], 500);
    let pinned = store
        .record_clipboard_text_at("keep-me", "Browser", 501)
        .expect("text clip");
    assert_eq!(store.toggle_pin_clip(&pinned.id), Some(true));
    let _img_clip = store
        .record_clipboard_image_at(&sample_img_str, "640x480 JPG", "NanoShot", 502)
        .expect("image clip");
    store.set_clipboard_enabled(false);

    store.save_to_file(&json_path).expect("atomic save");
    assert!(json_path.exists());

    // No stray `.tmp` artifacts remain in the target directory.
    let leftovers: Vec<_> = fs::read_dir(json_path.parent().unwrap())
        .expect("read dir")
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "tmp"))
        .collect();
    assert!(leftovers.is_empty());

    let mut reloaded = ShelfStore::load_from_file(&json_path).expect("reload");
    assert_eq!(reloaded.active_tab(), ShelfSubTab::Clipboard);
    assert!(!reloaded.clipboard_enabled());
    assert_eq!(reloaded.files().len(), 1);
    assert_eq!(reloaded.files()[0].path, sample_img_str);
    assert_eq!(reloaded.clipboard_items().len(), 2);
    assert!(reloaded.clipboard_items()[0].pinned);
    assert_eq!(reloaded.clipboard_items()[0].payload, "keep-me");
    assert_eq!(reloaded.clipboard_items()[1].kind, ClipboardKind::ImageThumb);

    // SHA-256 index is restored on load so duplicates still deduplicate instead of doubling.
    reloaded.set_clipboard_enabled(true);
    let deduped = reloaded
        .record_clipboard_text_at("keep-me", "Browser", 600)
        .expect("dedup after reload");
    assert_eq!(deduped.id, pinned.id);
    assert_eq!(reloaded.clipboard_items().len(), 2);
}

#[test]
fn service_handle_action_covers_all_shelf_and_clipboard_branches_and_polling() {
    let ws = TempWorkspace::new("service");
    let store_path = ws.root.join("island_shelf.json");
    let img_path = ws.write_file("shot.png", &[7u8; 32]);
    let doc_path = ws.write_file("report.txt", b"nanodock");
    let img_str = img_path.to_string_lossy().into_owned();
    let doc_str = doc_path.to_string_lossy().into_owned();

    let mock_clip = Arc::new(MockClipboard::new(10));
    let mock_bridge = Arc::new(MockBridge::default());
    let service = ShelfService::with_components(
        Some(store_path.clone()),
        Arc::clone(&mock_clip) as Arc<dyn ClipboardBackend>,
        Arc::clone(&mock_bridge) as Arc<dyn ShelfEcosystemBridge>,
        Duration::from_millis(25),
    );

    assert_eq!(service.module_id(), IslandModuleId::ShelfClip);
    assert!(!service.status().running);
    assert!(service.status().healthy);

    // Non-shelf actions are ignored cleanly.
    assert!(!service.handle_action(&IslandAction::ToggleKeepExpanded));

    // SwitchTab & AddFiles
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::SwitchTab(
        ShelfSubTab::Clipboard
    ))));
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::AddFiles(vec![
        img_str.clone(),
        doc_str.clone(),
    ]))));
    let snap = service.snapshot();
    assert_eq!(snap.active_tab, ShelfSubTab::Clipboard);
    assert_eq!(snap.files.len(), 2);
    let img_file_id = snap
        .files
        .iter()
        .find(|f| f.path == img_str)
        .expect("img entry")
        .id
        .clone();

    // OpenFile, RevealInNanoFiles, CopyFilePath, PackFilesArchive, SyncToNanoFilesShelf
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::OpenFile(
        img_file_id.clone()
    ))));
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::RevealInNanoFiles(
        doc_str.clone()
    ))));
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::CopyFilePath(
        img_file_id.clone()
    ))));
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::PackFilesArchive {
        format: "zip".to_owned(),
    })));
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::SyncToNanoFilesShelf)));

    // Polling: self-written CopyFilePath synced sequence number, so immediate poll is a no-op.
    assert!(!service.poll_clipboard_once());

    // Polling: sensitive clipboard content is skipped without recording.
    mock_clip.push_outcome(ClipboardReadOutcome::SensitiveSkipped);
    assert!(!service.poll_clipboard_once());
    assert!(service.snapshot().clipboard_items.is_empty());

    // Polling: busy clipboard leaves sequence unconsumed so next retry succeeds.
    mock_clip.push_outcome(ClipboardReadOutcome::Busy);
    assert!(!service.poll_clipboard_once());
    {
        let mut st = mock_clip.state.lock().unwrap();
        st.next_outcome = ClipboardReadOutcome::Text {
            text: "copied from editor".to_owned(),
            source_app: "VSCode".to_owned(),
        };
    }
    assert!(service.poll_clipboard_once());
    let text_clip = service.snapshot().clipboard_items[0].clone();
    assert_eq!(text_clip.payload, "copied from editor");
    assert_eq!(text_clip.source_app, "VSCode");

    // Record image clipboard entry + OCR & Pin-on-Top via both file id and clip id.
    let img_clip = service
        .record_clipboard_image(&img_str, "1280x720 PNG", "NanoShot")
        .expect("record image clip");
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::OcrExtractText {
        path_or_clip_id: img_clip.id.clone(),
    })));
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::PinImageToDesktop {
        path_or_clip_id: img_file_id.clone(),
    })));
    // Text clip rejected gracefully for image OCR.
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::OcrExtractText {
        path_or_clip_id: text_clip.id.clone(),
    })));
    assert!(
        service
            .snapshot()
            .last_feedback
            .as_deref()
            .is_some_and(|msg| msg.contains("文本"))
    );

    // CopyClipItem, TogglePinClipItem, DeleteClipItem, ClearUnpinnedClips
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::CopyClipItem(
        text_clip.id.clone()
    ))));
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::TogglePinClipItem(
        text_clip.id.clone()
    ))));
    let _extra = service
        .record_clipboard_text("temporary clip", "Notepad")
        .expect("extra clip");
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::DeleteClipItem(
        img_clip.id.clone()
    ))));
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::ClearUnpinnedClips)));

    let remaining_clips = service.snapshot().clipboard_items;
    assert_eq!(remaining_clips.len(), 1);
    assert_eq!(remaining_clips[0].id, text_clip.id);
    assert!(remaining_clips[0].pinned);

    // RemoveFile & ClearFiles (source files remain untouched on disk).
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::RemoveFile(
        img_file_id
    ))));
    assert_eq!(service.snapshot().files.len(), 1);
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::ClearFiles)));
    assert!(service.snapshot().files.is_empty());
    assert!(img_path.exists());
    assert!(doc_path.exists());

    // Verify bridge invocations and clipboard writes.
    assert_eq!(
        mock_clip.written_texts(),
        vec![img_str.clone(), "copied from editor".to_owned()]
    );
    let calls = mock_bridge.calls();
    assert!(calls.contains(&format!("open:{img_str}")));
    assert!(calls.contains(&format!("reveal:{doc_str}")));
    assert!(calls.contains(&"pack:zip:2".to_owned()));
    assert!(calls.contains(&"sync:2".to_owned()));
    assert!(calls.contains(&format!("ocr:{img_str}")));
    assert!(calls.contains(&format!("pin:{img_str}")));

    // Lifecycle start/stop sanity check (idempotent start + clean thread teardown).
    service.start();
    service.start();
    assert!(service.status().running);
    service.stop();
    assert!(!service.status().running);
    assert!(store_path.exists());
}

#[test]
fn windows11_clipboard_history_item_id_allows_exclude_monitor_format_while_blocking_secrets() {
    // Windows 11 `cbdhsvc` attaches BOTH `ClipboardHistoryItemId` and
    // `ExcludeClipboardContentFromMonitorProcessing` to normal copies (in either order).
    assert!(!should_skip_clipboard_formats([
        "HTML Format",
        "ExcludeClipboardContentFromMonitorProcessing",
        "ClipboardHistoryItemId",
    ]));
    assert!(!should_skip_clipboard_formats([
        "ClipboardHistoryItemId",
        "ExcludeClipboardContentFromMonitorProcessing",
    ]));
    assert!(!should_skip_clipboard_metadata(
        [
            "ExcludeClipboardContentFromMonitorProcessing",
            "ClipboardHistoryItemId",
            "CanIncludeInClipboardHistory",
        ],
        Some(&[1, 0, 0, 0]),
    ));

    // Without `ClipboardHistoryItemId`, `ExcludeClipboardContentFromMonitorProcessing` still skips.
    assert!(should_skip_clipboard_metadata(
        ["ExcludeClipboardContentFromMonitorProcessing"],
        None,
    ));

    // `CanIncludeInClipboardHistory == 0` ALWAYS skips even when `ClipboardHistoryItemId` exists.
    assert!(should_skip_clipboard_metadata(
        ["ClipboardHistoryItemId", "CanIncludeInClipboardHistory"],
        Some(&[0, 0, 0, 0]),
    ));

    // Explicit password managers and concealed/autogenerated formats ALWAYS skip.
    for secret_fmt in [
        "Clipboard Viewer Ignore",
        "org.nspasteboard.ConcealedType",
        "org.nspasteboard.TransientType",
        "org.nspasteboard.AutoGeneratedType",
        "AutoGeneratedType",
        "1Password",
        "com.agilebits.onepassword",
        "KeePass",
        "Bitwarden",
        "Dashlane",
        "LastPass",
        "Enpass",
    ] {
        assert!(
            should_skip_clipboard_metadata(
                [
                    "ClipboardHistoryItemId",
                    "ExcludeClipboardContentFromMonitorProcessing",
                    secret_fmt,
                ],
                Some(&[1, 0, 0, 0]),
            ),
            "secret format `{secret_fmt}` must always be skipped"
        );
    }
}

fn build_test_dib(
    header_size: u32,
    width: i32,
    height: i32,
    bit_count: u16,
    compression: u32,
    extra_bytes: &[u8],
    pixel_bytes: &[u8],
) -> Vec<u8> {
    let mut dib = vec![0u8; header_size as usize];
    dib[0..4].copy_from_slice(&header_size.to_le_bytes());
    dib[4..8].copy_from_slice(&width.to_le_bytes());
    dib[8..12].copy_from_slice(&height.to_le_bytes());
    dib[12..14].copy_from_slice(&1u16.to_le_bytes());
    dib[14..16].copy_from_slice(&bit_count.to_le_bytes());
    dib[16..20].copy_from_slice(&compression.to_le_bytes());
    dib[20..24].copy_from_slice(&(pixel_bytes.len() as u32).to_le_bytes());
    dib.extend_from_slice(extra_bytes);
    dib.extend_from_slice(pixel_bytes);
    dib
}

#[test]
fn dib_to_bmp_bytes_handles_rgb_bitfields_top_down_v5_and_rejects_malformed() {
    // 1. 2x2 32-bit BI_RGB bottom-up DIB -> bfOffBits = 14 + 40 = 54.
    let dib_rgb32 = build_test_dib(40, 2, 2, 32, 0, &[], &[0xAAu8; 16]);
    let (bmp, w, h) = dib_to_bmp_bytes(&dib_rgb32).expect("valid 32bpp BI_RGB");
    assert_eq!((w, h), (2, 2));
    assert_eq!(&bmp[0..2], b"BM");
    assert_eq!(u32::from_le_bytes(bmp[2..6].try_into().unwrap()) as usize, bmp.len());
    assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 54);
    assert_eq!(&bmp[14..], dib_rgb32.as_slice());

    // 2. 3x2 24-bit top-down (negative height) -> stride = ((3*24 + 31)/32)*4 = 12 bytes/row.
    let dib_rgb24 = build_test_dib(40, 3, -2, 24, 0, &[], &[0x11u8; 24]);
    let (bmp24, w24, h24) = dib_to_bmp_bytes(&dib_rgb24).expect("valid 24bpp top-down");
    assert_eq!((w24, h24), (3, 2));
    assert_eq!(u32::from_le_bytes(bmp24[10..14].try_into().unwrap()), 54);

    // 3. 2x2 32-bit BI_BITFIELDS (40-byte header + 12-byte masks) -> bfOffBits = 66.
    let masks = [0u8; 12];
    let dib_bf = build_test_dib(40, 2, 2, 32, 3, &masks, &[0x55u8; 16]);
    let (bmp_bf, _, _) = dib_to_bmp_bytes(&dib_bf).expect("valid 32bpp BI_BITFIELDS");
    assert_eq!(u32::from_le_bytes(bmp_bf[10..14].try_into().unwrap()), 66);

    // 4. BITMAPV5HEADER (124 bytes) with BI_BITFIELDS -> masks live inside header, bfOffBits = 138.
    let dib_v5 = build_test_dib(124, 2, 2, 32, 3, &[], &[0x77u8; 16]);
    let (bmp_v5, _, _) = dib_to_bmp_bytes(&dib_v5).expect("valid BITMAPV5HEADER");
    assert_eq!(u32::from_le_bytes(bmp_v5[10..14].try_into().unwrap()), 138);

    // 5. Rejects malformed/truncated/invalid headers.
    assert!(dib_to_bmp_bytes(&[]).is_none());
    assert!(dib_to_bmp_bytes(&dib_rgb32[..20]).is_none());
    assert!(dib_to_bmp_bytes(&build_test_dib(40, 0, 2, 32, 0, &[], &[0u8; 16])).is_none());
    assert!(dib_to_bmp_bytes(&build_test_dib(40, 2, 2, 32, 0, &[], &[0u8; 4])).is_none());
}

#[test]
fn startup_capture_on_change_notification_image_capture_and_manual_refresh() {
    let ws = TempWorkspace::new("startup-image");
    let store_path = ws.root.join("island_shelf.json");
    let mock_clip = Arc::new(MockClipboard::new(100));
    {
        // Pre-populate clipboard BEFORE service construction & start().
        let mut st = mock_clip.state.lock().unwrap();
        st.next_outcome = ClipboardReadOutcome::Text {
            text: "pre-existing clipboard text".to_owned(),
            source_app: "Notepad".to_owned(),
        };
    }

    let service = Arc::new(ShelfService::with_components(
        Some(store_path.clone()),
        Arc::clone(&mock_clip) as Arc<dyn ClipboardBackend>,
        Arc::new(MockBridge::default()),
        Duration::from_millis(20),
    ));

    // Verify `on_change` fires without deadlocking when callback calls `service.snapshot()`.
    let change_count = Arc::new(AtomicUsize::new(0));
    let cb_count = Arc::clone(&change_count);
    let cb_service = Arc::clone(&service);
    service.set_on_change(move || {
        let _snap = cb_service.snapshot();
        cb_count.fetch_add(1, Ordering::AcqRel);
    });

    // `start()` immediately captures the pre-existing clipboard item.
    service.start();
    let deadline = Instant::now() + Duration::from_secs(2);
    while change_count.load(Ordering::Acquire) == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    service.stop();

    assert_eq!(change_count.load(Ordering::Acquire), 1);
    let snap = service.snapshot();
    assert_eq!(snap.clipboard_items.len(), 1);
    assert_eq!(snap.clipboard_items[0].payload, "pre-existing clipboard text");

    // Restarting with the exact same clipboard deduplicates cleanly (still 1 item).
    service.start();
    let deadline2 = Instant::now() + Duration::from_secs(2);
    while change_count.load(Ordering::Acquire) < 2 && Instant::now() < deadline2 {
        std::thread::sleep(Duration::from_millis(10));
    }
    service.stop();
    assert_eq!(service.snapshot().clipboard_items.len(), 1);

    // Image capture via `ClipboardReadOutcome::Image` writes deterministic `.bmp` under workspace.
    let dib = build_test_dib(40, 2, 2, 32, 0, &[], &[0xCCu8; 16]);
    let (bmp_bytes, width, height) = dib_to_bmp_bytes(&dib).expect("bmp");
    mock_clip.push_outcome(ClipboardReadOutcome::Image {
        bmp_bytes: bmp_bytes.clone(),
        width,
        height,
        source_app: "Snipping Tool".to_owned(),
    });
    let before_img = change_count.load(Ordering::Acquire);
    assert!(service.poll_clipboard_once());
    assert_eq!(change_count.load(Ordering::Acquire), before_img + 1);

    let snap_after_img = service.snapshot();
    assert_eq!(snap_after_img.clipboard_items.len(), 2);
    let img_item = &snap_after_img.clipboard_items[0];
    assert_eq!(img_item.kind, ClipboardKind::ImageThumb);
    assert_eq!(img_item.preview, "2×2 BMP");
    assert_eq!(img_item.source_app, "Snipping Tool");
    let thumb_path = PathBuf::from(&img_item.payload);
    assert!(thumb_path.exists());
    assert!(thumb_path.starts_with(ws.root.join("clipboard_thumbs")));
    assert_eq!(fs::read(&thumb_path).expect("read bmp"), bmp_bytes);

    // `capture_clipboard_now()` forces a read even without a sequence number change,
    // and deduplicates the identical BMP path cleanly.
    assert!(!service.poll_clipboard_once());
    let before_force = change_count.load(Ordering::Acquire);
    assert!(service.capture_clipboard_now());
    assert_eq!(change_count.load(Ordering::Acquire), before_force + 1);
    assert_eq!(service.snapshot().clipboard_items.len(), 2);

    // When clipboard recording is disabled, `capture_clipboard_now()` and `start()` do not capture.
    service.set_clipboard_enabled(false);
    mock_clip.push_outcome(ClipboardReadOutcome::Text {
        text: "disabled text".to_owned(),
        source_app: "Edge".to_owned(),
    });
    assert!(!service.capture_clipboard_now());
    service.start();
    std::thread::sleep(Duration::from_millis(50));
    service.stop();
    assert_eq!(service.snapshot().clipboard_items.len(), 2);
}

#[test]
fn copy_image_clip_item_writes_cf_dib_for_bmp_and_png_without_writing_path_text() {
    let ws = TempWorkspace::new("copy-image-dib");
    let mock_clip = Arc::new(MockClipboard::new(50));
    let service = ShelfService::with_components(
        Some(ws.root.join("island_shelf.json")),
        Arc::clone(&mock_clip) as Arc<dyn ClipboardBackend>,
        Arc::new(MockBridge::default()),
        Duration::from_millis(25),
    );

    // 1. Capture a BMP via clipboard polling, then copy it back via `ShelfAction::CopyClipItem`.
    let dib = build_test_dib(40, 2, 2, 32, 0, &[], &[0xABu8; 16]);
    let (bmp_bytes, w, h) = dib_to_bmp_bytes(&dib).expect("valid bmp");
    assert_eq!(bmp_bytes_to_dib(&bmp_bytes).expect("bmp->dib"), dib);

    mock_clip.push_outcome(ClipboardReadOutcome::Image {
        bmp_bytes,
        width: w,
        height: h,
        source_app: "Snipping Tool".to_owned(),
    });
    assert!(service.poll_clipboard_once());
    let bmp_clip_id = service.snapshot().clipboard_items[0].id.clone();

    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::CopyClipItem(
        bmp_clip_id
    ))));
    assert!(
        mock_clip.written_texts().is_empty(),
        "copying an ImageThumb must NEVER write the local path as plain text"
    );
    assert_eq!(mock_clip.written_dibs().len(), 1);
    assert_eq!(mock_clip.written_dibs()[0], dib);
    assert_eq!(
        service.snapshot().last_feedback.as_deref(),
        Some("已复制图片到剪贴板")
    );

    // 2. Also convert a `.png` file into valid `CF_DIB` and write via `write_dib`.
    let mut png_bytes = Vec::new();
    let img = image::RgbaImage::from_pixel(3, 2, image::Rgba([0x10, 0x20, 0x30, 0xFF]));
    img.write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
        .expect("encode png");
    let converted_dib = image_bytes_to_dib(&png_bytes).expect("png->dib");
    let (_, cw, ch) = dib_to_bmp_bytes(&converted_dib).expect("valid converted dib");
    assert_eq!((cw, ch), (3, 2));

    let png_path = ws.write_file("clip.png", &png_bytes);
    let png_clip = service
        .record_clipboard_image(&png_path.to_string_lossy(), "3×2 PNG", "NanoShot")
        .expect("record png clip");
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::CopyClipItem(
        png_clip.id
    ))));
    assert!(mock_clip.written_texts().is_empty());
    assert_eq!(mock_clip.written_dibs().len(), 2);
    assert_eq!(mock_clip.written_dibs()[1], converted_dib);

    // 3. Missing cached image reports an error without falling back to writing path text.
    let missing_clip = service
        .record_clipboard_image("C:\\nonexistent\\missing_clip.bmp", "Missing", "Test")
        .expect("record missing clip");
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::CopyClipItem(
        missing_clip.id
    ))));
    assert!(mock_clip.written_texts().is_empty());
    assert!(
        service
            .snapshot()
            .last_feedback
            .as_deref()
            .is_some_and(|m| m.contains("复制图片失败"))
    );
}

#[test]
fn hdrop_codec_and_clipboard_file_list_capture_and_restore() {
    // 1. Unicode DROPFILES round-trip
    let sample_paths = vec![
        "C:\\Users\\Alice\\Documents\\报告.pdf".to_owned(),
        "D:\\Work\\NanoDock".to_owned(),
    ];
    let encoded = build_hdrop_bytes(&sample_paths).expect("encode hdrop");
    assert_eq!(parse_hdrop_bytes(&encoded), Some(sample_paths.clone()));

    // 2. ANSI DROPFILES (`fWide = 0`) parsing
    let mut ansi = vec![0u8; 20];
    ansi[0..4].copy_from_slice(&20u32.to_le_bytes());
    ansi.extend_from_slice(b"C:\\temp\\a.txt\0C:\\temp\\b.txt\0\0");
    assert_eq!(
        parse_hdrop_bytes(&ansi),
        Some(vec![
            "C:\\temp\\a.txt".to_owned(),
            "C:\\temp\\b.txt".to_owned()
        ])
    );
    assert!(parse_hdrop_bytes(&[0u8; 10]).is_none());
    assert!(build_hdrop_bytes(&[]).is_err());

    // 3. Preview helper formatting
    assert_eq!(
        build_files_preview(&["C:\\a\\photo.png".to_owned()]),
        "[文件] photo.png"
    );
    assert_eq!(
        build_files_preview(&[
            "C:\\a\\one.txt".to_owned(),
            "C:\\a\\two.txt".to_owned(),
            "C:\\a\\three.txt".to_owned(),
        ]),
        "[3 个文件] one.txt, two.txt 等"
    );

    // 4. End-to-end capture from `ClipboardReadOutcome::Files` and restore via `CopyClipItem`
    let ws = TempWorkspace::new("hdrop-service");
    let f1 = ws.write_file("alpha.txt", b"a");
    let f2 = ws.create_dir("beta_dir");
    let paths = vec![
        f1.to_string_lossy().into_owned(),
        f2.to_string_lossy().into_owned(),
    ];

    let mock_clip = Arc::new(MockClipboard::new(1));
    let service = ShelfService::with_components(
        Some(ws.root.join("island_shelf.json")),
        Arc::clone(&mock_clip) as Arc<dyn ClipboardBackend>,
        Arc::new(MockBridge::default()),
        Duration::from_millis(25),
    );

    mock_clip.push_outcome(ClipboardReadOutcome::Files {
        paths: paths.clone(),
        source_app: "文件资源管理器".to_owned(),
    });
    assert!(service.poll_clipboard_once());
    let clip = service.snapshot().clipboard_items[0].clone();
    assert_eq!(clip.kind, ClipboardKind::Text);
    assert_eq!(clip.preview, "[2 个文件] alpha.txt, beta_dir");
    assert_eq!(clip.payload, paths.join("\n"));

    // While files exist on disk, `CopyClipItem` restores `CF_HDROP` via `write_files`.
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::CopyClipItem(
        clip.id.clone()
    ))));
    assert_eq!(mock_clip.written_files(), vec![paths.clone()]);
    assert!(mock_clip.written_texts().is_empty());

    // After a file is deleted from disk, `CopyClipItem` gracefully falls back to copying path text.
    fs::remove_file(&f1).unwrap();
    assert!(service.handle_action(&IslandAction::Shelf(ShelfAction::CopyClipItem(
        clip.id
    ))));
    assert_eq!(mock_clip.written_texts(), vec![paths.join("\n")]);
}
