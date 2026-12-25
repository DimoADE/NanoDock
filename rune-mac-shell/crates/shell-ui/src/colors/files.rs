//! Centralized color tokens for NanoFiles views (Light, Dark, and Reduce Transparency).

use rune::Color;

use super::srgb_rgba;

/// Complete semantic color palette for NanoFiles chrome, Drop Shelf, list/grid/column surfaces,
/// active split panes, breadcrumbs, transfers, and Quick Look.
#[derive(Clone, Copy, Debug)]
pub struct FilesColors {
    /// Recessed Drop Shelf card fill inside the sidebar.
    pub shelf_bg: Color,
    /// Recessed Drop Shelf subtle border.
    pub shelf_border: Color,
    /// Highlighted fill when dragging files over the Drop Shelf.
    pub shelf_drag_bg: Color,
    /// Highlighted border when dragging files over the Drop Shelf.
    pub shelf_drag_border: Color,
    /// Drop Shelf badge pill fill.
    pub shelf_badge_bg: Color,
    /// Drop Shelf micro action button fill.
    pub shelf_action_bg: Color,
    /// Drop Shelf micro action button hover fill.
    pub shelf_action_hover: Color,
    /// Subtle hover fill for individual rows inside the Drop Shelf.
    pub shelf_item_hover_bg: Color,
    /// Floating internal drag ghost pill surface fill.
    pub drag_ghost_bg: Color,
    /// Floating internal drag ghost pill hairline border.
    pub drag_ghost_border: Color,
    /// Floating internal drag ghost multi-item count badge fill.
    pub drag_ghost_badge_bg: Color,

    /// Main content canvas background.
    pub content_bg: Color,
    /// Sticky 28pt list header surface background.
    pub header_bg: Color,
    /// Hairline divider beneath table header and above bottom bar.
    pub hairline: Color,
    /// Subtle vertical column divider in header and Miller columns.
    pub column_divider: Color,

    /// Even-row rounded zebra capsule fill (`r = 8pt`).
    pub row_zebra_bg: Color,
    /// Subtle hover pill fill for unselected rows and grid tiles.
    pub row_hover_bg: Color,
    /// Active selected row/tile fill.
    pub row_selected_bg: Color,
    /// Inactive window/pane selected row/tile fill.
    pub row_selected_inactive_bg: Color,
    /// Subtle border around selected grid cards.
    pub grid_selected_border: Color,
    /// Grid card thumbnail well background.
    pub grid_thumb_bg: Color,
    /// Mouse rubber-band marquee selection fill.
    pub marquee_fill: Color,
    /// Mouse rubber-band marquee selection border.
    pub marquee_border: Color,

    /// Active pane indicator border in dual-pane mode.
    pub active_pane_border: Color,
    /// Inactive pane hairline border in dual-pane mode.
    pub inactive_pane_border: Color,

    /// Tab strip background when 2+ tabs are open.
    pub tab_strip_bg: Color,
    /// Active tab pill background.
    pub tab_active_bg: Color,
    /// Inactive tab hover background.
    pub tab_hover_bg: Color,

    /// Bottom path & status bar surface background.
    pub bottom_bar_bg: Color,
    /// Breadcrumb segment hover pill fill.
    pub breadcrumb_hover_bg: Color,
    /// Compact pill fill for status/transfer indicator.
    pub status_pill_bg: Color,
    /// Input well fill for inline filter/search boxes.
    pub input_well_bg: Color,
    /// Input well border.
    pub input_well_border: Color,

    /// Quick Look floating card fill (for Reduce Transparency or code well).
    pub quick_look_surface_bg: Color,
    /// Quick Look monospace code / text excerpt surface background.
    pub quick_look_code_bg: Color,
    /// Quick Look outer hairline border.
    pub quick_look_border: Color,
    /// Quick Look bottom floating pill fill (used in Reduce Transparency).
    pub quick_look_pill_bg: Color,
    /// Modal scrim dim color behind Quick Look & modal overlays.
    pub modal_scrim: Color,

