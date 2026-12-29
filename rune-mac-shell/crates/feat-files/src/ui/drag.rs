//! In-window Drop Shelf drag controller and native OS outbound file/directory drag-out
//! (`El::drag_out` -> Windows OLE `DoDragDrop` with `SHCreateDataObject` / `CF_HDROP`).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use rune::{
    Color, Drag, DragImage, DragItem, DragOperation, DragOutcome, El, Phase, Spring, TextStyle,
    Transition, Tx, el, icon, row, text,
};

use shell_ui::colors::FilesColors;

use super::content_list::collect_context_paths;
use super::model::{FilesAction, FilesFileOpAction, FilesNavAction, FilesShelfAction, FilesInternalDrag};
use super::state::NanoFilesState;

pub(super) const DRAG_THRESHOLD_DIP: f32 = 6.0;
const DRAG_PILL_MAX_W_DIP: f32 = 220.0;
const DRAG_PILL_H_DIP: f32 = 30.0;
const DRAG_PILL_OFFSET_DIP: f32 = 12.0;
pub(super) const OUTBOUND_DRAG_SOURCE_OPACITY: f32 = 0.55;
pub(super) const CUT_ITEM_OPACITY: f32 = 0.48;

/// Snapshot of an active outbound OS drag started from NanoFiles, shared synchronously with the
/// Win32 OLE `IDropTarget` so self-drops (same directory or shelf-onto-shelf) can be rejected
/// immediately during `DragEnter`/`DragOver` without race conditions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutboundDragSnapshot {
    pub paths: Vec<PathBuf>,
    pub from_shelf: bool,
}

/// Laid-out client rectangles in physical pixels and active outbound drag metadata, shared with
/// the synchronous OLE handler. Rune's effective scale includes both per-monitor DPI and UI zoom.
#[derive(Clone, Debug, Default)]
pub struct FilesDropBounds(Arc<Mutex<DropRects>>);

#[derive(Debug, Default)]
struct DropRects {
    shelf: [f32; 4],
    pane: [f32; 4],
    scale: f32,
    folders: Vec<(String, rune::Live<[f32; 4]>)>,
    sidebar_folders: Vec<(String, rune::Live<[f32; 4]>)>,
    groups: std::collections::HashMap<String, [f32; 4]>,
    outbound_drag: Option<OutboundDragSnapshot>,
}

impl FilesDropBounds {
    pub(super) fn set_shelf(&self, rect: [f32; 4], scale: f32) {
        let mut bounds = self.0.lock().unwrap_or_else(|e| e.into_inner());
        bounds.shelf = rect.map(|v| v * scale);
        if scale.is_finite() && scale > 0.0 {
            bounds.scale = scale;
        }
    }

    pub(super) fn set_pane(&self, rect: [f32; 4], scale: f32) {
        let mut bounds = self.0.lock().unwrap_or_else(|e| e.into_inner());
        bounds.pane = rect.map(|v| v * scale);
        if scale.is_finite() && scale > 0.0 {
            bounds.scale = scale;
        }
    }

