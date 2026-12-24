//! Detail Tab 2 (`Storage & Relocation`): directory path breakdown with NanoFiles launch
//! and lossless C-drive to D-drive migration / revert card.

use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::icons::MacIcon;
use macos_kit::tokens::ControlSize;
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{El, TextStyle, col, el, row, text};
use shell_ui::colors::{FilesColors, MonitorPalette};

use super::i18n::AppMgrStrings;
use super::model::{AppDataPath, AppEntry, AppMgrAction, DataPathKind, format_mb};
use super::state::NanoAppManagerState;
use super::widgets::{
    PillTone, group_card, group_row, section_header, status_pill, storage_bar_card,
    storage_segment_color,
};

/// Builds the `Storage & Migration` tab body for the selected application.
pub fn build_storage_tab(
    app: &AppEntry,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let dir_rows: Vec<El> = app
        .data_paths
        .iter()
        .enumerate()
        .map(|(idx, dp)| build_data_path_row(app, dp, idx, s, theme, mon))
        .collect();

    let dir_card = group_card(
        format!("appmgr-storage-dirs-{}", app.id),
        dir_rows,
        theme,
        colors,
        mon,
    );
    let migrate_card = group_card(
        format!("appmgr-storage-mig-{}", app.id),
        vec![build_migration_row(app, s, theme)],
        theme,
        colors,
        mon,
    );

    col()
        .key(format!("appmgr-tab-storage-{}", app.id))
        .w_full()
        .px(18.0)
        .py(16.0)
        .gap(16.0)
        .child(storage_bar_card(app, false, s, theme, mon))
        .child(
            col()
                .w_full()
                .child(section_header(s.section_dir_breakdown, None, theme))
                .child(dir_card),
        )
        .child(
            col()
                .w_full()
                .child(section_header(s.section_migration, None, theme))
                .child(migrate_card),
        )
}

fn build_data_path_row(
    app: &AppEntry,
    dp: &AppDataPath,
    idx: usize,
    s: &AppMgrStrings,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let dot_c = storage_segment_color(dp.kind, theme, mon);

    let mut title = row()
        .gap(6.0)
        .center_y()
        .child(el().size(7.0, 7.0).radius(2.0).fill(dot_c).a11y_hidden())
        .child(
            text(&dp.label)
                .font(TextStyle::new(12.5, 580.0))
                .color(p.label_primary)
                .truncate()
                .shrink(),
        );
    if dp.migrated {
        title = title.child(status_pill(s.pill_migrated, None, PillTone::Accent, theme, mon));
    }

    let action_btn = if dp.kind == DataPathKind::Cache && dp.size_mb > 0 {
        let app_id = app.id.clone();
        MacButton::new(s.clean_btn)
            .key(format!("appmgr-path-clean-{}-{idx}", app.id))
            .icon(&MacIcon::BROOM_CLEAN)
            .size(ControlSize::Small)
            .on_press(move |st: &mut NanoAppManagerState| st.clean_app_cache(&app_id))
            .build(theme)
    } else {
        let path = dp.path.clone();
        MacButton::new(s.open_location)
            .key(format!("appmgr-path-open-{}-{idx}", app.id))
            .icon(&MacIcon::FOLDER)
            .size(ControlSize::Small)
            .on_press(move |st: &mut NanoAppManagerState| {
                st.emit(AppMgrAction::OpenDirectory(path.clone()));
            })
            .build(theme)
    };

    let right = row()
        .gap(10.0)
        .center_y()
        .child(
            text(format_mb(dp.size_mb))
                .font(TextStyle::new(12.0, 620.0).tabular_nums())
                .color(p.label_primary),
        )
        .child(action_btn);

    group_row(
        format!("appmgr-path-row-{}-{idx}", app.id),
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(3.0)
            .child(title)
            .child(
                text(&dp.path)
                    .font(TextStyle::new(11.0, 440.0))
                    .color(p.label_secondary)
                    .truncate(),
            ),
        right,
    )
}

fn build_migration_row(app: &AppEntry, s: &AppMgrStrings, theme: &MacTheme) -> El {
    let p = theme.palette();
    let (title, desc) = if let Some(dst) = &app.migrated_to {
        (
            s.migration_done_title,
            format!("{}{dst}{}", s.migration_done_desc_prefix, s.migration_done_desc_suffix),
        )
    } else {
        (s.migration_ready_title, s.migration_ready_desc.to_owned())
    };

    let btn = if app.migrated_to.is_some() {
        let app_id = app.id.clone();
        MacButton::new(s.revert_to_c)
            .key(format!("appmgr-mig-revert-{}", app.id))
            .size(ControlSize::Small)
            .on_press(move |st: &mut NanoAppManagerState| {
                if let Some(a) = st.apps.iter_mut().find(|a| a.id == app_id) {
                    a.migrated_to = None;
                    for dp in &mut a.data_paths {
                        dp.migrated = false;
                    }
                }
                st.emit(AppMgrAction::RevertMigration(app_id.clone()));
            })
            .build(theme)
    } else {
        let app_id = app.id.clone();
        MacButton::new(s.start_migration)
            .key(format!("appmgr-mig-start-{}", app.id))
            .icon(&MacIcon::ARROW_MOVE_DISK)
            .role(ButtonRole::Prominent)
            .size(ControlSize::Small)
            .disabled(app.broken)
            .on_press(move |st: &mut NanoAppManagerState| st.open_migrate_sheet(&app_id))
            .build(theme)
    };

    group_row(
        format!("appmgr-mig-row-{}", app.id),
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .gap(2.0)
            .child(text(title).font(TextStyle::new(12.5, 580.0)).color(p.label_primary))
            .child(text(desc).font(TextStyle::new(11.0, 450.0)).color(p.label_secondary).wrap()),
        btn,
    )
}
