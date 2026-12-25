//! Settings window page (`PAGE_DOCK_STAGE_MANAGER`) and change dispatcher for Stage Manager.

use std::sync::Arc;

use shell_ui::{
    PopoverContent, StageAnimMode, StageManagerConfig, StageSpringPreset,
    settings_window::{
        Control::{self, *},
        Label::{self, *},
        PAGE_DOCK_STAGE_MANAGER,
    },
};

use super::{Pages, choices};
use crate::state::ShellRuntime;

impl ShellRuntime {
    pub(super) fn stage_manager_settings(&self, pages: &mut Pages) {
        let cfg = self
            .stage_manager_handle()
            .map(|h| h.current_config())
            .unwrap_or_default();
        pages[PAGE_DOCK_STAGE_MANAGER] = stage_manager_page(&cfg, self.locale());
    }
}

pub(crate) fn stage_manager_page(
    cfg: &StageManagerConfig,
    locale: shell_ui::UiLocale,
) -> Vec<(Label, Control)> {
    let choice = choices(locale);
    let anim_idx = match cfg.anim_mode {
        StageAnimMode::Native => 0,
        StageAnimMode::Strip => 1,
        StageAnimMode::Arc => 2,
    };
    let spring_idx = match cfg.spring_preset {
        StageSpringPreset::Apple => 0,
        StageSpringPreset::Bouncy => 1,
        StageSpringPreset::Smooth => 2,
    };
    let grouping_idx = usize::from(!cfg.group_same_app_windows_together);

    let mut rows: Vec<(Label, Control)> = vec![
        (Stage, Switch(cfg.enabled)),
        (StageSectionThumbnails, Section),
        (StageShowThumbnails, Switch(cfg.show_thumbnails)),
    ];
    if cfg.show_thumbnails {
        rows.push((StageLiveThumbnails, Switch(cfg.live_thumbnails)));
    }
    rows.extend([
        (StageSectionAnimation, Section),
        (
            StageAnimMode,
            choice(anim_idx, &[StageAnimNative, StageAnimStrip, StageAnimArc]),
        ),
        (
            StageSpringPreset,
            choice(
                spring_idx,
                &[StageSpringApple, StageSpringBouncy, StageSpringSmooth],
            ),
        ),
        (StageSectionBehavior, Section),
        (StageShowRecentApps, Switch(cfg.show_recent_apps_sidebar)),
        (
            StageClickWallpaperDesktop,
            Switch(cfg.click_wallpaper_to_reveal_desktop),
        ),
        (
            StageWindowGrouping,
            choice(grouping_idx, &[StageGroupAllAtOnce, StageGroupOneAtATime]),
        ),
        (StageForceLeftMonitors, Switch(cfg.force_left_on_all_monitors)),
    ]);
    rows
}

pub(crate) fn is_stage_manager_setting(label: Label) -> bool {
    matches!(
        label,
        Stage
            | StageShowThumbnails
            | StageLiveThumbnails
            | StageAnimMode
            | StageSpringPreset
            | StageShowRecentApps
            | StageClickWallpaperDesktop
            | StageWindowGrouping
            | StageForceLeftMonitors
    )
}

pub(crate) fn apply_stage_manager_set_value(
    cfg: &mut StageManagerConfig,
    label: Label,
    value: u32,
) -> bool {
    let on = value != 0;
    match label {
        Stage => cfg.enabled = on,
        StageShowThumbnails => cfg.show_thumbnails = on,
        StageLiveThumbnails => cfg.live_thumbnails = on,
        StageAnimMode => {
            cfg.anim_mode = match value {
                1 => StageAnimMode::Strip,
                2 => StageAnimMode::Arc,
                _ => StageAnimMode::Native,
            };
        }
        StageSpringPreset => {
            cfg.spring_preset = match value {
                1 => StageSpringPreset::Bouncy,
                2 => StageSpringPreset::Smooth,
                _ => StageSpringPreset::Apple,
            };
        }
        StageShowRecentApps => cfg.show_recent_apps_sidebar = on,
        StageClickWallpaperDesktop => cfg.click_wallpaper_to_reveal_desktop = on,
        StageWindowGrouping => cfg.group_same_app_windows_together = value == 0,
        StageForceLeftMonitors => cfg.force_left_on_all_monitors = on,
        _ => return false,
    }
    true
}

pub(crate) fn handle_stage_manager_setting_change(
    label: Label,
    value: u32,
    rt: &Arc<ShellRuntime>,
) -> bool {
    if !is_stage_manager_setting(label) {
        return false;
    }
    if let Some(stage) = rt.stage_manager_handle() {
        let mut cfg = stage.current_config();
        if apply_stage_manager_set_value(&mut cfg, label, value) {
            stage.update_config(cfg);
            let next_cc = crate::popovers::build_control_center_state(rt);
            rt.windows.popover_handle.update_if(move |pop, _| {
                if let PopoverContent::ControlCenter(ref mut cur) = pop.content
                    && cur.stage_manager != next_cc.stage_manager
                {
                    cur.stage_manager = next_cc.stage_manager;
                    return true;
                }
                false
            });
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_ui::UiLocale;

    #[test]
    fn stage_manager_page_hides_live_toggle_when_thumbnails_disabled() {
        let mut cfg = StageManagerConfig::default();
        let rows_on = stage_manager_page(&cfg, UiLocale::ZhCn);
        assert!(rows_on.iter().any(|(l, _)| *l == StageShowThumbnails));
        assert!(rows_on.iter().any(|(l, _)| *l == StageLiveThumbnails));
        assert!(rows_on.iter().any(|(l, _)| *l == StageAnimMode));
        assert!(rows_on.iter().any(|(l, _)| *l == StageWindowGrouping));

        cfg.show_thumbnails = false;
        let rows_off = stage_manager_page(&cfg, UiLocale::ZhCn);
        assert!(rows_off.iter().any(|(l, _)| *l == StageShowThumbnails));
        assert!(!rows_off.iter().any(|(l, _)| *l == StageLiveThumbnails));
    }

    #[test]
    fn apply_stage_manager_set_value_updates_every_option() {
        let mut cfg = StageManagerConfig::default();
        assert!(apply_stage_manager_set_value(&mut cfg, Stage, 1));
        assert!(apply_stage_manager_set_value(&mut cfg, StageShowThumbnails, 0));
        assert!(apply_stage_manager_set_value(&mut cfg, StageLiveThumbnails, 0));
        assert!(apply_stage_manager_set_value(&mut cfg, StageAnimMode, 2));
        assert!(apply_stage_manager_set_value(&mut cfg, StageSpringPreset, 1));
        assert!(apply_stage_manager_set_value(&mut cfg, StageShowRecentApps, 0));
        assert!(apply_stage_manager_set_value(&mut cfg, StageClickWallpaperDesktop, 0));
        assert!(apply_stage_manager_set_value(&mut cfg, StageWindowGrouping, 1));
        assert!(apply_stage_manager_set_value(&mut cfg, StageForceLeftMonitors, 1));
        assert!(!apply_stage_manager_set_value(&mut cfg, General, 1));

        assert!(cfg.enabled);
        assert!(!cfg.show_thumbnails);
        assert!(!cfg.live_thumbnails);
        assert_eq!(cfg.anim_mode, StageAnimMode::Arc);
        assert_eq!(cfg.spring_preset, StageSpringPreset::Bouncy);
        assert!(!cfg.show_recent_apps_sidebar);
        assert!(!cfg.click_wallpaper_to_reveal_desktop);
        assert!(!cfg.group_same_app_windows_together);
        assert!(cfg.force_left_on_all_monitors);
    }
}