    /// Path navigation pill background (default non-editing state).
    pub path_bar_bg: Color,
    /// Path navigation pill hover background.
    pub path_bar_hover_bg: Color,
    /// Path navigation pill hairline border.
    pub path_bar_border: Color,
    /// Second-row command bar background surface.
    pub command_bar_bg: Color,
    /// Command bar button hover pill fill.
    pub command_btn_hover_bg: Color,
    /// Primary "New" command button fill.
    pub command_primary_bg: Color,
    /// Primary "New" command button hover fill.
    pub command_primary_hover_bg: Color,

    /// Windows 11 window control glyph color (active window).
    pub win_ctrl_fg: Color,
    /// Windows 11 window control glyph color (inactive window).
    pub win_ctrl_fg_inactive: Color,
    /// Windows 11 minimize/maximize hover background.
    pub win_ctrl_hover_bg: Color,
    /// Windows 11 close button hover background (`#C42B1C`).
    pub win_ctrl_close_hover_bg: Color,
    /// Windows 11 close button hover glyph color (`#FFFFFF`).
    pub win_ctrl_close_hover_fg: Color,

    /// Transfer progress track background.
    pub transfer_track_bg: Color,
    /// Transfer error tint foreground.
    pub transfer_error_fg: Color,
    /// Destructive action red tint.
    pub destructive_fg: Color,
    /// Sidebar selected disk usage bar track fill.
    pub disk_bar_track: Color,
    /// Sidebar selected disk usage bar normal fill (< 80%).
    pub disk_bar_fill_normal: Color,
    /// Sidebar selected disk usage bar warning fill (80%..90%).
    pub disk_bar_fill_warn: Color,
    /// Sidebar selected disk usage bar critical fill (>= 90%).
    pub disk_bar_fill_high: Color,

    /// File-type semantic icon tints.
    pub icon_folder: Color,
    pub icon_archive: Color,
    pub icon_disk_image: Color,
    pub icon_pdf: Color,
    pub icon_word: Color,
    pub icon_spreadsheet: Color,
    pub icon_presentation: Color,
    pub icon_markdown: Color,
    pub icon_text: Color,
    pub icon_config: Color,
    pub icon_code: Color,
    pub icon_web: Color,
    pub icon_script: Color,
    pub icon_database: Color,
    pub icon_font: Color,
    pub icon_vector: Color,
    pub icon_image: Color,
    pub icon_audio: Color,
    pub icon_video: Color,
    pub icon_document: Color,
    pub icon_executable: Color,
    pub icon_installer: Color,
    pub icon_shortcut: Color,
    pub icon_book: Color,
}

/// Resolves the semantic NanoFiles palette for `(dark, reduce_transparency)`.
pub fn files_colors(dark: bool, reduce_transparency: bool) -> FilesColors {
    if dark {
        dark_files_colors(reduce_transparency)
    } else {
        light_files_colors(reduce_transparency)
    }
}

