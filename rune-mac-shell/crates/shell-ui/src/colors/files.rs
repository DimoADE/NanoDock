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

    /// Cloud placeholder status badges (`FS-P0-04`).
    pub cloud_online_fg: Color,
    pub cloud_pinned_fg: Color,
    pub cloud_syncing_fg: Color,
    pub cloud_error_fg: Color,

    /// Version-control status badges (`FS-P2-03`).
    pub vcs_modified_fg: Color,
    pub vcs_added_fg: Color,
    pub vcs_untracked_fg: Color,
    pub vcs_conflict_fg: Color,
    pub vcs_deleted_fg: Color,
    pub vcs_pill_bg: Color,

    /// macOS Finder-aligned 7-color file tag dots (`FS-P2-04`).
    pub tag_red: Color,
    pub tag_orange: Color,
    pub tag_yellow: Color,
    pub tag_green: Color,
    pub tag_blue: Color,
    pub tag_purple: Color,
    pub tag_gray: Color,

    /// Offline network / directory load error Liquid Glass alert banner (`FS-P0-03`).
    pub offline_banner_bg: Color,
    pub offline_banner_border: Color,
    pub offline_banner_fg: Color,
    pub offline_banner_btn_bg: Color,
    pub offline_banner_btn_hover_bg: Color,

    /// Editable archive indicator pill (`FS-P1-03`).
    pub archive_writable_badge_bg: Color,
    pub archive_writable_badge_fg: Color,

    /// Search match substring highlight colors (`SR-P0-01`, `SR-P1-02`).
    pub search_match_bg: Color,
    pub search_match_fg: Color,
    pub search_match_selected_bg: Color,
    pub search_match_selected_fg: Color,

    /// Search scope bar, option toggles, visual filter tokens, and category chips (`SR-P0-02`, `SR-P1-02`).
    pub search_bar_bg: Color,
    pub search_scope_track_bg: Color,
    pub search_scope_active_bg: Color,
    pub search_scope_active_fg: Color,
    pub search_option_bg: Color,
    pub search_option_hover_bg: Color,
    pub search_option_active_bg: Color,
    pub search_option_active_fg: Color,
    pub search_option_active_border: Color,
    pub search_token_bg: Color,
    pub search_token_border: Color,
    pub search_token_fg: Color,
    pub search_token_close_hover_bg: Color,
    pub search_chip_bg: Color,
    pub search_chip_hover_bg: Color,
    pub search_chip_border: Color,
    pub search_chip_active_bg: Color,
    pub search_chip_active_fg: Color,
    pub search_chip_active_border: Color,

    /// Similar-results fallback banner colors (`SR-P1-03`).
    pub search_similar_bg: Color,
    pub search_similar_border: Color,
    pub search_similar_fg: Color,

    /// Quick Location & Command Palette Liquid Glass overlay colors (`SR-P2-03`).
    pub palette_surface_bg: Color,
    pub palette_border: Color,
    pub palette_input_bg: Color,
    pub palette_row_hover_bg: Color,
    pub palette_row_selected_bg: Color,
    pub palette_row_selected_fg: Color,
    pub palette_badge_bg: Color,
    pub palette_badge_fg: Color,
    pub palette_shortcut_bg: Color,
    pub palette_shortcut_border: Color,
    pub palette_shortcut_fg: Color,

    /// Operation error/info toasts & warning banners (`OP-P0-02`).
    pub toast_error_bg: Color,
    pub toast_error_border: Color,
    pub toast_error_fg: Color,
    pub toast_info_bg: Color,
    pub toast_info_border: Color,
    pub toast_info_fg: Color,

    /// Transfer pause / verify states (`OP-P1-01`).
    pub transfer_paused_bg: Color,
    pub transfer_paused_fg: Color,

    /// Properties & Hash verification card (`OP-P2-01`).
    pub hash_match_bg: Color,
    pub hash_match_fg: Color,
    pub hash_mismatch_bg: Color,
    pub hash_mismatch_fg: Color,
    pub props_card_bg: Color,
    pub props_card_border: Color,

    /// Dual-pane folder compare diff badges (`OP-P2-02`).
    pub diff_only_left_bg: Color,
    pub diff_only_left_fg: Color,
    pub diff_only_right_bg: Color,
    pub diff_only_right_fg: Color,
    pub diff_newer_bg: Color,
    pub diff_newer_fg: Color,
    pub diff_different_bg: Color,
    pub diff_different_fg: Color,

    /// Elevation / ACL takeover banner (`OP-P1-04`, `OP-P2-04`).
    pub acl_banner_bg: Color,
    pub acl_banner_border: Color,
    pub acl_banner_fg: Color,

    /// Syntax highlighting, Markdown & Hex inspector (`QL-P1-01`, `QL-P1-04`).
    pub syntax_keyword: Color,
    pub syntax_string: Color,
    pub syntax_comment: Color,
    pub syntax_number: Color,
    pub syntax_type: Color,
    pub syntax_func: Color,
    pub syntax_line_num: Color,
    pub md_quote_border: Color,
    pub md_code_bg: Color,
    pub hex_offset_fg: Color,
    pub hex_ascii_fg: Color,

    /// Photos Wall timeline scrubber, Media HUD & skeleton fill (`QL-P2-01`, `QL-P2-02`).
    pub timeline_scrubber_bg: Color,
    pub timeline_scrubber_fg: Color,
    pub media_hud_bg: Color,
    pub skeleton_bg: Color,
}

