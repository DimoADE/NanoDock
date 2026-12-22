//! NanoIsland v2 Page 1: File Drop Shelf & Rich Clipboard History.
//!
//! Pure declarative Rune UI aligned with `shell-island-core::shelf` snapshots and actions,
//! featuring NanoArchive / NanoFiles / NanoShot ecosystem bridges.

use std::time::Duration;

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, TextStyle, Tx, col, el, icon, row, spacer, text};
use shell_island_core::{
    ClipboardItem, ClipboardKind, IslandAction, ShelfAction, ShelfClipSnapshot, ShelfFileEntry,
    ShelfSubTab,
};

use crate::colors::IslandPalette;
use crate::island::state::NanoIslandState;

const MAX_VISIBLE_SHELF_SLOTS: usize = 4;
const MAX_VISIBLE_CLIP_ROWS: usize = 4;

fn format_file_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.1} GB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MB", b / MIB)
    } else if b >= KIB {
        format!("{:.0} KB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn dispatch_shelf(state: &mut NanoIslandState, tx: &mut Tx, action: ShelfAction) {
    state.dispatch_hub_action(IslandAction::Shelf(action));
    tx.wake_after(Duration::ZERO);
}

fn render_subtab_chip(
    key: &'static str,
    label: String,
    glyph: &'static Icon,
    active: bool,
    tab: ShelfSubTab,
    palette: &IslandPalette,
) -> El {
    let fg = if active { palette.text_primary } else { palette.text_secondary };
    let bg = if active { palette.chip_active_bg } else { palette.card_subtle_bg };
    let glyph_fg = if active { palette.accent_hud } else { palette.text_muted };
    row()
        .key(key)
        .role("tab")
        .label(label.clone())
        .px(8.0)
        .py(4.0)
        .gap(5.0)
        .radius(9.0)
        .fill(bg)
        .hover(palette.pill_button_hover)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_shelf(state, tx, ShelfAction::SwitchTab(tab));
        })
        .child(icon(glyph, 12.0).color(glyph_fg))
        .child(
            text(label)
                .font(TextStyle::new(11.0, if active { 640.0 } else { 520.0 }).tabular_nums())
                .color(fg),
        )
}

fn render_pill_action(
    key: impl Into<String>,
    label: &'static str,
    glyph: &'static Icon,
    tint: Color,
    compact: bool,
    palette: &IslandPalette,
    action: ShelfAction,
) -> El {
    let (px, py, gap, radius, icon_sz) = if compact {
        (5.0, 2.0, 3.0, 6.0, 10.5)
    } else {
        (7.0, 3.5, 4.0, 8.0, 11.5)
    };
    row()
        .key(key)
        .role("button")
        .label(label)
        .px(px)
        .py(py)
        .gap(gap)
        .radius(radius)
        .fill(palette.pill_button_bg)
        .hover(palette.pill_button_hover)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_shelf(state, tx, action.clone());
        })
        .child(icon(glyph, icon_sz).color(tint))
        .child(
            text(label)
                .font(TextStyle::new(10.5, 560.0))
                .color(palette.text_secondary),
        )
}

fn render_icon_btn(
    key: String,
    label: &'static str,
    glyph: &'static Icon,
    colors: [Color; 3],
    size: f32,
    action: ShelfAction,
) -> El {
    let [icon_fg, bg, hover_bg] = colors;
    el().key(key)
        .role("button")
        .label(label)
        .size(size, size)
        .radius((size * 0.35).max(6.0))
        .fill(bg)
        .hover(hover_bg)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_shelf(state, tx, action.clone());
        })
        .child(icon(glyph, 10.5).color(icon_fg))
}