    // Rebuild the hit list with the visible rows. Rune updates each rect through
    // scrolling and animations, even when the virtual list doesn't rebuild.
    pub(super) fn begin_content(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).folders.clear();
    }

    pub(super) fn begin_sidebar(&self) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sidebar_folders
            .clear();
    }

    pub(super) fn clear_sidebar(&self) {
        let mut bounds = self.0.lock().unwrap_or_else(|e| e.into_inner());
        bounds.sidebar_folders.clear();
        bounds.groups.clear();
    }

    pub(super) fn sidebar_folder(&self, element: El, path: &str) -> El {
        if !is_droppable_sidebar_dir(path) {
            return element;
        }
        let rect = rune::Live::new([0.0; 4]);
        let element = element.drawn_rect_into(&rect);
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sidebar_folders
            .push((path.to_owned(), rect));
        element
    }

    pub fn sidebar_folder_at(&self, point_px: [f32; 2]) -> Option<String> {
        let bounds = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !bounds.scale.is_finite() || bounds.scale <= 0.0 {
            return None;
        }
        let point = point_px.map(|v| v / bounds.scale);
        bounds
            .sidebar_folders
            .iter()
            .find(|(_, rect)| contains(rune::Live::get(rect), point))
            .map(|(path, _)| path.clone())
    }

    pub(super) fn folder(&self, element: El, path: &str, is_dir: bool) -> El {
        if !is_dir {
            return element;
        }
        let rect = rune::Live::new([0.0; 4]);
        let element = element.drawn_rect_into(&rect);
        self.0.lock().unwrap_or_else(|e| e.into_inner()).folders.push((path.to_owned(), rect));
        element
    }

    pub fn folder_at(&self, point_px: [f32; 2]) -> Option<String> {
        let bounds = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !contains(bounds.pane, point_px) || bounds.scale <= 0.0 {
            return None;
        }
        let point = point_px.map(|v| v / bounds.scale);
        bounds.folders.iter()
            .find(|(_, rect)| contains(rune::Live::get(rect), point))
            .map(|(path, _)| path.clone())
    }

    pub(super) fn set_group(&self, id: &str, rect: [f32; 4], scale: f32) {
        let mut bounds = self.0.lock().unwrap_or_else(|e| e.into_inner());
        bounds.groups.insert(id.to_owned(), rect.map(|v| v * scale));
        if scale.is_finite() && scale > 0.0 {
            bounds.scale = scale;
        }
    }

    pub fn group_at(&self, point_px: [f32; 2]) -> Option<String> {
        let bounds = self.0.lock().unwrap_or_else(|e| e.into_inner());
        bounds.groups.iter().find(|(_, rect)| contains(**rect, point_px)).map(|(id, _)| id.clone())
    }

    pub fn retain_groups(&self, ids: &[super::model::FilesCustomSidebarGroup]) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).groups
            .retain(|id, _| ids.iter().any(|g| g.id == *id));
    }

    pub fn set_outbound_drag(&self, paths: Vec<PathBuf>, from_shelf: bool) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .outbound_drag = (!paths.is_empty()).then_some(OutboundDragSnapshot { paths, from_shelf });
    }

    pub fn clear_outbound_drag(&self) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .outbound_drag = None;
    }

    pub fn outbound_drag_snapshot(&self) -> Option<OutboundDragSnapshot> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .outbound_drag
            .clone()
    }

    pub fn over_shelf(&self, point_px: [f32; 2]) -> bool {
        contains(
            self.0.lock().unwrap_or_else(|e| e.into_inner()).shelf,
            point_px,
        )
    }

    pub fn pane_at(&self, point_px: [f32; 2]) -> Option<usize> {
        let bounds = self.0.lock().unwrap_or_else(|e| e.into_inner());
        contains(bounds.pane, point_px).then_some(0)
    }

    pub fn scale(&self) -> f32 {
        let s = self.0.lock().unwrap_or_else(|e| e.into_inner()).scale;
        if s.is_finite() && s > 0.0 { s } else { 1.0 }
    }
}

