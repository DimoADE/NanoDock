//! NanoIsland v2 Page 1: File Drop Shelf & Rich Clipboard History.
//!
//! Pure declarative Rune UI aligned with `shell-island-core::shelf` snapshots and actions,
//! styled with a content-first frameless layout where the island shell is the sole outer frame.

use std::time::Duration;

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, ScrollSpec, TextStyle, Tx, col, el, icon, row, spacer, text};
use shell_island_core::{
    ClipboardItem, ClipboardKind, IslandAction, ShelfAction, ShelfClipSnapshot, ShelfFileEntry,
    ShelfSubTab,
};

use crate::colors::IslandPalette;
use crate::i18n::UiLocale;
use crate::island::copy::loc4;
use crate::island::state::NanoIslandState;

const SHELF_SLOTS_PER_ROW: usize = 4;
const MAX_VISIBLE_SHELF_SLOTS: usize = 12;
const MAX_VISIBLE_CLIP_ROWS: usize = 30;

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

fn render_subtab(
    key: &'static str,
    label: String,
    glyph: &'static Icon,
    active: bool,
    tab: ShelfSubTab,
    palette: &IslandPalette,
) -> El {
    let fg = if active { palette.accent_hud } else { palette.text_secondary };
    let glyph_fg = if active { palette.accent_hud } else { palette.text_muted };
    let underline = if active { palette.accent_hud } else { Color::TRANSPARENT };
    col()
        .key(key)
        .role("tab")
        .label(label.clone())
        .px(6.0)
        .py(2.5)
        .gap(2.5)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_shelf(state, tx, ShelfAction::SwitchTab(tab));
        })
        .child(
            row()
                .gap(4.5)
                .center_y()
                .child(icon(glyph, 11.5).color(glyph_fg))
                .child(
                    text(label)
                        .font(TextStyle::new(11.0, if active { 660.0 } else { 500.0 }).tabular_nums())
                        .color(fg),
                ),
        )
        .child(el().w(20.0).h(2.0).radius(1.0).fill(underline))
}

fn render_ghost_action(
    key: impl Into<String>,
    label: &'static str,
    glyph: &'static Icon,
    tint: Color,
    compact: bool,
    palette: &IslandPalette,
    action: ShelfAction,
) -> El {
    let (px, py, gap, icon_sz) = if compact {
        (4.5, 2.0, 3.0, 10.5)
    } else {
        (6.0, 3.0, 4.0, 11.5)
    };
    row()
        .key(key)
        .role("button")
        .label(label)
        .px(px)
        .py(py)
        .gap(gap)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_shelf(state, tx, action.clone());
        })
        .child(icon(glyph, icon_sz).color(tint))
        .child(
            text(label)
                .font(TextStyle::new(10.5, 540.0))
                .color(palette.text_secondary),
        )
}

fn render_icon_btn(
    key: String,
    label: &'static str,
    glyph: &'static Icon,
    icon_fg: Color,
    hover_bg: Color,
    size: f32,
    action: ShelfAction,
) -> El {
    el().key(key)
        .role("button")
        .label(label)
        .size(size, size)
        .radius(6.0)
        .hover(hover_bg)
        .center()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_shelf(state, tx, action.clone());
        })
        .child(icon(glyph, 10.5).color(icon_fg))
}