fn render_top_bar(snap: &ShelfClipSnapshot, palette: &IslandPalette) -> El {
    let is_shelf = snap.active_tab == ShelfSubTab::Shelf;
    let mut actions = row().key("island-shelf-quick-actions").gap(4.0).center_y();
    if is_shelf {
        actions = actions
            .child(render_pill_action(
                "island-shelf-pack-zip",
                "打包 ZIP",
                &MacIcon::ARCHIVE_COMPRESS,
                palette.accent_hud,
                false,
                palette,
                ShelfAction::PackFilesArchive {
                    format: "zip".to_owned(),
                },
            ))
            .child(render_pill_action(
                "island-shelf-sync-nanofiles",
                "同步 NanoFiles",
                &MacIcon::SHARE,
                palette.accent_network_up,
                false,
                palette,
                ShelfAction::SyncToNanoFilesShelf,
            ))
            .child(render_pill_action(
                "island-shelf-clear-files",
                "清空",
                &MacIcon::TRASH,
                palette.accent_danger,
                false,
                palette,
                ShelfAction::ClearFiles,
            ));
    } else {
        actions = actions.child(render_pill_action(
            "island-clip-clear-unpinned",
            "清空未固定",
            &MacIcon::BROOM_CLEAN,
            palette.accent_warning,
            false,
            palette,
            ShelfAction::ClearUnpinnedClips,
        ));
    }

    row()
        .key("island-shelf-top-bar")
        .w_full()
        .gap(6.0)
        .center_y()
        .child(render_subtab_chip(
            "island-shelf-tab-files",
            format!("置物架 ({})", snap.files.len()),
            &MacIcon::SHELF_TRAY,
            is_shelf,
            ShelfSubTab::Shelf,
            palette,
        ))
        .child(render_subtab_chip(
            "island-shelf-tab-clip",
            format!("剪贴板 ({})", snap.clipboard_items.len()),
            &MacIcon::CLIPBOARD_TEXT,
            !is_shelf,
            ShelfSubTab::Clipboard,
            palette,
        ))
        .child(spacer())
        .child(actions)
}

fn shelf_entry_icon(entry: &ShelfFileEntry, palette: &IslandPalette) -> (&'static Icon, Color) {
    if entry.is_dir {
        (&MacIcon::FOLDER, palette.accent_mail)
    } else if entry.is_image {
        (&MacIcon::PHOTO, palette.accent_health)
    } else {
        (&MacIcon::DOC, palette.text_secondary)
    }
}

fn render_shelf_card_header(idx: usize, entry: &ShelfFileEntry, palette: &IslandPalette) -> El {
    let (glyph, icon_color) = shelf_entry_icon(entry, palette);
    let badge_text = if entry.is_image {
        Some("图片".to_owned())
    } else if !entry.extension.trim().is_empty() {
        Some(entry.extension.trim().to_ascii_uppercase())
    } else {
        None
    };

    let mut top = row().w_full().gap(4.0).center_y().child(
        el().size(22.0, 22.0)
            .radius(7.0)
            .fill(icon_color.alpha(0.16))
            .center()
            .child(icon(glyph, 12.5).color(icon_color)),
    );
    if let Some(tag) = badge_text {
        top = top.child(
            el().px(4.5).py(1.5).radius(5.0).fill(palette.pill_button_bg).child(
                text(tag)
                    .font(TextStyle::new(10.5, 600.0))
                    .color(palette.text_muted),
            ),
        );
    }
    top.child(spacer()).child(render_icon_btn(
        format!("island-shelf-remove-{idx}"),
        "移除暂存（不删源文件）",
        &MacIcon::XMARK,
        [palette.text_muted, Color::TRANSPARENT, palette.accent_danger.alpha(0.22)],
        18.0,
        ShelfAction::RemoveFile(entry.id.clone()),
    ))
}

fn render_shelf_card_actions(idx: usize, entry: &ShelfFileEntry, palette: &IslandPalette) -> El {
    let id = entry.id.clone();
    let mut actions = row().w_full().gap(3.0).center_y().child(render_pill_action(
        format!("island-shelf-reveal-{idx}"),
        "定位",
        &MacIcon::FOLDER,
        palette.accent_mail,
        true,
        palette,
        ShelfAction::RevealInNanoFiles(id.clone()),
    ));
    if entry.is_image {
        actions = actions
            .child(render_pill_action(
                format!("island-shelf-ocr-{idx}"),
                "OCR",
                &MacIcon::OCR_TEXT_VIEWFINDER,
                palette.accent_ai,
                true,
                palette,
                ShelfAction::OcrExtractText {
                    path_or_clip_id: id.clone(),
                },
            ))
            .child(render_pill_action(
                format!("island-shelf-pin-img-{idx}"),
                "贴图",
                &MacIcon::PIN,
                palette.accent_health,
                true,
                palette,
                ShelfAction::PinImageToDesktop {
                    path_or_clip_id: id,
                },
            ));
    }
    actions
}

