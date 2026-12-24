//! Unit and integration tests for NanoArchive CLI flags, 120ms IPC batch coalescing,
//! zero-GPU headless `--archive-cli` end-to-end execution, and `--snap` scene presets.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use shell_ui::archive::{ArchiveDialogState, ArchiveWindowMode, ProgressHudStatus};

use crate::cli::{ArchiveCliAction, ShellCliArgs, should_attach_parent_console};

use super::headless_cli::run_headless_archive_cli;
use super::ipc::{ArchiveIpcCommand, BATCH_DEBOUNCE_MS, BatchCoalescer};
use super::scenes::{ARCHIVE_SCENES, HUD_SCENES, apply_initial_archive_scene, apply_initial_hud_scene};

#[test]
fn cli_parses_all_standardized_archive_flags_and_console_attach() {
    let open = ShellCliArgs::parse(["--archive-open", r"C:\Work\demo.zip"]);
    assert_eq!(open.archive_action, Some(ArchiveCliAction::Open(PathBuf::from(r"C:\Work\demo.zip"))));
    assert!(open.has_archive_gui_command());
    assert!(!open.is_headless());
    assert!(open.rune_args.is_empty());

    let hub = ShellCliArgs::parse(["--archive-hub"]);
    assert_eq!(hub.archive_action, Some(ArchiveCliAction::Hub));
    assert!(hub.has_archive_gui_command());

    let smart = ShellCliArgs::parse(["--archive-extract-smart", r"C:\a.7z", "--to", r"D:\out"]);
    assert_eq!(
        smart.archive_action,
        Some(ArchiveCliAction::ExtractSmart {
            archive: PathBuf::from(r"C:\a.7z"),
            to: Some(PathBuf::from(r"D:\out")),
        })
    );

    let here = ShellCliArgs::parse(["--archive-extract-here=C:\\b.zip"]);
    assert_eq!(here.archive_action, Some(ArchiveCliAction::ExtractHere(PathBuf::from(r"C:\b.zip"))));

    let folder = ShellCliArgs::parse(["--archive-extract-folder", r"C:\c.tar.gz"]);
    assert_eq!(folder.archive_action, Some(ArchiveCliAction::ExtractFolder(PathBuf::from(r"C:\c.tar.gz"))));

    let qzip = ShellCliArgs::parse(["--archive-quick-zip", r"C:\f1.txt", r"C:\f2.txt"]);
    assert_eq!(
        qzip.archive_action,
        Some(ArchiveCliAction::QuickZip(vec![PathBuf::from(r"C:\f1.txt"), PathBuf::from(r"C:\f2.txt")]))
    );

    let q7z = ShellCliArgs::parse(["--archive-quick-7z", r"C:\dir"]);
    assert_eq!(q7z.archive_action, Some(ArchiveCliAction::Quick7z(vec![PathBuf::from(r"C:\dir")])));

    let wizard = ShellCliArgs::parse(["--archive-compress-ui", r"C:\a.md", r"C:\b.md"]);
    assert_eq!(
        wizard.archive_action,
        Some(ArchiveCliAction::CompressUi(vec![PathBuf::from(r"C:\a.md"), PathBuf::from(r"C:\b.md")]))
    );

    let test = ShellCliArgs::parse(["--archive-test", r"C:\release.7z"]);
    assert_eq!(test.archive_action, Some(ArchiveCliAction::Test(PathBuf::from(r"C:\release.7z"))));

    let hcli = ShellCliArgs::parse(["--archive-cli", "list", r"C:\a.zip", "--json"]);
    assert_eq!(hcli.archive_cli_args, Some(vec!["list".into(), r"C:\a.zip".into(), "--json".into()]));
    assert!(hcli.is_headless());
    assert!(!hcli.should_engage_explorer_guard());
    assert!(should_attach_parent_console(["--archive-cli", "list"]));

    let reg = ShellCliArgs::parse(["--archive-register-assoc"]);
    assert!(reg.archive_register_assoc && reg.is_headless());
    assert!(should_attach_parent_console(["--archive-register-assoc"]));

    let restore = ShellCliArgs::parse(["--restore-archive-assoc"]);
    assert!(restore.restore_archive_assoc && restore.is_headless());
    assert!(should_attach_parent_console(["--restore-archive-assoc"]));
}