fn fs_v2_defaults(dark: bool, reduce_transparency: bool) -> FilesColors {
    let t = Color::TRANSPARENT;
    let mut base = FilesColors {
        shelf_bg: t, shelf_border: t, shelf_drag_bg: t, shelf_drag_border: t,
        shelf_badge_bg: t, shelf_action_bg: t, shelf_action_hover: t, shelf_item_hover_bg: t,
        drag_ghost_bg: t, drag_ghost_border: t, drag_ghost_badge_bg: t, content_bg: t,
        header_bg: t, hairline: t, column_divider: t, row_zebra_bg: t, row_hover_bg: t,
        row_selected_bg: t, row_selected_inactive_bg: t, grid_selected_border: t,
        grid_thumb_bg: t, marquee_fill: t, marquee_border: t, active_pane_border: t,
        inactive_pane_border: t, tab_strip_bg: t, tab_active_bg: t, tab_hover_bg: t,
        bottom_bar_bg: t, breadcrumb_hover_bg: t, status_pill_bg: t, input_well_bg: t,
        input_well_border: t, quick_look_surface_bg: t, quick_look_code_bg: t,
        quick_look_border: t, quick_look_pill_bg: t, modal_scrim: t, path_bar_bg: t,
        path_bar_hover_bg: t, path_bar_border: t, command_bar_bg: t, command_btn_hover_bg: t,
        command_primary_bg: t, command_primary_hover_bg: t, win_ctrl_fg: t,
        win_ctrl_fg_inactive: t, win_ctrl_hover_bg: t, win_ctrl_close_hover_bg: t,
        win_ctrl_close_hover_fg: t, transfer_track_bg: t, transfer_error_fg: t,
        destructive_fg: t, disk_bar_track: t, disk_bar_fill_normal: t, disk_bar_fill_warn: t,
        disk_bar_fill_high: t, icon_folder: t, icon_archive: t, icon_disk_image: t,
        icon_pdf: t, icon_word: t, icon_spreadsheet: t, icon_presentation: t,
        icon_markdown: t, icon_text: t, icon_config: t, icon_code: t, icon_web: t,
        icon_script: t, icon_database: t, icon_font: t, icon_vector: t, icon_image: t,
        icon_audio: t, icon_video: t, icon_document: t, icon_executable: t,
        icon_installer: t, icon_shortcut: t, icon_book: t,
        cloud_online_fg: t, cloud_pinned_fg: t, cloud_syncing_fg: t, cloud_error_fg: t,
        vcs_modified_fg: t, vcs_added_fg: t, vcs_untracked_fg: t, vcs_conflict_fg: t,
        vcs_deleted_fg: t, vcs_pill_bg: t, tag_red: t, tag_orange: t, tag_yellow: t,
        tag_green: t, tag_blue: t, tag_purple: t, tag_gray: t, offline_banner_bg: t,
        offline_banner_border: t, offline_banner_fg: t, offline_banner_btn_bg: t,
        offline_banner_btn_hover_bg: t, archive_writable_badge_bg: t,
        archive_writable_badge_fg: t,
        search_match_bg: t, search_match_fg: t, search_match_selected_bg: t,
        search_match_selected_fg: t, search_bar_bg: t, search_scope_track_bg: t,
        search_scope_active_bg: t, search_scope_active_fg: t, search_option_bg: t,
        search_option_hover_bg: t, search_option_active_bg: t, search_option_active_fg: t,
        search_option_active_border: t, search_token_bg: t, search_token_border: t,
        search_token_fg: t, search_token_close_hover_bg: t, search_chip_bg: t,
        search_chip_hover_bg: t, search_chip_border: t, search_chip_active_bg: t,
        search_chip_active_fg: t, search_chip_active_border: t, search_similar_bg: t,
        search_similar_border: t, search_similar_fg: t, palette_surface_bg: t,
        palette_border: t, palette_input_bg: t, palette_row_hover_bg: t,
        palette_row_selected_bg: t, palette_row_selected_fg: t, palette_badge_bg: t,
        palette_badge_fg: t, palette_shortcut_bg: t, palette_shortcut_border: t,
        palette_shortcut_fg: t, toast_error_bg: t, toast_error_border: t, toast_error_fg: t,
        toast_info_bg: t, toast_info_border: t, toast_info_fg: t, transfer_paused_bg: t,
        transfer_paused_fg: t, hash_match_bg: t, hash_match_fg: t, hash_mismatch_bg: t,
        hash_mismatch_fg: t, props_card_bg: t, props_card_border: t, diff_only_left_bg: t,
        diff_only_left_fg: t, diff_only_right_bg: t, diff_only_right_fg: t, diff_newer_bg: t,
        diff_newer_fg: t, diff_different_bg: t, diff_different_fg: t, acl_banner_bg: t,
        acl_banner_border: t, acl_banner_fg: t, syntax_keyword: t, syntax_string: t,
        syntax_comment: t, syntax_number: t, syntax_type: t, syntax_func: t, syntax_line_num: t,
        md_quote_border: t, md_code_bg: t, hex_offset_fg: t, hex_ascii_fg: t,
        timeline_scrubber_bg: t, timeline_scrubber_fg: t, media_hud_bg: t, skeleton_bg: t,
    };
    if dark {
        base.cloud_online_fg = srgb_rgba(56, 189, 248, 0.95);
        base.cloud_pinned_fg = srgb_rgba(74, 222, 128, 0.96);
        base.cloud_syncing_fg = srgb_rgba(64, 156, 255, 0.96);
        base.cloud_error_fg = srgb_rgba(255, 69, 58, 0.98);
        base.vcs_modified_fg = srgb_rgba(251, 191, 36, 1.0);
        base.vcs_added_fg = srgb_rgba(74, 222, 128, 1.0);
        base.vcs_untracked_fg = srgb_rgba(148, 163, 184, 0.95);
        base.vcs_conflict_fg = srgb_rgba(255, 69, 58, 1.0);
        base.vcs_deleted_fg = srgb_rgba(248, 113, 113, 0.92);
        base.vcs_pill_bg = srgb_rgba(255, 255, 255, if reduce_transparency { 0.14 } else { 0.10 });
        base.tag_red = srgb_rgba(255, 69, 58, 1.0);
        base.tag_orange = srgb_rgba(255, 159, 10, 1.0);
        base.tag_yellow = srgb_rgba(255, 214, 10, 1.0);
        base.tag_green = srgb_rgba(48, 209, 88, 1.0);
        base.tag_blue = srgb_rgba(10, 132, 255, 1.0);
        base.tag_purple = srgb_rgba(191, 90, 242, 1.0);
        base.tag_gray = srgb_rgba(152, 152, 157, 1.0);
        base.offline_banner_bg = if reduce_transparency {
            srgb_rgba(66, 46, 22, 1.0)
        } else {
            srgb_rgba(255, 159, 10, 0.18)
        };
        base.offline_banner_border = srgb_rgba(255, 159, 10, if reduce_transparency { 0.46 } else { 0.34 });
        base.offline_banner_fg = srgb_rgba(253, 224, 71, 0.96);
        base.offline_banner_btn_bg = srgb_rgba(255, 159, 10, if reduce_transparency { 0.28 } else { 0.22 });
        base.offline_banner_btn_hover_bg = srgb_rgba(255, 159, 10, if reduce_transparency { 0.38 } else { 0.32 });
        base.archive_writable_badge_bg = srgb_rgba(48, 209, 88, if reduce_transparency { 0.24 } else { 0.18 });
        base.archive_writable_badge_fg = srgb_rgba(74, 222, 128, 1.0);
    } else {
        base.cloud_online_fg = srgb_rgba(2, 132, 199, 0.92);
        base.cloud_pinned_fg = srgb_rgba(22, 163, 74, 0.96);
        base.cloud_syncing_fg = srgb_rgba(0, 122, 255, 0.94);
        base.cloud_error_fg = srgb_rgba(220, 38, 38, 0.96);
        base.vcs_modified_fg = srgb_rgba(217, 119, 6, 1.0);
        base.vcs_added_fg = srgb_rgba(22, 163, 74, 1.0);
        base.vcs_untracked_fg = srgb_rgba(100, 116, 139, 0.94);
        base.vcs_conflict_fg = srgb_rgba(220, 38, 38, 1.0);
        base.vcs_deleted_fg = srgb_rgba(185, 28, 28, 0.90);
        base.vcs_pill_bg = srgb_rgba(15, 23, 42, if reduce_transparency { 0.09 } else { 0.06 });
        base.tag_red = srgb_rgba(255, 59, 48, 1.0);
        base.tag_orange = srgb_rgba(255, 149, 0, 1.0);
        base.tag_yellow = srgb_rgba(255, 204, 0, 1.0);
        base.tag_green = srgb_rgba(52, 199, 89, 1.0);
        base.tag_blue = srgb_rgba(0, 122, 255, 1.0);
        base.tag_purple = srgb_rgba(175, 82, 222, 1.0);
        base.tag_gray = srgb_rgba(142, 142, 147, 1.0);
        base.offline_banner_bg = if reduce_transparency {
            srgb_rgba(254, 243, 199, 1.0)
        } else {
            srgb_rgba(245, 158, 11, 0.14)
        };
        base.offline_banner_border = srgb_rgba(217, 119, 6, if reduce_transparency { 0.42 } else { 0.30 });
        base.offline_banner_fg = srgb_rgba(146, 64, 14, 1.0);
        base.offline_banner_btn_bg = srgb_rgba(217, 119, 6, if reduce_transparency { 0.22 } else { 0.16 });
        base.offline_banner_btn_hover_bg = srgb_rgba(217, 119, 6, if reduce_transparency { 0.32 } else { 0.24 });
        base.archive_writable_badge_bg = srgb_rgba(22, 163, 74, if reduce_transparency { 0.20 } else { 0.14 });
        base.archive_writable_badge_fg = srgb_rgba(21, 128, 61, 1.0);
    }
    apply_search_v2_colors(&mut base, dark, reduce_transparency);
    apply_ops_v3_colors(&mut base, dark, reduce_transparency);
    apply_ql_v4_colors(&mut base, dark, reduce_transparency);
    base
}

