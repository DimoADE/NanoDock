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
