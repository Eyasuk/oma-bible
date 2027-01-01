//! The tile workspace: the reading column, the studies sidebar, the
//! interlinear, word study and other study tools as resizable tiles.
//!
//! Every tile has its own header with a close button, can be dragged by its
//! header into another column, and tools dragged from the dock drop into the
//! column under the pointer. Columns resize horizontally and tiles inside a
//! column resize vertically.

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::{
    ActiveTheme, Icon, h_flex, h_resizable, resizable_panel, v_flex, v_resizable,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use oma_bible_core::original::OriginalWord;
use oma_bible_core::studies::StudyVerse;

use crate::app::{NoteTarget, OmaBibleApp, Overlay, Screen, chip, format_note_date};
use crate::explore::Fetch;
use crate::reader::ReaderView;
use crate::tools::Tool;

/// The tiles that can live in the workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileKind {
    Sidebar,
    Reader,
    Interlinear,
    WordStudy,
    Study,
    Commentary,
    CrossReferences,
    Footnotes,
    Note,
    Notepad,
}

impl TileKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sidebar => "Sidebar",
            Self::Reader => "Reader",
            Self::Interlinear => "Interlinear",
            Self::WordStudy => "Word study",
            Self::Study => "Study",
            Self::Commentary => "Commentary",
            Self::CrossReferences => "Cross-references",
            Self::Footnotes => "Footnotes",
            Self::Note => "Notes",
            Self::Notepad => "Notepad",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Self::Sidebar => IconName::LibraryBig,
            Self::Reader => IconName::BookOpen,
            Self::Interlinear => IconName::BookOpenText,
            Self::WordStudy => IconName::Languages,
            Self::Study => IconName::Waypoints,
            Self::Commentary => IconName::BookText,
            Self::CrossReferences => IconName::Link,
            Self::Footnotes => IconName::TextQuote,
            Self::Note => IconName::StickyNote,
            Self::Notepad => IconName::NotebookText,
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar",
            Self::Reader => "reader",
            Self::Interlinear => "interlinear",
            Self::WordStudy => "word_study",
            Self::Study => "study",
            Self::Commentary => "commentary",
            Self::CrossReferences => "references",
            Self::Footnotes => "footnotes",
            Self::Note => "note",
            Self::Notepad => "notepad",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "sidebar" => Self::Sidebar,
            "reader" => Self::Reader,
            "interlinear" => Self::Interlinear,
            "word_study" => Self::WordStudy,
            "study" => Self::Study,
            "commentary" => Self::Commentary,
            "references" => Self::CrossReferences,
            "footnotes" => Self::Footnotes,
            "note" => Self::Note,
            "notepad" => Self::Notepad,
            _ => return None,
        })
    }

    /// The tile a dock tool opens when clicked or dropped on the workspace.
    pub fn from_tool(tool: Tool) -> Option<Self> {
        Some(match tool {
            Tool::Note => Self::Note,
            Tool::Notepad => Self::Notepad,
            Tool::Explore => Self::Study,
            Tool::Sidebar => Self::Sidebar,
            Tool::Reader => Self::Reader,
            Tool::Interlinear => Self::Interlinear,
            Tool::WordStudy => Self::WordStudy,
            Tool::Commentary => Self::Commentary,
            Tool::CrossReferences => Self::CrossReferences,
            Tool::Footnotes => Self::Footnotes,
            _ => return None,
        })
    }

    /// The default three-column workspace: sidebar, reader, and the study
    /// rail with the interlinear over the word study.
    pub fn default_layout() -> Vec<Vec<Self>> {
        vec![
            vec![Self::Sidebar],
            vec![Self::Reader],
            vec![Self::Interlinear, Self::WordStudy],
        ]
    }

    pub fn layout_from_settings(saved: Option<&[Vec<String>]>) -> Vec<Vec<Self>> {
        let Some(saved) = saved else {
            return Self::default_layout();
        };
        let mut seen = Vec::new();
        let mut columns = Vec::new();
        for column in saved {
            let mut tiles = Vec::new();
            for key in column {
                if let Some(kind) = Self::from_key(key)
                    && !seen.contains(&kind)
                {
                    seen.push(kind);
                    tiles.push(kind);
                }
            }
            if !tiles.is_empty() {
                columns.push(tiles);
            }
        }
        columns
    }

    fn layout_to_settings(columns: &[Vec<Self>]) -> Vec<Vec<String>> {
        columns
            .iter()
            .map(|column| column.iter().map(|kind| kind.key().to_string()).collect())
            .collect()
    }
}

/// A tool or tile being dragged onto the workspace.
#[derive(Clone, Debug)]
pub struct TileDrag {
    pub kind: TileKind,
    /// The tile's spot when moving an existing tile; `None` for a dock tool.
    pub from: Option<(usize, usize)>,
}

/// The small pill that follows the pointer while a tool or tile is dragged.
pub(crate) struct TileDragPreview {
    kind: TileKind,
}

impl TileDragPreview {
    pub(crate) fn new(kind: TileKind) -> Self {
        Self { kind }
    }
}

impl Render for TileDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .items_center()
            .gap(px(7.))
            .px(px(11.))
            .py(px(7.))
            .rounded(px(10.))
            .bg(cx.theme().popover)
            .border_1()
            .border_color(cx.theme().accent)
            .shadow_md()
            .child(
                Icon::new(self.kind.icon())
                    .size(px(14.))
                    .text_color(cx.theme().accent),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(cx.theme().foreground)
                    .child(self.kind.label()),
            )
    }
}

impl OmaBibleApp {
    /// Turn the tile workspace on or off and remember the choice.
    pub fn toggle_study_split(&mut self, cx: &mut Context<Self>) {
        self.settings.study_split = !self.settings.study_split;
        let _ = self.settings.save();
        let on = self.settings.study_split;
        if on {
            self.overlay = Overlay::None;
            self.screen = Screen::Reader;
            self.scroll_to_verse_later(cx);
        }
        let message = if on {
            "Tile workspace · drag tools from the dock onto a column · × closes a tile · Ctrl+B closes"
        } else {
            "Tile workspace closed"
        };
        self.set_status(message, cx);
    }