fn apply_ql_v4_colors(base: &mut FilesColors, dark: bool, rt: bool) {
    if dark {
        base.syntax_keyword = srgb_rgba(252, 95, 163, 1.0);
        base.syntax_string = srgb_rgba(252, 106, 93, 1.0);
        base.syntax_comment = srgb_rgba(128, 140, 152, 1.0);
        base.syntax_number = srgb_rgba(208, 191, 105, 1.0);
        base.syntax_type = srgb_rgba(93, 216, 255, 1.0);
        base.syntax_func = srgb_rgba(161, 103, 230, 1.0);
        base.syntax_line_num = srgb_rgba(142, 147, 158, if rt { 0.86 } else { 0.65 });
        base.md_quote_border = srgb_rgba(64, 156, 255, if rt { 0.88 } else { 0.72 });
        base.md_code_bg = if rt { srgb_rgba(24, 26, 33, 1.0) } else { srgb_rgba(0, 0, 0, 0.30) };
        base.hex_offset_fg = srgb_rgba(100, 210, 255, 0.94);
        base.hex_ascii_fg = srgb_rgba(134, 239, 172, 0.94);
        base.timeline_scrubber_bg = if rt { srgb_rgba(38, 40, 48, 0.98) } else { srgb_rgba(30, 32, 40, 0.78) };
        base.timeline_scrubber_fg = srgb_rgba(235, 238, 245, 0.92);
        base.media_hud_bg = if rt { srgb_rgba(28, 30, 38, 0.98) } else { srgb_rgba(24, 26, 34, 0.80) };
        base.skeleton_bg = srgb_rgba(255, 255, 255, if rt { 0.12 } else { 0.07 });
    } else {
        base.syntax_keyword = srgb_rgba(173, 61, 164, 1.0);
        base.syntax_string = srgb_rgba(209, 47, 27, 1.0);
        base.syntax_comment = srgb_rgba(112, 127, 140, 1.0);
        base.syntax_number = srgb_rgba(39, 42, 216, 1.0);
        base.syntax_type = srgb_rgba(11, 79, 121, 1.0);
        base.syntax_func = srgb_rgba(62, 128, 135, 1.0);
        base.syntax_line_num = srgb_rgba(100, 116, 139, if rt { 0.86 } else { 0.68 });
        base.md_quote_border = srgb_rgba(0, 122, 255, if rt { 0.82 } else { 0.65 });
        base.md_code_bg = if rt { srgb_rgba(238, 241, 247, 1.0) } else { srgb_rgba(15, 23, 42, 0.05) };
        base.hex_offset_fg = srgb_rgba(2, 106, 167, 0.94);
        base.hex_ascii_fg = srgb_rgba(21, 128, 61, 0.94);
        base.timeline_scrubber_bg = if rt { srgb_rgba(242, 244, 248, 0.98) } else { srgb_rgba(252, 253, 255, 0.82) };
        base.timeline_scrubber_fg = srgb_rgba(30, 41, 59, 0.92);
        base.media_hud_bg = if rt { srgb_rgba(246, 248, 252, 0.98) } else { srgb_rgba(252, 253, 255, 0.84) };
        base.skeleton_bg = srgb_rgba(15, 23, 42, if rt { 0.09 } else { 0.055 });
    }
}