/// Returns `true` when `path` is a real local/UNC share directory that can accept file drops in
/// the sidebar (skipping virtual shell URIs like `shell:RecycleBinFolder` and bare UNC servers).
pub(super) fn is_droppable_sidebar_dir(path: &str) -> bool {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("shell:")
        || lower.starts_with("nanofiles:")
        || lower.starts_with("webdav://")
        || lower.starts_with("ftp://")
        || lower.starts_with("ftps://")
        || lower.starts_with("sftp://")
        || lower.starts_with("mtp://")
        || lower.starts_with(r"\\wsl$\")
        || lower.starts_with(r"\\wsl.localhost\")
    {
        return false;
    }
    if let Some(rest) = trimmed.strip_prefix(r"\\") {
        let mut parts = rest.split('\\').filter(|s| !s.is_empty());
        return parts.next().is_some() && parts.next().is_some();
    }
    true
}

/// Normalizes a NanoFiles path string into a real Win32 filesystem `PathBuf` suitable for OLE
/// `SHCreateDataObject` / `CF_HDROP`, stripping `\\?\` verbatim prefixes and rejecting virtual
/// shell URIs such as `shell:RecycleBinFolder`.
pub fn normalize_drag_out_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("shell:")
        || lower.starts_with("nanofiles:")
        || lower.starts_with("webdav://")
        || lower.starts_with("ftp://")
        || lower.starts_with("ftps://")
        || lower.starts_with("sftp://")
        || lower.starts_with("mtp://")
        || lower.starts_with(r"\\wsl$\")
        || lower.starts_with(r"\\wsl.localhost\")
    {
        return None;
    }
    if let Some(rest) = trimmed
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| trimmed.strip_prefix(r"\\?\unc\"))
    {
        return (!rest.is_empty()).then(|| PathBuf::from(format!(r"\\{rest}")));
    }
    if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
        return (!rest.is_empty()).then(|| PathBuf::from(rest));
    }
    Some(PathBuf::from(trimmed))
}

fn build_drag_item_from_paths(paths: &[PathBuf]) -> Option<DragItem> {
    if paths.is_empty() {
        return None;
    }
    let mut item = DragItem::new()
        .allow(DragOperation::Move)
        .allow(DragOperation::Link)
        .within_app();
    for path in paths {
        item = item.file(path);
    }
    Some(item)
}

fn build_fallback_compact_drag_image(label: &str, count: usize, dark: bool) -> Option<DragImage> {
    let char_count = label.chars().count().clamp(4, 24) as f32;
    let extra_badge = if count > 1 { 26.0 } else { 0.0 };
    let w_dip = (44.0 + char_count * 7.5 + extra_badge).clamp(92.0, DRAG_PILL_MAX_W_DIP);
    let h_dip = DRAG_PILL_H_DIP;
    let w = w_dip.round() as u32;
    let h = h_dip.round() as u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    let bg = if dark { [38u8, 40, 48, 236] } else { [248u8, 250, 254, 240] };
    let border = if dark { [64u8, 156, 255, 165] } else { [0u8, 122, 255, 130] };
    let r = h as f32 * 0.5;
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let hw = (cx - 0.5).max(1.0);
    let hh = (cy - 0.5).max(1.0);
    for y in 0..h {
        for x in 0..w {
            let qx = ((x as f32 + 0.5) - cx).abs() - (hw - r);
            let qy = ((y as f32 + 0.5) - cy).abs() - (hh - r);
            let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let is_edge = d > -1.2;
            let c = if is_edge { border } else { bg };
            let idx = ((y * w + x) * 4) as usize;
            rgba[idx] = c[0];
            rgba[idx + 1] = c[1];
            rgba[idx + 2] = c[2];
            rgba[idx + 3] = (f32::from(c[3]) * cov).round() as u8;
        }
    }
    Some(DragImage::rgba(w, h, &rgba)?.size(w_dip, h_dip).hotspot(20.0, h_dip * 0.5))
}

fn attach_compact_drag_image(
    state: &NanoFilesState,
    item: DragItem,
    label: &str,
    count: usize,
    is_dir: bool,
) -> DragItem {
    let scale = state.drop_bounds.scale();
    let img = state
        .on_build_drag_ghost
        .as_ref()
        .and_then(|builder| builder(label, count, is_dir, state.dark, scale))
        .or_else(|| build_fallback_compact_drag_image(label, count, state.dark));
    match img {
        Some(image) => item.image(image),
        None => item,
    }
}

/// Builds a native OS [`DragItem`] for dragging a file/directory entry (or active multi-selection)
/// out of `pane_idx`, returning `None` during inline rename or inside virtual archive views.
pub(super) fn build_entry_drag_item(
    state: &NanoFilesState,
    pane_idx: usize,
    entry_id: &str,
    entry_path: &str,
    is_dir: bool,
) -> Option<DragItem> {
    if state.inline_rename_path.is_some() {
        return None;
    }
    if state
        .pane(pane_idx)
        .current_tab()
        .is_some_and(|tab| tab.is_archive_view)
    {
        return None;
    }
    let raw_paths = collect_context_paths(state, pane_idx, entry_id, entry_path);
    let paths: Vec<PathBuf> = raw_paths
        .iter()
        .filter_map(|p| normalize_drag_out_path(p))
        .collect();
    let item = build_drag_item_from_paths(&paths)?;
    let label = state
        .pane(pane_idx)
        .current_tab()
        .and_then(|tab| tab.entries.iter().find(|e| e.id == entry_id))
        .map(|e| e.display_name.as_str())
        .unwrap_or_else(|| basename_of(entry_path));
    let item = attach_compact_drag_image(state, item, label, paths.len(), is_dir);
    state.drop_bounds.set_outbound_drag(paths, false);
    Some(item)
}

/// Builds a native OS [`DragItem`] for dragging a staged file/directory out of the Drop Shelf.
pub(super) fn build_shelf_drag_item(
    state: &NanoFilesState,
    item_path: &str,
    is_dir: bool,
) -> Option<DragItem> {
    let path = normalize_drag_out_path(item_path)?;
    let paths = vec![path];
    let item = build_drag_item_from_paths(&paths)?;
    let label = basename_of(item_path);
    let item = attach_compact_drag_image(state, item, label, paths.len(), is_dir);
    state.drop_bounds.set_outbound_drag(paths, true);
    Some(item)
}

/// Returns `true` when `path` is part of an active outbound OS drag session (for subtle dimming).
#[inline]
pub(super) fn is_outbound_dragging_path(state: &NanoFilesState, path: &str) -> bool {
    !state.outbound_drag_paths.is_empty()
        && state
            .outbound_drag_paths
            .iter()
            .any(|p| p.eq_ignore_ascii_case(path))
}

/// Returns `true` when `path` is currently staged for a Cut (`Ctrl+X`) move operation.
#[inline]
pub(super) fn is_cut_path(state: &NanoFilesState, path: &str) -> bool {
    !state.cut_paths.is_empty()
        && state
            .cut_paths
            .iter()
            .any(|p| p.eq_ignore_ascii_case(path))
}

/// Resolves row/tile opacity for active cut or outbound-drag dimming feedback.
#[inline]
pub(super) fn entry_dim_opacity(state: &NanoFilesState, path: &str) -> f32 {
    if is_cut_path(state, path) {
        CUT_ITEM_OPACITY
    } else if is_outbound_dragging_path(state, path) {
        OUTBOUND_DRAG_SOURCE_OPACITY
    } else {
        1.0
    }
}

/// Attaches native OS outbound drag-out (active on live OS windows) plus headless `on_drag`
/// fallback to a NanoFiles file/directory row or grid tile.
pub(super) fn attach_entry_drag(
    el: El,
    pane_idx: usize,
    entry_id: String,
    entry_path: String,
    is_dir: bool,
) -> El {
    let out_id = entry_id.clone();
    let out_path = entry_path.clone();
    let start_id = entry_id.clone();
    let start_path = entry_path.clone();
    let end_id = entry_id.clone();
    let end_path = entry_path.clone();
    el.click_slop(DRAG_THRESHOLD_DIP)
        .drag_threshold(DRAG_THRESHOLD_DIP)
        .drag_out(move |st: &NanoFilesState| {
            build_entry_drag_item(st, pane_idx, &out_id, &out_path, is_dir)
        })
        .on_drag_start(move |st: &mut NanoFilesState, _| {
            st.dismiss_popups();
            let raw = collect_context_paths(st, pane_idx, &start_id, &start_path);
            let normalized: Vec<PathBuf> = raw
                .iter()
                .filter_map(|p| normalize_drag_out_path(p))
                .collect();
            st.drop_bounds.set_outbound_drag(normalized, false);
            st.outbound_drag_paths = raw;
        })
        .on_drag_end(move |st: &mut NanoFilesState, outcome: DragOutcome, _| {
            st.drop_bounds.clear_outbound_drag();
            st.group_hover = None;
            st.sidebar_drop_hover_path = None;
            st.shelf_drag_hover = false;
            let paths = if st.outbound_drag_paths.is_empty() {
                collect_context_paths(st, pane_idx, &end_id, &end_path)
            } else {
                std::mem::take(&mut st.outbound_drag_paths)
            };
            st.dispatch(FilesAction::FileOp(FilesFileOpAction::OutboundDragEnded {
                paths,
                from_shelf: false,
                moved: outcome == DragOutcome::Moved,
            }));
        })
        .on_drag(move |st: &mut NanoFilesState, d, tx| {
            handle_entry_drag(st, d, tx, pane_idx, &entry_id, &entry_path, is_dir);
        })
}

/// Attaches native OS outbound drag-out (active on live OS windows) plus headless `on_drag`
/// fallback to a staged Drop Shelf item.
pub(super) fn attach_shelf_item_drag(el: El, item_path: String, is_dir: bool) -> El {
    let out_path = item_path.clone();
    let start_path = item_path.clone();
    let end_path = item_path.clone();
    el.click_slop(DRAG_THRESHOLD_DIP)
        .drag_threshold(DRAG_THRESHOLD_DIP)
        .drag_out(move |st: &NanoFilesState| build_shelf_drag_item(st, &out_path, is_dir))
        .on_drag_start(move |st: &mut NanoFilesState, _| {
            st.dismiss_popups();
            let normalized = normalize_drag_out_path(&start_path).into_iter().collect();
            st.drop_bounds.set_outbound_drag(normalized, true);
            st.outbound_drag_paths = vec![start_path.clone()];
        })
        .on_drag_end(move |st: &mut NanoFilesState, outcome: DragOutcome, _| {
            st.drop_bounds.clear_outbound_drag();
            st.group_hover = None;
            st.sidebar_drop_hover_path = None;
            st.shelf_drag_hover = false;
            let paths = if st.outbound_drag_paths.is_empty() {
                vec![end_path.clone()]
            } else {
                std::mem::take(&mut st.outbound_drag_paths)
            };
            st.dispatch(FilesAction::FileOp(FilesFileOpAction::OutboundDragEnded {
                paths,
                from_shelf: true,
                moved: outcome == DragOutcome::Moved,
            }));
        })
        .on_drag(move |st: &mut NanoFilesState, d, tx| {
            handle_shelf_item_drag(st, d, tx, &item_path, is_dir);
        })
}

fn contains([x, y, w, h]: [f32; 4], [px, py]: [f32; 2]) -> bool {
    px >= x && px < x + w && py >= y && py < y + h
}

pub(super) fn handle_entry_drag(
    state: &mut NanoFilesState,
    d: &Drag,
    tx: &mut Tx,
    pane_idx: usize,
    entry_id: &str,
    entry_path: &str,
    is_dir: bool,
) {
    handle_drag(state, d, tx, false, is_dir, |st| {
        collect_context_paths(st, pane_idx, entry_id, entry_path)
    });
}

pub(super) fn handle_shelf_item_drag(
    state: &mut NanoFilesState,
    d: &Drag,
    tx: &mut Tx,
    item_path: &str,
    is_dir: bool,
) {
    handle_drag(state, d, tx, true, is_dir, |_| vec![item_path.to_owned()]);
}

fn handle_drag(
    state: &mut NanoFilesState,
    d: &Drag,
    tx: &mut Tx,
    from_shelf: bool,
    is_dir: bool,
    paths: impl FnOnce(&NanoFilesState) -> Vec<String>,
) {
    if d.cancelled() {
        state.group_hover = None;
        state.sidebar_drop_hover_path = None;
        state.internal_drag = None;
        state.shelf_drag_hover = false;
        return;
    }
    if d.phase == Phase::Down {
        tx.live_only();
        return;
    }

    let [x, y] = d.window_point();
    let point = [x * tx.scale(), y * tx.scale()];
    let over_shelf = state.show_drop_shelf && state.drop_bounds.over_shelf(point);
    let sidebar_folder = if !over_shelf {
        state.drop_bounds.sidebar_folder_at(point)
    } else {
        None
    };
    let group = if is_dir && !over_shelf && sidebar_folder.is_none() {
        state.drop_bounds.group_at(point)
    } else {
        None
    };
    if d.phase == Phase::Move {
        if let Some(drag) = &mut state.internal_drag {
            drag.pointer_x = x;
            drag.pointer_y = y;
        } else {
            // Use the same axis slop as Rune's click recognition.
            if d.dx.abs().max(d.dy.abs()) <= DRAG_THRESHOLD_DIP {
                tx.live_only();
                return;
            }
            state.dismiss_popups();
            state.internal_drag = Some(FilesInternalDrag {
                paths: paths(state),
                from_shelf,
                is_dir,
                pointer_x: x,
                pointer_y: y,
            });
        }
        state.sidebar_drop_hover_path = sidebar_folder;
        state.group_hover = group;
        state.shelf_drag_hover = over_shelf;
        return;
    }

    state.shelf_drag_hover = false;
    state.sidebar_drop_hover_path = None;
    state.group_hover = None;
    let Some(drag) = state.internal_drag.take() else {
        tx.live_only();
        return;
    };
    let mods = tx.mods();
    let is_move = mods.shift && !mods.ctrl;
    if let Some(drop) = &state.on_window_drop
        && let Some(point) = d.screen_point()
        && (from_shelf || !state.active_tab().is_some_and(|tab| tab.is_archive_view))
        && drop(point, &drag.paths, is_move)
    {
        return;
    }
    // Dropping onto a concrete sidebar directory transfers files into that directory;
    // dropping onto a custom group header/empty body still pins dragged folders.
    if let Some(target_path) = sidebar_folder {
        if (drag.from_shelf || !state.active_tab().is_some_and(|tab| tab.is_archive_view))
            && !drag.paths.is_empty()
        {
            state.dispatch(FilesAction::FileOp(FilesFileOpAction::DropFilesIntoPath {
                target_path,
                paths: drag.paths,
                is_move,
            }));
        }
    } else if let Some(group) = group {
        if state.are_folders(&drag.paths) {
            state.dispatch(FilesAction::Nav(FilesNavAction::PinFolders { group, paths: drag.paths }));
        }
    } else if drag.from_shelf && !over_shelf {
        if let Some(path) = drag.paths.into_iter().next() {
            state.dispatch(FilesAction::Shelf(FilesShelfAction::Remove(path)));
        }
    } else if !drag.from_shelf && over_shelf && !drag.paths.is_empty() {
        state.dispatch(FilesAction::Shelf(FilesShelfAction::DropPaths(drag.paths)));
    }
}

/// Renders the cursor-following translucent floating drag capsule in the topmost overlay layer.
pub(super) fn build_internal_drag_overlay(
    state: &NanoFilesState,
    win_w: f32,
    win_h: f32,
    theme: &MacTheme,
    colors: &FilesColors,
) -> Option<El> {
    let drag = state.internal_drag.as_ref()?;
    let first_path = drag.paths.first()?;
    let label = basename_of(first_path);
    let count = drag.paths.len();
    let is_dir = drag.is_dir;
    let palette = theme.palette();

    let glyph = if is_dir {
        &MacIcon::FOLDER
    } else {
        &MacIcon::DOC
    };
    let tint = if is_dir {
        colors.icon_folder
    } else {
        colors.icon_document
    };

    let mut pill = row()
        .key("nanofiles-internal-drag-pill")
        .max_w(DRAG_PILL_MAX_W_DIP)
        .h(DRAG_PILL_H_DIP)
        .px(10.0)
        .gap(6.0)
        .radius(15.0)
        .continuous_corners()
        .center_y()
        .fill(colors.drag_ghost_bg)
        .border(1.0, colors.drag_ghost_border)
        .transition(Transition::none())
        .motion(Spring::NONE)
        .inert()
        .child(icon(glyph, 14.0).color(tint).a11y_hidden())
        .child(
            text(label)
                .font(TextStyle::new(12.0, 520.0))
                .color(palette.label_primary)
                .truncate()
                .shrink(),
        );

    if count > 1 {
        pill = pill.child(
            row()
                .key("nanofiles-internal-drag-count")
                .h(18.0)
                .px(6.0)
                .radius(9.0)
                .fill(colors.drag_ghost_badge_bg)
                .center()
                .child(
                    text(count.to_string())
                        .font(TextStyle::new(10.5, 650.0))
                        .color(Color::WHITE),
                ),
        );
    }

    let x = (drag.pointer_x + DRAG_PILL_OFFSET_DIP)
        .clamp(8.0, (win_w - DRAG_PILL_MAX_W_DIP - 8.0).max(8.0));
    let y = (drag.pointer_y + DRAG_PILL_OFFSET_DIP)
        .clamp(8.0, (win_h - DRAG_PILL_H_DIP - 8.0).max(8.0));

    Some(
        el().key("nanofiles-internal-drag-layer")
            .w_full()
            .h_full()
            .inert()
            .child(
                el().absolute(x, y)
                    .transition(Transition::none())
                    .motion(Spring::NONE)
                    .inert()
                    .child(pill),
            ),
    )
}

pub(super) fn basename_of(path: &str) -> &str {
    let trimmed = path.trim_end_matches(['\\', '/']);
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
}