#[test]
fn batch_coalescer_merges_rapid_multi_select_within_120ms_and_flushes_on_deadline() {
    let mut coalescer = BatchCoalescer::new(Duration::from_millis(BATCH_DEBOUNCE_MS));
    let t0 = Instant::now();

    assert!(coalescer
        .push(ArchiveIpcCommand::CompressUi { paths: vec![PathBuf::from(r"C:\a.txt")] }, t0)
        .is_empty());
    assert!(coalescer
        .push(
            ArchiveIpcCommand::CompressUi {
                paths: vec![PathBuf::from(r"C:\b.txt"), PathBuf::from(r"c:\A.TXT")],
            },
            t0 + Duration::from_millis(40),
        )
        .is_empty());
    assert!(coalescer
        .push(
            ArchiveIpcCommand::CompressUi { paths: vec![PathBuf::from(r"C:\c.txt")] },
            t0 + Duration::from_millis(90),
        )
        .is_empty());

    // Not yet due at 150ms (sliding deadline is 90 + 120 = 210ms).
    assert!(coalescer.flush_due(t0 + Duration::from_millis(150)).is_none());

    let flushed = coalescer
        .flush_due(t0 + Duration::from_millis(215))
        .expect("coalesced batch must flush once deadline passes");
    assert_eq!(
        flushed,
        ArchiveIpcCommand::CompressUi {
            paths: vec![
                PathBuf::from(r"C:\a.txt"),
                PathBuf::from(r"C:\b.txt"),
                PathBuf::from(r"C:\c.txt"),
            ],
        }
    );

    // Non-batch command flushes an in-flight batch first, then emits itself immediately.
    assert!(coalescer
        .push(ArchiveIpcCommand::QuickZip { paths: vec![PathBuf::from(r"C:\x.txt")] }, t0)
        .is_empty());
    let immediate = coalescer.push(
        ArchiveIpcCommand::Open { path: PathBuf::from(r"C:\pkg.zip") },
        t0 + Duration::from_millis(20),
    );
    assert_eq!(
        immediate,
        vec![
            ArchiveIpcCommand::QuickZip { paths: vec![PathBuf::from(r"C:\x.txt")] },
            ArchiveIpcCommand::Open { path: PathBuf::from(r"C:\pkg.zip") },
        ]
    );
    assert!(coalescer.next_deadline().is_none());
}