fn apply_ops_v3_colors(base: &mut FilesColors, dark: bool, rt: bool) {
    if dark {
        apply_ops_v3_dark(base, rt);
    } else {
        apply_ops_v3_light(base, rt);
    }
}

fn apply_ops_v3_dark(base: &mut FilesColors, rt: bool) {
    base.toast_error_bg = if rt { srgb_rgba(68, 28, 30, 1.0) } else { srgb_rgba(56, 22, 26, 0.88) };
    base.toast_error_border = srgb_rgba(255, 69, 58, if rt { 0.62 } else { 0.42 });
    base.toast_error_fg = srgb_rgba(255, 138, 128, 1.0);
    base.toast_info_bg = if rt { srgb_rgba(32, 42, 58, 1.0) } else { srgb_rgba(28, 36, 52, 0.88) };
    base.toast_info_border = srgb_rgba(64, 156, 255, if rt { 0.56 } else { 0.36 });
    base.toast_info_fg = srgb_rgba(147, 197, 253, 1.0);

    base.transfer_paused_bg = srgb_rgba(255, 159, 10, if rt { 0.28 } else { 0.20 });
    base.transfer_paused_fg = srgb_rgba(253, 211, 106, 1.0);

    base.hash_match_bg = srgb_rgba(48, 209, 88, if rt { 0.28 } else { 0.20 });
    base.hash_match_fg = srgb_rgba(110, 231, 143, 1.0);
    base.hash_mismatch_bg = srgb_rgba(255, 69, 58, if rt { 0.30 } else { 0.22 });
    base.hash_mismatch_fg = srgb_rgba(255, 128, 120, 1.0);
    base.props_card_bg = if rt { srgb_rgba(42, 44, 54, 1.0) } else { srgb_rgba(255, 255, 255, 0.055) };
    base.props_card_border = srgb_rgba(255, 255, 255, if rt { 0.20 } else { 0.11 });

    base.diff_only_left_bg = srgb_rgba(10, 132, 255, if rt { 0.30 } else { 0.22 });
    base.diff_only_left_fg = srgb_rgba(128, 200, 255, 1.0);
    base.diff_only_right_bg = srgb_rgba(191, 90, 242, if rt { 0.30 } else { 0.22 });
    base.diff_only_right_fg = srgb_rgba(221, 160, 255, 1.0);
    base.diff_newer_bg = srgb_rgba(48, 209, 88, if rt { 0.28 } else { 0.20 });
    base.diff_newer_fg = srgb_rgba(110, 231, 143, 1.0);
    base.diff_different_bg = srgb_rgba(255, 159, 10, if rt { 0.30 } else { 0.22 });
    base.diff_different_fg = srgb_rgba(255, 208, 112, 1.0);

    base.acl_banner_bg = if rt { srgb_rgba(64, 46, 24, 1.0) } else { srgb_rgba(255, 159, 10, 0.16) };
    base.acl_banner_border = srgb_rgba(255, 179, 64, if rt { 0.56 } else { 0.36 });
    base.acl_banner_fg = srgb_rgba(255, 214, 122, 1.0);
}