fn render_shelf_file_card(idx: usize, entry: &ShelfFileEntry, palette: &IslandPalette) -> El {
    let open_id = entry.id.clone();
    let size_text = if entry.is_dir {
        "文件夹".to_owned()
    } else {
        format_file_size(entry.size_bytes)
    };
    let open_area = col()
        .key(format!("island-shelf-open-{idx}"))
        .role("button")
        .label(format!("打开 {}", entry.display_name))
        .w_full()
        .gap(2.0)
        .px(2.0)
        .py(2.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_shelf(state, tx, ShelfAction::OpenFile(open_id.clone()));
        })
        .child(
            text(entry.display_name.clone())
                .font(TextStyle::new(11.0, 620.0))
                .color(palette.text_primary)
                .truncate(),
        )
        .child(
            text(size_text)
                .font(TextStyle::new(10.5, 480.0).tabular_nums())
                .color(palette.text_muted)
                .truncate(),
        );

    col()
        .key(format!("island-shelf-card-{idx}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .padding(7.0)
        .gap(5.0)
        .radius(11.0)
        .continuous_corners()
        .fill(palette.card_subtle_bg)
        .border(0.75, palette.surface_border)
        .child(render_shelf_card_header(idx, entry, palette))
        .child(open_area)
        .child(render_shelf_card_actions(idx, entry, palette))
}

fn render_empty_state(
    key: &'static str,
    glyph: &'static Icon,
    title: &'static str,
    subtitle: Option<&'static str>,
    palette: &IslandPalette,
) -> El {
    let mut box_el = col()
        .key(key)
        .w_full()
        .grow(1.0)
        .padding(12.0)
        .gap(5.0)
        .radius(12.0)
        .continuous_corners()
        .fill(palette.card_subtle_bg)
        .border(0.75, palette.surface_border)
        .center()
        .child(icon(glyph, 19.0).color(palette.text_muted))
        .child(
            text(title)
                .font(TextStyle::new(11.5, 600.0))
                .color(palette.text_secondary),
        );
    if let Some(sub) = subtitle {
        box_el = box_el.child(
            text(sub)
                .font(TextStyle::new(10.5, 460.0))
                .color(palette.text_muted)
                .truncate(),
        );
    }
    box_el
}

fn render_shelf_view(snap: &ShelfClipSnapshot, palette: &IslandPalette) -> El {
    if snap.files.is_empty() {
        return render_empty_state(
            "island-shelf-empty",
            &MacIcon::SHELF_TRAY,
            "将文件拖入灵动岛即可暂存",
            Some("移除暂存不会删除源文件，支持打包 ZIP 与图片 OCR"),
            palette,
        );
    }

    let mut slots = row().key("island-shelf-slots").w_full().grow(1.0).gap(6.0);
    for (idx, entry) in snap.files.iter().take(MAX_VISIBLE_SHELF_SLOTS).enumerate() {
        slots = slots.child(render_shelf_file_card(idx, entry, palette));
    }
    if snap.files.len() > MAX_VISIBLE_SHELF_SLOTS {
        let extra = snap.files.len() - MAX_VISIBLE_SHELF_SLOTS;
        slots = slots.child(
            col()
                .key("island-shelf-overflow-badge")
                .w(42.0)
                .radius(11.0)
                .continuous_corners()
                .fill(palette.card_subtle_bg)
                .border(0.75, palette.surface_border)
                .center()
                .child(
                    text(format!("+{extra}"))
                        .font(TextStyle::new(12.0, 660.0).tabular_nums())
                        .color(palette.text_secondary),
                ),
        );
    }
    slots
}

fn render_clip_trailing(idx: usize, item: &ClipboardItem, palette: &IslandPalette) -> El {
    let mut trailing = row().gap(3.0).center_y();
    if item.kind == ClipboardKind::ImageThumb {
        trailing = trailing
            .child(render_pill_action(
                format!("island-clip-ocr-{idx}"),
                "OCR",
                &MacIcon::OCR_TEXT_VIEWFINDER,
                palette.accent_ai,
                true,
                palette,
                ShelfAction::OcrExtractText {
                    path_or_clip_id: item.id.clone(),
                },
            ))
            .child(render_pill_action(
                format!("island-clip-pin-img-{idx}"),
                "贴图",
                &MacIcon::PIN,
                palette.accent_health,
                true,
                palette,
                ShelfAction::PinImageToDesktop {
                    path_or_clip_id: item.id.clone(),
                },
            ));
    }
    let pin_bg = if item.pinned {
        palette.accent_otp.alpha(0.20)
    } else {
        palette.pill_button_bg
    };
    let pin_fg = if item.pinned { palette.accent_otp } else { palette.text_muted };
    trailing
        .child(render_icon_btn(
            format!("island-clip-toggle-pin-{idx}"),
            if item.pinned { "取消固定" } else { "固定条目" },
            &MacIcon::PIN_TACK,
            [pin_fg, pin_bg, palette.pill_button_hover],
            20.0,
            ShelfAction::TogglePinClipItem(item.id.clone()),
        ))
        .child(render_icon_btn(
            format!("island-clip-delete-{idx}"),
            "删除剪贴板条目",
            &MacIcon::XMARK,
            [palette.text_muted, palette.pill_button_bg, palette.accent_danger.alpha(0.22)],
            20.0,
            ShelfAction::DeleteClipItem(item.id.clone()),
        ))
}

fn render_clipboard_row(idx: usize, item: &ClipboardItem, palette: &IslandPalette) -> El {
    let copy_id = item.id.clone();
    let is_image = item.kind == ClipboardKind::ImageThumb;
    let (lead_glyph, lead_fg) = if item.pinned {
        (&MacIcon::PIN_TACK, palette.accent_otp)
    } else if is_image {
        (&MacIcon::PHOTO, palette.accent_health)
    } else {
        (&MacIcon::COPY_DOC, palette.text_muted)
    };
    let preview_text = if item.preview.trim().is_empty() {
        if is_image { "图片剪贴板项".to_owned() } else { "(空文本)".to_owned() }
    } else {
        item.preview.clone()
    };

    let mut copy_area = row()
        .key(format!("island-clip-copy-{idx}"))
        .role("button")
        .label(format!("重新复制 {preview_text}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .px(4.0)
        .py(2.0)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_shelf(state, tx, ShelfAction::CopyClipItem(copy_id.clone()));
        })
        .child(icon(lead_glyph, 12.0).color(lead_fg))
        .child(
            text(preview_text)
                .font(TextStyle::new(11.0, if item.pinned { 600.0 } else { 500.0 }))
                .color(palette.text_primary)
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        );
    if !item.source_app.trim().is_empty() {
        copy_area = copy_area.child(
            text(item.source_app.clone())
                .font(TextStyle::new(10.5, 460.0))
                .color(palette.text_muted)
                .truncate(),
        );
    }

    let row_bg = if item.pinned { palette.chip_active_bg } else { palette.card_subtle_bg };
    let border_fg = if item.pinned {
        palette.accent_otp.alpha(0.42)
    } else {
        palette.surface_border.alpha(0.65)
    };
    row()
        .key(format!("island-clip-row-{idx}"))
        .w_full()
        .px(6.0)
        .py(3.5)
        .gap(5.0)
        .radius(9.0)
        .fill(row_bg)
        .border(0.75, border_fg)
        .center_y()
        .child(copy_area)
        .child(render_clip_trailing(idx, item, palette))
}

fn render_clipboard_view(snap: &ShelfClipSnapshot, palette: &IslandPalette) -> El {
    if snap.clipboard_items.is_empty() {
        let msg = if snap.clipboard_enabled {
            "暂无剪贴板历史记录"
        } else {
            "剪贴板录制已暂停"
        };
        return render_empty_state(
            "island-clip-empty",
            &MacIcon::CLIPBOARD_TEXT,
            msg,
            None,
            palette,
        );
    }

    let mut list = col().key("island-clip-list").w_full().grow(1.0).gap(4.0);
    for (idx, item) in snap.clipboard_items.iter().take(MAX_VISIBLE_CLIP_ROWS).enumerate() {
        list = list.child(render_clipboard_row(idx, item, palette));
    }
    list
}

/// Renders the NanoIsland v2 File Drop Shelf & Rich Clipboard History page.
pub fn render_shelf_clip_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.shelf;
    let body = match snap.active_tab {
        ShelfSubTab::Shelf => render_shelf_view(snap, palette),
        ShelfSubTab::Clipboard => render_clipboard_view(snap, palette),
    };

    let mut root = col()
        .key("island-page-shelf-clip")
        .w_full()
        .grow(1.0)
        .gap(6.0)
        .child(render_top_bar(snap, palette))
        .child(body);

    if let Some(feedback) = snap.last_feedback.as_deref().map(str::trim)
        && !feedback.is_empty()
    {
        root = root.child(
            row()
                .key("island-shelf-feedback")
                .w_full()
                .px(4.0)
                .gap(4.0)
                .center_y()
                .child(el().size(5.0, 5.0).radius(2.5).fill(palette.accent_hud))
                .child(
                    text(feedback.to_owned())
                        .font(TextStyle::new(10.5, 500.0))
                        .color(palette.text_muted)
                        .truncate(),
                ),
        );
    }
    root
}