    pub fn has_tile(&self, kind: TileKind) -> bool {
        self.tile_columns
            .iter()
            .any(|column| column.contains(&kind))
    }

    fn save_tile_layout(&mut self) {
        self.settings.tile_layout = Some(TileKind::layout_to_settings(&self.tile_columns));
        let _ = self.settings.save();
    }

    /// Add a tile if it is not open yet, in the column where its kind
    /// usually lives.
    pub fn ensure_tile(&mut self, kind: TileKind, cx: &mut Context<Self>) {
        if self.has_tile(kind) {
            return;
        }
        match kind {
            TileKind::Sidebar => {
                self.tile_columns.insert(0, vec![TileKind::Sidebar]);
            }
            TileKind::Reader => {
                let index = usize::from(
                    self.tile_columns
                        .first()
                        .is_some_and(|column| column.contains(&TileKind::Sidebar)),
                );
                let index = index.min(self.tile_columns.len());
                self.tile_columns.insert(index, vec![TileKind::Reader]);
            }
            _ => {
                let needs_rail = self.tile_columns.last().is_none_or(|column| {
                    column
                        .iter()
                        .all(|tile| matches!(tile, TileKind::Sidebar | TileKind::Reader))
                });
                if needs_rail {
                    self.tile_columns.push(vec![kind]);
                } else if let Some(column) = self.tile_columns.last_mut() {
                    column.push(kind);
                }
            }
        }
        if kind == TileKind::Reader {
            self.scroll_to_verse_later(cx);
        }
        self.save_tile_layout();
        cx.notify();
    }

    /// Close one tile and remember the new layout.
    pub fn remove_tile(&mut self, kind: TileKind, cx: &mut Context<Self>) {
        let mut removed = false;
        for column in &mut self.tile_columns {
            if let Some(index) = column.iter().position(|tile| *tile == kind) {
                column.remove(index);
                removed = true;
                break;
            }
        }
        self.tile_columns.retain(|column| !column.is_empty());
        if removed {
            self.save_tile_layout();
            self.set_status(
                format!(
                    "{} tile closed · drag a tool from the dock to add a tile",
                    kind.label()
                ),
                cx,
            );
        }
        cx.notify();
    }

    /// Dock click in the workspace: close an open tile, or open it.
    pub fn toggle_tile(&mut self, kind: TileKind, cx: &mut Context<Self>) {
        self.overlay = Overlay::None;
        if self.screen == Screen::Reader && self.settings.study_split && self.has_tile(kind) {
            self.remove_tile(kind, cx);
            return;
        }
        let was_workspace = self.screen == Screen::Reader && self.settings.study_split;
        if !was_workspace {
            self.screen = Screen::Reader;
            self.settings.study_split = true;
            let _ = self.settings.save();
            self.scroll_to_verse_later(cx);
        }
        self.ensure_tile(kind, cx);
        self.set_status(format!("{} tile opened", kind.label()), cx);
        cx.notify();
    }

    /// Restore the default sidebar / reader / study rail layout.
    pub fn restore_tile_layout(&mut self, cx: &mut Context<Self>) {
        self.tile_columns = TileKind::default_layout();
        self.save_tile_layout();
        self.scroll_to_verse_later(cx);
        self.set_status("Default tiles restored", cx);
        cx.notify();
    }

    /// Drop a dock tool or a dragged tile into a column (`None` appends to
    /// the last column), at `row` or the end of the column.
    pub fn drop_tile(
        &mut self,
        drag: &TileDrag,
        column: Option<usize>,
        row: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let kind = drag.kind;
        if self.tile_columns.is_empty() {
            self.tile_columns.push(Vec::new());
        }
        let mut target_col = column
            .map(|index| index.min(self.tile_columns.len() - 1))
            .unwrap_or(self.tile_columns.len() - 1);
        if self.tile_columns[target_col].is_empty() && column.is_none() {
            target_col = self.tile_columns.len() - 1;
        }

        // A tile lives in one place, so take it out of its old column first.
        let mut removed_from = None;
        if let Some((from_col, from_row)) = drag.from
            && let Some(col) = self.tile_columns.get_mut(from_col)
            && col.get(from_row) == Some(&kind)
        {
            col.remove(from_row);
            removed_from = Some((from_col, from_row));
        }
        if removed_from.is_none() {
            for (col_index, col) in self.tile_columns.iter_mut().enumerate() {
                if let Some(row_index) = col.iter().position(|tile| *tile == kind) {
                    col.remove(row_index);
                    removed_from = Some((col_index, row_index));
                    break;
                }
            }
        }
        let mut insert_row = row;
        if let Some((from_col, from_row)) = removed_from {
            if from_col == target_col && insert_row.is_some_and(|index| index > from_row) {
                insert_row = insert_row.map(|index| index - 1);
            }
            if from_col < target_col && self.tile_columns[from_col].is_empty() {
                self.tile_columns.remove(from_col);
                target_col -= 1;
            }
        }
        let column = &mut self.tile_columns[target_col];
        let index = insert_row.unwrap_or(column.len()).min(column.len());
        column.insert(index, kind);
        self.tile_columns.retain(|column| !column.is_empty());
        if kind == TileKind::Reader {
            self.scroll_to_verse_later(cx);
        }
        self.save_tile_layout();
        self.set_status(format!("{} tile placed", kind.label()), cx);
        cx.notify();
    }

    /// Dropping a tool on the plain reader opens the tile workspace with
    /// the tool tiled there.
    pub fn drop_tile_on_reader(&mut self, drag: &TileDrag, cx: &mut Context<Self>) {
        if self.screen != Screen::Reader {
            return;
        }
        let was_workspace = self.settings.study_split;
        if !was_workspace {
            self.overlay = Overlay::None;
            self.settings.study_split = true;
            let _ = self.settings.save();
            self.scroll_to_verse_later(cx);
            if self.has_tile(drag.kind) {
                self.set_status(
                    format!("{} tile is open in the workspace", drag.kind.label()),
                    cx,
                );
                cx.notify();
                return;
            }
        }
        self.drop_tile(drag, None, None, cx);
    }