fn apply_ops_v3_light(base: &mut FilesColors, rt: bool) {
    base.toast_error_bg = if rt { srgb_rgba(254, 242, 242, 1.0) } else { srgb_rgba(255, 245, 245, 0.92) };
    base.toast_error_border = srgb_rgba(220, 38, 38, if rt { 0.48 } else { 0.32 });
    base.toast_error_fg = srgb_rgba(185, 28, 28, 1.0);
    base.toast_info_bg = if rt { srgb_rgba(239, 246, 255, 1.0) } else { srgb_rgba(244, 249, 255, 0.92) };
    base.toast_info_border = srgb_rgba(0, 122, 255, if rt { 0.44 } else { 0.28 });
    base.toast_info_fg = srgb_rgba(0, 82, 196, 1.0);

    base.transfer_paused_bg = srgb_rgba(245, 158, 11, if rt { 0.22 } else { 0.15 });
    base.transfer_paused_fg = srgb_rgba(146, 64, 14, 1.0);

    base.hash_match_bg = srgb_rgba(22, 163, 74, if rt { 0.20 } else { 0.14 });
    base.hash_match_fg = srgb_rgba(21, 128, 61, 1.0);
    base.hash_mismatch_bg = srgb_rgba(220, 38, 38, if rt { 0.20 } else { 0.14 });
    base.hash_mismatch_fg = srgb_rgba(185, 28, 28, 1.0);
    base.props_card_bg = if rt { srgb_rgba(245, 247, 251, 1.0) } else { srgb_rgba(15, 23, 42, 0.035) };
    base.props_card_border = srgb_rgba(15, 23, 42, if rt { 0.16 } else { 0.085 });

    base.diff_only_left_bg = srgb_rgba(0, 122, 255, if rt { 0.20 } else { 0.13 });
    base.diff_only_left_fg = srgb_rgba(0, 82, 196, 1.0);
    base.diff_only_right_bg = srgb_rgba(147, 51, 234, if rt { 0.20 } else { 0.13 });
    base.diff_only_right_fg = srgb_rgba(126, 34, 206, 1.0);
    base.diff_newer_bg = srgb_rgba(22, 163, 74, if rt { 0.20 } else { 0.13 });
    base.diff_newer_fg = srgb_rgba(21, 128, 61, 1.0);
    base.diff_different_bg = srgb_rgba(217, 119, 6, if rt { 0.22 } else { 0.14 });
    base.diff_different_fg = srgb_rgba(146, 64, 14, 1.0);

    base.acl_banner_bg = if rt { srgb_rgba(254, 243, 199, 1.0) } else { srgb_rgba(245, 158, 11, 0.13) };
    base.acl_banner_border = srgb_rgba(217, 119, 6, if rt { 0.46 } else { 0.30 });
    base.acl_banner_fg = srgb_rgba(146, 64, 14, 1.0);
}

