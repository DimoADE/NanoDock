//! NanoIsland v3 Page 5: Dedicated File Drop Shelf Island.
//!
//! Pure declarative Rune UI aligned with `shell-island-core::shelf` snapshots and actions.

use macos_kit::MacTextStyleExt;
use macos_kit::icons::MacIcon;
use rune::{Color, El, Icon, ScrollSpec, TextStyle, TxHandler, col, el, icon, row, spacer, text};
use shell_island_core::{IslandAction, ShelfAction, ShelfClipSnapshot, ShelfFileEntry};

use shell_ui::colors::IslandPalette;
use nano_i18n::UiLocale;
use nano_i18n::island::loc4;
use crate::ui::state::NanoIslandState;

use super::{press_hub_action, wheel_scroll_list};

const SHELF_SLOTS_PER_ROW: usize = 4;
const MAX_VISIBLE_SHELF_SLOTS: usize = 12;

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

fn press_shelf(action: ShelfAction) -> TxHandler {
    press_hub_action(IslandAction::Shelf(action))
}

fn render_ghost_action(
    key: impl Into<String>,
    label: &'static str,
    glyph: &'static Icon,
    tint: Color,
    palette: &IslandPalette,
    action: ShelfAction,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .px(5.0)
        .py(2.5)
        .gap(3.5)
        .radius(6.0)
        .hover(palette.pill_button_bg)
        .center_y()
        .hit()
        .on_press(press_shelf(action))
        .child(icon(glyph, 10.5).color(tint))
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
        .on_press(press_shelf(action))
        .child(icon(glyph, 10.5).color(icon_fg))
}

fn render_top_bar(snap: &ShelfClipSnapshot, locale: UiLocale, palette: &IslandPalette) -> El {
    let count = snap.files.len();
    let summary = if count == 0 {
        loc4(
            locale,
            "拖入文件暂存",
            "拖入檔案暫存",
            "拖入檔案暫存",
            "Drop files to stage",
        )
        .to_owned()
    } else if matches!(locale, UiLocale::EnUs) {
        format!("{count} files")
    } else {
        format!("{count} {}", loc4(locale, "个文件", "個檔案", "個檔案", "files"))
    };
    row()
        .key("island-shelf-top-bar")
        .w_full()
        .gap(4.0)
        .center_y()
        .child(icon(&MacIcon::SHELF_TRAY, 11.5).color(palette.accent_hud))
        .child(
            text(summary)
                .font(TextStyle::new(10.5, 560.0).tabular_nums())
                .color(if count == 0 {
                    palette.text_muted
                } else {
                    palette.text_secondary
                }),
        )
        .child(spacer())
        .child(render_ghost_action(
            "island-shelf-pack-zip",
            loc4(locale, "打包 ZIP", "封存 ZIP", "壓縮 ZIP", "ZIP"),
            &MacIcon::ARCHIVE_COMPRESS,
            palette.accent_hud,
            palette,
            ShelfAction::PackFilesArchive {
                format: "zip".to_owned(),
            },
        ))
        .child(render_ghost_action(
            "island-shelf-sync-nanofiles",
            loc4(locale, "NanoFiles", "NanoFiles", "NanoFiles", "NanoFiles"),
            &MacIcon::SHARE,
            palette.accent_network_up,
            palette,
            ShelfAction::SyncToNanoFilesShelf,
        ))
        .child(render_ghost_action(
            "island-shelf-clear-files",
            loc4(locale, "清空", "清空", "清空", "Clear"),
            &MacIcon::TRASH,
            palette.accent_danger,
            palette,
            ShelfAction::ClearFiles,
        ))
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

fn render_shelf_card_actions(
    idx: usize,
    entry: &ShelfFileEntry,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let mut actions = row().w_full().gap(3.0).center_y().child(render_icon_btn(
        format!("island-shelf-reveal-{idx}"),
        loc4(locale, "在 NanoFiles 定位", "定位檔案", "定位檔案", "Reveal"),
        &MacIcon::FOLDER,
        palette.accent_mail,
        palette.pill_button_bg,
        20.0,
        ShelfAction::RevealInNanoFiles(entry.id.clone()),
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
                ShelfAction::OcrExtractText { path_or_clip_id: entry.id.clone() },
            ))
            .child(render_icon_btn(
                format!("island-shelf-pin-img-{idx}"),
                loc4(locale, "贴图到桌面", "釘圖至桌面", "貼圖至桌面", "Pin Image"),
                &MacIcon::PIN,
                palette.accent_health,
                palette.pill_button_bg,
                20.0,
                ShelfAction::PinImageToDesktop { path_or_clip_id: entry.id.clone() },
            ));
    }
    actions
}