fn light_files_colors(reduce_transparency: bool) -> FilesColors {
    let alpha_boost = if reduce_transparency { 1.0 } else { 0.0 };
    FilesColors {
        shelf_bg: if reduce_transparency {
            srgb_rgba(232, 235, 241, 0.98)
        } else {
            srgb_rgba(255, 255, 255, 0.46)
        },
        shelf_border: srgb_rgba(15, 23, 42, if reduce_transparency { 0.14 } else { 0.09 }),
        shelf_drag_bg: srgb_rgba(0, 122, 255, if reduce_transparency { 0.18 } else { 0.12 }),
        shelf_drag_border: srgb_rgba(0, 122, 255, 0.85),
        shelf_badge_bg: srgb_rgba(0, 122, 255, 0.14),
        shelf_action_bg: srgb_rgba(15, 23, 42, 0.06),
        shelf_action_hover: srgb_rgba(15, 23, 42, 0.11),
        shelf_item_hover_bg: srgb_rgba(15, 23, 42, 0.065),
        drag_ghost_bg: if reduce_transparency {
            srgb_rgba(248, 250, 254, 0.98)
        } else {
            srgb_rgba(255, 255, 255, 0.86)
        },
        drag_ghost_border: srgb_rgba(0, 122, 255, 0.42),
        drag_ghost_badge_bg: srgb_rgba(0, 122, 255, 0.92),

        content_bg: srgb_rgba(255, 255, 255, if reduce_transparency { 1.0 } else { 0.96 }),
        header_bg: if reduce_transparency {
            srgb_rgba(246, 247, 250, 1.0)
        } else {
            srgb_rgba(250, 251, 253, 0.92)
        },
        hairline: srgb_rgba(0, 0, 0, 0.08 + 0.04 * alpha_boost),
        column_divider: srgb_rgba(0, 0, 0, 0.09 + 0.03 * alpha_boost),

        row_zebra_bg: srgb_rgba(0, 0, 0, if reduce_transparency { 0.042 } else { 0.032 }),
        row_hover_bg: srgb_rgba(0, 0, 0, 0.055),
        row_selected_bg: srgb_rgba(0, 122, 255, 0.92),
        row_selected_inactive_bg: srgb_rgba(142, 142, 147, 0.24),
        grid_selected_border: srgb_rgba(0, 122, 255, 0.90),
        grid_thumb_bg: srgb_rgba(0, 0, 0, if reduce_transparency { 0.045 } else { 0.03 }),
        marquee_fill: srgb_rgba(0, 122, 255, if reduce_transparency { 0.20 } else { 0.14 }),
        marquee_border: srgb_rgba(0, 122, 255, 0.80),

        active_pane_border: srgb_rgba(0, 122, 255, 0.45),
        inactive_pane_border: srgb_rgba(0, 0, 0, 0.08),

        tab_strip_bg: if reduce_transparency {
            srgb_rgba(238, 240, 244, 1.0)
        } else {
            srgb_rgba(242, 244, 248, 0.85)
        },
        tab_active_bg: srgb_rgba(255, 255, 255, 0.96),
        tab_hover_bg: srgb_rgba(0, 0, 0, 0.05),

        bottom_bar_bg: if reduce_transparency {
            srgb_rgba(244, 245, 248, 1.0)
        } else {
            srgb_rgba(248, 249, 252, 0.90)
        },
        breadcrumb_hover_bg: srgb_rgba(0, 0, 0, 0.065),
        status_pill_bg: srgb_rgba(0, 122, 255, 0.12),
        input_well_bg: srgb_rgba(0, 0, 0, if reduce_transparency { 0.075 } else { 0.055 }),
        input_well_border: srgb_rgba(0, 0, 0, if reduce_transparency { 0.14 } else { 0.08 }),

        quick_look_surface_bg: if reduce_transparency {
            srgb_rgba(248, 249, 252, 0.99)
        } else {
            srgb_rgba(252, 253, 255, 0.86)
        },
        quick_look_code_bg: srgb_rgba(15, 23, 42, if reduce_transparency { 0.055 } else { 0.04 }),
        quick_look_border: srgb_rgba(0, 0, 0, 0.12),
        quick_look_pill_bg: if reduce_transparency {
            srgb_rgba(246, 248, 252, 0.98)
        } else {
            srgb_rgba(252, 253, 255, 0.86)
        },
        modal_scrim: srgb_rgba(0, 0, 0, 0.24),

        path_bar_bg: if reduce_transparency {
            srgb_rgba(238, 240, 245, 1.0)
        } else {
            srgb_rgba(0, 0, 0, 0.045)
        },
        path_bar_hover_bg: srgb_rgba(0, 0, 0, if reduce_transparency { 0.09 } else { 0.07 }),
        path_bar_border: srgb_rgba(0, 0, 0, if reduce_transparency { 0.13 } else { 0.08 }),
        command_bar_bg: if reduce_transparency {
            srgb_rgba(246, 247, 250, 1.0)
        } else {
            srgb_rgba(250, 251, 253, 0.78)
        },
        command_btn_hover_bg: srgb_rgba(0, 0, 0, 0.065),
        command_primary_bg: srgb_rgba(0, 122, 255, if reduce_transparency { 0.16 } else { 0.12 }),
        command_primary_hover_bg: srgb_rgba(0, 122, 255, if reduce_transparency { 0.24 } else { 0.18 }),

        win_ctrl_fg: srgb_rgba(24, 24, 28, 0.88),
        win_ctrl_fg_inactive: srgb_rgba(24, 24, 28, 0.42),
        win_ctrl_hover_bg: srgb_rgba(0, 0, 0, 0.075),
        win_ctrl_close_hover_bg: srgb_rgba(196, 43, 28, 1.0),
        win_ctrl_close_hover_fg: Color::WHITE,

        transfer_track_bg: srgb_rgba(0, 0, 0, 0.09),
        transfer_error_fg: srgb_rgba(215, 38, 34, 1.0),
        destructive_fg: srgb_rgba(220, 38, 38, 1.0),
        disk_bar_track: srgb_rgba(0, 0, 0, if reduce_transparency { 0.14 } else { 0.10 }),
        disk_bar_fill_normal: srgb_rgba(0, 122, 255, 0.92),
        disk_bar_fill_warn: srgb_rgba(245, 158, 11, 0.95),
        disk_bar_fill_high: srgb_rgba(239, 68, 68, 0.95),

        icon_folder: srgb_rgba(28, 146, 244, 1.0),
        icon_archive: srgb_rgba(217, 119, 6, 1.0),
        icon_disk_image: srgb_rgba(99, 102, 241, 1.0),
        icon_pdf: srgb_rgba(220, 38, 38, 1.0),
        icon_word: srgb_rgba(37, 99, 235, 1.0),
        icon_spreadsheet: srgb_rgba(22, 163, 74, 1.0),
        icon_presentation: srgb_rgba(234, 88, 12, 1.0),
        icon_markdown: srgb_rgba(79, 70, 229, 1.0),
        icon_text: srgb_rgba(100, 116, 139, 1.0),
        icon_config: srgb_rgba(202, 138, 4, 1.0),
        icon_code: srgb_rgba(13, 148, 136, 1.0),
        icon_web: srgb_rgba(2, 132, 199, 1.0),
        icon_script: srgb_rgba(5, 150, 105, 1.0),
        icon_database: srgb_rgba(147, 51, 234, 1.0),
        icon_font: srgb_rgba(219, 39, 119, 1.0),
        icon_vector: srgb_rgba(244, 63, 94, 1.0),
        icon_image: srgb_rgba(225, 29, 72, 1.0),
        icon_audio: srgb_rgba(168, 85, 247, 1.0),
        icon_video: srgb_rgba(124, 58, 237, 1.0),
        icon_document: srgb_rgba(71, 85, 105, 1.0),
        icon_executable: srgb_rgba(37, 99, 235, 1.0),
        icon_installer: srgb_rgba(8, 145, 178, 1.0),
        icon_shortcut: srgb_rgba(100, 116, 139, 1.0),
        icon_book: srgb_rgba(180, 83, 9, 1.0),
    }
}