    /// Open a study from the sidebar without leaving the workspace: the
    /// notepad shows up as a tile.
    pub(crate) fn open_study_in_workspace(
        &mut self,
        id: u64,
        focus_title: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_study_editor(id, focus_title, window, cx);
        if self.settings.study_split {
            self.screen = Screen::Reader;
            self.ensure_tile(TileKind::Notepad, cx);
            cx.notify();
        }
    }

    pub(crate) fn new_study_in_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_study(window, cx);
        if self.settings.study_split {
            self.screen = Screen::Reader;
            self.ensure_tile(TileKind::Notepad, cx);
            cx.notify();
        }
    }

    /// Ctrl+N and the dock while the workspace is open: show or hide the
    /// notepad as a tile instead of leaving for the full-screen notepad.
    pub(crate) fn toggle_notepad_in_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_tile(TileKind::Notepad) {
            self.remove_tile(TileKind::Notepad, cx);
            return;
        }
        self.overlay = Overlay::None;
        let id = match &self.study_editor {
            Some(editor) => Some(editor.id),
            None => self.studies.filtered("").first().map(|study| study.id),
        };
        match id {
            Some(id) => self.open_study_editor(id, false, window, cx),
            None => self.new_study(window, cx),
        }
        self.screen = Screen::Reader;
        self.ensure_tile(TileKind::Notepad, cx);
        self.set_status("Notepad tile open", cx);
        cx.notify();
    }
}

// ── Workspace layout ────────────────────────────────────────────────────

pub fn render(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let workspace = div()
        .id("tile-workspace")
        .size_full()
        .min_h_0()
        .relative()
        .bg(cx.theme().background)
        .on_drop(cx.listener(|this, drag: &TileDrag, _, cx| {
            this.drop_tile(drag, None, None, cx);
        }))
        .drag_over::<TileDrag>(|style, _, _, cx| {
            style
                .border_2()
                .border_color(cx.theme().accent.opacity(0.55))
        });

    if app.tile_columns.is_empty() {
        return workspace.child(empty_workspace(cx)).into_any_element();
    }

    let signature = layout_signature(&app.tile_columns);
    let has_reader = app
        .tile_columns
        .iter()
        .any(|column| column.contains(&TileKind::Reader));
    let mut columns = h_resizable(SharedString::from(format!("tile-columns-{signature}")));
    for (index, tiles) in app.tile_columns.iter().enumerate() {
        let mut panel = resizable_panel().size_range(px(140.)..px(1400.));
        if let Some(width) = column_initial_width(tiles, has_reader) {
            panel = panel.size(width).fixed();
        }
        columns = columns.child(panel.child(render_column(app, index, tiles, cx)));
    }
    workspace.child(columns).into_any_element()
}

fn layout_signature(columns: &[Vec<TileKind>]) -> String {
    columns
        .iter()
        .map(|column| {
            column
                .iter()
                .map(|kind| kind.key())
                .collect::<Vec<_>>()
                .join("-")
        })
        .collect::<Vec<_>>()
        .join("_")
}

fn column_initial_width(tiles: &[TileKind], has_reader_elsewhere: bool) -> Option<Pixels> {
    if tiles.len() == 1 && tiles[0] == TileKind::Sidebar {
        return Some(px(216.));
    }
    let is_rail = !tiles.contains(&TileKind::Reader) && !tiles.contains(&TileKind::Sidebar);
    if is_rail && has_reader_elsewhere {
        return Some(px(360.));
    }
    None
}

fn render_column(
    app: &OmaBibleApp,
    column: usize,
    tiles: &[TileKind],
    cx: &mut Context<OmaBibleApp>,
) -> AnyElement {
    let signature = tiles
        .iter()
        .map(|kind| kind.key())
        .collect::<Vec<_>>()
        .join("-");
    let mut stack = v_resizable(SharedString::from(format!(
        "tile-stack-{column}-{signature}"
    )));
    for (row, kind) in tiles.iter().enumerate() {
        let panel = resizable_panel()
            .size_range(px(80.)..px(3000.))
            .child(render_tile(app, column, row, *kind, cx));
        stack = stack.child(panel);
    }

    div()
        .id(SharedString::from(format!("tile-column-{column}")))
        .size_full()
        .min_w_0()
        .min_h_0()
        .on_drop(cx.listener(move |this, drag: &TileDrag, _, cx| {
            this.drop_tile(drag, Some(column), None, cx);
        }))
        .drag_over::<TileDrag>(|style, _, _, cx| {
            style
                .border_2()
                .border_color(cx.theme().accent.opacity(0.75))
        })
        .child(stack)
        .into_any_element()
}

fn empty_workspace(cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let border = cx.theme().border;
    let foreground = cx.theme().foreground;
    let accent = cx.theme().accent;
    let hover = cx.theme().selection;

    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .p(px(24.))
        .child(
            v_flex()
                .items_center()
                .gap(px(12.))
                .px(px(30.))
                .py(px(28.))
                .rounded(px(18.))
                .border_1()
                .border_color(border)
                .bg(cx.theme().popover)
                .child(
                    Icon::new(IconName::LayoutGrid)
                        .size(px(26.))
                        .text_color(accent),
                )
                .child(
                    div()
                        .text_size(px(16.))
                        .text_color(foreground)
                        .child("Drop a tool here to tile it"),
                )
                .child(
                    div()
                        .max_w(px(380.))
                        .text_center()
                        .text_size(px(12.))
                        .line_height(px(19.))
                        .text_color(muted)
                        .child("Drag a tool from the dock and drop it on the workspace, or click a tool in the dock. Every tile can be resized, dragged by its header and closed with ×."),
                )
                .child(
                    h_flex()
                        .id("tile-restore-defaults")
                        .items_center()
                        .gap(px(6.))
                        .px(px(12.))
                        .py(px(6.))
                        .rounded(px(10.))
                        .cursor_pointer()
                        .bg(cx.theme().muted)
                        .text_size(px(12.))
                        .text_color(foreground)
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(|this, _, _, cx| this.restore_tile_layout(cx)))
                        .child(Icon::new(IconName::Columns2).size(px(14.)))
                        .child("Restore default tiles"),
                ),
        )
        .into_any_element()
}

// ── One tile ────────────────────────────────────────────────────────────

