//! Sticky 28pt sortable column header bar and column width metrics for NanoFiles List view.

use macos_kit::MacTheme;
use macos_kit::icons::MacIcon;
use rune::{El, TextStyle, el, icon, row, spacer, text};

use shell_ui::colors::FilesColors;
use shell_ui::i18n::files::FilesStrings;

use super::model::{FilesAction, FilesViewAction, FilesSortDir, FilesSortField, NANOFILES_LIST_HEADER_HEIGHT_DIP};
use super::state::NanoFilesState;

pub(super) const ROW_INSET_X_DIP: f32 = 10.0;
pub(super) const COL_MODIFIED_W_DIP: f32 = 148.0;
pub(super) const COL_SIZE_W_DIP: f32 = 88.0;
pub(super) const COL_KIND_W_DIP: f32 = 112.0;

/// Builds the 28pt sticky sortable column header (`Name | Date Modified | Size | Kind`).
pub(super) fn build_sticky_header(
    state: &NanoFilesState,
    s: &FilesStrings,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let divider = || {
        el().size(theme.hairline_dip(), 14.0)
            .fill(colors.column_divider)
            .a11y_hidden()
    };

    row()
        .key("nanofiles-list-header")
        .w_full()
        .h(NANOFILES_LIST_HEADER_HEIGHT_DIP)
        .px(ROW_INSET_X_DIP)
        .center_y()
        .fill(colors.header_bg)
        .child(build_header_cell(
            "name",
            s.col_name,
            FilesSortField::Name,
            None,
            false,
            state,
            theme,
            colors,
        ))
        .child(divider())
        .child(build_header_cell(
            "modified",
            s.col_modified,
            FilesSortField::Modified,
            Some(COL_MODIFIED_W_DIP),
            false,
            state,
            theme,
            colors,
        ))
        .child(divider())
        .child(build_header_cell(
            "size",
            s.col_size,
            FilesSortField::Size,
            Some(COL_SIZE_W_DIP),
            true,
            state,
            theme,
            colors,
        ))
        .child(divider())
        .child(build_header_cell(
            "kind",
            s.col_kind,
            FilesSortField::Kind,
            Some(COL_KIND_W_DIP),
            false,
            state,
            theme,
            colors,
        ))
}

#[allow(clippy::too_many_arguments)]
fn build_header_cell(
    slug: &'static str,
    label: &'static str,
    field: FilesSortField,
    fixed_w: Option<f32>,
    right_align: bool,
    state: &NanoFilesState,
    theme: &MacTheme,
    colors: &FilesColors,
) -> El {
    let palette = theme.palette();
    let active = state.sort_field == field;
    let next_dir = if active {
        state.sort_dir.toggled()
    } else if field == FilesSortField::Modified || field == FilesSortField::Size {
        FilesSortDir::Desc
    } else {
        FilesSortDir::Asc
    };

    let mut cell = row()
        .key(format!("nanofiles-col-hdr-{slug}"))
        .role("button")
        .label(label)
        .h(NANOFILES_LIST_HEADER_HEIGHT_DIP)
        .px(10.0)
        .gap(4.0)
        .center_y()
        .hover(colors.row_hover_bg)
        .hit()
        .on_press(move |st: &mut NanoFilesState| {
            st.dismiss_popups();
            st.sort_field = field;
            st.sort_dir = next_dir;
            st.dispatch(FilesAction::View(FilesViewAction::SetSort(field, next_dir)));
        });

    cell = if let Some(w) = fixed_w {
        cell.w(w)
    } else {
        cell.grow(1.0).shrink().min_w(160.0)
    };

    let label_el = text(label)
        .font(TextStyle::new(11.5, if active { 620.0 } else { 510.0 }))
        .color(if active {
            palette.label_primary
        } else {
            palette.label_secondary
        })
        .truncate();

    if right_align {
        cell = cell.child(spacer()).child(label_el);
    } else {
        cell = cell.child(label_el).child(spacer());
    }

    if active {
        let sort_glyph = match state.sort_dir {
            FilesSortDir::Asc => &MacIcon::LIST_SORT_ASC,
            FilesSortDir::Desc => &MacIcon::LIST_SORT_DESC,
        };
        cell = cell.child(
            icon(sort_glyph, 11.0)
                .color(palette.label_secondary)
                .a11y_hidden(),
        );
    }
    cell
}