fn dark_files_colors(reduce_transparency: bool) -> FilesColors {
    let alpha_boost = if reduce_transparency { 1.0 } else { 0.0 };
    FilesColors {
        shelf_bg: if reduce_transparency {
            srgb_rgba(40, 42, 50, 0.98)
        } else {
            srgb_rgba(255, 255, 255, 0.06)
        },
        shelf_border: srgb_rgba(255, 255, 255, if reduce_transparency { 0.16 } else { 0.11 }),
        shelf_drag_bg: srgb_rgba(10, 132, 255, if reduce_transparency { 0.26 } else { 0.20 }),
        shelf_drag_border: srgb_rgba(64, 156, 255, 0.92),
        shelf_badge_bg: srgb_rgba(10, 132, 255, 0.26),
        shelf_action_bg: srgb_rgba(255, 255, 255, 0.08),
        shelf_action_hover: srgb_rgba(255, 255, 255, 0.15),
        shelf_item_hover_bg: srgb_rgba(255, 255, 255, 0.09),
        drag_ghost_bg: if reduce_transparency {
            srgb_rgba(38, 40, 48, 0.98)
        } else {
            srgb_rgba(36, 38, 46, 0.86)
        },
        drag_ghost_border: srgb_rgba(64, 156, 255, 0.52),
        drag_ghost_badge_bg: srgb_rgba(10, 132, 255, 0.94),

        content_bg: srgb_rgba(28, 29, 34, if reduce_transparency { 1.0 } else { 0.96 }),
        header_bg: if reduce_transparency {
            srgb_rgba(34, 35, 42, 1.0)
        } else {
            srgb_rgba(32, 33, 40, 0.92)
        },
        hairline: srgb_rgba(255, 255, 255, 0.09 + 0.05 * alpha_boost),
        column_divider: srgb_rgba(255, 255, 255, 0.10 + 0.04 * alpha_boost),

        row_zebra_bg: srgb_rgba(255, 255, 255, if reduce_transparency { 0.055 } else { 0.042 }),
        row_hover_bg: srgb_rgba(255, 255, 255, 0.075),
        row_selected_bg: srgb_rgba(10, 132, 255, 0.90),
        row_selected_inactive_bg: srgb_rgba(255, 255, 255, 0.16),
        grid_selected_border: srgb_rgba(64, 156, 255, 0.95),
        grid_thumb_bg: srgb_rgba(255, 255, 255, if reduce_transparency { 0.07 } else { 0.05 }),
        marquee_fill: srgb_rgba(10, 132, 255, if reduce_transparency { 0.28 } else { 0.22 }),
        marquee_border: srgb_rgba(64, 156, 255, 0.88),

        active_pane_border: srgb_rgba(10, 132, 255, 0.55),
        inactive_pane_border: srgb_rgba(255, 255, 255, 0.09),

        tab_strip_bg: if reduce_transparency {
            srgb_rgba(34, 35, 42, 1.0)
        } else {
            srgb_rgba(30, 31, 38, 0.88)
        },
        tab_active_bg: srgb_rgba(255, 255, 255, 0.12),
        tab_hover_bg: srgb_rgba(255, 255, 255, 0.06),

        bottom_bar_bg: if reduce_transparency {
            srgb_rgba(32, 33, 40, 1.0)
        } else {
            srgb_rgba(30, 31, 38, 0.92)
        },
        breadcrumb_hover_bg: srgb_rgba(255, 255, 255, 0.09),
        status_pill_bg: srgb_rgba(10, 132, 255, 0.24),
        input_well_bg: srgb_rgba(255, 255, 255, if reduce_transparency { 0.10 } else { 0.075 }),
        input_well_border: srgb_rgba(255, 255, 255, if reduce_transparency { 0.18 } else { 0.11 }),

        quick_look_surface_bg: if reduce_transparency {
            srgb_rgba(34, 36, 44, 0.99)
        } else {
            srgb_rgba(36, 38, 48, 0.84)
        },
        quick_look_code_bg: srgb_rgba(0, 0, 0, if reduce_transparency { 0.34 } else { 0.26 }),
        quick_look_border: srgb_rgba(255, 255, 255, 0.16),
        quick_look_pill_bg: if reduce_transparency {
            srgb_rgba(36, 38, 46, 0.98)
        } else {
            srgb_rgba(32, 34, 42, 0.84)
        },
        modal_scrim: srgb_rgba(0, 0, 0, 0.44),

        path_bar_bg: if reduce_transparency {
            srgb_rgba(42, 44, 52, 1.0)
        } else {
            srgb_rgba(255, 255, 255, 0.07)
        },
        path_bar_hover_bg: srgb_rgba(255, 255, 255, if reduce_transparency { 0.13 } else { 0.105 }),
        path_bar_border: srgb_rgba(255, 255, 255, if reduce_transparency { 0.16 } else { 0.11 }),
        command_bar_bg: if reduce_transparency {
            srgb_rgba(32, 33, 40, 1.0)
        } else {
            srgb_rgba(30, 31, 38, 0.78)
        },
        command_btn_hover_bg: srgb_rgba(255, 255, 255, 0.09),
        command_primary_bg: srgb_rgba(10, 132, 255, if reduce_transparency { 0.28 } else { 0.22 }),
        command_primary_hover_bg: srgb_rgba(10, 132, 255, if reduce_transparency { 0.38 } else { 0.30 }),

        win_ctrl_fg: srgb_rgba(244, 245, 248, 0.90),
        win_ctrl_fg_inactive: srgb_rgba(244, 245, 248, 0.42),
        win_ctrl_hover_bg: srgb_rgba(255, 255, 255, 0.10),
        win_ctrl_close_hover_bg: srgb_rgba(196, 43, 28, 1.0),
        win_ctrl_close_hover_fg: Color::WHITE,

        transfer_track_bg: srgb_rgba(255, 255, 255, 0.14),
        transfer_error_fg: srgb_rgba(255, 86, 82, 1.0),
        destructive_fg: srgb_rgba(255, 69, 58, 1.0),
        disk_bar_track: srgb_rgba(255, 255, 255, if reduce_transparency { 0.20 } else { 0.14 }),
        disk_bar_fill_normal: srgb_rgba(10, 132, 255, 0.94),
        disk_bar_fill_warn: srgb_rgba(255, 159, 10, 0.96),
        disk_bar_fill_high: srgb_rgba(255, 69, 58, 0.96),

        icon_folder: srgb_rgba(74, 174, 255, 1.0),
        icon_archive: srgb_rgba(245, 158, 11, 1.0),
        icon_disk_image: srgb_rgba(129, 140, 248, 1.0),
        icon_pdf: srgb_rgba(248, 113, 113, 1.0),
        icon_word: srgb_rgba(96, 165, 250, 1.0),
        icon_spreadsheet: srgb_rgba(74, 222, 128, 1.0),
        icon_presentation: srgb_rgba(251, 146, 60, 1.0),
        icon_markdown: srgb_rgba(129, 140, 248, 1.0),
        icon_text: srgb_rgba(148, 163, 184, 1.0),
        icon_config: srgb_rgba(250, 204, 21, 1.0),
        icon_code: srgb_rgba(45, 212, 191, 1.0),
        icon_web: srgb_rgba(56, 189, 248, 1.0),
        icon_script: srgb_rgba(52, 211, 153, 1.0),
        icon_database: srgb_rgba(192, 132, 252, 1.0),
        icon_font: srgb_rgba(244, 114, 182, 1.0),
        icon_vector: srgb_rgba(251, 113, 133, 1.0),
        icon_image: srgb_rgba(251, 113, 133, 1.0),
        icon_audio: srgb_rgba(192, 132, 252, 1.0),
        icon_video: srgb_rgba(167, 139, 250, 1.0),
        icon_document: srgb_rgba(148, 163, 184, 1.0),
        icon_executable: srgb_rgba(96, 165, 250, 1.0),
        icon_installer: srgb_rgba(34, 211, 238, 1.0),
        icon_shortcut: srgb_rgba(148, 163, 184, 1.0),
        icon_book: srgb_rgba(251, 191, 36, 1.0),
    }
}
