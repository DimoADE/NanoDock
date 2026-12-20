//! Four-stage atomic Data Migration Liquid Glass sheet (`MigrateSheetState`).

use macos_kit::controls::{ButtonRole, MacButton};
use macos_kit::icons::MacIcon;
use macos_kit::overlays::MacSheet;
use macos_kit::{MacTextStyleExt, MacTheme};
use rune::{Color, El, TextStyle, col, el, icon, row, spacer, text};

use crate::colors::{FilesColors, MonitorPalette};

use super::i18n::AppMgrStrings;
use super::model::{
    AppEntry, AppMgrAction, AppMgrSheet, MigrateSheetState, MigrationDriveOption, format_mb,
};
use super::state::NanoAppManagerState;
use super::widgets::{PillTone, app_brand_badge, group_card, group_row, status_pill};

/// Builds the 4-stage atomic Data Migration sheet.
pub fn build_migrate_sheet(
    app: &AppEntry,
    mig: &MigrateSheetState,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let title = format!("{} · {}", s.migrate_sheet_title, app.name);
    let subtitle = format!(
        "{}{}{}",
        s.migrate_sheet_sub_prefix,
        format_mb(mig.data_mb),
        s.migrate_sheet_sub_suffix
    );

    let paths_card = group_card(
        "appmgr-mig-paths-card",
        vec![
            group_row(
                "appmgr-mig-src",
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(s.migrate_src_title).font(TextStyle::new(12.5, 580.0)).color(p.label_primary))
                    .child(text(&mig.source_path).font(TextStyle::new(11.0, 440.0)).color(p.label_secondary).truncate()),
                status_pill(&format_mb(mig.data_mb), None, PillTone::Warn, theme, mon),
            ),
            group_row(
                "appmgr-mig-dst",
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(2.0)
                    .child(text(s.migrate_dst_title).font(TextStyle::new(12.5, 580.0)).color(p.label_primary))
                    .child(text(&mig.target_path).font(TextStyle::new(11.0, 440.0)).color(p.label_secondary).truncate()),
                status_pill(&mig.target_free_label, None, PillTone::Ok, theme, mon),
            ),
        ],
        theme,
        colors,
        mon,
    );

    let stage_labels = [s.migrate_step_1, s.migrate_step_2, s.migrate_step_3, s.migrate_step_4];
    let stage_rows: Vec<El> = stage_labels
        .into_iter()
        .enumerate()
        .map(|(i, lbl)| build_stage_row(i, lbl, mig, theme, mon))
        .collect();

    let drive_picker = build_drive_picker(mig, s, theme, colors, mon);

    let body = col()
        .w_full()
        .px(18.0)
        .gap(12.0)
        .child(
            row()
                .gap(10.0)
                .center_y()
                .child(app_brand_badge(app, false, theme))
                .child(text(subtitle).font(TextStyle::new(12.0, 500.0)).color(p.label_secondary).truncate()),
        )
        .child(drive_picker)
        .child(paths_card)
        .child(group_card("appmgr-mig-stages-card", stage_rows, theme, colors, mon));

    let footer = build_migrate_footer(app, mig, s, theme);

    MacSheet::new()
        .key("appmgr-migrate-sheet")
        .title(title)
        .width(560.0)
        .no_shadow_margin()
        .child(body)
        .footer(footer)
        .build(theme)
}

fn build_drive_picker(
    mig: &MigrateSheetState,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let mut chips = row().key("appmgr-mig-drives-row").w_full().gap(8.0).center_y();
    if mig.volumes.is_empty() {
        chips = chips.child(
            text(if s.system_drive_tag == "System" {
                "No available target drives detected"
            } else {
                "未检测到可用目标磁盘"
            })
            .font(TextStyle::new(11.5, 480.0))
            .color(p.label_secondary),
        );
    } else {
        for vol in &mig.volumes {
            let active = vol.drive_letter.eq_ignore_ascii_case(&mig.selected_drive);
            chips = chips.child(build_drive_chip(vol, active, mig.running, s, theme, colors, mon));
        }
    }
    col()
        .key("appmgr-mig-drive-picker")
        .w_full()
        .gap(6.0)
        .child(
            text(s.migrate_choose_drive)
                .font(TextStyle::new(11.5, 620.0))
                .color(p.label_secondary),
        )
        .child(chips)
}