#[test]
fn headless_archive_cli_compress_list_test_extract_end_to_end() {
    let dir = std::env::temp_dir().join(format!(
        "nanoarchive_cli_e2e_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let src_dir = dir.join("src");
    let out_dir = dir.join("extracted");
    fs::create_dir_all(&src_dir).expect("create src dir");
    fs::write(src_dir.join("hello.txt"), b"NanoArchive CLI roundtrip test").expect("write a");
    fs::write(src_dir.join("notes.md"), b"# Title\nContent").expect("write b");

    let zip_path = dir.join("bundle.zip");

    let compress_args: Vec<String> = vec![
        "compress".into(),
        zip_path.to_string_lossy().into_owned(),
        src_dir.join("hello.txt").to_string_lossy().into_owned(),
        src_dir.join("notes.md").to_string_lossy().into_owned(),
        "--format".into(),
        "zip".into(),
        "--level".into(),
        "2".into(),
        "--json".into(),
    ];
    assert_eq!(run_headless_archive_cli(&compress_args), 0);
    assert!(zip_path.is_file());

    let list_args: Vec<String> = vec![
        "list".into(),
        zip_path.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    assert_eq!(run_headless_archive_cli(&list_args), 0);

    let test_args: Vec<String> = vec![
        "test".into(),
        zip_path.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    assert_eq!(run_headless_archive_cli(&test_args), 0);

    let extract_args: Vec<String> = vec![
        "extract".into(),
        zip_path.to_string_lossy().into_owned(),
        "--smart".into(),
        "--to".into(),
        out_dir.to_string_lossy().into_owned(),
        "--json".into(),
    ];
    assert_eq!(run_headless_archive_cli(&extract_args), 0);
    assert_eq!(
        fs::read_to_string(out_dir.join("bundle").join("hello.txt")).expect("read extracted"),
        "NanoArchive CLI roundtrip test"
    );

    // Invalid subcommand returns exit code 1 cleanly.
    assert_eq!(run_headless_archive_cli(&["bogus".into(), "--json".into()]), 1);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn snap_scene_presets_cover_all_archive_and_hud_states_cleanly() {
    assert_eq!(ARCHIVE_SCENES.len(), 13);
    assert_eq!(HUD_SCENES.len(), 6);

    let mut st = shell_ui::archive::NanoArchiveState::default();
    apply_initial_archive_scene(&mut st, "archive-explorer-light");
    assert_eq!(st.mode, ArchiveWindowMode::Explorer);
    assert!(!st.dark && !st.reduce_transparency);

    apply_initial_archive_scene(&mut st, "archive-smart-extract-light");
    assert_eq!(st.mode, ArchiveWindowMode::Explorer);
    assert!(st.extract_panel.open && !st.extract_panel.dest_dir.is_empty());

    apply_initial_archive_scene(&mut st, "archive-hub-dark");
    assert_eq!(st.mode, ArchiveWindowMode::Hub);
    assert!(st.dark && !st.reduce_transparency);

    apply_initial_archive_scene(&mut st, "archive-wizard-rt");
    assert_eq!(st.mode, ArchiveWindowMode::CompressWizard);
    assert!(st.dark && st.reduce_transparency);

    apply_initial_archive_scene(&mut st, "archive-bomb-dark");
    assert!(matches!(st.dialog, ArchiveDialogState::ZipBombAlert { .. }));

    let mut hud = shell_ui::archive::ProgressHudState::default();
    apply_initial_hud_scene(&mut hud, "archive-hud-rt");
    assert!(hud.dark && hud.reduce_transparency);
    assert_eq!(hud.status, ProgressHudStatus::Running);

    apply_initial_hud_scene(&mut hud, "archive-hud-completed-light");
    assert!(!hud.dark && !hud.reduce_transparency);
    assert_eq!(hud.status, ProgressHudStatus::Completed);

    // Top-right HUD placement aligns with the system notification lane rather than bottom-right.
    let opts = super::host::hud_window_options((0, 0), (1920, 1080), 1.0, false, false);
    let (win_x, win_y) = opts.position.expect("hud window position");
    assert!(win_x > 1200, "HUD must sit on the right side (x={win_x})");
    assert!(win_y < 100, "HUD must sit in the top-right notification lane (y={win_y})");
}

#[test]
fn archive_controller_compress_extract_and_queue_controls_never_deadlock() {
    use std::sync::{Arc, Mutex};

    use rune::{App, AppSpec};
    use shell_archive::{Codepage, ExtractMode, TaskState};
    use shell_ui::UiLocale;
    use shell_ui::archive::{
        CompressWizardWindowState, ExtractModeOption, ExtractPanelState, NANOARCHIVE_DEFAULT_SIZE,
        NANOARCHIVE_HUD_SIZE, NANOARCHIVE_WIZARD_SIZE, NanoArchiveState, ProgressHudState,
        archive_view, compress_wizard_window_view, progress_hud_view,
    };
    use shell_win32::NanoArchivePreferences;

    use super::controller::ArchiveWindowController;

    let archive_app = App::new(AppSpec::new(
        "NanoArchive Test",
        NANOARCHIVE_DEFAULT_SIZE,
        NanoArchiveState::default,
        archive_view,
    ));
    let wizard_app = App::new(AppSpec::new(
        "NanoArchive Wizard Test",
        NANOARCHIVE_WIZARD_SIZE,
        CompressWizardWindowState::default,
        compress_wizard_window_view,
    ));
    let hud_app = App::new(AppSpec::new(
        "NanoArchive HUD Test",
        NANOARCHIVE_HUD_SIZE,
        ProgressHudState::default,
        progress_hud_view,
    ));

    let prefs = NanoArchivePreferences {
        open_dest_after_extract: false,
        ..Default::default()
    };

    let controller = Arc::new(Mutex::new(ArchiveWindowController::new(
        archive_app.handle(),
        wizard_app.handle(),
        hud_app.handle(),
        None,
        prefs,
        UiLocale::ZhCn,
        false,
        false,
        false,
        true,
        false,
    )));
    ArchiveWindowController::bind_queue_observer(&controller);
    assert!(std::sync::OnceLock::get(&controller.lock().unwrap().queue).is_none());

    let dir = std::env::temp_dir().join(format!(
        "nanoarchive_deadlock_reg_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let src_file = dir.join("payload.txt");
    let quick_out = dir.join("quick_out");
    let panel_out = dir.join("panel_out");
    fs::create_dir_all(&dir).expect("create temp test dir");
    fs::write(&src_file, b"NanoArchive no-deadlock end-to-end payload").expect("write source");

    // 1. Quick compress while holding the controller mutex (exact UI callback condition).
    let (compress_id, queue) = {
        let mut ctrl = controller.lock().expect("lock controller for quick compress");
        ctrl.start_quick_compress(vec![src_file.clone()], false);
        let id = ctrl.active_hud_task_id.expect("quick compress sets active_hud_task_id");
        (id, Arc::clone(ctrl.queue()))
    };
    let snap = queue.wait_task(compress_id).expect("quick compress task snapshot");
    assert_eq!(snap.state, TaskState::Completed, "quick compress error: {:?}", snap.error_message);
    let zip_path = snap.output_path.expect("quick compress produces zip path");
    assert!(zip_path.is_file());

    // 2. Quick extract (Subfolder + HUD) while holding the controller mutex.
    let extract_id = {
        let mut ctrl = controller.lock().expect("lock controller for quick extract");
        ctrl.start_extract(zip_path.clone(), ExtractMode::Subfolder, Some(quick_out.clone()), None, true);
        ctrl.active_hud_task_id.expect("quick extract sets active_hud_task_id")
    };
    let snap = queue.wait_task(extract_id).expect("quick extract task snapshot");
    assert_eq!(snap.state, TaskState::Completed, "quick extract error: {:?}", snap.error_message);
    assert_eq!(
        fs::read_to_string(quick_out.join("payload").join("payload.txt")).expect("read quick extracted"),
        "NanoArchive no-deadlock end-to-end payload"
    );

    // 3. Smart extract from panel while holding the controller mutex.
    let panel_id = {
        let mut ctrl = controller.lock().expect("lock controller for panel extract");
        let panel = ExtractPanelState {
            open: true,
            dest_dir: panel_out.to_string_lossy().into_owned(),
            mode: ExtractModeOption::Smart,
            open_after: false,
            ..Default::default()
        };
        ctrl.start_extract_from_panel(zip_path.clone(), &panel, Codepage::Auto, None);
        ctrl.active_panel_task_id.expect("panel extract sets active_panel_task_id")
    };
    let snap = queue.wait_task(panel_id).expect("panel extract task snapshot");
    assert_eq!(snap.state, TaskState::Completed, "panel extract error: {:?}", snap.error_message);
    assert_eq!(
        fs::read_to_string(panel_out.join("payload.txt")).expect("read panel extracted"),
        "NanoArchive no-deadlock end-to-end payload"
    );

    // 4. Pause / resume / cancel queue state mutations while holding the controller mutex.
    {
        let ctrl = controller.lock().expect("lock controller for queue mutations");
        let _ = ctrl.queue().pause_task(panel_id);
        let _ = ctrl.queue().resume_task(panel_id);
        let _ = ctrl.queue().cancel_task(panel_id);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn p0_03_temp_edit_writeback_binds_original_archive_and_guards_tab_switch_close_and_replace() {
    use std::sync::{Arc, Mutex};

    use rune::{App, AppSpec};
    use shell_archive::codecs::read_entry_bytes;
    use shell_archive::ops::enqueue_compress;
    use shell_archive::{Codepage, CompressFormat, CompressLevel, CompressSpec, SplitPreset, TaskState};
    use shell_ui::UiLocale;
    use shell_ui::archive::{
        ArchiveTabState, ArchiveWindowMode, CompressWizardWindowState, NANOARCHIVE_DEFAULT_SIZE,
        NANOARCHIVE_HUD_SIZE, NANOARCHIVE_WIZARD_SIZE, NanoArchiveState, ProgressHudState,
        archive_view, compress_wizard_window_view, progress_hud_view,
    };
    use shell_win32::NanoArchivePreferences;

    use super::actions::handle_temp_edit_update;
    use super::controller::ArchiveWindowController;

    let dir = std::env::temp_dir().join(format!(
        "nanoarchive_p0_03_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let src_a = dir.join("src_a");
    let src_b = dir.join("src_b");
    fs::create_dir_all(&src_a).unwrap();
    fs::create_dir_all(&src_b).unwrap();
    fs::write(src_a.join("notes.txt"), b"from-A-original").unwrap();
    fs::write(src_b.join("notes.txt"), b"from-B-original").unwrap();

    let zip_a = dir.join("A.zip");
    let zip_b = dir.join("B.zip");

    let archive_app = App::new(AppSpec::new(
        "NanoArchive P0-03",
        NANOARCHIVE_DEFAULT_SIZE,
        NanoArchiveState::default,
        archive_view,
    ));
    let wizard_app = App::new(AppSpec::new(
        "NanoArchive Wizard P0-03",
        NANOARCHIVE_WIZARD_SIZE,
        CompressWizardWindowState::default,
        compress_wizard_window_view,
    ));
    let hud_app = App::new(AppSpec::new(
        "NanoArchive HUD P0-03",
        NANOARCHIVE_HUD_SIZE,
        ProgressHudState::default,
        progress_hud_view,
    ));
    let controller = Arc::new(Mutex::new(ArchiveWindowController::new(
        archive_app.handle(),
        wizard_app.handle(),
        hud_app.handle(),
        None,
        NanoArchivePreferences::default(),
        UiLocale::ZhCn,
        false,
        false,
        false,
        true,
        false,
    )));
    let weak = Arc::downgrade(&controller);

    let make_zip = |src_file: PathBuf, out_zip: PathBuf| {
        let queue = Arc::clone(controller.lock().unwrap().queue());
        let id = enqueue_compress(
            &queue,
            CompressSpec {
                sources: vec![src_file],
                output_path: out_zip,
                format: CompressFormat::Zip,
                level: CompressLevel::Fast,
                encryption: None,
                split: SplitPreset::None,
                exclude_os_junk: false,
                exclude_dev_build_dirs: false,
                comment: None,
                flatten_roots: false,
            },
        );
        let snap = queue.wait_task(id).unwrap();
        assert_eq!(snap.state, TaskState::Completed);
    };
    make_zip(src_a.join("notes.txt"), zip_a.clone());
    make_zip(src_b.join("notes.txt"), zip_b.clone());

    let make_tab = |id: u64, title: &str, path: &PathBuf| ArchiveTabState {
        id,
        title: title.into(),
        archive_path: path.to_string_lossy().into_owned(),
        format_badge: "ZIP".into(),
        is_readonly: false,
        ..Default::default()
    };

    // Case 1: Open `notes.txt` from A.zip, switch active tab to B.zip, then confirm update.
    // Write-back MUST update A.zip only and MUST NOT touch B.zip.
    let temp_a = controller
        .lock()
        .unwrap()
        .temp_edit
        .open_entry_for_edit(&zip_a, "notes.txt", Codepage::Auto, None, true, Arc::new(|_| {}))
        .expect("open A notes.txt");
    fs::write(&temp_a, b"from-A-updated").unwrap();

    let mut ui_state = NanoArchiveState {
        mode: ArchiveWindowMode::Explorer,
        tabs: vec![make_tab(1, "A.zip", &zip_a), make_tab(2, "B.zip", &zip_b)],
        active_tab: 1, // B.zip is active!
        ..Default::default()
    };
    let (task_id, queue) = {
        let mut ctrl = controller.lock().unwrap();
        let tid = handle_temp_edit_update(
            &mut ctrl,
            Some(&mut ui_state),
            zip_a.to_string_lossy().into_owned(),
            "notes.txt".into(),
            temp_a.to_string_lossy().into_owned(),
            &weak,
        )
        .expect("writeback bound to original open tab A.zip must enqueue");
        (tid, Arc::clone(ctrl.queue()))
    };
    assert_eq!(queue.wait_task(task_id).unwrap().state, TaskState::Completed);
    assert_eq!(
        read_entry_bytes(&zip_a, "notes.txt", Codepage::Auto, None, 1024).unwrap(),
        b"from-A-updated"
    );
    assert_eq!(
        read_entry_bytes(&zip_b, "notes.txt", Codepage::Auto, None, 1024).unwrap(),
        b"from-B-original",
        "B.zip must NEVER be overwritten by A.zip temp-edit write-back"
    );

    // Case 2: Original tab A.zip is closed -> write-back must be rejected and B.zip untouched.
    let temp_a2 = controller
        .lock()
        .unwrap()
        .temp_edit
        .open_entry_for_edit(&zip_a, "notes.txt", Codepage::Auto, None, true, Arc::new(|_| {}))
        .expect("open A notes.txt #2");
    fs::write(&temp_a2, b"should-not-write-closed").unwrap();
    ui_state.tabs.retain(|t| t.id != 1);
    ui_state.active_tab = 0;
    {
        let mut ctrl = controller.lock().unwrap();
        let tid = handle_temp_edit_update(
            &mut ctrl,
            Some(&mut ui_state),
            zip_a.to_string_lossy().into_owned(),
            "notes.txt".into(),
            temp_a2.to_string_lossy().into_owned(),
            &weak,
        );
        assert!(tid.is_none(), "closed original tab must block write-back");
        assert!(!ctrl.temp_edit.has_session(&temp_a2));
    }
    assert_eq!(
        read_entry_bytes(&zip_a, "notes.txt", Codepage::Auto, None, 1024).unwrap(),
        b"from-A-updated"
    );
    assert_eq!(
        read_entry_bytes(&zip_b, "notes.txt", Codepage::Auto, None, 1024).unwrap(),
        b"from-B-original"
    );

    // Case 3: Original archive A.zip is externally replaced on disk -> identity mismatch blocks write-back.
    ui_state.tabs.insert(0, make_tab(1, "A.zip", &zip_a));
    let temp_a3 = controller
        .lock()
        .unwrap()
        .temp_edit
        .open_entry_for_edit(&zip_a, "notes.txt", Codepage::Auto, None, true, Arc::new(|_| {}))
        .expect("open A notes.txt #3");
    fs::write(&temp_a3, b"should-not-write-replaced").unwrap();
    // Replace A.zip on disk with a differently sized zip so identity changes.
    fs::write(src_a.join("notes.txt"), b"externally-replaced-archive-payload-longer").unwrap();
    make_zip(src_a.join("notes.txt"), zip_a.clone());
    {
        let mut ctrl = controller.lock().unwrap();
        let tid = handle_temp_edit_update(
            &mut ctrl,
            Some(&mut ui_state),
            zip_a.to_string_lossy().into_owned(),
            "notes.txt".into(),
            temp_a3.to_string_lossy().into_owned(),
            &weak,
        );
        assert!(tid.is_none(), "replaced archive must fail identity check");
    }
    assert_eq!(
        read_entry_bytes(&zip_a, "notes.txt", Codepage::Auto, None, 1024).unwrap(),
        b"externally-replaced-archive-payload-longer"
    );
    assert_eq!(
        read_entry_bytes(&zip_b, "notes.txt", Codepage::Auto, None, 1024).unwrap(),
        b"from-B-original"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn ui_queue_cards_enforces_hard_cap_and_updates_existing_in_place() {
    use shell_ui::archive::{ArchiveQueueCard, ArchiveTaskStatus};

    use super::controller::{MAX_UI_QUEUE_CARDS, upsert_ui_queue_card};

    let make_card = |task_id: u64, progress: f32, status: ArchiveTaskStatus| ArchiveQueueCard {
        task_id,
        title: format!("task-{task_id}"),
        detail: String::new(),
        progress,
        speed_label: String::new(),
        eta_label: String::new(),
        status,
        output_dir: String::new(),
        error_message: None,
    };

    let mut queue = Vec::new();
    let total = (MAX_UI_QUEUE_CARDS + 72) as u64;
    for id in 1..=total {
        upsert_ui_queue_card(&mut queue, make_card(id, 0.5, ArchiveTaskStatus::Running));
    }

    assert_eq!(queue.len(), MAX_UI_QUEUE_CARDS);
    assert_eq!(queue[0].task_id, total);
    assert_eq!(
        queue[MAX_UI_QUEUE_CARDS - 1].task_id,
        total - (MAX_UI_QUEUE_CARDS as u64) + 1
    );

    // Updating an existing card mutates it in place without growing the queue.
    let target_id = total - 5;
    upsert_ui_queue_card(
        &mut queue,
        make_card(target_id, 1.0, ArchiveTaskStatus::Completed),
    );
    assert_eq!(queue.len(), MAX_UI_QUEUE_CARDS);
    let updated = queue
        .iter()
        .find(|c| c.task_id == target_id)
        .expect("updated task must remain in queue");
    assert_eq!(updated.status, ArchiveTaskStatus::Completed);
    assert!((updated.progress - 1.0).abs() < f32::EPSILON);
}

#[test]
fn sevenz_cli_roundtrip_and_output_stem_sanitization() {
    use super::projection::{default_archive_stem_for_source, sanitize_output_stem};

    // Stem sanitization avoids duplicate extensions like `backup.7z.7z` or `backup.zip.7z`.
    assert_eq!(sanitize_output_stem("backup.7z", "7z"), "backup");
    assert_eq!(sanitize_output_stem("backup.ZIP", "7z"), "backup");
    assert_eq!(sanitize_output_stem("release.tar.gz", "7z"), "release");
    assert_eq!(sanitize_output_stem("  v1.2.3  ", "7z"), "v1.2.3");
    assert_eq!(sanitize_output_stem("   ", "7z"), "Archive");

    let dir = std::env::temp_dir().join(format!(
        "nanoarchive_7z_cli_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let versioned_dir = dir.join("release.1.2");
    fs::create_dir_all(&versioned_dir).expect("create versioned dir");
    assert_eq!(default_archive_stem_for_source(&versioned_dir), "release.1.2");

    let note_file = versioned_dir.join("说明.txt");
    fs::write(&note_file, "7z CLI 加密往返验证").expect("write unicode note");
    let empty_file = versioned_dir.join("empty.txt");
    fs::write(&empty_file, b"").expect("write empty file");

    let archive_7z = dir.join("release.7z");
    let out_dir = dir.join("extracted");

    let compress_args: Vec<String> = vec![
        "compress".into(),
        archive_7z.to_string_lossy().into_owned(),
        versioned_dir.to_string_lossy().into_owned(),
        "--format".into(),
        "7z".into(),
        "--level".into(),
        "2".into(),
        "--password".into(),
        "7z-cli-pass".into(),
        "--encrypt-names".into(),
        "--json".into(),
    ];
    assert_eq!(run_headless_archive_cli(&compress_args), 0);
    assert!(archive_7z.is_file());

    let list_args: Vec<String> = vec![
        "list".into(),
        archive_7z.to_string_lossy().into_owned(),
        "--password".into(),
        "7z-cli-pass".into(),
        "--json".into(),
    ];
    assert_eq!(run_headless_archive_cli(&list_args), 0);

    let test_args: Vec<String> = vec![
        "test".into(),
        archive_7z.to_string_lossy().into_owned(),
        "--password".into(),
        "7z-cli-pass".into(),
        "--json".into(),
    ];
    assert_eq!(run_headless_archive_cli(&test_args), 0);

    let extract_args: Vec<String> = vec![
        "extract".into(),
        archive_7z.to_string_lossy().into_owned(),
        "--smart".into(),
        "--to".into(),
        out_dir.to_string_lossy().into_owned(),
        "--password".into(),
        "7z-cli-pass".into(),
        "--json".into(),
    ];
    assert_eq!(run_headless_archive_cli(&extract_args), 0);
    assert_eq!(
        fs::read_to_string(out_dir.join("release.1.2").join("说明.txt")).expect("read 7z note"),
        "7z CLI 加密往返验证"
    );
    assert_eq!(
        fs::read(out_dir.join("release.1.2").join("empty.txt")).expect("read 7z empty"),
        b""
    );

    let _ = fs::remove_dir_all(&dir);
}