fn render_tile(
    app: &OmaBibleApp,
    column: usize,
    row: usize,
    kind: TileKind,
    cx: &mut Context<OmaBibleApp>,
) -> AnyElement {
    let border = cx.theme().border;
    let accent = cx.theme().accent;
    let muted = cx.theme().muted_foreground;
    let foreground = cx.theme().foreground;
    let hover_bg = cx.theme().selection;

    let header = h_flex()
        .id(SharedString::from(format!(
            "tile-header-{:?}-{column}-{row}",
            kind
        )))
        .w_full()
        .h(px(34.))
        .flex_shrink_0()
        .items_center()
        .gap(px(7.))
        .px(px(12.))
        .bg(cx.theme().popover)
        .border_b_1()
        .border_color(border)
        .cursor_pointer()
        .on_drag(
            TileDrag {
                kind,
                from: Some((column, row)),
            },
            move |drag, _, _, cx| {
                cx.stop_propagation();
                let kind = drag.kind;
                cx.new(|_| TileDragPreview::new(kind))
            },
        )
        .child(
            Icon::new(IconName::GripVertical)
                .size(px(12.))
                .text_color(muted),
        )
        .child(Icon::new(kind.icon()).size(px(13.)).text_color(accent))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(12.))
                .text_color(foreground)
                .child(kind.label()),
        )
        .child(div().flex_1())
        .child(
            div()
                .id(SharedString::from(format!(
                    "tile-close-{:?}-{column}-{row}",
                    kind
                )))
                .size(px(22.))
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
                .text_color(muted)
                .hover(move |style| style.bg(hover_bg).text_color(foreground))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.remove_tile(kind, cx);
                }))
                .child(Icon::new(IconName::X).size(px(12.))),
        );

    v_flex()
        .id(SharedString::from(format!(
            "tile-{:?}-{column}-{row}",
            kind
        )))
        .size_full()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .bg(cx.theme().background)
        .border_1()
        .border_color(border)
        .on_drop(cx.listener(move |this, drag: &TileDrag, _, cx| {
            this.drop_tile(drag, Some(column), Some(row), cx);
        }))
        .drag_over::<TileDrag>(|style, _, _, cx| style.border_2().border_color(cx.theme().accent))
        .child(header)
        .child(
            v_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(tile_body(app, kind, cx)),
        )
        .into_any_element()
}

fn tile_body(app: &OmaBibleApp, kind: TileKind, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    match kind {
        TileKind::Sidebar => sidebar_body(app, cx),
        TileKind::Reader => v_flex()
            .size_full()
            .min_h_0()
            .child(ReaderView::compact(cx.entity()))
            .into_any_element(),
        TileKind::Interlinear => interlinear_pane(app, cx),
        TileKind::WordStudy => word_pane(app, cx),
        TileKind::Study => crate::explore::study_tile(app, cx),
        TileKind::Commentary => crate::explore::commentary_tile(app, cx),
        TileKind::CrossReferences => crate::explore::references_tile(app, cx),
        TileKind::Footnotes => crate::explore::footnotes_tile(app, cx),
        TileKind::Note => note_tile(app, cx),
        TileKind::Notepad => notepad_tile(app, cx),
    }
}

// ── Sidebar tile ────────────────────────────────────────────────────────

#[derive(Clone, Copy)]
enum Nav {
    Today,
    Read,
    Library,
    Notes,
    Search,
}

fn sidebar_body(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let border = cx.theme().border;
    let muted = cx.theme().muted_foreground;
    let accent = cx.theme().accent;
    let foreground = cx.theme().foreground;

    let nav = v_flex().w_full().gap(px(2.)).px(px(10.)).children([
        nav_button(IconName::CalendarDays, "Today", false, Nav::Today, cx),
        nav_button(IconName::BookOpen, "Read", true, Nav::Read, cx),
        nav_button(IconName::LibraryBig, "Library", false, Nav::Library, cx),
        nav_button(IconName::StickyNote, "Notes", false, Nav::Notes, cx),
        nav_button(IconName::Search, "Search", false, Nav::Search, cx),
    ]);

    let filtered = app.filtered_studies();
    let query = app.studies_query.trim().to_string();
    let mut rows: Vec<AnyElement> = Vec::new();
    if !query.is_empty() {
        let hover = cx.theme().selection;
        rows.push(
            h_flex()
                .id("split-study-filter")
                .w_full()
                .items_center()
                .gap(px(6.))
                .px(px(10.))
                .py(px(5.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(accent)
                        .child(format!("Filtered by {query}")),
                )
                .child(
                    div()
                        .id("split-study-filter-clear")
                        .size(px(20.))
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_color(muted)
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.studies_query.clear();
                            this.studies_selected = 0;
                            cx.notify();
                        }))
                        .child(Icon::new(IconName::X).size(px(11.))),
                )
                .into_any_element(),
        );
    }
    let filtered_count = filtered.len();
    for study in filtered {
        let subtitle = study
            .verses
            .first()
            .map(|verse| {
                if verse.translation.is_empty() {
                    verse.reference()
                } else {
                    format!("{} · {}", verse.reference(), verse.translation)
                }
            })
            .unwrap_or_else(|| "No verses yet".to_string());
        let id = study.id;
        let title = study.display_title().to_string();
        let hover = cx.theme().selection;
        rows.push(
            v_flex()
                .id(SharedString::from(format!("split-study-{id}")))
                .w_full()
                .gap(px(1.))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(8.))
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.settings.study_split {
                        this.open_study_in_workspace(id, false, window, cx);
                    } else {
                        this.open_study_editor(id, false, window, cx);
                    }
                }))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(foreground)
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(muted)
                        .truncate()
                        .child(subtitle),
                )
                .into_any_element(),
        );
    }
    if rows.is_empty() && query.is_empty() {
        rows.push(
            div()
                .px(px(10.))
                .py(px(8.))
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(muted)
                .child("No studies yet. + starts one, or add a verse with a.")
                .into_any_element(),
        );
    } else if rows.is_empty() {
        rows.push(
            div()
                .px(px(10.))
                .py(px(8.))
                .text_size(px(12.))
                .line_height(px(18.))
                .text_color(muted)
                .child(format!("No studies match {query}."))
                .into_any_element(),
        );
    }

    let translation = app
        .translation()
        .map(|translation| translation.abbreviation.clone())
        .unwrap_or_else(|| "—".to_string());
    let footer = format!("{} · {}", translation, app.themes.active().name);
    let hover = cx.theme().selection;

    v_flex()
        .id("split-sidebar")
        .size_full()
        .min_h_0()
        .bg(cx.theme().popover)
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap(px(8.))
                .px(px(16.))
                .pt(px(16.))
                .pb(px(12.))
                .child(
                    Icon::new(IconName::BookOpen)
                        .size(px(17.))
                        .text_color(accent),
                )
                .child(
                    div()
                        .text_size(px(14.))
                        .text_color(foreground)
                        .child("Oma Bible"),
                )
                .child(div().flex_1())
                .child(div().text_size(px(10.)).text_color(muted).child("STUDY")),
        )
        .child(nav)
        .child(
            div()
                .w_full()
                .h(px(1.))
                .flex_shrink_0()
                .bg(border)
                .my(px(12.)),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .px(px(16.))
                .pb(px(6.))
                .child(div().flex_1().text_size(px(10.)).text_color(muted).child(
                    if query.is_empty() {
                        format!("STUDIES · {}", app.studies.len())
                    } else {
                        format!("STUDIES · {} OF {}", filtered_count, app.studies.len())
                    },
                ))
                .child(
                    div()
                        .id("split-new-study")
                        .size(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .text_color(muted)
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(|this, _, window, cx| {
                            if this.settings.study_split {
                                this.new_study_in_workspace(window, cx);
                            } else {
                                this.new_study(window, cx);
                            }
                        }))
                        .child(Icon::new(IconName::Plus).size(px(13.))),
                ),
        )
        .child(
            v_flex()
                .id("split-studies")
                .flex_1()
                .min_h_0()
                .w_full()
                .gap(px(2.))
                .px(px(10.))
                .pb(px(10.))
                .overflow_y_scroll()
                .children(rows),
        )
        .child(
            h_flex()
                .id("split-sidebar-footer")
                .w_full()
                .items_center()
                .gap(px(8.))
                .px(px(14.))
                .py(px(10.))
                .border_t_1()
                .border_color(border)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(|this, _, _, cx| this.open_settings_sheet(cx)))
                .child(
                    Icon::new(IconName::Settings)
                        .size(px(13.))
                        .text_color(muted),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(muted)
                        .child(footer),
                ),
        )
        .into_any_element()
}