fn build_drive_chip(
    vol: &MigrationDriveOption,
    active: bool,
    disabled: bool,
    s: &AppMgrStrings,
    theme: &MacTheme,
    colors: &FilesColors,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let bg = if active { mon.chip_active_bg } else { mon.card_fill };
    let bd = if active { mon.chip_active_border } else { mon.card_border };
    let fg = if active { mon.chip_active_fg } else { p.label_primary };
    let drive_tag = if vol.is_system_drive {
        format!("{}: ({})", vol.drive_letter, s.system_drive_tag)
    } else if !vol.label.is_empty() {
        format!("{}: {}", vol.drive_letter, vol.label)
    } else {
        format!("{}:", vol.drive_letter)
    };
    let free_lbl = format!("{}{}", s.free_space_prefix, format_mb(vol.free_mb));
    let letter = vol.drive_letter.clone();

    let mut chip = row()
        .key(format!("appmgr-mig-drive-{}", vol.drive_letter))
        .role("button")
        .label(&drive_tag)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(10.0)
        .py(8.0)
        .gap(7.0)
        .radius(10.0)
        .continuous_corners()
        .center_y()
        .fill(bg)
        .border(theme.hairline_dip(), bd)
        .child(icon(&MacIcon::HARD_DRIVE, 14.0).color(if active { fg } else { p.label_secondary }).a11y_hidden())
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(1.0)
                .child(text(drive_tag).font(TextStyle::new(12.0, 620.0)).color(fg).truncate())
                .child(
                    text(free_lbl)
                        .font(TextStyle::new(10.5, 480.0).tabular_nums())
                        .color(if active { fg.alpha(0.85) } else { p.label_secondary })
                        .truncate(),
                ),
        );

    if !disabled {
        chip = chip
            .hover(if active { bg } else { colors.row_hover_bg })
            .hit()
            .on_press(move |st: &mut NanoAppManagerState| st.select_migration_drive(&letter));
    }
    chip
}

fn build_stage_row(
    idx: usize,
    lbl: &'static str,
    mig: &MigrateSheetState,
    theme: &MacTheme,
    mon: &MonitorPalette,
) -> El {
    let p = theme.palette();
    let num = (idx + 1) as u8;
    let done = mig.completed_stages >= num;
    let active = mig.running && mig.completed_stages == idx as u8;
    let dot_bg = if done {
        mon.eco_qos_green
    } else if active {
        theme.accent_color()
    } else {
        p.fill_tertiary
    };
    let dot_fg = if done || active { Color::WHITE } else { p.label_secondary };
    row()
        .key(format!("appmgr-mig-stage-{num}"))
        .w_full()
        .px(14.0)
        .py(10.0)
        .gap(9.0)
        .center_y()
        .child(
            el().size(18.0, 18.0)
                .radius(9.0)
                .fill(dot_bg)
                .center()
                .child(if done {
                    icon(&MacIcon::CHECKMARK, 10.0).color(dot_fg).a11y_hidden()
                } else {
                    text(num.to_string()).font(TextStyle::new(10.5, 700.0).tabular_nums()).color(dot_fg)
                }),
        )
        .child(
            text(lbl)
                .font(TextStyle::new(12.0, 540.0))
                .color(if done { mon.eco_qos_green } else { p.label_primary }),
        )
}

fn build_migrate_footer(
    app: &AppEntry,
    mig: &MigrateSheetState,
    s: &AppMgrStrings,
    theme: &MacTheme,
) -> El {
    let app_id = app.id.clone();
    let dst_path = mig.target_path.clone();
    let mut foot_right = row().gap(8.0).center_y().child(dismiss_sheet_btn(
        "appmgr-mig-close",
        if mig.done { s.done_btn } else { s.cancel_btn },
        theme,
    ));
    if !mig.done {
        let can_start = !mig.running && !mig.volumes.is_empty() && !mig.target_path.is_empty();
        foot_right = foot_right.child(
            MacButton::new(if mig.running { s.migrating_btn } else { s.start_migration })
                .key("appmgr-mig-run")
                .role(ButtonRole::Prominent)
                .disabled(!can_start)
                .default_button(true)
                .on_press(move |st: &mut NanoAppManagerState| {
                    if let AppMgrSheet::Migrate(ref mut m) = st.sheet {
                        if m.running || m.volumes.is_empty() || m.target_path.is_empty() {
                            return;
                        }
                        m.completed_stages = 0;
                        m.running = true;
                        m.done = false;
                    }
                    st.emit(AppMgrAction::StartMigration {
                        app_id: app_id.clone(),
                        target_path: dst_path.clone(),
                    });
                })
                .build(theme),
        );
    }

    row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
            text(s.migrate_rollback_note)
                .font(TextStyle::new(11.0, 460.0))
                .color(theme.palette().label_secondary),
        )
        .child(spacer())
        .child(foot_right)
}

/// Shared Cancel / Close sheet button.
pub fn dismiss_sheet_btn(key: &'static str, label: &'static str, theme: &MacTheme) -> El {
    MacButton::new(label)
        .key(key)
        .cancel_button(true)
        .on_press(|st: &mut NanoAppManagerState| {
            st.sheet = AppMgrSheet::None;
            st.emit(AppMgrAction::DismissSheet);
        })
        .build(theme)
}