fn render_top_bar(snap: &ShelfClipSnapshot, locale: UiLocale, palette: &IslandPalette) -> El {
    let is_shelf = snap.active_tab == ShelfSubTab::Shelf;
    let mut actions = row().key("island-shelf-quick-actions").gap(3.0).center_y();
    if is_shelf {
        actions = actions
            .child(render_ghost_action(
                "island-shelf-pack-zip",
                loc4(locale, "打包", "封存", "壓縮", "ZIP"),
                &MacIcon::ARCHIVE_COMPRESS,
                palette.accent_hud,
                true,
                palette,
                ShelfAction::PackFilesArchive {
                    format: "zip".to_owned(),
                },
            ))
            .child(render_ghost_action(
                "island-shelf-sync-nanofiles",
                loc4(locale, "同步", "同步", "同步", "Sync"),
                &MacIcon::SHARE,
                palette.accent_network_up,
                true,
                palette,
                ShelfAction::SyncToNanoFilesShelf,
            ))
            .child(render_ghost_action(
                "island-shelf-clear-files",
                loc4(locale, "清空", "清空", "清空", "Clear"),
                &MacIcon::TRASH,
                palette.accent_danger,
                true,
                palette,
                ShelfAction::ClearFiles,
            ));
    } else {
        actions = actions.child(render_ghost_action(
            "island-clip-clear-unpinned",
            loc4(locale, "清空未固定", "清空未釘選", "清空未固定", "Clear Unpinned"),
            &MacIcon::BROOM_CLEAN,
            palette.accent_warning,
            false,
            palette,
            ShelfAction::ClearUnpinnedClips,
        ));
    }

    let shelf_lbl = loc4(locale, "置物架", "暫存架", "暫存架", "Shelf");
    let clip_lbl = loc4(locale, "剪贴板", "剪貼簿", "剪貼簿", "Clipboard");
    row()
        .key("island-shelf-top-bar")
        .w_full()
        .gap(5.0)
        .center_y()
        .child(render_subtab(
            "island-shelf-tab-files",
            format!("{shelf_lbl} ({})", snap.files.len()),
            &MacIcon::SHELF_TRAY,
            is_shelf,
            ShelfSubTab::Shelf,
            palette,
        ))
        .child(render_subtab(
            "island-shelf-tab-clip",
            format!("{clip_lbl} ({})", snap.clipboard_items.len()),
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

fn render_shelf_item_header(
    idx: usize,
    entry: &ShelfFileEntry,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let (glyph, icon_color) = shelf_entry_icon(entry, palette);
    let type_tag = if entry.is_image {
        Some(loc4(locale, "图片", "圖片", "圖片", "IMG").to_owned())
    } else if !entry.extension.trim().is_empty() {
        Some(entry.extension.trim().to_ascii_uppercase())
    } else {
        None
    };

    let mut top = row()
        .w_full()
        .gap(5.0)
        .center_y()
        .child(icon(glyph, 14.0).color(icon_color));
    if let Some(tag) = type_tag {
        top = top.child(
            text(tag)
                .font(TextStyle::new(10.0, 580.0))
                .color(palette.text_muted)
                .truncate()
                .shrink()
                .min_w(0.0),
        );
    }
    top.child(spacer()).child(render_icon_btn(
        format!("island-shelf-remove-{idx}"),
        loc4(
            locale,
            "移除暂存（不删源文件）",
            "移除暫存（不刪來源檔）",
            "移除暫存（不刪原檔）",
            "Remove from shelf (keeps file)",
        ),
        &MacIcon::XMARK,
        palette.text_muted,
        palette.accent_danger.alpha(0.20),
        18.0,
        ShelfAction::RemoveFile(entry.id.clone()),
    ))
}

fn render_shelf_item_actions(
    idx: usize,
    entry: &ShelfFileEntry,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let id = entry.id.clone();
    let mut actions = row().w_full().gap(3.0).center_y().child(render_icon_btn(
        format!("island-shelf-reveal-{idx}"),
        loc4(locale, "定位", "定位", "定位", "Reveal"),
        &MacIcon::FOLDER,
        palette.accent_mail,
        palette.pill_button_bg,
        20.0,
        ShelfAction::RevealInNanoFiles(id.clone()),
    ));
    if entry.is_image {
        actions = actions
            .child(render_icon_btn(
                format!("island-shelf-ocr-{idx}"),
                "OCR",
                &MacIcon::OCR_TEXT_VIEWFINDER,
                palette.accent_ai,
                palette.pill_button_bg,
                20.0,
                ShelfAction::OcrExtractText {
                    path_or_clip_id: id.clone(),
                },
            ))
            .child(render_icon_btn(
                format!("island-shelf-pin-img-{idx}"),
                loc4(locale, "贴图", "釘圖", "貼圖", "Pin Image"),
                &MacIcon::PIN,
                palette.accent_health,
                palette.pill_button_bg,
                20.0,
                ShelfAction::PinImageToDesktop {
                    path_or_clip_id: id,
                },
            ));
    }
    actions
}

fn render_shelf_file_item(
    idx: usize,
    entry: &ShelfFileEntry,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let open_id = entry.id.clone();
    let size_text = if entry.is_dir {
        loc4(locale, "文件夹", "資料夾", "資料夾", "Folder").to_owned()
    } else {
        format_file_size(entry.size_bytes)
    };
    let open_prefix = loc4(locale, "打开", "開啟", "開啟", "Open");
    let open_area = col()
        .key(format!("island-shelf-open-{idx}"))
        .role("button")
        .label(format!("{open_prefix} {}", entry.display_name))
        .w_full()
        .gap(2.0)
        .px(3.0)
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
        .px(6.0)
        .py(4.0)
        .gap(4.0)
        .radius(8.0)
        .hover(palette.card_subtle_bg)
        .child(render_shelf_item_header(idx, entry, locale, palette))
        .child(open_area)
        .child(render_shelf_item_actions(idx, entry, locale, palette))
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
        .py(12.0)
        .gap(5.0)
        .center()
        .child(icon(glyph, 19.0).color(palette.text_muted))
        .child(
            text(title)
                .font(TextStyle::new(11.5, 580.0))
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

fn render_shelf_view(snap: &ShelfClipSnapshot, locale: UiLocale, palette: &IslandPalette) -> El {
    if snap.files.is_empty() {
        return render_empty_state(
            "island-shelf-empty",
            &MacIcon::SHELF_TRAY,
            loc4(
                locale,
                "将文件拖入灵动岛即可暂存",
                "將檔案拖入動態島即可暫存",
                "將檔案拖入動態島即可暫存",
                "Drop files into NanoIsland to stage",
            ),
            Some(loc4(
                locale,
                "移除暂存不会删除源文件，支持打包 ZIP 与图片 OCR",
                "移除暫存不會刪除來源檔，支援封存 ZIP 與圖片 OCR",
                "移除暫存不會刪除原檔，支援壓縮 ZIP 及圖片 OCR",
                "Removing keeps originals · ZIP & image OCR ready",
            )),
            palette,
        );
    }

    let visible_files: Vec<&ShelfFileEntry> = snap.files.iter().take(MAX_VISIBLE_SHELF_SLOTS).collect();
    if visible_files.len() <= SHELF_SLOTS_PER_ROW {
        let mut slots = row().key("island-shelf-slots").w_full().grow(1.0).gap(4.0);
        for (idx, entry) in visible_files.into_iter().enumerate() {
            if idx > 0 {
                slots = slots.child(el().w(0.5).h_full().fill(palette.divider.alpha(0.55)));
            }
            slots = slots.child(render_shelf_file_item(idx, entry, locale, palette));
        }
        return slots;
    }

    let mut grid = col().key("island-shelf-slots").w_full().gap(6.0);
    for (row_idx, chunk) in visible_files.chunks(SHELF_SLOTS_PER_ROW).enumerate() {
        if row_idx > 0 {
            grid = grid.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.55)));
        }
        let mut line = row().w_full().gap(4.0);
        for (col_idx, entry) in chunk.iter().enumerate() {
            if col_idx > 0 {
                line = line.child(el().w(0.5).h_full().fill(palette.divider.alpha(0.55)));
            }
            let idx = row_idx * SHELF_SLOTS_PER_ROW + col_idx;
            line = line.child(render_shelf_file_item(idx, entry, locale, palette));
        }
        for _ in chunk.len()..SHELF_SLOTS_PER_ROW {
            line = line.child(el().grow(1.0).shrink().min_w(0.0));
        }
        grid = grid.child(line);
    }
    if snap.files.len() > MAX_VISIBLE_SHELF_SLOTS {
        let extra = snap.files.len() - MAX_VISIBLE_SHELF_SLOTS;
        grid = grid.child(
            row()
                .key("island-shelf-overflow-badge")
                .w_full()
                .py(2.0)
                .center()
                .child(
                    text(format!("+{extra}"))
                        .font(TextStyle::new(11.0, 620.0).tabular_nums())
                        .color(palette.text_muted),
                ),
        );
    }
    grid
}

fn render_clip_trailing(
    idx: usize,
    item: &ClipboardItem,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let mut trailing = row().gap(2.0).center_y();
    if item.kind == ClipboardKind::ImageThumb {
        trailing = trailing
            .child(render_ghost_action(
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
            .child(render_ghost_action(
                format!("island-clip-pin-img-{idx}"),
                loc4(locale, "贴图", "釘圖", "貼圖", "Pin"),
                &MacIcon::PIN,
                palette.accent_health,
                true,
                palette,
                ShelfAction::PinImageToDesktop {
                    path_or_clip_id: item.id.clone(),
                },
            ));
    }
    let pin_fg = if item.pinned { palette.accent_otp } else { palette.text_muted };
    trailing
        .child(render_icon_btn(
            format!("island-clip-toggle-pin-{idx}"),
            if item.pinned {
                loc4(locale, "取消固定", "取消釘選", "取消固定", "Unpin")
            } else {
                loc4(locale, "固定条目", "釘選項目", "固定項目", "Pin item")
            },
            &MacIcon::PIN_TACK,
            pin_fg,
            palette.pill_button_bg,
            20.0,
            ShelfAction::TogglePinClipItem(item.id.clone()),
        ))
        .child(render_icon_btn(
            format!("island-clip-delete-{idx}"),
            loc4(
                locale,
                "删除剪贴板条目",
                "刪除剪貼簿項目",
                "刪除剪貼簿項目",
                "Delete clipboard item",
            ),
            &MacIcon::XMARK,
            palette.text_muted,
            palette.accent_danger.alpha(0.20),
            20.0,
            ShelfAction::DeleteClipItem(item.id.clone()),
        ))
}

fn render_clipboard_row(
    idx: usize,
    item: &ClipboardItem,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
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
        if is_image {
            loc4(locale, "图片剪贴板项", "圖片剪貼簿項目", "圖片剪貼簿項目", "Image clip")
                .to_owned()
        } else {
            loc4(locale, "(空文本)", "(空文字)", "(空文字)", "(Empty)").to_owned()
        }
    } else {
        item.preview.clone()
    };
    let copy_prefix = loc4(locale, "重新复制", "重新複製", "重新複製", "Copy");

    let mut copy_area = row()
        .key(format!("island-clip-copy-{idx}"))
        .role("button")
        .label(format!("{copy_prefix} {preview_text}"))
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(6.0)
        .px(4.0)
        .py(2.0)
        .radius(6.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .hit()
        .on_press(move |state: &mut NanoIslandState, tx: &mut Tx| {
            dispatch_shelf(state, tx, ShelfAction::CopyClipItem(copy_id.clone()));
        })
        .child(icon(lead_glyph, 12.0).color(lead_fg))
        .child(
            text(preview_text)
                .font(TextStyle::new(11.0, if item.pinned { 620.0 } else { 500.0 }))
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
                .max_w(80.0)
                .shrink()
                .min_w(0.0)
                .truncate(),
        );
    }

    row()
        .key(format!("island-clip-row-{idx}"))
        .w_full()
        .px(6.0)
        .py(3.5)
        .gap(5.0)
        .radius(7.0)
        .hover(palette.card_subtle_bg)
        .center_y()
        .child(copy_area)
        .child(render_clip_trailing(idx, item, locale, palette))
}

fn render_clipboard_view(
    snap: &ShelfClipSnapshot,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    if snap.clipboard_items.is_empty() {
        let msg = if snap.clipboard_enabled {
            loc4(
                locale,
                "暂无剪贴板历史记录",
                "尚無剪貼簿歷史紀錄",
                "暫無剪貼簿歷史記錄",
                "No clipboard history yet",
            )
        } else {
            loc4(
                locale,
                "剪贴板录制已暂停",
                "剪貼簿記錄已暫停",
                "剪貼簿記錄已暫停",
                "Clipboard recording paused",
            )
        };
        return render_empty_state(
            "island-clip-empty",
            &MacIcon::CLIPBOARD_TEXT,
            msg,
            None,
            palette,
        );
    }

    let mut list = col().key("island-clip-list").w_full().gap(2.0);
    for (idx, item) in snap.clipboard_items.iter().take(MAX_VISIBLE_CLIP_ROWS).enumerate() {
        if idx > 0 {
            list = list.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.55)));
        }
        list = list.child(render_clipboard_row(idx, item, locale, palette));
    }
    list
}

/// Renders the NanoIsland v2 File Drop Shelf & Rich Clipboard History page.
pub fn render_shelf_clip_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.shelf;
    let locale = s.locale;
    let body = match snap.active_tab {
        ShelfSubTab::Shelf => render_shelf_view(snap, locale, palette),
        ShelfSubTab::Clipboard => render_clipboard_view(snap, locale, palette),
    };
    let scroll_body = col()
        .key(format!("island-shelf-scroll-{:?}", snap.active_tab))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(body);

    let mut root = col()
        .key("island-page-shelf-clip")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_top_bar(snap, locale, palette))
        .child(scroll_body);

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