fn apply_search_v2_colors(base: &mut FilesColors, dark: bool, rt: bool) {
    if dark {
        apply_search_v2_dark(base, rt);
    } else {
        apply_search_v2_light(base, rt);
    }
}

fn apply_search_v2_dark(base: &mut FilesColors, rt: bool) {
    base.search_match_bg = srgb_rgba(10, 132, 255, if rt { 0.34 } else { 0.25 });
    base.search_match_fg = srgb_rgba(125, 198, 255, 1.0);
    base.search_match_selected_bg = srgb_rgba(255, 255, 255, if rt { 0.32 } else { 0.26 });
    base.search_match_selected_fg = Color::WHITE;

    base.search_bar_bg = if rt {
        srgb_rgba(33, 35, 42, 1.0)
    } else {
        srgb_rgba(30, 32, 40, 0.82)
    };
    base.search_scope_track_bg = if rt {
        srgb_rgba(44, 46, 56, 1.0)
    } else {
        srgb_rgba(255, 255, 255, 0.075)
    };
    base.search_scope_active_bg = if rt {
        srgb_rgba(10, 132, 255, 0.96)
    } else {
        srgb_rgba(10, 132, 255, 0.88)
    };
    base.search_scope_active_fg = Color::WHITE;

    base.search_option_bg = srgb_rgba(255, 255, 255, if rt { 0.11 } else { 0.07 });
    base.search_option_hover_bg = srgb_rgba(255, 255, 255, if rt { 0.18 } else { 0.13 });
    base.search_option_active_bg = srgb_rgba(10, 132, 255, if rt { 0.34 } else { 0.26 });
    base.search_option_active_fg = srgb_rgba(128, 200, 255, 1.0);
    base.search_option_active_border = srgb_rgba(64, 156, 255, if rt { 0.78 } else { 0.54 });

    base.search_token_bg = srgb_rgba(10, 132, 255, if rt { 0.28 } else { 0.20 });
    base.search_token_border = srgb_rgba(64, 156, 255, if rt { 0.62 } else { 0.42 });
    base.search_token_fg = srgb_rgba(162, 214, 255, 1.0);
    base.search_token_close_hover_bg = srgb_rgba(255, 255, 255, if rt { 0.24 } else { 0.18 });

    base.search_chip_bg = if rt {
        srgb_rgba(44, 46, 56, 1.0)
    } else {
        srgb_rgba(255, 255, 255, 0.065)
    };
    base.search_chip_hover_bg = srgb_rgba(255, 255, 255, if rt { 0.16 } else { 0.12 });
    base.search_chip_border = srgb_rgba(255, 255, 255, if rt { 0.22 } else { 0.11 });
    base.search_chip_active_bg = srgb_rgba(10, 132, 255, if rt { 0.96 } else { 0.90 });
    base.search_chip_active_fg = Color::WHITE;
    base.search_chip_active_border = srgb_rgba(64, 156, 255, if rt { 1.0 } else { 0.86 });

    base.search_similar_bg = if rt {
        srgb_rgba(58, 46, 24, 1.0)
    } else {
        srgb_rgba(255, 159, 10, 0.16)
    };
    base.search_similar_border = srgb_rgba(255, 179, 64, if rt { 0.56 } else { 0.36 });
    base.search_similar_fg = srgb_rgba(255, 212, 121, 0.98);

    base.palette_surface_bg = if rt {
        srgb_rgba(36, 38, 46, 1.0)
    } else {
        srgb_rgba(34, 36, 46, 0.88)
    };
    base.palette_border = srgb_rgba(255, 255, 255, if rt { 0.26 } else { 0.16 });
    base.palette_input_bg = if rt {
        srgb_rgba(46, 48, 58, 1.0)
    } else {
        srgb_rgba(255, 255, 255, 0.08)
    };
    base.palette_row_hover_bg = srgb_rgba(255, 255, 255, if rt { 0.12 } else { 0.085 });
    base.palette_row_selected_bg = srgb_rgba(10, 132, 255, if rt { 0.96 } else { 0.90 });
    base.palette_row_selected_fg = Color::WHITE;
    base.palette_badge_bg = srgb_rgba(255, 255, 255, if rt { 0.16 } else { 0.11 });
    base.palette_badge_fg = srgb_rgba(209, 213, 219, 0.95);
    base.palette_shortcut_bg = srgb_rgba(255, 255, 255, if rt { 0.14 } else { 0.09 });
    base.palette_shortcut_border = srgb_rgba(255, 255, 255, if rt { 0.24 } else { 0.16 });
    base.palette_shortcut_fg = srgb_rgba(229, 231, 235, 0.92);
}