fn nav_button(
    icon: IconName,
    label: &'static str,
    active: bool,
    action: Nav,
    cx: &mut Context<OmaBibleApp>,
) -> AnyElement {
    let text = if active {
        cx.theme().accent
    } else {
        cx.theme().foreground
    };
    let icon_color = if active {
        cx.theme().accent
    } else {
        cx.theme().muted_foreground
    };
    let hover = cx.theme().selection;
    h_flex()
        .id(SharedString::from(format!("split-nav-{label}")))
        .w_full()
        .items_center()
        .gap(px(10.))
        .px(px(10.))
        .py(px(7.))
        .rounded(px(8.))
        .cursor_pointer()
        .text_size(px(13.))
        .text_color(text)
        .hover(move |style| style.bg(hover))
        .on_click(cx.listener(move |this, _, window, cx| match action {
            Nav::Today => this.open_plans(cx),
            Nav::Read => {
                this.overlay = Overlay::None;
                this.screen = Screen::Reader;
                this.set_status("Reading", cx);
            }
            Nav::Library => this.open_translations(Screen::Reader, cx),
            Nav::Notes => this.open_study(cx),
            Nav::Search => this.open_search(window, cx),
        }))
        .child(Icon::new(icon).size(px(15.)).text_color(icon_color))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .into_any_element()
}

// ── Interlinear and word study tiles ────────────────────────────────────

fn interlinear_pane(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let border = cx.theme().border;
    let muted = cx.theme().muted_foreground;
    let foreground = cx.theme().foreground;
    let accent = cx.theme().accent;
    let reference = app
        .explore
        .target
        .as_ref()
        .map(|target| format!("{}:{}", target.chapter, target.verse))
        .unwrap_or_default();

    let header = h_flex()
        .w_full()
        .items_center()
        .gap(px(7.))
        .px(px(16.))
        .py(px(10.))
        .border_b_1()
        .border_color(border)
        .child(
            Icon::new(IconName::BookOpenText)
                .size(px(14.))
                .text_color(accent),
        )
        .child(
            div()
                .text_size(px(13.))
                .text_color(foreground)
                .child("Interlinear"),
        )
        .when(!reference.is_empty(), |row| {
            row.child(
                div()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(reference.clone()),
            )
        })
        .child(div().flex_1())
        .child(div().text_size(px(11.)).text_color(muted).child("Original"));

    let body: AnyElement = match app.target_words() {
        None | Some(Fetch::Loading) => note("Loading original words…", cx),
        Some(Fetch::Failed(error)) => {
            note(format!("Could not load the original words: {error}"), cx)
        }
        Some(Fetch::Ready(words)) if words.is_empty() => {
            note("No original-language words for this verse.", cx)
        }
        Some(Fetch::Ready(words)) => {
            let picked = app.picked_word().unwrap_or(0);
            let rtl = words.first().is_some_and(OriginalWord::is_rtl);
            let mut chips: Vec<AnyElement> = Vec::with_capacity(words.len());
            for (index, word) in words.iter().enumerate() {
                chips.push(word_chip(index, word, index == picked, cx));
            }
            h_flex()
                .w_full()
                .flex_wrap()
                .gap(px(5.))
                .p(px(14.))
                .when(rtl, |flow| flow.flex_row_reverse())
                .children(chips)
                .into_any_element()
        }
    };

    v_flex()
        .size_full()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .child(header)
        .child(
            v_flex()
                .id("split-interlinear")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .child(body),
        )
        .into_any_element()
}