fn render_shelf_file_card(
    idx: usize,
    entry: &ShelfFileEntry,
    locale: UiLocale,
    palette: &IslandPalette,
) -> El {
    let (glyph, icon_color) = shelf_entry_icon(entry, palette);
    let size_text = if entry.is_dir {
        loc4(locale, "文件夹", "資料夾", "資料夾", "Folder").to_owned()
    } else {
        format_file_size(entry.size_bytes)
    };
    let open_prefix = loc4(locale, "打开", "開啟", "開啟", "Open");
    let header = row().w_full().gap(4.0).center_y()
        .child(icon(glyph, 14.0).color(icon_color))
        .child(spacer())
        .child(render_icon_btn(
            format!("island-shelf-remove-{idx}"),
            loc4(locale, "移除暂存（不删源文件）", "移除暫存（不刪來源檔）", "移除暫存（不刪原檔）", "Remove from shelf"),
            &MacIcon::XMARK, palette.text_muted, palette.accent_danger.alpha(0.20), 18.0,
            ShelfAction::RemoveFile(entry.id.clone()),
        ));
    let open_area = col()
        .key(format!("island-shelf-open-{idx}")).role("button")
        .label(format!("{open_prefix} {}", entry.display_name))
        .w_full().gap(2.0).px(3.0).py(2.0).radius(6.0).hover(palette.pill_button_bg).hit()
        .on_press(press_shelf(ShelfAction::OpenFile(entry.id.clone())))
        .child(text(entry.display_name.clone()).font(TextStyle::new(11.0, 620.0)).color(palette.text_primary).truncate())
        .child(text(size_text).font(TextStyle::new(10.0, 480.0).tabular_nums()).color(palette.text_muted).truncate());

    col()
        .key(format!("island-shelf-card-{idx}"))
        .grow(1.0).shrink().min_w(0.0).px(6.0).py(5.0).gap(4.0).radius(8.0)
        .hover(palette.card_subtle_bg)
        .child(header)
        .child(open_area)
        .child(render_shelf_card_actions(idx, entry, locale, palette))
}

fn render_shelf_empty_state(
    locale: UiLocale,
    drag_hover: bool,
    palette: &IslandPalette,
) -> El {
    let mut empty = col()
        .key("island-shelf-empty")
        .w_full()
        .grow(1.0)
        .px(12.0)
        .py(12.0)
        .gap(5.0)
        .radius(12.0)
        .continuous_corners()
        .center();
    if drag_hover {
        empty = empty
            .fill(palette.accent_hud.alpha(0.14))
            .border(1.5, palette.accent_hud.alpha(0.75));
    }
    empty
        .child(icon(&MacIcon::SHELF_TRAY, 20.0).color(palette.accent_hud))
        .child(
            text(if drag_hover {
                loc4(
                    locale,
                    "松开即可暂存到暂存架",
                    "放開即可暫存至暫存架",
                    "放開即可暫存至暫存架",
                    "Release to stage in Drop Shelf",
                )
            } else {
                loc4(
                    locale,
                    "将文件拖入灵动岛即可暂存",
                    "將檔案拖入動態島即可暫存",
                    "將檔案拖入動態島即可暫存",
                    "Drop files into NanoIsland to stage",
                )
            })
            .font(TextStyle::new(11.5, 600.0))
            .color(if drag_hover {
                palette.accent_hud
            } else {
                palette.text_primary
            }),
        )
        .child(
            text(loc4(
                locale,
                "移除暂存不删源文件 · 支持打包 ZIP / OCR / 桌面贴图",
                "移除暫存不刪來源檔 · 支援 ZIP / OCR / 桌面釘圖",
                "移除暫存不刪原檔 · 支援 ZIP / OCR / 桌面貼圖",
                "Removing keeps originals · ZIP, OCR & Pin ready",
            ))
            .font(TextStyle::new(10.0, 480.0))
            .color(palette.text_muted)
            .truncate(),
        )
}

fn render_shelf_drop_banner(locale: UiLocale, palette: &IslandPalette) -> El {
    row()
        .key("island-shelf-drop-banner")
        .w_full()
        .px(8.0)
        .py(4.0)
        .gap(5.0)
        .radius(8.0)
        .continuous_corners()
        .fill(palette.accent_hud.alpha(0.14))
        .border(1.0, palette.accent_hud.alpha(0.72))
        .center()
        .child(icon(&MacIcon::SHELF_TRAY, 12.0).color(palette.accent_hud))
        .child(
            text(loc4(
                locale,
                "松开即可添加到暂存架",
                "放開即可加入暫存架",
                "放開即可加入暫存架",
                "Release to add to Drop Shelf",
            ))
            .font(TextStyle::new(10.5, 600.0))
            .color(palette.accent_hud),
        )
}

/// Renders the dedicated NanoIsland v3 File Drop Shelf page.
pub fn render_shelf_page(s: &NanoIslandState, palette: &IslandPalette) -> El {
    let snap = &s.hub.shelf;
    let locale = s.locale;
    let drag_hover = s.file_drag_hovering;

    let body = if snap.files.is_empty() {
        render_shelf_empty_state(locale, drag_hover, palette)
    } else {
        let visible: Vec<&ShelfFileEntry> = snap.files.iter().take(MAX_VISIBLE_SHELF_SLOTS).collect();
        let mut grid = col().key("island-shelf-slots").w_full().gap(4.0);
        for (row_idx, chunk) in visible.chunks(SHELF_SLOTS_PER_ROW).enumerate() {
            if row_idx > 0 {
                grid = grid.child(el().w_full().h(0.5).fill(palette.divider.alpha(0.42)));
            }
            let mut line = row().w_full().gap(4.0);
            for (col_idx, entry) in chunk.iter().enumerate() {
                let idx = row_idx * SHELF_SLOTS_PER_ROW + col_idx;
                line = line.child(render_shelf_file_card(idx, entry, locale, palette));
            }
            for _ in chunk.len()..SHELF_SLOTS_PER_ROW {
                line = line.child(el().grow(1.0).shrink().min_w(0.0));
            }
            grid = grid.child(line);
        }
        col()
            .key("island-shelf-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .hit()
            .on_wheel_handler(wheel_scroll_list("island-shelf-scroll"))
            .child(grid)
    };

    let mut root = col()
        .key("island-page-shelf")
        .w_full()
        .h_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .child(render_top_bar(snap, locale, palette));

    if drag_hover && !snap.files.is_empty() {
        root = root.child(render_shelf_drop_banner(locale, palette));
    }

    root = root.child(body);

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
                        .font(TextStyle::new(10.0, 500.0))
                        .color(palette.text_muted)
                        .truncate(),
                ),
        );
    }
    root
}
