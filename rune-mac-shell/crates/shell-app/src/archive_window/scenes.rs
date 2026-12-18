//! Deterministic `--snap` offline visual verification scenes for NanoArchive
//! (`"archive"`, `"archive_wizard"`, and `"archive_hud"`).

use shell_ui::archive::{
    CompressWizardWindowState, NanoArchiveState, ProgressHudState, sample_bomb_alert_state,
    sample_explorer_state, sample_hub_state, sample_hud_completed_state, sample_hud_state,
    sample_smart_extract_state, sample_wizard_state, sample_wizard_window_state,
};

pub(super) type ArchiveSceneEntry = (&'static str, fn(&mut NanoArchiveState));
pub(super) type WizardSceneEntry = (&'static str, fn(&mut CompressWizardWindowState));
pub(super) type HudSceneEntry = (&'static str, fn(&mut ProgressHudState));

/// Named offline snapshot scenes registered on the `"archive"` Rune `AppSpec`.
pub(super) const ARCHIVE_SCENES: &[ArchiveSceneEntry] = &[
    ("archive-explorer-light", |s| *s = sample_explorer_state(false, false)),
    ("archive-explorer-dark", |s| *s = sample_explorer_state(true, false)),
    ("archive-explorer-rt", |s| *s = sample_explorer_state(true, true)),
    ("archive-smart-extract-light", |s| *s = sample_smart_extract_state(false, false)),
    ("archive-smart-extract-dark", |s| *s = sample_smart_extract_state(true, false)),
    ("archive-smart-extract-rt", |s| *s = sample_smart_extract_state(true, true)),
    ("archive-hub-light", |s| *s = sample_hub_state(false, false)),
    ("archive-hub-dark", |s| *s = sample_hub_state(true, false)),
    ("archive-hub-rt", |s| *s = sample_hub_state(true, true)),
    ("archive-wizard-light", |s| *s = sample_wizard_state(false, false)),
    ("archive-wizard-dark", |s| *s = sample_wizard_state(true, false)),
    ("archive-wizard-rt", |s| *s = sample_wizard_state(true, true)),
    ("archive-bomb-dark", |s| *s = sample_bomb_alert_state(true, false)),
];

/// Named offline snapshot scenes registered on the standalone `"archive_wizard"` Rune `AppSpec`.
pub(super) const WIZARD_SCENES: &[WizardSceneEntry] = &[
    ("archive-wizard-simple-light", |s| *s = sample_wizard_window_state(false, false, false)),
    ("archive-wizard-simple-dark", |s| *s = sample_wizard_window_state(true, false, false)),
    ("archive-wizard-simple-rt", |s| *s = sample_wizard_window_state(true, true, false)),
    ("archive-wizard-advanced-light", |s| *s = sample_wizard_window_state(false, false, true)),
    ("archive-wizard-advanced-dark", |s| *s = sample_wizard_window_state(true, false, true)),
    ("archive-wizard-advanced-rt", |s| *s = sample_wizard_window_state(true, true, true)),
];

/// Named offline snapshot scenes registered on the `"archive_hud"` Rune `AppSpec`.
pub(super) const HUD_SCENES: &[HudSceneEntry] = &[
    ("archive-hud-light", |s| *s = sample_hud_state(false, false)),
    ("archive-hud-dark", |s| *s = sample_hud_state(true, false)),
    ("archive-hud-rt", |s| *s = sample_hud_state(true, true)),
    ("archive-hud-completed-light", |s| *s = sample_hud_completed_state(false, false)),
    ("archive-hud-completed-dark", |s| *s = sample_hud_completed_state(true, false)),
    ("archive-hud-completed-rt", |s| *s = sample_hud_completed_state(true, true)),
];

/// Applies a named `--scene` preset onto `NanoArchiveState` when running headless.
pub(super) fn apply_initial_archive_scene(state: &mut NanoArchiveState, scene_name: &str) {
    for &(name, apply) in ARCHIVE_SCENES {
        if name == scene_name {
            apply(state);
            return;
        }
    }
}

/// Applies a named `--scene` preset onto `CompressWizardWindowState` when running headless.
pub(super) fn apply_initial_wizard_scene(state: &mut CompressWizardWindowState, scene_name: &str) {
    for &(name, apply) in WIZARD_SCENES {
        if name == scene_name {
            apply(state);
            return;
        }
    }
}

/// Applies a named `--scene` preset onto `ProgressHudState` when running headless.
pub(super) fn apply_initial_hud_scene(state: &mut ProgressHudState, scene_name: &str) {
    for &(name, apply) in HUD_SCENES {
        if name == scene_name {
            apply(state);
            return;
        }
    }
}