fn word_chip(
    index: usize,
    word: &OriginalWord,
    picked: bool,
    cx: &mut Context<OmaBibleApp>,
) -> AnyElement {
    let foreground = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let accent = cx.theme().accent;
    let border = cx.theme().border;
    let hover = cx.theme().muted;
    let picked_bg = cx.theme().muted;
    v_flex()
        .id(SharedString::from(format!("split-word-{index}")))
        .items_center()
        .gap(px(1.))
        .px(px(8.))
        .py(px(6.))
        .rounded(px(9.))
        .border_1()
        .border_color(if picked { accent } else { border })
        .when(picked, |chip| chip.bg(picked_bg))
        .when(!picked, |chip| chip.hover(move |style| style.bg(hover)))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| this.pick_word(index, cx)))
        .child(
            div()
                .text_size(px(18.))
                .text_color(foreground)
                .child(word.text.clone()),
        )
        .child(
            div()
                .text_size(px(10.))
                .text_color(muted)
                .child(word.transliteration.clone().unwrap_or_default()),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(if picked { accent } else { muted })
                .child(word.gloss.clone().unwrap_or_else(|| "—".to_string())),
        )
        .into_any_element()
}

fn word_pane(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let border = cx.theme().border;
    let muted = cx.theme().muted_foreground;
    let foreground = cx.theme().foreground;
    let accent = cx.theme().accent;

    let total = match app.target_words() {
        Some(Fetch::Ready(words)) => words.len(),
        _ => 0,
    };
    let picked = app.picked_word().unwrap_or(0);
    let counter = if total == 0 {
        String::new()
    } else {
        format!("{} of {}", picked + 1, total)
    };

    let mut header = h_flex()
        .w_full()
        .items_center()
        .gap(px(7.))
        .px(px(16.))
        .py(px(10.))
        .border_b_1()
        .border_color(border)
        .child(
            Icon::new(IconName::Languages)
                .size(px(14.))
                .text_color(accent),
        )
        .child(
            div()
                .text_size(px(13.))
                .text_color(foreground)
                .child("Word study"),
        )
        .child(div().flex_1());
    if total > 0 {
        header = header
            .child(arrow_button(
                "split-word-prev",
                IconName::ChevronLeft,
                -1,
                cx,
            ))
            .child(
                div()
                    .min_w(px(44.))
                    .text_center()
                    .text_size(px(11.))
                    .text_color(muted)
                    .child(counter),
            )
            .child(arrow_button(
                "split-word-next",
                IconName::ChevronRight,
                1,
                cx,
            ));
    }

    v_flex()
        .size_full()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .child(header)
        .child(
            v_flex()
                .id("split-word-study")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .px(px(16.))
                .py(px(14.))
                .child(word_body(app, cx)),
        )
        .into_any_element()
}

fn arrow_button(
    id: &'static str,
    icon: IconName,
    delta: isize,
    cx: &mut Context<OmaBibleApp>,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let hover = cx.theme().selection;
    div()
        .id(id)
        .size(px(24.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .text_color(muted)
        .hover(move |style| style.bg(hover))
        .on_click(cx.listener(move |this, _, _, cx| this.step_word(delta, cx)))
        .child(Icon::new(icon).size(px(14.)))
        .into_any_element()
}

fn word_body(app: &OmaBibleApp, cx: &App) -> AnyElement {
    let words = match app.target_words() {
        None | Some(Fetch::Loading) => return note("Loading the original words…", cx),
        Some(Fetch::Failed(error)) => {
            return note(format!("Could not load the original words: {error}"), cx);
        }
        Some(Fetch::Ready(words)) => words,
    };
    if words.is_empty() {
        return note("No original-language words for this verse.", cx);
    }
    let picked = app.picked_word().unwrap_or(0);
    let Some(word) = words.get(picked) else {
        return note("No original-language words for this verse.", cx);
    };

    let muted = cx.theme().muted_foreground;
    let foreground = cx.theme().foreground;
    let accent = cx.theme().accent;
    let border = cx.theme().border;

    let language = match word.language.as_str() {
        "hebrew" => "Hebrew",
        "aramaic" => "Aramaic",
        "greek" => "Greek",
        other => other,
    };
    let facts = [
        Some(language.to_string()),
        word.strongs
            .clone()
            .map(|strongs| format!("Strong's {strongs}")),
        word.parsing.clone(),
    ]
    .into_iter()
    .flatten()
    .filter(|fact| !fact.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");

    let mut body = v_flex().w_full().gap(px(12.)).child(
        h_flex()
            .items_baseline()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(30.))
                    .text_color(foreground)
                    .child(word.text.clone()),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(muted)
                    .child(word.transliteration.clone().unwrap_or_default()),
            ),
    );
    if !facts.is_empty() {
        body = body.child(div().text_size(px(12.)).text_color(muted).child(facts));
    }

    body = body.child(div().w_full().h(px(1.)).bg(border));
    body = body.child(section_label("Meaning", cx));
    if let Some(gloss) = word.gloss.clone().filter(|gloss| !gloss.is_empty()) {
        body = body.child(
            div()
                .text_size(px(13.))
                .text_color(accent)
                .child(format!("In this verse: “{gloss}”")),
        );
    }

    body = body.child(
        match word
            .strongs
            .as_ref()
            .and_then(|strongs| app.explore.lexicon.get(strongs))
        {
            _ if word.strongs.is_none() => note("No Strong's number for this word.", cx),
            None | Some(Fetch::Loading) => note("Loading the lexicon…", cx),
            Some(Fetch::Failed(error)) => note(format!("Could not load the lexicon: {error}"), cx),
            Some(Fetch::Ready(None)) => note("No lexicon entry for this word.", cx),
            Some(Fetch::Ready(Some(entry))) => {
                let mut senses = v_flex().w_full().gap(px(12.));
                for sense in &entry.senses {
                    senses = senses.child(
                        v_flex()
                            .w_full()
                            .gap(px(4.))
                            .child(
                                h_flex()
                                    .items_baseline()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .text_color(foreground)
                                            .child(sense.lemma.clone()),
                                    )
                                    .child(div().text_size(px(11.)).text_color(muted).child(
                                        format!(
                                            "{} · {}",
                                            sense.transliteration, sense.part_of_speech
                                        ),
                                    )),
                            )
                            .when(!sense.gloss.is_empty(), |block| {
                                block.child(
                                    div()
                                        .text_size(px(13.))
                                        .text_color(accent)
                                        .child(sense.gloss.clone()),
                                )
                            })
                            .children(sense.paragraphs().into_iter().map(|line| {
                                div()
                                    .w_full()
                                    .text_size(px(13.))
                                    .line_height(px(21.))
                                    .text_color(foreground)
                                    .child(line)
                            })),
                    );
                }
                senses.into_any_element()
            }
        },
    );

    if word.parsing_full.is_some() || word.parsing.is_some() {
        body = body.child(section_label("Grammar", cx));
        if let Some(parsing) = word.parsing_full.clone() {
            body = body.child(
                div()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(foreground)
                    .child(parsing),
            );
        }
        if let Some(parsing) = word.parsing.clone() {
            body = body.child(div().text_size(px(12.)).text_color(muted).child(parsing));
        }
    }

    body.child(
        div()
            .pt(px(4.))
            .text_size(px(10.))
            .line_height(px(15.))
            .text_color(muted)
            .child(
                "Words: Berean Standard Bible interlinear (public domain). Lexicon: STEPBible.org / Tyndale House brief lexicons (TBESH, TBESG), CC BY 4.0.",
            ),
    )
    .into_any_element()
}