fn apply_search_v2_light(base: &mut FilesColors, rt: bool) {
    base.search_match_bg = srgb_rgba(0, 122, 255, if rt { 0.20 } else { 0.14 });
    base.search_match_fg = srgb_rgba(0, 82, 196, 1.0);
    base.search_match_selected_bg = srgb_rgba(255, 255, 255, if rt { 0.30 } else { 0.24 });
    base.search_match_selected_fg = Color::WHITE;

    base.search_bar_bg = if rt {
        srgb_rgba(244, 246, 250, 1.0)
    } else {
        srgb_rgba(248, 249, 253, 0.80)
    };
    base.search_scope_track_bg = if rt {
        srgb_rgba(232, 235, 242, 1.0)
    } else {
        srgb_rgba(15, 23, 42, 0.055)
    };
    base.search_scope_active_bg = if rt {
        srgb_rgba(0, 122, 255, 0.96)
    } else {
        srgb_rgba(0, 122, 255, 0.90)
    };
    base.search_scope_active_fg = Color::WHITE;

    base.search_option_bg = srgb_rgba(15, 23, 42, if rt { 0.08 } else { 0.05 });
    base.search_option_hover_bg = srgb_rgba(15, 23, 42, if rt { 0.14 } else { 0.09 });
    base.search_option_active_bg = srgb_rgba(0, 122, 255, if rt { 0.20 } else { 0.14 });
    base.search_option_active_fg = srgb_rgba(0, 88, 204, 1.0);
    base.search_option_active_border = srgb_rgba(0, 122, 255, if rt { 0.65 } else { 0.42 });

    base.search_token_bg = srgb_rgba(0, 122, 255, if rt { 0.18 } else { 0.12 });
    base.search_token_border = srgb_rgba(0, 122, 255, if rt { 0.48 } else { 0.30 });
    base.search_token_fg = srgb_rgba(0, 82, 196, 1.0);
    base.search_token_close_hover_bg = srgb_rgba(0, 122, 255, if rt { 0.26 } else { 0.18 });

    base.search_chip_bg = if rt {
        srgb_rgba(255, 255, 255, 1.0)
    } else {
        srgb_rgba(15, 23, 42, 0.045)
    };
    base.search_chip_hover_bg = srgb_rgba(15, 23, 42, if rt { 0.11 } else { 0.08 });
    base.search_chip_border = srgb_rgba(15, 23, 42, if rt { 0.20 } else { 0.09 });
    base.search_chip_active_bg = srgb_rgba(0, 122, 255, if rt { 0.96 } else { 0.90 });
    base.search_chip_active_fg = Color::WHITE;
    base.search_chip_active_border = srgb_rgba(0, 102, 224, if rt { 1.0 } else { 0.86 });

    base.search_similar_bg = if rt {
        srgb_rgba(254, 243, 199, 1.0)
    } else {
        srgb_rgba(245, 158, 11, 0.13)
    };
    base.search_similar_border = srgb_rgba(217, 119, 6, if rt { 0.48 } else { 0.32 });
    base.search_similar_fg = srgb_rgba(146, 64, 14, 1.0);

    base.palette_surface_bg = if rt {
        srgb_rgba(250, 251, 254, 1.0)
    } else {
        srgb_rgba(252, 253, 255, 0.90)
    };
    base.palette_border = srgb_rgba(15, 23, 42, if rt { 0.24 } else { 0.13 });
    base.palette_input_bg = if rt {
        srgb_rgba(241, 244, 249, 1.0)
    } else {
        srgb_rgba(15, 23, 42, 0.05)
    };
    base.palette_row_hover_bg = srgb_rgba(15, 23, 42, if rt { 0.09 } else { 0.06 });
    base.palette_row_selected_bg = srgb_rgba(0, 122, 255, if rt { 0.96 } else { 0.92 });
    base.palette_row_selected_fg = Color::WHITE;
    base.palette_badge_bg = srgb_rgba(15, 23, 42, if rt { 0.10 } else { 0.065 });
    base.palette_badge_fg = srgb_rgba(51, 65, 85, 0.95);
    base.palette_shortcut_bg = srgb_rgba(15, 23, 42, if rt { 0.09 } else { 0.055 });
    base.palette_shortcut_border = srgb_rgba(15, 23, 42, if rt { 0.20 } else { 0.12 });
    base.palette_shortcut_fg = srgb_rgba(51, 65, 85, 0.92);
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
        ..fs_v2_defaults(false, reduce_transparency)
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
        ..fs_v2_defaults(true, reduce_transparency)
    }
}