fn section_label(text: &'static str, cx: &App) -> AnyElement {
    div()
        .pt(px(2.))
        .text_size(px(10.))
        .text_color(cx.theme().muted_foreground)
        .child(text.to_uppercase())
        .into_any_element()
}

fn note(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .w_full()
        .p(px(16.))
        .text_size(px(13.))
        .line_height(px(21.))
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
        .into_any_element()
}

// ── Notes tile ──────────────────────────────────────────────────────────

fn tile_icon_button(
    id: SharedString,
    icon: IconName,
    cx: &mut Context<OmaBibleApp>,
    action: impl Fn(&mut OmaBibleApp, &mut Window, &mut Context<OmaBibleApp>) + 'static,
) -> AnyElement {
    let hover_bg = cx.theme().muted;
    let hover_fg = cx.theme().foreground;
    div()
        .id(id)
        .size(px(24.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .text_color(cx.theme().muted_foreground)
        .hover(move |style| style.bg(hover_bg).text_color(hover_fg))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            action(this, window, cx);
        }))
        .child(Icon::new(icon).size(px(13.)))
        .into_any_element()
}

fn note_tile(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let Some((translation, book, chapter, verse)) = app.current_reference() else {
        return note("No verse selected.", cx);
    };
    let target = NoteTarget {
        translation,
        book: book.clone(),
        chapter,
        verse,
    };
    let reference = format!("{} {}:{}", book, chapter, verse);
    let notes: Vec<(u64, String, u64)> = app
        .verse_notes(&target)
        .iter()
        .map(|note| (note.id, note.body.clone(), note.updated.max(note.created)))
        .collect();

    let notes_empty = notes.is_empty();
    let border = cx.theme().border;
    let muted = cx.theme().muted_foreground;
    let foreground = cx.theme().foreground;
    let accent = cx.theme().accent;
    let hover = cx.theme().selection;

    let header = h_flex()
        .w_full()
        .items_center()
        .gap(px(8.))
        .px(px(14.))
        .py(px(10.))
        .child(
            Icon::new(IconName::StickyNote)
                .size(px(14.))
                .text_color(accent),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.))
                .text_color(muted)
                .child(format!("NOTES ON {}", reference.to_uppercase())),
        )
        .child(
            h_flex()
                .id("tile-note-new")
                .flex_shrink_0()
                .items_center()
                .gap(px(5.))
                .px(px(9.))
                .py(px(4.))
                .rounded_full()
                .cursor_pointer()
                .bg(cx.theme().muted)
                .text_size(px(11.))
                .text_color(foreground)
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(|this, _, window, cx| this.open_note_for_current(window, cx)))
                .child(Icon::new(IconName::Plus).size(px(12.)))
                .child("New note"),
        );

    let mut cards = v_flex().w_full().gap(px(10.));
    for (id, body, date) in notes {
        let target = target.clone();
        cards = cards.child(
            v_flex()
                .id(SharedString::from(format!("tile-note-card-{id}")))
                .w_full()
                .gap(px(8.))
                .px(px(14.))
                .py(px(12.))
                .rounded(px(12.))
                .bg(cx.theme().popover)
                .border_1()
                .border_color(border)
                .child(crate::app::note_body(&body, 14., cx))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(muted)
                                .child(format_note_date(date)),
                        )
                        .child(
                            h_flex()
                                .gap(px(2.))
                                .child(tile_icon_button(
                                    SharedString::from(format!("tile-note-edit-{id}")),
                                    IconName::Pencil,
                                    cx,
                                    move |this, window, cx| {
                                        this.open_note_editor(
                                            target.clone(),
                                            Some(id),
                                            String::new(),
                                            false,
                                            window,
                                            cx,
                                        );
                                    },
                                ))
                                .child(tile_icon_button(
                                    SharedString::from(format!("tile-note-delete-{id}")),
                                    IconName::Trash,
                                    cx,
                                    move |this, _, cx| this.delete_note(id, cx),
                                )),
                        ),
                ),
        );
    }
    if notes_empty {
        cards = cards.child(
            div()
                .py(px(18.))
                .text_size(px(13.))
                .line_height(px(21.))
                .text_color(muted)
                .child("No notes on this verse yet. Select it in the reader and add one."),
        );
    }

    v_flex()
        .size_full()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .child(header)
        .child(
            v_flex()
                .id("tile-note-list")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .px(px(14.))
                .pb(px(14.))
                .child(cards),
        )
        .into_any_element()
}

// ── Notepad tile ────────────────────────────────────────────────────────

fn notepad_tile(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let foreground = cx.theme().foreground;
    let hover = cx.theme().selection;

    let Some(editor) = app.study_editor.as_ref() else {
        return v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .p(px(20.))
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(muted)
                    .child("No study open. Start one or switch to a study."),
            )
            .child(
                h_flex()
                    .gap(px(8.))
                    .child(
                        h_flex()
                            .id("tile-notepad-new")
                            .items_center()
                            .gap(px(6.))
                            .px(px(11.))
                            .py(px(6.))
                            .rounded(px(10.))
                            .cursor_pointer()
                            .bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                            .text_size(px(12.))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_study_in_workspace(window, cx)
                            }))
                            .child(Icon::new(IconName::Plus).size(px(13.)))
                            .child("New study"),
                    )
                    .child(
                        h_flex()
                            .id("tile-notepad-switch")
                            .items_center()
                            .gap(px(6.))
                            .px(px(11.))
                            .py(px(6.))
                            .rounded(px(10.))
                            .cursor_pointer()
                            .bg(cx.theme().muted)
                            .text_color(foreground)
                            .text_size(px(12.))
                            .hover(move |style| style.bg(hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_study_switcher(window, cx)
                            }))
                            .child(Icon::new(IconName::LibraryBig).size(px(13.)))
                            .child("Switch study"),
                    ),
            )
            .into_any_element();
    };
    let id = editor.id;
    let Some(study) = app.studies.get(id) else {
        return note("This study is no longer available.", cx);
    };

    let verses: Vec<String> = study.verses.iter().map(StudyVerse::reference).collect();
    let mut tags = oma_bible_core::studies::parse_tags(&editor.title.read(cx).value());
    for tag in oma_bible_core::studies::parse_tags(&editor.body.read(cx).value()) {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    let updated = format!("Edited {}", format_note_date(study.updated));

    let mut verse_row = h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(px(5.))
        .child(
            Icon::new(IconName::BookOpen)
                .size(px(13.))
                .text_color(muted),
        );
    if verses.is_empty() {
        verse_row = verse_row.child(
            div()
                .text_size(px(11.))
                .text_color(muted)
                .child("No verses yet · a adds a verse in the reader"),
        );
    }
    for (index, reference) in verses.into_iter().enumerate() {
        verse_row = verse_row.child(
            chip(SharedString::from(format!("tile-study-verse-{index}")), cx)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.jump_to_study_verse(id, index, window, cx);
                }))
                .child(reference)
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "tile-study-verse-remove-{index}"
                        )))
                        .rounded_full()
                        .text_color(muted)
                        .hover(move |style| style.text_color(foreground))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.remove_study_verse(id, index, window, cx);
                        }))
                        .child(Icon::new(IconName::X).size(px(11.))),
                ),
        );
    }

    let mut tag_row = h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(px(5.))
        .child(Icon::new(IconName::Tag).size(px(13.)).text_color(muted));
    if tags.is_empty() {
        tag_row = tag_row.child(
            div()
                .text_size(px(11.))
                .text_color(muted)
                .child("Write #tags anywhere to group your studies"),
        );
    }
    for tag in tags {
        let query = format!("#{tag}");
        tag_row = tag_row.child(
            chip(SharedString::from(format!("tile-study-tag-{tag}")), cx)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.studies_query = query.clone();
                    this.studies_selected = 0;
                    this.close_study_editor(window, cx);
                    if this.settings.study_split {
                        this.screen = Screen::Reader;
                        this.overlay = Overlay::None;
                        this.ensure_tile(TileKind::Sidebar, cx);
                    }
                }))
                .child(format!("#{tag}")),
        );
    }

    v_flex()
        .size_full()
        .min_h_0()
        .w_full()
        .gap(px(4.))
        .px(px(16.))
        .pt(px(10.))
        .pb(px(10.))
        .child(
            h_flex()
                .items_center()
                .gap(px(6.))
                .text_size(px(10.))
                .text_color(muted)
                .child(Icon::new(IconName::NotebookText).size(px(12.)))
                .child("STUDY ·")
                .child(updated),
        )
        .child(
            div().child(
                Input::new(&editor.title)
                    .appearance(false)
                    .h(px(36.))
                    .text_size(px(20.))
                    .line_height(px(28.)),
            ),
        )
        .child(
            div().flex().flex_1().min_h_0().child(
                Textarea::new(&editor.body)
                    .appearance(false)
                    .h_full()
                    .text_size(px(15.))
                    .line_height(px(24.)),
            ),
        )
        .child(
            v_flex()
                .w_full()
                .flex_shrink_0()
                .gap(px(6.))
                .pt(px(6.))
                .border_t_1()
                .border_color(cx.theme().border)
                .child(verse_row)
                .child(tag_row),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` macro would shadow the std one.
    use super::TileKind;

    #[test]
    fn default_layout_is_sidebar_reader_and_study_rail() {
        let layout = TileKind::layout_from_settings(None);
        assert_eq!(
            layout,
            vec![
                vec![TileKind::Sidebar],
                vec![TileKind::Reader],
                vec![TileKind::Interlinear, TileKind::WordStudy],
            ]
        );
    }

    #[test]
    fn empty_saved_layout_stays_empty() {
        let saved = Some(Vec::new());
        assert!(TileKind::layout_from_settings(saved.as_deref()).is_empty());
    }

    #[test]
    fn layout_round_trips_through_settings() {
        let layout = vec![
            vec![TileKind::Reader, TileKind::Commentary],
            vec![TileKind::Sidebar],
            vec![
                TileKind::Interlinear,
                TileKind::WordStudy,
                TileKind::Study,
                TileKind::CrossReferences,
                TileKind::Footnotes,
                TileKind::Note,
                TileKind::Notepad,
            ],
        ];
        let saved = TileKind::layout_to_settings(&layout);
        assert_eq!(TileKind::layout_from_settings(Some(&saved)), layout);
    }

    #[test]
    fn layout_from_settings_drops_unknown_duplicate_and_empty_columns() {
        let saved = vec![
            vec![
                "unknown".to_string(),
                "reader".to_string(),
                "reader".to_string(),
            ],
            vec!["missing".to_string()],
            vec!["word_study".to_string(), "interlinear".to_string()],
            vec!["reader".to_string()],
        ];
        let layout = TileKind::layout_from_settings(Some(&saved));
        assert_eq!(
            layout,
            vec![
                vec![TileKind::Reader],
                vec![TileKind::WordStudy, TileKind::Interlinear],
            ]
        );
    }

    #[test]
    fn every_tile_kind_round_trips_its_key() {
        for kind in [
            TileKind::Sidebar,
            TileKind::Reader,
            TileKind::Interlinear,
            TileKind::WordStudy,
            TileKind::Study,
            TileKind::Commentary,
            TileKind::CrossReferences,
            TileKind::Footnotes,
            TileKind::Note,
            TileKind::Notepad,
        ] {
            assert_eq!(TileKind::from_key(kind.key()), Some(kind));
        }
    }
}
