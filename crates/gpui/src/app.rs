use std::error::Error;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;

use gpui_kit::assets::{AllAssets, IconName};
use gpui_kit::base::TextSelection;
use gpui_kit::component::input::{
    Input, InputEvent, InputState, Position, Textarea, TextareaState,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;
use oma_bible_core::{
    bible::{Library, Translation},
    fonts,
    plans::{PlanReading, ReadingPlans},
    remote::{self, DownloadControl, RemoteCatalog, RemoteTranslation},
    storage::{Bookmark, Bookmarks, HighlightColor, Highlights, Notes, Settings},
    studies::{Selection, Studies, Study, StudyVerse},
    theme::{ThemeCatalog, ThemeChoice, omarchy_theme_title},
};

use crate::actions::*;
use crate::chrome;
use crate::explore::{self, Explore, ExploreTab};
use crate::plans::{self as reading_plans, PlanArm, PlanScrollWatch, PlanStart};
use crate::reader::ReaderView;
use crate::study_split::{TileDrag, TileKind};
use crate::theme as app_theme;
use crate::tools::Tool;

pub fn run() -> Result<(), Box<dyn Error>> {
    application().with_assets(AllAssets).run(|cx| {
        gpui_kit::component::init(cx);
        bind_keys(cx);

        let library = Library::load_default();
        let mut themes = ThemeCatalog::load();
        let settings = Settings::load();
        // A theme picked in the app wins, on Omarchy too; none saved means
        // follow Omarchy (or the system appearance elsewhere).
        themes.apply_saved(settings.theme.as_deref());
        let bookmarks = Bookmarks::load();
        let highlights = Highlights::load();

        if let Some(translation) = library.translations().first() {
            let sample = fonts::sample_text(translation);
            let _ = fonts::prepare_for_text(&sample, false);
        }

        let (worker_tx, worker_rx) = mpsc::channel();

        let window_bounds =
            WindowBounds::Windowed(Bounds::centered(None, size(px(1220.), px(840.)), cx));
        let options = WindowOptions {
            window_bounds: Some(window_bounds),
            window_min_size: Some(size(px(940.), px(640.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Oma Bible".into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            // The Wayland app id: Hyprland's window class, and the name the
            // desktop entry matches.
            app_id: Some("oma-bible".into()),
            ..Default::default()
        };

        open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                OmaBibleApp::new(
                    library, settings, bookmarks, highlights, themes, worker_tx, worker_rx, window,
                    cx,
                )
            })
        })
        .expect("failed to open window");

        cx.activate(true);
    });

    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusPane {
    Books,
    Chapters,
    Verses,
}

impl FocusPane {
    pub fn next(self) -> Self {
        match self {
            Self::Books => Self::Chapters,
            Self::Chapters => Self::Verses,
            Self::Verses => Self::Books,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Reader,
    Translations,
    Themes,
    Downloads,
    Languages,
    Study,
    Studies,
    /// A study's notepad, full screen. Ctrl+N flips between it and the Bible.
    Notepad,
    Plans,
    Plan,
    Help,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    Search,
    TranslationFilter,
    DownloadFilter,
    LanguageFilter,
    StudyFilter,
}

/// Lightweight overlays keep the reader on screen instead of replacing it
/// with a full page. The navigator is the primary way to move around; the
/// settings sheet holds library, appearance and reading preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overlay {
    None,
    Navigator,
    Settings,
    Highlight,
    NoteDetail,
    NoteEditor,
    Explore,
    Wheel,
    StudyPicker,
    StudyCommentary,
    PlanStart,
}

pub enum WorkerMessage {
    Catalog(Result<RemoteCatalog, String>),
    Download(Result<DownloadDone, String>),
}

pub struct DownloadDone {
    pub id: String,
    pub translation: Translation,
    pub font_notice: Option<String>,
}

pub struct DownloadState {
    pub id: String,
    pub name: String,
    pub control: DownloadControl,
}

pub struct InputPrompt {
    pub kind: InputKind,
    pub state: Entity<InputState>,
}

#[derive(Clone)]
pub struct NoteTarget {
    pub translation: String,
    pub book: String,
    pub chapter: u32,
    pub verse: u32,
}

/// A note being written or edited in the editor sheet.
pub struct NoteEditor {
    pub target: NoteTarget,
    /// `None` for a new note.
    pub id: Option<u64>,
    pub body: Entity<TextareaState>,
    /// Single-line field that inserts a quoted verse, e.g. `John 3:16-18`.
    pub reference: Entity<InputState>,
    /// Return to the verse's note list after saving or cancelling.
    pub from_list: bool,
}

/// The study notepad: an editable title over the study's text.
pub struct StudyEditor {
    pub id: u64,
    pub title: Entity<InputState>,
    pub body: Entity<TextareaState>,
}

/// What the study picker sheet is for.
pub enum StudyPick {
    /// Add the selected verses to a study, or to a new one (the first row).
    Add {
        verses: Vec<StudyVerse>,
        quote: Option<String>,
        /// `John 3:16-18`, for messages.
        label: String,
    },
    /// Open one of the studies that hold a verse.
    Open(Vec<u64>),
    /// Switch to any study, or start a new one (the first row).
    Switch,
}

pub struct OmaBibleApp {
    pub library: Library,
    pub settings: Settings,
    pub bookmarks: Bookmarks,
    pub highlights: Highlights,
    pub notes: Notes,
    pub themes: ThemeCatalog,
    pub screen: Screen,
    pub focus: FocusPane,
    pub translation_index: usize,
    pub book_index: usize,
    pub chapter_index: usize,
    pub verse_index: usize,
    pub search_query: String,
    pub search_matches: Vec<usize>,
    pub search_index: usize,
    pub status: SharedString,
    pub pending_g: bool,
    /// Anchor of a Vim-style visual selection, as a zero-based verse index.
    pub visual_anchor: Option<usize>,
    /// Verses added one by one with Ctrl+click, in verse order.
    pub picked: Vec<usize>,
    /// Verse where a left-button drag started; dragging over other verses
    /// turns into a visual range from here.
    pub drag_anchor: Option<usize>,

    // screen selections / state
    pub translation_selected: usize,
    pub translation_query: String,
    pub theme_selected: usize,
    pub download_selected: usize,
    pub download_query: String,
    pub download_language: Option<String>,
    pub language_selected: usize,
    pub language_query: String,
    pub study_selected: usize,
    pub settings_selected: usize,
    pub highlight_selected: usize,
    /// The commentary dropdown in settings is open.
    pub commentary_open: bool,
    pub commentary_pick: usize,

    pub input: Option<InputPrompt>,
    pub note_detail: Option<NoteTarget>,
    /// Card picked in the verse's note list.
    pub note_selected: usize,
    pub note_editor: Option<NoteEditor>,
    pub studies: Studies,
    pub studies_selected: usize,
    pub studies_query: String,
    pub study_editor: Option<StudyEditor>,
    pub study_pick: Option<StudyPick>,
    pub study_pick_selected: usize,
    /// A study waiting for a second delete press.
    pub study_delete_armed: Option<u64>,
    /// Bumped on every notepad edit; a save runs once typing pauses.
    study_autosave: u64,
    /// Window height at the last render, so tall sheets fit short windows.
    pub viewport_height: f32,
    pub plans: ReadingPlans,
    /// Row of the plans screen: plans you follow, then plans to start.
    pub plans_selected: usize,
    /// The plan whose days are on screen.
    pub plan_open: Option<u64>,
    pub plan_day_selected: usize,
    /// Restart or stop waiting for a second press.
    pub plan_armed: Option<PlanArm>,
    /// A day's reading opened from a plan, marked done once read.
    pub plan_reading: Option<PlanReading>,
    pub plan_scroll_watch: PlanScrollWatch,
    /// The start sheet's plan and date.
    pub plan_start: Option<PlanStart>,
    pub plans_return: Screen,
    /// Cross-references, commentary and footnotes for one verse.
    pub explore: Explore,
    /// The tile workspace's columns, each a stack of tiles. Saved in
    /// `settings.tile_layout` whenever a tile is added or closed.
    pub tile_columns: Vec<Vec<TileKind>>,
    /// Give keyboard focus back to the reader on the next render.
    refocus: bool,

    pub overlay: Overlay,
    /// Window position the wheel opens around; `None` centres it.
    pub wheel_center: Option<Point<Pixels>>,
    pub wheel_hover: Option<Tool>,
    /// The chapter notes stack fans out while the pointer is over it.
    pub notes_expanded: bool,
    pub nav_book_index: usize,
    pub nav_chapter_index: usize,
    pub nav_book_scroll: ScrollHandle,
    pub nav_chapter_scroll: ScrollHandle,
    pub reading_scroll: ScrollHandle,
    pub screen_scroll: ScrollHandle,

    pub catalog: Option<RemoteCatalog>,
    pub catalog_loading: bool,
    pub catalog_error: Option<String>,
    pub download: Option<DownloadState>,
    /// A ticker is redrawing while a worker thread is busy.
    worker_watch: bool,

    pub theme_return: Screen,
    pub translation_return: Screen,
    pub download_return: Screen,

    worker_tx: Sender<WorkerMessage>,
    worker_rx: Receiver<WorkerMessage>,
    pub(crate) focus_handle: FocusHandle,
}

impl OmaBibleApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        library: Library,
        settings: Settings,
        bookmarks: Bookmarks,
        highlights: Highlights,
        mut themes: ThemeCatalog,
        worker_tx: Sender<WorkerMessage>,
        worker_rx: Receiver<WorkerMessage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let translation_index = settings
            .translation
            .as_deref()
            .and_then(|abbr| {
                library
                    .translations()
                    .iter()
                    .position(|t| t.abbreviation.eq_ignore_ascii_case(abbr))
            })
            .unwrap_or_else(|| library.default_index());

        // Off Omarchy, start in the palette that matches the desktop's
        // light/dark appearance. A theme picked in the selector wins.
        if !themes.is_on_omarchy() && settings.theme.is_none() {
            let dark = app_theme::system_is_dark(window);
            if let Some(index) = themes
                .themes()
                .iter()
                .position(|theme| theme.mode.is_dark() == dark)
            {
                themes.select(index);
            }
        }

        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);

        let notes = Notes::load_or_import(&bookmarks);
        let mut app = Self {
            library,
            settings: settings.clone(),
            bookmarks,
            notes,
            highlights,
            themes,
            screen: Screen::Reader,
            focus: FocusPane::Verses,
            translation_index,
            book_index: 0,
            chapter_index: 0,
            verse_index: 0,
            search_query: String::new(),
            search_matches: Vec::new(),
            search_index: 0,
            status: "Ready".into(),
            pending_g: false,
            visual_anchor: None,
            picked: Vec::new(),
            drag_anchor: None,
            translation_selected: translation_index,
            translation_query: String::new(),
            theme_selected: 0,
            download_selected: 0,
            download_query: String::new(),
            download_language: settings
                .download_language
                .clone()
                .or_else(|| Some(oma_bible_core::bundle::DEFAULT_DOWNLOAD_LANGUAGE.to_string())),
            language_selected: 0,
            language_query: String::new(),
            study_selected: 0,
            settings_selected: 0,
            highlight_selected: 0,
            commentary_open: false,
            commentary_pick: 0,
            input: None,
            note_detail: None,
            note_selected: 0,
            note_editor: None,
            studies: Studies::load(),
            studies_selected: 0,
            studies_query: String::new(),
            study_editor: None,
            study_pick: None,
            study_pick_selected: 0,
            study_delete_armed: None,
            study_autosave: 0,
            viewport_height: 800.,
            plans: ReadingPlans::load(),
            plans_selected: 0,
            plan_open: None,
            plan_day_selected: 0,
            plan_armed: None,
            plan_reading: None,
            plan_scroll_watch: PlanScrollWatch::default(),
            plan_start: None,
            plans_return: Screen::Reader,
            explore: Explore::default(),
            tile_columns: TileKind::layout_from_settings(settings.tile_layout.as_deref()),
            refocus: false,
            overlay: Overlay::None,
            wheel_center: None,
            wheel_hover: None,
            notes_expanded: false,
            nav_book_index: 0,
            nav_chapter_index: 0,
            nav_book_scroll: ScrollHandle::new(),
            nav_chapter_scroll: ScrollHandle::new(),
            reading_scroll: ScrollHandle::new(),
            screen_scroll: ScrollHandle::new(),
            catalog: None,
            catalog_loading: false,
            catalog_error: None,
            download: None,
            worker_watch: false,
            theme_return: Screen::Reader,
            translation_return: Screen::Reader,
            download_return: Screen::Reader,
            worker_tx,
            worker_rx,
            focus_handle,
        };

        app.restore_position();
        app.theme_selected = app.themes.choice_index();
        app.translation_selected = app.translation_index;
        app.nav_book_index = app.book_index;
        app.nav_chapter_index = app.chapter_index;
        app.scroll_to_verse_later(cx);

        if app.library.translations().is_empty() {
            app.open_downloads(Screen::Reader, cx);
            app.status = "No translations installed. Open Downloads to add one.".into();
        }

        // `restore_position` restores settings, so the palette is installed
        // once the app owns its theme catalog.
        app.theme_selected = app.themes.choice_index();
        app_theme::apply(app.themes.active(), cx);
        app.observe_appearance(window, cx);
        app.watch_omarchy_theme(cx);

        app
    }

    /// Apply the current core palette to gpui-kit's global theme.
    pub fn apply_current_theme(&mut self, cx: &mut Context<Self>) {
        app_theme::apply(self.themes.active(), cx);
        self.theme_selected = self.themes.choice_index();
        cx.notify();
    }

    /// Follow Omarchy's active theme while the reader stays open.
    ///
    /// Omarchy swaps the `current/theme` link when the desktop theme changes;
    /// re-reading it keeps the reader in step without a restart. Off Omarchy
    /// the saved selection and system appearance are authoritative instead.
    fn watch_omarchy_theme(&mut self, cx: &mut Context<Self>) {
        if !self.themes.is_on_omarchy() {
            return;
        }

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                let Ok(()) = this.update(cx, |this, cx| {
                    if this.themes.refresh_active() {
                        this.apply_current_theme(cx);
                    }
                }) else {
                    break;
                };
            }
        })
        .detach();
    }

    fn observe_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.observe_window_appearance(window, |this, window, cx| {
            if this.themes.is_on_omarchy() || this.settings.theme.is_some() {
                return;
            }
            let dark = app_theme::system_is_dark(window);
            if let Some(index) = this
                .themes
                .themes()
                .iter()
                .position(|theme| theme.mode.is_dark() == dark)
            {
                this.themes.select(index);
                this.apply_current_theme(cx);
            }
        })
        .detach();
    }

    fn restore_position(&mut self) {
        if let Some(abbr) = self.settings.translation.clone()
            && let Some(i) = self
                .library
                .translations()
                .iter()
                .position(|t| t.abbreviation.eq_ignore_ascii_case(&abbr))
        {
            self.translation_index = i;
        }
        if let Some(book) = self.settings.book.clone()
            && let Some(i) = self.translation().and_then(|t| {
                t.books
                    .iter()
                    .position(|b| b.name.eq_ignore_ascii_case(&book))
            })
        {
            self.book_index = i;
        }
        if let Some(ch) = self.settings.chapter
            && let Some(i) = self
                .book()
                .and_then(|b| b.chapters.iter().position(|c| c.number == ch))
        {
            self.chapter_index = i;
        }
        if let Some(v) = self.settings.verse
            && let Some(chapter) = self.chapter()
        {
            self.verse_index = (v as usize)
                .saturating_sub(1)
                .min(chapter.verse_count().saturating_sub(1));
        }
        self.clamp_indices();
    }

    pub fn translation(&self) -> Option<&Translation> {
        self.library.translations().get(self.translation_index)
    }
    pub fn book(&self) -> Option<&oma_bible_core::bible::BibleBook> {
        self.translation()
            .and_then(|t| t.books.get(self.book_index))
    }
    pub fn chapter(&self) -> Option<&oma_bible_core::bible::Chapter> {
        self.book().and_then(|b| b.chapters.get(self.chapter_index))
    }

    pub fn current_reference(&self) -> Option<(String, String, u32, u32)> {
        let t = self.translation()?;
        let b = self.book()?;
        let c = self.chapter()?;
        Some((
            t.abbreviation.clone(),
            b.name.clone(),
            c.number,
            self.verse_index as u32 + 1,
        ))
    }

    /// Verses that should appear in the reader.
    ///
    /// Some downloaded translations keep verse slots with no text. Empty slots
    /// are skipped so they do not leave blank rows, unless they carry a
    /// bookmark, note, or highlight that still needs to be visible.
    pub fn visible_verse_indices(&self) -> Vec<usize> {
        let Some(translation) = self.translation() else {
            return Vec::new();
        };
        let Some(book) = self.book() else {
            return Vec::new();
        };
        let Some(chapter) = self.chapter() else {
            return Vec::new();
        };
        chapter
            .verses
            .iter()
            .enumerate()
            .filter(|(index, text)| {
                let verse = *index as u32 + 1;
                !text.trim().is_empty()
                    || self
                        .bookmarks
                        .find(&translation.abbreviation, &book.name, chapter.number, verse)
                        .is_some()
                    || self
                        .highlights
                        .find(&translation.abbreviation, &book.name, chapter.number, verse)
                        .is_some()
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// Sorted anchor-to-cursor range while a visual selection is active.
    pub fn visual_range(&self) -> Option<(usize, usize)> {
        self.visual_anchor
            .map(|anchor| (anchor.min(self.verse_index), anchor.max(self.verse_index)))
    }

    /// Whether a verse is part of the current multi-verse selection.
    pub fn in_selection(&self, index: usize) -> bool {
        self.visual_range()
            .is_some_and(|(start, end)| index >= start && index <= end)
            || self.picked.binary_search(&index).is_ok()
    }

    /// Whether more than the cursor verse is selected.
    pub fn has_multi_selection(&self) -> bool {
        self.visual_anchor.is_some() || !self.picked.is_empty()
    }

    /// Number of visible verses an action would apply to.
    pub fn selection_count(&self) -> usize {
        self.action_verse_indices().len()
    }

    /// Visible verses an action should apply to: every picked verse plus the
    /// visual range, or just the cursor verse.
    fn action_verse_indices(&self) -> Vec<usize> {
        let visible = self.visible_verse_indices();
        if self.has_multi_selection() {
            visible
                .into_iter()
                .filter(|index| self.in_selection(*index))
                .collect()
        } else if visible.contains(&self.verse_index) {
            vec![self.verse_index]
        } else {
            Vec::new()
        }
    }

    /// Left-button press on a verse. A plain press selects it and starts a
    /// possible drag; Shift extends a range from the cursor; Ctrl adds or
    /// removes the verse from a set of picked verses.
    pub fn press_verse(&mut self, index: usize, modifiers: Modifiers, cx: &mut Context<Self>) {
        if modifiers.control || modifiers.platform {
            if self.picked.is_empty() {
                // Start the set from what is already selected.
                self.picked = self.action_verse_indices();
                self.visual_anchor = None;
            }
            match self.picked.binary_search(&index) {
                Ok(position) => {
                    self.picked.remove(position);
                }
                Err(position) => self.picked.insert(position, index),
            }
            self.drag_anchor = None;
        } else if modifiers.shift {
            self.picked.clear();
            self.visual_anchor = self.visual_anchor.or(Some(self.verse_index));
            self.drag_anchor = None;
        } else {
            self.clear_visual();
            self.drag_anchor = Some(index);
        }
        self.verse_index = index;
        self.announce_selection(cx);
    }

    /// The pointer moved over a verse with the left button held.
    pub fn drag_over_verse(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(anchor) = self.drag_anchor else {
            return;
        };
        if index == self.verse_index {
            return;
        }
        self.visual_anchor = (index != anchor).then_some(anchor);
        self.verse_index = index;
        self.announce_selection(cx);
    }

    /// Right-click target: keep a selection the verse belongs to, otherwise
    /// select just that verse.
    pub fn menu_verse(&mut self, index: usize) {
        if !self.in_selection(index) {
            self.clear_visual();
            self.verse_index = index;
        }
    }

    pub fn end_drag(&mut self) {
        self.drag_anchor = None;
    }

    fn announce_selection(&mut self, cx: &mut Context<Self>) {
        if self.has_multi_selection() {
            let count = self.selection_count();
            self.set_status(
                format!(
                    "{count} verse{} selected · H highlight · y copy · Esc clear",
                    if count == 1 { "" } else { "s" }
                ),
                cx,
            );
        } else {
            self.status = "Ready".into();
            cx.notify();
        }
    }

    pub fn toggle_visual(&mut self, cx: &mut Context<Self>) {
        if self.visual_anchor.take().is_none() {
            self.visual_anchor = Some(self.verse_index);
            let count = self.selection_count().max(1);
            self.set_status(
                format!(
                    "Visual · {count} verse{}",
                    if count == 1 { "" } else { "s" }
                ),
                cx,
            );
        } else {
            self.set_status("Visual off", cx);
        }
    }

    pub(crate) fn clear_visual(&mut self) {
        self.visual_anchor = None;
        self.picked.clear();
        self.drag_anchor = None;
    }

    /// Scroll the reader to a verse, accounting for skipped empty verses.
    pub(crate) fn scroll_to_verse(&self, verse_index: usize) {
        self.reading_scroll
            .scroll_to_item(self.verse_scroll_item(verse_index));
    }

    /// The scroll child for a verse: child 0 is the chapter heading.
    fn verse_scroll_item(&self, verse_index: usize) -> usize {
        let visible = self.visible_verse_indices();
        if visible.is_empty() {
            return 0;
        }
        let position = visible
            .iter()
            .position(|index| *index == verse_index)
            .or_else(|| visible.iter().position(|index| *index > verse_index))
            .unwrap_or(visible.len() - 1);
        position + 1
    }

    /// Scroll once the next frame has laid the reading column out, so a
    /// fresh window or a layout change lands on the selected verse.
    pub(crate) fn scroll_to_verse_later(&self, cx: &mut Context<Self>) {
        let item = self.verse_scroll_item(self.verse_index);
        let scroll = self.reading_scroll.clone();
        scroll.scroll_to_item(item);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(32))
                .await;
            this.update(cx, |_, cx| {
                scroll.scroll_to_item(item);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn clamp_indices(&mut self) {
        if self.library.translations().is_empty() {
            self.translation_index = 0;
            self.book_index = 0;
            self.chapter_index = 0;
            self.verse_index = 0;
            return;
        }
        self.translation_index = self
            .translation_index
            .min(self.library.translations().len().saturating_sub(1));
        let bc = self.translation().map(|t| t.books.len()).unwrap_or(0);
        if bc == 0 {
            self.book_index = 0;
            self.chapter_index = 0;
            self.verse_index = 0;
            return;
        }
        self.book_index = self.book_index.min(bc - 1);
        let cc = self.book().map(|b| b.chapters.len()).unwrap_or(0);
        if cc == 0 {
            self.chapter_index = 0;
            self.verse_index = 0;
            return;
        }
        self.chapter_index = self.chapter_index.min(cc - 1);
        let vc = self.chapter().map(|c| c.verses.len()).unwrap_or(0);
        self.verse_index = if vc == 0 {
            0
        } else {
            self.verse_index.min(vc - 1)
        };
        let visible = self.visible_verse_indices();
        if !visible.is_empty() && !visible.contains(&self.verse_index) {
            self.verse_index = visible
                .iter()
                .copied()
                .find(|index| *index >= self.verse_index)
                .unwrap_or_else(|| *visible.last().expect("visible verses are not empty"));
        }
    }

    pub fn set_status<S: Into<SharedString>>(&mut self, s: S, cx: &mut Context<Self>) {
        self.status = s.into();
        cx.notify();
    }

    pub fn save_position(&mut self) {
        self.settings.translation = self.translation().map(|t| t.abbreviation.clone());
        self.settings.book = self.book().map(|b| b.name.clone());
        self.settings.chapter = self.chapter().map(|c| c.number);
        self.settings.verse = self.chapter().map(|_| self.verse_index as u32 + 1);
        // The theme is saved only when it is picked, so moving around
        // never turns "follow the desktop" into a fixed choice.
        let _ = self.settings.save();
    }

    pub(crate) fn clear_search(&mut self) {
        self.search_query.clear();
        self.search_matches.clear();
        self.search_index = 0;
    }

    /// Switches translation and stays on the same passage when the new
    /// translation has it, so switching away and back keeps your place.
    fn switch_translation(&mut self, index: usize) {
        if self.library.translations().is_empty() {
            return;
        }
        let passage = self.translation().zip(self.chapter()).map(|(t, c)| {
            (
                t.book_id(self.book_index),
                t.books[self.book_index].name.clone(),
                c.number,
            )
        });
        self.translation_index = index.min(self.library.translations().len() - 1);
        self.translation_selected = self.translation_index;
        let found = passage.and_then(|(id, name, chapter)| {
            self.translation()?
                .passage_indices(id.as_deref(), &name, chapter)
        });
        match found {
            Some((book, chapter)) => {
                self.book_index = book;
                self.chapter_index = chapter;
            }
            None => {
                self.book_index = 0;
                self.chapter_index = 0;
                self.verse_index = 0;
            }
        }
        self.clamp_indices();
        self.clear_search();
        self.clear_visual();
        self.scroll_to_verse(self.verse_index);
    }

    fn select_book(&mut self, delta: isize) {
        let Some(t) = self.translation() else {
            return;
        };
        let len = t.books.len();
        if len == 0 {
            return;
        }
        self.book_index = step(self.book_index, delta, len);
        self.chapter_index = 0;
        self.verse_index = 0;
        self.clear_visual();
        self.clear_search();
        self.reading_scroll.scroll_to_item(0);
    }
    fn select_chapter(&mut self, delta: isize) {
        let Some(b) = self.book() else {
            return;
        };
        let len = b.chapters.len();
        if len == 0 {
            return;
        }
        self.chapter_index = step(self.chapter_index, delta, len);
        self.verse_index = 0;
        self.clear_visual();
        self.clear_search();
        self.reading_scroll.scroll_to_item(0);
    }
    fn select_verse(&mut self, delta: isize) {
        let visible = self.visible_verse_indices();
        if visible.is_empty() {
            return;
        }
        let current = visible
            .iter()
            .position(|index| *index == self.verse_index)
            .unwrap_or_else(|| {
                if delta >= 0 {
                    visible
                        .iter()
                        .position(|index| *index > self.verse_index)
                        .unwrap_or(0)
                } else {
                    visible
                        .iter()
                        .rposition(|index| *index < self.verse_index)
                        .unwrap_or(visible.len() - 1)
                }
            });
        let next = current.saturating_add_signed(delta).min(visible.len() - 1);
        self.verse_index = visible[next];
        self.scroll_to_verse(self.verse_index);
    }

    fn move_up(&mut self, cx: &mut Context<Self>) {
        match self.screen {
            Screen::Reader => match self.focus {
                FocusPane::Books => self.select_book(-1),
                FocusPane::Chapters => self.select_chapter(-1),
                FocusPane::Verses => self.select_verse(-1),
            },
            _ => self.move_screen_selection(-1),
        }
        cx.notify();
    }
    fn move_down(&mut self, cx: &mut Context<Self>) {
        match self.screen {
            Screen::Reader => match self.focus {
                FocusPane::Books => self.select_book(1),
                FocusPane::Chapters => self.select_chapter(1),
                FocusPane::Verses => self.select_verse(1),
            },
            _ => self.move_screen_selection(1),
        }
        cx.notify();
    }
    fn move_left(&mut self, cx: &mut Context<Self>) {
        if self.screen == Screen::Reader {
            self.prev_chapter(cx);
        }
    }
    fn move_right(&mut self, cx: &mut Context<Self>) {
        if self.screen == Screen::Reader {
            self.next_chapter(cx);
        }
    }

    fn page(&mut self, dir: isize, cx: &mut Context<Self>) {
        let delta = 10 * dir;
        match self.screen {
            Screen::Reader => match self.focus {
                FocusPane::Books => self.select_book(delta),
                FocusPane::Chapters => self.select_chapter(delta),
                FocusPane::Verses => self.select_verse(delta),
            },
            _ => self.move_screen_selection(delta),
        }
        cx.notify();
    }

    fn go_top(&mut self, cx: &mut Context<Self>) {
        match self.screen {
            Screen::Reader => match self.focus {
                FocusPane::Books => {
                    self.book_index = 0;
                    self.chapter_index = 0;
                    self.verse_index = 0;
                    self.clear_search();
                }
                FocusPane::Chapters => {
                    self.chapter_index = 0;
                    self.verse_index = 0;
                    self.clear_search();
                }
                FocusPane::Verses => {
                    self.verse_index = self.visible_verse_indices().first().copied().unwrap_or(0);
                }
            },
            _ => self.set_screen_selected(0),
        }
        if self.screen == Screen::Reader {
            match self.focus {
                FocusPane::Verses => self.scroll_to_verse(self.verse_index),
                _ => self.reading_scroll.scroll_to_item(0),
            }
        }
        cx.notify();
    }
    fn go_bottom(&mut self, cx: &mut Context<Self>) {
        match self.screen {
            Screen::Reader => match self.focus {
                FocusPane::Books => {
                    self.book_index = self
                        .translation()
                        .map(|t| t.books.len().saturating_sub(1))
                        .unwrap_or(0);
                    self.chapter_index = 0;
                    self.verse_index = 0;
                    self.clear_search();
                }
                FocusPane::Chapters => {
                    self.chapter_index = self
                        .book()
                        .map(|b| b.chapters.len().saturating_sub(1))
                        .unwrap_or(0);
                    self.verse_index = 0;
                    self.clear_search();
                }
                FocusPane::Verses => {
                    self.verse_index = self.visible_verse_indices().last().copied().unwrap_or(0)
                }
            },
            _ => {
                let n = self.screen_item_count().saturating_sub(1);
                self.set_screen_selected(n);
            }
        }
        if self.screen == Screen::Reader {
            self.scroll_to_verse(self.verse_index);
        }
        cx.notify();
    }

    pub fn prev_chapter(&mut self, cx: &mut Context<Self>) {
        self.clear_visual();
        if self.chapter_index > 0 {
            self.chapter_index -= 1;
            self.verse_index = 0;
            self.clear_search();
        } else if self.book_index > 0 {
            self.book_index -= 1;
            self.chapter_index = self
                .book()
                .map(|b| b.chapters.len().saturating_sub(1))
                .unwrap_or(0);
            self.verse_index = 0;
            self.clear_search();
        }
        self.reading_scroll.scroll_to_item(0);
        cx.notify();
    }
    pub fn next_chapter(&mut self, cx: &mut Context<Self>) {
        // Following a plan's reading, the next chapter is the reading's.
        if self.next_plan_chapter(cx) {
            return;
        }
        self.clear_visual();
        let ch_count = self.book().map(|b| b.chapters.len()).unwrap_or(0);
        if self.chapter_index + 1 < ch_count {
            self.chapter_index += 1;
            self.verse_index = 0;
            self.clear_search();
        } else {
            let b_count = self.translation().map(|t| t.books.len()).unwrap_or(0);
            if self.book_index + 1 < b_count {
                self.book_index += 1;
                self.chapter_index = 0;
                self.verse_index = 0;
                self.clear_search();
            }
        }
        self.reading_scroll.scroll_to_item(0);
        cx.notify();
    }

    // --- screen navigation/state ---
    pub fn open_translations(&mut self, from: Screen, cx: &mut Context<Self>) {
        self.translation_return = from;
        self.translation_query.clear();
        self.translation_selected = self.translation_index;
        self.screen = Screen::Translations;
        self.screen_scroll.scroll_to_item(self.translation_selected);
        cx.notify();
    }
    pub fn open_themes(&mut self, from: Screen, cx: &mut Context<Self>) {
        self.theme_return = from;
        self.theme_selected = self.themes.choice_index();
        self.screen = Screen::Themes;
        self.screen_scroll.scroll_to_item(self.theme_selected);
        cx.notify();
    }
    pub fn open_downloads(&mut self, from: Screen, cx: &mut Context<Self>) {
        self.download_return = from;
        self.screen = Screen::Downloads;
        self.screen_scroll.scroll_to_item(self.download_selected);
        self.fetch_catalog(cx);
        cx.notify();
    }
    pub fn open_study(&mut self, cx: &mut Context<Self>) {
        self.study_selected = 0;
        self.screen = Screen::Study;
        self.screen_scroll.scroll_to_item(0);
        cx.notify();
    }
    pub fn open_help(&mut self, cx: &mut Context<Self>) {
        self.screen = Screen::Help;
        self.screen_scroll.scroll_to_item(0);
        cx.notify();
    }

    pub fn close_screen(&mut self, cx: &mut Context<Self>) {
        self.input = None;
        self.screen = match self.screen {
            Screen::Themes => self.theme_return,
            Screen::Translations => self.translation_return,
            Screen::Downloads | Screen::Languages => self.download_return,
            _ => Screen::Reader,
        };
        if self.screen != Screen::Downloads && self.screen != Screen::Languages {
            // keep download_return sane
        }
        cx.notify();
    }

    // --- minimal reader overlays ---
    pub fn reader_font_size(&self) -> f32 {
        (self.settings.font_size as f32).clamp(26.0, 44.0)
    }

    pub fn open_navigator(&mut self, cx: &mut Context<Self>) {
        self.nav_book_index = self.book_index;
        self.nav_chapter_index = self.chapter_index;
        self.overlay = Overlay::Navigator;
        self.scroll_navigator(cx);
        cx.notify();
    }

    /// Reveal the selected book and chapter in the navigator.
    ///
    /// `scroll_to_item` needs the scroll container's child bounds, which do not
    /// exist until the overlay has been laid out once. The deferred second pass
    /// makes the first `o` (and a book change made during that first frame)
    /// land on the right rows.
    fn scroll_navigator(&self, cx: &mut Context<Self>) {
        let book = self.nav_book_index;
        let chapter = self.nav_chapter_index;
        let book_scroll = self.nav_book_scroll.clone();
        let chapter_scroll = self.nav_chapter_scroll.clone();
        book_scroll.scroll_to_item(book);
        chapter_scroll.scroll_to_item(chapter);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(16))
                .await;
            this.update(cx, |_, cx| {
                book_scroll.scroll_to_item(book);
                chapter_scroll.scroll_to_item(chapter);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn open_settings_sheet(&mut self, cx: &mut Context<Self>) {
        self.settings_selected = self
            .settings_selected
            .min(self.settings_row_count().saturating_sub(1));
        self.overlay = Overlay::Settings;
        cx.notify();
    }

    pub fn close_overlay(&mut self, cx: &mut Context<Self>) {
        self.commentary_open = false;
        if self.note_editor.take().is_some() {
            self.refocus = true;
        }
        self.study_pick = None;
        self.plan_start = None;
        if self.overlay != Overlay::None {
            if self.screen == Screen::Notepad {
                self.refocus = true;
            }
            self.overlay = Overlay::None;
            cx.notify();
        }
    }

    fn nav_book(&self) -> Option<&oma_bible_core::bible::BibleBook> {
        self.translation()
            .and_then(|translation| translation.books.get(self.nav_book_index))
    }

    fn nav_chapter_count(&self) -> usize {
        self.nav_book().map(|book| book.chapters.len()).unwrap_or(0)
    }

    fn nav_move_book(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = self.translation().map(|t| t.books.len()).unwrap_or(0);
        if count == 0 {
            return;
        }
        self.nav_book_index = step(self.nav_book_index, delta, count);
        self.nav_chapter_index = 0;
        self.scroll_navigator(cx);
    }

    fn nav_move_chapter(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = self.nav_chapter_count();
        if count == 0 {
            return;
        }
        self.nav_chapter_index = step(self.nav_chapter_index, delta, count);
        self.scroll_navigator(cx);
    }

    fn nav_select_book(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.translation().map(|t| t.books.len()).unwrap_or(0) {
            return;
        }
        if self.nav_book_index != index {
            self.nav_book_index = index;
            self.nav_chapter_index = 0;
        }
        self.scroll_navigator(cx);
    }

    fn apply_navigator(&mut self, cx: &mut Context<Self>) {
        let book_count = self.translation().map(|t| t.books.len()).unwrap_or(0);
        if book_count == 0 {
            self.overlay = Overlay::None;
            cx.notify();
            return;
        }
        self.nav_book_index = self.nav_book_index.min(book_count - 1);
        let chapter_count = self.nav_chapter_count();
        self.book_index = self.nav_book_index;
        self.chapter_index = if chapter_count == 0 {
            0
        } else {
            self.nav_chapter_index.min(chapter_count - 1)
        };
        self.verse_index = 0;
        self.overlay = Overlay::None;
        self.screen = Screen::Reader;
        self.clear_search();
        self.clear_visual();
        self.reading_scroll.scroll_to_item(0);
        self.save_position();
        self.status = "Ready".into();
        cx.notify();
    }

    fn activate_settings_sheet_item(&mut self, cx: &mut Context<Self>) {
        match self.settings_selected {
            0 => {
                self.overlay = Overlay::None;
                self.open_themes(self.screen, cx);
            }
            1 => {
                self.overlay = Overlay::None;
                self.open_translations(self.screen, cx);
            }
            2 => {
                self.overlay = Overlay::None;
                self.open_downloads(self.screen, cx);
            }
            3 => {
                self.overlay = Overlay::None;
                self.open_study(cx);
            }
            4 => {
                self.settings.show_verse_numbers = !self.settings.show_verse_numbers;
                let _ = self.settings.save();
                self.status = format!(
                    "Verse numbers {}",
                    if self.settings.show_verse_numbers {
                        "on"
                    } else {
                        "off"
                    }
                )
                .into();
                cx.notify();
            }
            5 => {
                self.adjust_font_size(2, cx);
            }
            6 => self.cycle_dock(cx),
            7 => self.toggle_commentary_dropdown(cx),
            8 => self.open_studies(cx),
            9 => self.open_plans(cx),
            10 => {
                self.overlay = Overlay::None;
                self.open_help(cx);
            }
            _ => {}
        }
    }

    fn adjust_font_size(&mut self, delta: i32, cx: &mut Context<Self>) {
        let next = (self.reader_font_size() as i32 + delta).clamp(24, 44);
        self.settings.font_size = next as u32;
        let _ = self.settings.save();
        self.status = format!("Text size {next}px").into();
        cx.notify();
    }

    fn handle_overlay_key(
        &mut self,
        key: &str,
        ctrl: bool,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.overlay {
            Overlay::Navigator => match key {
                "escape" | "q" | "o" => self.close_overlay(cx),
                "j" | "down" => {
                    self.nav_move_book(1, cx);
                    cx.notify();
                }
                "k" | "up" => {
                    self.nav_move_book(-1, cx);
                    cx.notify();
                }
                "h" | "left" => {
                    self.nav_move_chapter(-1, cx);
                    cx.notify();
                }
                "l" | "right" | "tab" => {
                    self.nav_move_chapter(1, cx);
                    cx.notify();
                }
                "enter" => self.apply_navigator(cx),
                _ => {}
            },
            Overlay::Settings if self.commentary_open => {
                let count = self.commentary_options().map(<[_]>::len).unwrap_or(0);
                match key {
                    "escape" | "q" | "h" | "left" => {
                        self.commentary_open = false;
                        cx.notify();
                    }
                    "j" | "down" if count > 0 => {
                        self.commentary_pick = (self.commentary_pick + 1) % count;
                        cx.notify();
                    }
                    "k" | "up" if count > 0 => {
                        self.commentary_pick = (self.commentary_pick + count - 1) % count;
                        cx.notify();
                    }
                    "enter" | "space" | " " => self.pick_commentary(cx),
                    _ => {}
                }
            }
            Overlay::Settings => match key {
                "escape" | "q" | "," => self.close_overlay(cx),
                "j" | "down" => {
                    self.settings_selected =
                        (self.settings_selected + 1).min(self.settings_row_count() - 1);
                    cx.notify();
                }
                "k" | "up" => {
                    self.settings_selected = self.settings_selected.saturating_sub(1);
                    cx.notify();
                }
                "enter" => self.activate_settings_sheet_item(cx),
                "+" | "=" if !ctrl => self.adjust_font_size(2, cx),
                "-" | "_" => self.adjust_font_size(-2, cx),
                _ => {}
            },
            Overlay::Highlight => {
                let count = HighlightColor::ALL.len() + 1;
                match key {
                    "escape" | "q" => self.close_overlay(cx),
                    "h" if shift => self.close_overlay(cx),
                    "j" | "down" | "l" | "right" | "tab" => {
                        self.highlight_selected = (self.highlight_selected + 1) % count;
                        cx.notify();
                    }
                    "k" | "up" | "h" | "left" => {
                        self.highlight_selected = (self.highlight_selected + count - 1) % count;
                        cx.notify();
                    }
                    "enter" => self.apply_highlight(cx),
                    "x" | "delete" | "backspace" => {
                        self.highlight_selected = HighlightColor::ALL.len();
                        self.apply_highlight(cx);
                    }
                    "1" => self.choose_highlight(0, cx),
                    "2" => self.choose_highlight(1, cx),
                    "3" => self.choose_highlight(2, cx),
                    "4" => self.choose_highlight(3, cx),
                    "5" => self.choose_highlight(HighlightColor::ALL.len(), cx),
                    _ => {}
                }
            }
            Overlay::NoteDetail => {
                let count = self
                    .note_detail
                    .clone()
                    .map(|target| self.verse_notes(&target).len())
                    .unwrap_or(0);
                match key {
                    "escape" | "q" => self.close_overlay(cx),
                    "j" | "down" if count > 0 => {
                        self.note_selected = (self.note_selected + 1) % count;
                        cx.notify();
                    }
                    "k" | "up" if count > 0 => {
                        self.note_selected = (self.note_selected + count - 1) % count;
                        cx.notify();
                    }
                    "n" | "a" => self.new_note_from_detail(window, cx),
                    "e" | "enter" => self.edit_note_detail(window, cx),
                    "x" | "d" | "delete" => self.delete_selected_note(cx),
                    _ => {}
                }
            }
            Overlay::NoteEditor => {}
            Overlay::StudyPicker => {
                let count = self.study_pick_rows();
                let adding = matches!(
                    self.study_pick,
                    Some(StudyPick::Add { .. } | StudyPick::Switch)
                );
                match key {
                    "escape" | "q" => self.close_overlay(cx),
                    "j" | "down" if count > 0 => {
                        self.study_pick_selected = (self.study_pick_selected + 1) % count;
                        cx.notify();
                    }
                    "k" | "up" if count > 0 => {
                        self.study_pick_selected = (self.study_pick_selected + count - 1) % count;
                        cx.notify();
                    }
                    "enter" => self.apply_study_pick(window, cx),
                    "n" if adding => {
                        self.study_pick_selected = 0;
                        self.apply_study_pick(window, cx);
                    }
                    _ => {}
                }
            }
            Overlay::PlanStart => match key {
                "escape" | "q" => self.close_overlay(cx),
                "h" | "left" | "k" | "up" | "-" => self.shift_plan_start(-1, cx),
                "l" | "right" | "j" | "down" | "+" | "=" => self.shift_plan_start(1, cx),
                "t" => self.shift_plan_start(0, cx),
                "enter" => self.confirm_plan_start(cx),
                _ => {}
            },
            Overlay::Explore => self.handle_explore_key(key, shift, cx),
            Overlay::StudyCommentary => self.handle_study_commentary_key(key, window, cx),
            Overlay::Wheel => match key {
                "escape" | "q" | "space" => self.close_overlay(cx),
                // Circle the ring: clockwise and back.
                "tab" if shift => self.step_wheel(-1, cx),
                "l" | "j" | "right" | "down" | "tab" => self.step_wheel(1, cx),
                "h" if !shift => self.step_wheel(-1, cx),
                "k" | "left" | "up" => self.step_wheel(-1, cx),
                "enter" => match self.wheel_hover {
                    Some(tool) => self.run_tool(tool, window, cx),
                    None => self.step_wheel(1, cx),
                },
                _ => {
                    let by_number = key
                        .parse::<usize>()
                        .ok()
                        .and_then(|n| n.checked_sub(1))
                        .and_then(|i| Tool::WHEEL.get(i).copied());
                    // GPUI reports Shift+h as "h" with `shift` set.
                    let typed = if shift && key.len() == 1 {
                        key.to_uppercase()
                    } else {
                        key.to_string()
                    };
                    let by_key = Tool::WHEEL.iter().copied().find(|tool| tool.key() == typed);
                    if let Some(tool) = by_number.or(by_key) {
                        self.run_tool(tool, window, cx);
                    }
                }
            },
            Overlay::None => {}
        }
    }

    pub fn filtered_translations(&self) -> Vec<&Translation> {
        let q = self.translation_query.trim().to_lowercase();
        self.library
            .translations()
            .iter()
            .filter(|t| {
                q.is_empty()
                    || [
                        t.name.as_str(),
                        t.abbreviation.as_str(),
                        t.language.as_str(),
                    ]
                    .iter()
                    .any(|v| v.to_lowercase().contains(&q))
            })
            .collect()
    }
    pub fn filtered_remote(&self) -> Vec<&RemoteTranslation> {
        self.catalog
            .as_ref()
            .map(|c| c.filter(self.download_language.as_deref(), &self.download_query))
            .unwrap_or_default()
    }
    pub fn language_options(&self) -> Vec<(Option<String>, String, usize)> {
        let Some(catalog) = &self.catalog else {
            return vec![];
        };
        let q = self.language_query.trim().to_lowercase();
        let mut out = Vec::new();
        if q.is_empty() {
            out.push((
                None,
                "All languages".to_string(),
                catalog.translations().len(),
            ));
        }
        for lang in catalog.languages() {
            if !q.is_empty()
                && ![
                    lang.name.as_str(),
                    lang.native_name.as_str(),
                    lang.code.as_str(),
                ]
                .iter()
                .any(|v| v.to_lowercase().contains(&q))
            {
                continue;
            }
            let label = if lang.native_name.is_empty()
                || lang.native_name.eq_ignore_ascii_case(&lang.name)
            {
                lang.name
            } else {
                format!("{} · {}", lang.name, lang.native_name)
            };
            out.push((Some(lang.code), label, lang.count));
        }
        out
    }

    fn screen_item_count(&self) -> usize {
        match self.screen {
            Screen::Themes => self.themes.choices().len(),
            Screen::Translations => self.filtered_translations().len(),
            Screen::Downloads => self.filtered_remote().len(),
            Screen::Languages => self.language_options().len(),
            Screen::Study => self.bookmarks.len(),
            Screen::Studies => self.filtered_studies().len(),
            Screen::Plans => self.plan_rows().len(),
            Screen::Plan => self.plan_day_count(),
            Screen::Help | Screen::Reader | Screen::Notepad => 0,
        }
    }
    fn screen_selected(&self) -> usize {
        match self.screen {
            Screen::Themes => self.theme_selected,
            Screen::Translations => self.translation_selected,
            Screen::Downloads => self.download_selected,
            Screen::Languages => self.language_selected,
            Screen::Study => self.study_selected,
            Screen::Studies => self.studies_selected,
            Screen::Plans => self.plans_selected,
            Screen::Plan => self.plan_day_selected,
            _ => 0,
        }
    }
    fn set_screen_selected(&mut self, v: usize) {
        let count = self.screen_item_count();
        let v = if count == 0 { 0 } else { v.min(count - 1) };
        match self.screen {
            Screen::Themes => self.theme_selected = v,
            Screen::Translations => self.translation_selected = v,
            Screen::Downloads => self.download_selected = v,
            Screen::Languages => self.language_selected = v,
            Screen::Study => self.study_selected = v,
            Screen::Studies => self.studies_selected = v,
            Screen::Plans => self.plans_selected = v,
            Screen::Plan => self.plan_day_selected = v,
            _ => {}
        }
        self.screen_scroll.scroll_to_item(v);
    }
    fn move_screen_selection(&mut self, delta: isize) {
        let c = self.screen_item_count();
        if c == 0 {
            return;
        }
        let next = step(self.screen_selected(), delta, c);
        self.set_screen_selected(next);
    }

    pub fn activate_screen_item(&mut self, cx: &mut Context<Self>) {
        match self.screen {
            Screen::Themes => {
                if let Some(saved) = self.themes.choose(self.theme_selected) {
                    self.settings.theme = saved;
                    let _ = self.settings.save();
                    self.apply_current_theme(cx);
                    self.status = if self.themes.is_following_omarchy() {
                        format!("Following Omarchy · {}", self.themes.active().name)
                    } else {
                        format!("Theme: {}", self.themes.active().name)
                    }
                    .into();
                }
                self.screen = self.theme_return;
            }
            Screen::Translations => {
                let abbr = self
                    .filtered_translations()
                    .get(self.translation_selected)
                    .map(|t| t.abbreviation.clone());
                if let Some(abbr) = abbr
                    && let Some(i) = self.library.position(&abbr)
                {
                    self.switch_translation(i);
                    self.save_position();
                    self.status = format!(
                        "Reading {}",
                        self.translation()
                            .map(|t| t.name.as_str())
                            .unwrap_or("translation")
                    )
                    .into();
                }
                self.screen = self.translation_return;
            }
            Screen::Downloads => self.start_download(false, cx),
            Screen::Languages => {
                let opts = self.language_options();
                if let Some((code, _, _)) = opts.get(self.language_selected) {
                    self.download_language = code.clone();
                    self.settings.download_language = code.clone();
                    let _ = self.settings.save();
                    self.download_selected = 0;
                    self.screen = Screen::Downloads;
                }
            }
            Screen::Study => self.jump_to_selected_bookmark(cx),
            // Opening a study needs the window; Enter and clicks open it.
            Screen::Studies | Screen::Notepad => {}
            // The plan screens handle their own keys and clicks.
            Screen::Plans | Screen::Plan => {}
            Screen::Help => self.screen = Screen::Reader,
            Screen::Reader => {
                self.clear_visual();
                self.focus = self.focus.next();
            }
        }
        cx.notify();
    }

    // --- search/bookmarks ---
    pub fn update_search(&mut self, cx: &mut Context<Self>) {
        let q = self.search_query.trim().to_lowercase();
        self.search_matches = if q.is_empty() {
            vec![]
        } else {
            self.chapter()
                .map(|c| {
                    c.verses
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| v.to_lowercase().contains(&q))
                        .map(|(i, _)| i)
                        .collect()
                })
                .unwrap_or_default()
        };
        self.search_index = 0;
        if let Some(&i) = self.search_matches.first() {
            self.verse_index = i;
            self.focus = FocusPane::Verses;
        }
        self.status = if self.search_query.trim().is_empty() {
            "Search cleared".into()
        } else if self.search_matches.is_empty() {
            "No matches in this chapter".into()
        } else {
            format!(
                "{} match(es) for \"{}\"",
                self.search_matches.len(),
                self.search_query.trim()
            )
            .into()
        };
        cx.notify();
    }
    pub fn next_match(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.search_matches.is_empty() {
            self.set_status("No active search in this chapter", cx);
            return;
        }
        let c = self.search_matches.len();
        self.search_index = if forward {
            (self.search_index + 1) % c
        } else {
            (self.search_index + c - 1) % c
        };
        self.verse_index = self.search_matches[self.search_index];
        self.focus = FocusPane::Verses;
        self.scroll_to_verse(self.verse_index);
        cx.notify();
    }

    pub fn toggle_bookmark(&mut self, cx: &mut Context<Self>) {
        let Some((t, b, ch, _)) = self.current_reference() else {
            self.set_status("No verse selected", cx);
            return;
        };
        let indices = self.action_verse_indices();
        if indices.is_empty() {
            self.set_status("No verse selected", cx);
            return;
        }
        let all_bookmarked = indices
            .iter()
            .all(|index| self.bookmarks.find(&t, &b, ch, *index as u32 + 1).is_some());
        for index in &indices {
            let verse = *index as u32 + 1;
            let exists = self.bookmarks.find(&t, &b, ch, verse).is_some();
            if all_bookmarked == exists {
                self.bookmarks.toggle(&t, &b, ch, verse);
            }
        }
        let _ = self.bookmarks.save();
        let count = indices.len();
        self.set_status(
            if all_bookmarked {
                format!(
                    "Removed {count} bookmark{}",
                    if count == 1 { "" } else { "s" }
                )
            } else {
                format!(
                    "Bookmarked {count} verse{}",
                    if count == 1 { "" } else { "s" }
                )
            },
            cx,
        );
        self.clear_visual();
    }

    /// Copy the selected verse or visual range to the system clipboard.
    pub fn copy_current_verse(&mut self, cx: &mut Context<Self>) {
        let Some((_, book, chapter_number, _)) = self.current_reference() else {
            self.set_status("No verse selected", cx);
            return;
        };
        let indices = self.action_verse_indices();
        let Some(chapter) = self.chapter() else {
            self.set_status("No verse selected", cx);
            return;
        };
        let text = indices
            .iter()
            .filter_map(|index| chapter.verses.get(*index))
            .map(|text| text.trim())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if text.is_empty() {
            self.set_status(format!("{book} {chapter_number} has no text"), cx);
            return;
        }
        let count = indices.len();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.set_status(
            if count == 1 {
                format!("Copied {book} {chapter_number}:{}", indices[0] + 1)
            } else {
                format!("Copied {count} verses from {book} {chapter_number}")
            },
            cx,
        );
        self.clear_visual();
    }

    fn cycle_dock(&mut self, cx: &mut Context<Self>) {
        self.settings.dock = self.settings.dock.next();
        let _ = self.settings.save();
        self.set_status(format!("Shortcut dock: {}", self.settings.dock.label()), cx);
    }

    fn settings_row_count(&self) -> usize {
        11
    }

    /// Open or close the commentary list under its settings row.
    pub fn toggle_commentary_dropdown(&mut self, cx: &mut Context<Self>) {
        self.settings_selected = 7;
        self.commentary_open = !self.commentary_open;
        if self.commentary_open {
            self.ensure_commentary_list(cx);
            let current = self.commentary_id();
            self.commentary_pick = self
                .commentary_options()
                .and_then(|list| list.iter().position(|c| c.id == current))
                .unwrap_or(0);
        }
        cx.notify();
    }

    fn pick_commentary(&mut self, cx: &mut Context<Self>) {
        let id = self
            .commentary_options()
            .and_then(|list| list.get(self.commentary_pick))
            .map(|c| c.id.clone());
        if let Some(id) = id {
            self.choose_commentary(&id, cx);
        }
        self.commentary_open = false;
        cx.notify();
    }

    /// Whether a tool's state is "on" for the selected verse.
    pub fn tool_active(&self, tool: Tool) -> bool {
        let workspace = self.screen == Screen::Reader && self.settings.study_split;
        if workspace {
            match tool {
                Tool::Note => return self.has_tile(TileKind::Note),
                Tool::Explore => return self.has_tile(TileKind::Study),
                Tool::Notepad => return self.has_tile(TileKind::Notepad),
                Tool::Sidebar => return self.has_tile(TileKind::Sidebar),
                Tool::Reader => return self.has_tile(TileKind::Reader),
                Tool::Interlinear => return self.has_tile(TileKind::Interlinear),
                Tool::WordStudy => return self.has_tile(TileKind::WordStudy),
                Tool::Commentary => return self.has_tile(TileKind::Commentary),
                Tool::CrossReferences => return self.has_tile(TileKind::CrossReferences),
                Tool::Footnotes => return self.has_tile(TileKind::Footnotes),
                _ => {}
            }
        }
        let Some((translation, book, chapter, verse)) = self.current_reference() else {
            return false;
        };
        match tool {
            Tool::Bookmark => self
                .bookmarks
                .find(&translation, &book, chapter, verse)
                .is_some(),
            Tool::Note => !self
                .notes
                .for_verse(&translation, &book, chapter, verse)
                .is_empty(),
            Tool::Highlight => self
                .highlights
                .find(&translation, &book, chapter, verse)
                .is_some(),
            Tool::Settings => self.overlay == Overlay::Settings,
            Tool::Chapters => self.overlay == Overlay::Navigator,
            Tool::Explore => self.overlay == Overlay::Explore,
            Tool::AddToStudy => !self.studies_for_verse(self.verse_index).is_empty(),
            Tool::Notepad => self.study_editor.is_some(),
            Tool::Split => self.settings.study_split,
            Tool::Studies => self.screen == Screen::Studies,
            Tool::Sidebar
            | Tool::Reader
            | Tool::Interlinear
            | Tool::WordStudy
            | Tool::Commentary
            | Tool::CrossReferences
            | Tool::Footnotes
            | Tool::Copy
            | Tool::NewStudy
            | Tool::PickStudy => false,
        }
    }

    pub fn run_tool(&mut self, tool: Tool, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.screen == Screen::Reader && self.settings.study_split;
        self.overlay = Overlay::None;
        self.wheel_hover = None;
        match tool {
            Tool::Bookmark => self.toggle_bookmark(cx),
            Tool::Note if workspace => self.toggle_tile(TileKind::Note, cx),
            Tool::Note => self.open_note_for_current_smart(window, cx),
            Tool::Highlight => self.open_highlight(cx),
            Tool::Copy => self.copy_current_verse(cx),
            Tool::Explore if workspace => self.toggle_tile(TileKind::Study, cx),
            Tool::Explore => self.open_explore(ExploreTab::References, cx),
            Tool::Split => self.toggle_study_split(cx),
            Tool::Sidebar => self.toggle_tile(TileKind::Sidebar, cx),
            Tool::Reader => self.toggle_tile(TileKind::Reader, cx),
            Tool::Interlinear => self.toggle_tile(TileKind::Interlinear, cx),
            Tool::WordStudy => self.toggle_tile(TileKind::WordStudy, cx),
            Tool::Commentary => self.toggle_tile(TileKind::Commentary, cx),
            Tool::CrossReferences => self.toggle_tile(TileKind::CrossReferences, cx),
            Tool::Footnotes => self.toggle_tile(TileKind::Footnotes, cx),
            Tool::AddToStudy => self.open_add_to_study(window, cx),
            Tool::NewStudy => self.new_study_from_selection(window, cx),
            Tool::PickStudy => self.pick_study_for_selection(cx),
            Tool::Studies => self.open_study_switcher(window, cx),
            Tool::Notepad if workspace => self.toggle_tile(TileKind::Notepad, cx),
            Tool::Notepad => self.toggle_notepad(window, cx),
            Tool::Settings => self.open_settings_sheet(cx),
            Tool::Chapters => self.open_navigator(cx),
        }
        cx.notify();
    }

    /// Move the wheel's pick one segment clockwise (`1`) or back (`-1`).
    /// The first step from nothing lands on the top or the last segment.
    fn step_wheel(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = Tool::WHEEL.len() as isize;
        let next = match self
            .wheel_hover
            .and_then(|tool| Tool::WHEEL.iter().position(|item| *item == tool))
        {
            Some(index) => (index as isize + delta).rem_euclid(count),
            None if delta > 0 => 0,
            None => count - 1,
        };
        self.wheel_hover = Some(Tool::WHEEL[next as usize]);
        cx.notify();
    }

    /// Open the action wheel around `center`, or in the middle of the window.
    pub fn open_wheel(&mut self, center: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if self.screen != Screen::Reader || self.overlay != Overlay::None {
            return;
        }
        self.wheel_center = center;
        self.wheel_hover = None;
        self.overlay = Overlay::Wheel;
        cx.notify();
    }

    /// Notes on verses in the open chapter as `(verse index, note id,
    /// text)`, in verse order.
    pub fn chapter_notes(&self) -> Vec<(usize, u64, String)> {
        let (Some(translation), Some(book), Some(chapter)) =
            (self.translation(), self.book(), self.chapter())
        else {
            return Vec::new();
        };
        self.notes
            .for_chapter(&translation.abbreviation, &book.name, chapter.number)
            .into_iter()
            .filter(|note| note.verse >= 1)
            .map(|note| (note.verse as usize - 1, note.id, note.body.clone()))
            .collect()
    }

    /// Select a verse from the notes stack and open its notes, with the
    /// clicked note picked.
    pub fn open_chapter_note(&mut self, verse_index: usize, id: u64, cx: &mut Context<Self>) {
        self.verse_index = verse_index;
        self.scroll_to_verse(verse_index);
        self.notes_expanded = false;
        if let Some(target) = self.current_target() {
            self.open_note_detail(target, cx);
            self.note_selected = self
                .verse_notes(&self.note_detail.clone().expect("just set"))
                .iter()
                .position(|note| note.id == id)
                .unwrap_or(0);
        }
    }

    /// The selected verse as a note target.
    fn current_target(&self) -> Option<NoteTarget> {
        self.current_reference()
            .map(|(translation, book, chapter, verse)| NoteTarget {
                translation,
                book,
                chapter,
                verse,
            })
    }

    /// Notes on a verse, oldest first.
    pub fn verse_notes(&self, target: &NoteTarget) -> Vec<&oma_bible_core::storage::StudyNote> {
        self.notes.for_verse(
            &target.translation,
            &target.book,
            target.chapter,
            target.verse,
        )
    }

    pub fn open_highlight(&mut self, cx: &mut Context<Self>) {
        let Some((translation, book, chapter, verse)) = self.current_reference() else {
            self.set_status("No verse selected", cx);
            return;
        };
        self.highlight_selected = self
            .highlights
            .find(&translation, &book, chapter, verse)
            .and_then(|highlight| {
                HighlightColor::ALL
                    .iter()
                    .position(|color| *color == highlight.color)
            })
            .unwrap_or(0);
        self.overlay = Overlay::Highlight;
        cx.notify();
    }

    fn choose_highlight(&mut self, index: usize, cx: &mut Context<Self>) {
        self.highlight_selected = index;
        self.apply_highlight(cx);
    }

    fn apply_highlight(&mut self, cx: &mut Context<Self>) {
        let Some((translation, book, chapter, _)) = self.current_reference() else {
            self.overlay = Overlay::None;
            self.set_status("No verse selected", cx);
            return;
        };
        let indices = self.action_verse_indices();
        if indices.is_empty() {
            self.overlay = Overlay::None;
            self.set_status("No verse selected", cx);
            return;
        }
        let count = indices.len();
        if self.highlight_selected >= HighlightColor::ALL.len() {
            for index in &indices {
                self.highlights
                    .remove(&translation, &book, chapter, *index as u32 + 1);
            }
            let _ = self.highlights.save();
            self.status = format!(
                "Removed highlight from {count} verse{}",
                if count == 1 { "" } else { "s" }
            )
            .into();
        } else {
            let color = HighlightColor::ALL[self.highlight_selected];
            for index in &indices {
                self.highlights
                    .set(&translation, &book, chapter, *index as u32 + 1, color);
            }
            let _ = self.highlights.save();
            self.status = format!(
                "Highlighted {count} verse{} · {}",
                if count == 1 { "" } else { "s" },
                color.label()
            )
            .into();
        }
        self.overlay = Overlay::None;
        self.clear_visual();
        cx.notify();
    }

    /// `M`: write a new note on the selected verse. With several verses
    /// selected, the note starts with all of them quoted.
    pub fn open_note_for_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.current_target() else {
            self.set_status("No verse selected", cx);
            return;
        };
        let prefill = if self.has_multi_selection() {
            let indices = self.action_verse_indices();
            self.quote_verses(&indices)
                .map(|quote| format!("{quote}\n\n"))
                .unwrap_or_default()
        } else {
            String::new()
        };
        self.clear_visual();
        self.open_note_editor(target, None, prefill, false, window, cx);
    }

    /// Show the verse's notes as cards.
    pub fn open_note_detail(&mut self, target: NoteTarget, cx: &mut Context<Self>) {
        self.note_detail = Some(target);
        self.note_selected = 0;
        self.overlay = Overlay::NoteDetail;
        cx.notify();
    }

    /// The note tool: the verse's notes when it has any, otherwise a new one.
    pub fn open_note_for_current_smart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.current_target() else {
            self.set_status("No verse selected", cx);
            return;
        };
        if self.verse_notes(&target).is_empty() || self.has_multi_selection() {
            self.open_note_for_current(window, cx);
        } else {
            self.open_note_detail(target, cx);
        }
    }

    /// Open the editor on a new note (`id: None`) or an existing one.
    pub fn open_note_editor(
        &mut self,
        target: NoteTarget,
        id: Option<u64>,
        prefill: String,
        from_list: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = match id.and_then(|id| self.notes.get(id)) {
            Some(note) => note.body.clone(),
            None => prefill,
        };
        let body = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(8, 18)
                .placeholder("Write your note… Shift+Enter or Enter for a new line")
                .default_value(text)
        });
        let reference = cx
            .new(|cx| InputState::new(window, cx).placeholder("Insert a verse, e.g. John 3:16-18"));
        cx.subscribe_in(
            &reference,
            window,
            |this, _state, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.insert_typed_reference(window, cx);
                }
            },
        )
        .detach();
        let focus = body.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.note_editor = Some(NoteEditor {
            target,
            id,
            body,
            reference,
            from_list,
        });
        self.overlay = Overlay::NoteEditor;
        cx.notify();
    }

    /// Edit the note picked in the verse's list, or start one when empty.
    fn edit_note_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.note_detail.clone() else {
            self.close_overlay(cx);
            return;
        };
        let id = self
            .verse_notes(&target)
            .get(self.note_selected)
            .map(|note| note.id);
        self.open_note_editor(target, id, String::new(), true, window, cx);
    }

    fn new_note_from_detail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.note_detail.clone() else {
            return;
        };
        self.open_note_editor(target, None, String::new(), true, window, cx);
    }

    pub fn edit_note(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.note_detail.clone() else {
            return;
        };
        self.open_note_editor(target, Some(id), String::new(), true, window, cx);
    }

    pub fn delete_note(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.notes.remove(id) {
            let _ = self.notes.save();
            self.status = "Note deleted".into();
        }
        if let Some(target) = self.note_detail.clone() {
            let count = self.verse_notes(&target).len();
            self.note_selected = self.note_selected.min(count.saturating_sub(1));
        }
        cx.notify();
    }

    fn delete_selected_note(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.note_detail.clone() else {
            return;
        };
        if let Some(id) = self
            .verse_notes(&target)
            .get(self.note_selected)
            .map(|note| note.id)
        {
            self.delete_note(id, cx);
        }
    }

    pub fn save_note_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.note_editor.take() else {
            return;
        };
        let text = editor.body.read(cx).value().to_string();
        let target = editor.target.clone();
        let reference = format!("{} {}:{}", target.book, target.chapter, target.verse);
        self.status = match editor.id {
            Some(id) if text.trim().is_empty() => {
                self.notes.remove(id);
                format!("Deleted note on {reference}")
            }
            Some(id) => {
                self.notes.update(id, &text);
                format!("Saved note on {reference}")
            }
            None => match self.notes.add(
                &target.translation,
                &target.book,
                target.chapter,
                target.verse,
                &text,
            ) {
                Some(_) => format!("Added note on {reference}"),
                None => "Empty note discarded".to_string(),
            },
        }
        .into();
        let _ = self.notes.save();
        window.focus(&self.focus_handle, cx);
        if editor.from_list && !self.verse_notes(&target).is_empty() {
            self.note_detail = Some(target);
            self.overlay = Overlay::NoteDetail;
        } else {
            self.overlay = Overlay::None;
        }
        cx.notify();
    }

    pub fn cancel_note_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.note_editor.take() else {
            return;
        };
        window.focus(&self.focus_handle, cx);
        self.overlay = if editor.from_list {
            Overlay::NoteDetail
        } else {
            Overlay::None
        };
        cx.notify();
    }

    /// Quote verses of the open chapter:
    /// `> “text” — Book 3:16-18`.
    fn quote_verses(&self, indices: &[usize]) -> Option<String> {
        let (book, chapter) = (self.book()?, self.chapter()?);
        quote(&book.name, chapter, indices)
    }

    /// Insert the note's own verse (or the reader selection) at the cursor.
    pub fn insert_selected_verses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.note_editor.as_ref() else {
            return;
        };
        let target = editor.target.clone();
        let body = editor.body.clone();
        let indices = self.action_verse_indices();
        let same_chapter = self
            .current_reference()
            .is_some_and(|(_, book, chapter, _)| book == target.book && chapter == target.chapter);
        let indices = if same_chapter && !indices.is_empty() {
            indices
        } else {
            vec![target.verse as usize - 1]
        };
        let text = self
            .find_book(&target.book)
            .and_then(|book| book.chapters.iter().find(|c| c.number == target.chapter))
            .and_then(|chapter| quote(&target.book, chapter, &indices));
        if let Some(text) = text {
            insert_block(&body, &text, window, cx);
        }
    }

    /// Insert the verse typed in the reference field.
    pub fn insert_typed_reference(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.note_editor.as_ref() else {
            return;
        };
        let (body, field) = (editor.body.clone(), editor.reference.clone());
        let typed = field.read(cx).value().to_string();
        if typed.trim().is_empty() {
            return;
        }
        match self.lookup_reference(&typed) {
            Some(text) => {
                insert_block(&body, &text, window, cx);
                field.update(cx, |state, cx| state.set_value("", window, cx));
                let focus = body.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
                self.status = "Verse inserted".into();
            }
            None => self.status = format!("No verse found for “{}”", typed.trim()).into(),
        }
        cx.notify();
    }

    fn find_book(&self, name: &str) -> Option<&oma_bible_core::bible::BibleBook> {
        self.translation()?
            .books
            .iter()
            .find(|book| book.name.eq_ignore_ascii_case(name))
    }

    /// `Book 3:16`, `Book 3:16-18` or `Book 3` (first verses) in the open
    /// translation. The book matches by full name, then by prefix.
    fn lookup_reference(&self, typed: &str) -> Option<String> {
        let (book_part, place) = typed.trim().rsplit_once(char::is_whitespace)?;
        let (chapter_part, verses_part) = match place.split_once(':') {
            Some((chapter, verses)) => (chapter, Some(verses)),
            None => (place, None),
        };
        let chapter_number: u32 = chapter_part.trim().parse().ok()?;
        let wanted = book_part.trim().to_lowercase();
        let books = &self.translation()?.books;
        let book = books
            .iter()
            .find(|book| book.name.to_lowercase() == wanted)
            .or_else(|| {
                books
                    .iter()
                    .find(|book| book.name.to_lowercase().starts_with(&wanted))
            })
            .or_else(|| {
                books
                    .iter()
                    .find(|book| book.name.to_lowercase().contains(&wanted))
            })?;
        let chapter = book.chapters.iter().find(|c| c.number == chapter_number)?;
        let count = chapter.verses.len();
        let (start, end) = match verses_part {
            Some(verses) => match verses.split_once('-') {
                Some((a, b)) => (a.trim().parse().ok()?, b.trim().parse().ok()?),
                None => {
                    let verse: usize = verses.trim().parse().ok()?;
                    (verse, verse)
                }
            },
            // A bare chapter quotes its opening verses only.
            None => (1, count.min(3)),
        };
        if start == 0 || start > count {
            return None;
        }
        let end = end.clamp(start, count).min(start + 29);
        let indices: Vec<usize> = (start - 1..end).collect();
        quote(&book.name, chapter, &indices)
    }

    /// Study screen `M`: the selected bookmark's notes.
    fn open_notes_for_selected_bookmark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(bm) = self
            .bookmarks
            .items()
            .iter()
            .rev()
            .nth(self.study_selected)
            .cloned()
        else {
            return;
        };
        let target = NoteTarget {
            translation: bm.translation,
            book: bm.book,
            chapter: bm.chapter,
            verse: bm.verse,
        };
        if self.verse_notes(&target).is_empty() {
            self.open_note_editor(target, None, String::new(), false, window, cx);
        } else {
            self.open_note_detail(target, cx);
        }
    }

    fn remove_selected_bookmark(&mut self, cx: &mut Context<Self>) {
        let count = self.bookmarks.len();
        if count == 0 {
            return;
        }
        let actual = count - 1 - self.study_selected.min(count - 1);
        if let Some(removed) = self.bookmarks.remove_index(actual) {
            let _ = self.bookmarks.save();
            self.study_selected = self
                .study_selected
                .min(self.bookmarks.len().saturating_sub(1));
            self.set_status(format!("Removed {}", removed.reference()), cx);
        }
    }

    fn jump_to_selected_bookmark(&mut self, cx: &mut Context<Self>) {
        let bm = self
            .bookmarks
            .items()
            .iter()
            .rev()
            .nth(self.study_selected)
            .cloned();
        if let Some(bm) = bm {
            self.jump_to(&bm, cx);
        }
    }
    fn jump_to(&mut self, bm: &Bookmark, cx: &mut Context<Self>) {
        let Some((ti, bi, ci, vc)) = self.locate(bm) else {
            self.set_status(format!("{} is no longer available", bm.reference()), cx);
            return;
        };
        self.translation_index = ti;
        self.book_index = bi;
        self.chapter_index = ci;
        self.verse_index = (bm.verse as usize)
            .saturating_sub(1)
            .min(vc.saturating_sub(1));
        self.focus = FocusPane::Verses;
        self.screen = Screen::Reader;
        self.clear_search();
        self.clear_visual();
        self.scroll_to_verse(self.verse_index);
        self.set_status(
            format!("Jumped to {} {}", bm.translation, bm.reference()),
            cx,
        );
    }
    /// Go to a verse of the open translation. Returns `false` when the
    /// chapter does not exist.
    pub fn jump_to_place(&mut self, book_index: usize, chapter: u32, verse: u32) -> bool {
        let Some(chapter_index) = self
            .translation()
            .and_then(|translation| translation.books.get(book_index))
            .and_then(|book| book.chapters.iter().position(|c| c.number == chapter))
        else {
            return false;
        };
        self.book_index = book_index;
        self.chapter_index = chapter_index;
        let count = self.chapter().map(|c| c.verse_count()).unwrap_or(0);
        self.verse_index = (verse as usize)
            .saturating_sub(1)
            .min(count.saturating_sub(1));
        self.focus = FocusPane::Verses;
        self.screen = Screen::Reader;
        self.clear_search();
        self.clear_visual();
        self.save_position();
        self.scroll_to_verse(self.verse_index);
        true
    }

    fn locate(&self, bm: &Bookmark) -> Option<(usize, usize, usize, usize)> {
        let ti = self
            .library
            .translations()
            .iter()
            .position(|t| t.abbreviation.eq_ignore_ascii_case(&bm.translation))?;
        let tr = &self.library.translations()[ti];
        let bi = tr
            .books
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case(&bm.book))?;
        let bk = &tr.books[bi];
        let ci = bk.chapters.iter().position(|c| c.number == bm.chapter)?;
        let vc = bk.chapters[ci].verse_count();
        (vc > 0).then_some((ti, bi, ci, vc))
    }

    // --- downloads/workers ---
    pub fn fetch_catalog(&mut self, cx: &mut Context<Self>) {
        if self.catalog.is_some() || self.catalog_loading {
            return;
        }
        self.catalog_loading = true;
        self.catalog_error = None;
        let tx = self.worker_tx.clone();
        thread::spawn(move || {
            let r = RemoteCatalog::fetch().map_err(|e| e.to_string());
            let _ = tx.send(WorkerMessage::Catalog(r));
        });
        self.watch_worker(cx);
        cx.notify();
    }

    /// Worker results are collected while rendering, and nothing renders
    /// without input. Tick while a worker is busy so progress updates and a
    /// finished download shows without the mouse having to move.
    fn watch_worker(&mut self, cx: &mut Context<Self>) {
        if self.worker_watch {
            return;
        }
        self.worker_watch = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let Ok(busy) = this.update(cx, |this, cx| {
                    this.poll_worker(cx);
                    let busy = this.catalog_loading || this.download.is_some();
                    if this.download.is_some() {
                        // Progress counter.
                        cx.notify();
                    }
                    if !busy {
                        this.worker_watch = false;
                    }
                    busy
                }) else {
                    break;
                };
                if !busy {
                    break;
                }
            }
        })
        .detach();
    }
    pub fn refresh_catalog(&mut self, cx: &mut Context<Self>) {
        if self.catalog_loading {
            return;
        }
        self.catalog = None;
        self.catalog_error = None;
        self.fetch_catalog(cx);
    }
    /// Downloads the selected catalogue entry. One that is already installed
    /// is opened instead, unless `again` asks for a fresh copy.
    fn start_download(&mut self, again: bool, cx: &mut Context<Self>) {
        let sel = self
            .filtered_remote()
            .get(self.download_selected)
            .map(|t| (t.id.clone(), t.title().to_string()));
        let Some((id, name)) = sel else {
            self.set_status("Choose a translation first", cx);
            return;
        };
        if !again && let Some(i) = self.library.position(&id) {
            self.switch_translation(i);
            self.save_position();
            self.screen = Screen::Reader;
            self.set_status(
                format!("Reading {name}, already downloaded · u in Downloads fetches it again"),
                cx,
            );
            return;
        }
        if let Some(busy) = &self.download {
            let msg = format!("Still downloading {} · Esc cancels it", busy.name);
            self.set_status(msg, cx);
            return;
        }
        let control = DownloadControl::new();
        self.download = Some(DownloadState {
            id: id.clone(),
            name,
            control: control.clone(),
        });
        self.status = format!("Downloading {id}...").into();
        let tx = self.worker_tx.clone();
        thread::spawn(move || {
            let r = remote::download_translation(&id, &control)
                .and_then(|tr| {
                    let sample = fonts::sample_text(&tr);
                    remote::save_download(&tr, &id)?;
                    let font_notice = fonts::prepare_for_text(&sample, true);
                    Ok(DownloadDone {
                        id: id.clone(),
                        translation: tr,
                        font_notice,
                    })
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(WorkerMessage::Download(r));
        });
        self.watch_worker(cx);
        cx.notify();
    }

    pub fn poll_worker(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        loop {
            match self.worker_rx.try_recv() {
                Ok(WorkerMessage::Catalog(r)) => {
                    self.catalog_loading = false;
                    match r {
                        Ok(c) => {
                            self.catalog = Some(c);
                            self.catalog_error = None;
                            self.download_selected = 0;
                        }
                        Err(e) => self.catalog_error = Some(e),
                    }
                    changed = true;
                }
                Ok(WorkerMessage::Download(r)) => {
                    let cancelled = self
                        .download
                        .as_ref()
                        .is_some_and(|d| d.control.is_cancelled());
                    self.download = None;
                    match r {
                        Ok(done) => {
                            let name = done.translation.name.clone();
                            let abbr = done.translation.abbreviation.clone();
                            // Inserting re-sorts the library: keep pointing at
                            // the translation being read while it moves.
                            let reading = self.translation().map(|t| t.abbreviation.clone());
                            self.library.insert_download(done.translation);
                            if let Some(i) = reading.and_then(|r| self.library.position(&r)) {
                                self.translation_index = i;
                            }
                            if let Some(i) = self.library.position(&abbr) {
                                self.switch_translation(i);
                            }
                            self.save_position();
                            let mut msg =
                                format!("Added {} from {}", name, remote::source_name(&done.id));
                            if let Some(n) = done.font_notice {
                                msg.push_str(" · ");
                                msg.push_str(&n);
                            }
                            self.status = msg.into();
                            self.screen = Screen::Reader;
                        }
                        Err(e) => {
                            self.status = if cancelled {
                                "Download cancelled".into()
                            } else {
                                format!("Download failed: {e}").into()
                            }
                        }
                    }
                    changed = true;
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        if changed {
            cx.notify();
        }
    }

    // --- input prompt (gpui-kit Input) ---
    fn create_prompt(
        &mut self,
        kind: InputKind,
        label: impl Into<SharedString>,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = label.into();
        let state = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(value)
                .placeholder(label.clone())
        });
        let state_for_sub = state.clone();
        cx.subscribe_in(
            &state_for_sub,
            window,
            move |this, _state, event, window, cx| {
                match event {
                    InputEvent::PressEnter { .. } => this.commit_input(window, cx),
                    InputEvent::Blur => { /* keep prompt open; commit/cancel is explicit */ }
                    _ => {}
                }
            },
        )
        .detach();
        let focus = state.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.input = Some(InputPrompt { kind, state });
        cx.notify();
    }

    /// The language picker for the download catalogue.
    pub fn open_languages(&mut self, cx: &mut Context<Self>) {
        self.language_query.clear();
        self.language_selected = 0;
        self.screen = Screen::Languages;
        cx.notify();
    }

    /// Clear the filter of the open list screen.
    pub fn clear_filter(&mut self, cx: &mut Context<Self>) {
        match self.screen {
            Screen::Translations => {
                self.translation_query.clear();
                self.translation_selected = 0;
            }
            Screen::Downloads => {
                self.download_query.clear();
                self.download_selected = 0;
            }
            Screen::Languages => {
                self.language_query.clear();
                self.language_selected = 0;
            }
            Screen::Studies => {
                self.studies_query.clear();
                self.studies_selected = 0;
            }
            _ => {}
        }
        cx.notify();
    }

    pub fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.create_prompt(
            InputKind::Search,
            "Search this chapter",
            self.search_query.clone(),
            window,
            cx,
        );
    }
    pub fn open_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.screen {
            Screen::Translations => self.create_prompt(
                InputKind::TranslationFilter,
                "Filter translations",
                self.translation_query.clone(),
                window,
                cx,
            ),
            Screen::Downloads => self.create_prompt(
                InputKind::DownloadFilter,
                "Search translations",
                self.download_query.clone(),
                window,
                cx,
            ),
            Screen::Languages => self.create_prompt(
                InputKind::LanguageFilter,
                "Search languages",
                self.language_query.clone(),
                window,
                cx,
            ),
            Screen::Studies => self.create_prompt(
                InputKind::StudyFilter,
                "Search studies, or #tag",
                self.studies_query.clone(),
                window,
                cx,
            ),
            _ => {}
        }
    }
    pub fn commit_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.input.take() else {
            return;
        };
        let value = prompt.state.read(cx).value().to_string();
        window.focus(&self.focus_handle, cx);
        match prompt.kind {
            InputKind::Search => {
                self.search_query = value.trim().to_string();
                self.update_search(cx);
                cx.notify();
                return;
            }
            InputKind::TranslationFilter => {
                self.translation_query = value.trim().to_string();
                self.translation_selected = 0;
            }
            InputKind::DownloadFilter => {
                self.download_query = value.trim().to_string();
                self.download_selected = 0;
            }
            InputKind::LanguageFilter => {
                self.language_query = value.trim().to_string();
                self.language_selected = 0;
            }
            InputKind::StudyFilter => {
                self.studies_query = value.trim().to_string();
                self.studies_selected = 0;
            }
        }
        cx.notify();
    }
    pub fn cancel_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input = None;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    // --- key handling fallback (direct) ---
    pub fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let key = ks.key.as_str();
        let ctrl = ks.modifiers.control;
        let shift = ks.modifiers.shift;

        // The note editor owns the keyboard; only its own shortcuts apply.
        if self.note_editor.is_some() {
            let command = ctrl || ks.modifiers.platform;
            match key {
                "escape" => self.cancel_note_editor(window, cx),
                "enter" | "s" if command => self.save_note_editor(window, cx),
                "i" if command => self.insert_selected_verses(window, cx),
                _ => {}
            }
            return;
        }

        // While typing in a tile (the notepad or a prompt field), leave the
        // keystrokes to the text field; only the workspace toggle and save
        // still apply.
        let workspace_command = ctrl || ks.modifiers.platform;
        if self.screen == Screen::Reader
            && self.settings.study_split
            && self.overlay == Overlay::None
            && window
                .focused(cx)
                .is_some_and(|handle| handle != self.focus_handle)
        {
            if workspace_command && key == "b" {
                self.toggle_study_split(cx);
                window.focus(&self.focus_handle, cx);
            } else if workspace_command && key == "n" {
                self.toggle_notepad_in_workspace(window, cx);
                window.focus(&self.focus_handle, cx);
            } else if workspace_command && key == "s" {
                self.save_study_editor(cx);
            } else if key == "escape" {
                window.focus(&self.focus_handle, cx);
            }
            return;
        }

        // So does the notepad while it is on screen. Esc and Ctrl+N go to
        // the Bible and leave the study open for adding verses.
        let command = ctrl || ks.modifiers.platform;
        if self.screen == Screen::Notepad {
            if self.overlay != Overlay::None {
                self.handle_overlay_key(key, ctrl, shift, window, cx);
                return;
            }
            match key {
                "escape" => self.show_bible(window, cx),
                "n" if command => self.show_bible(window, cx),
                "s" if command => self.save_study_editor(cx),
                "o" if command => self.open_study_switcher(window, cx),
                "r" if command => self.open_study_commentary(window, cx),
                _ => {}
            }
            return;
        }
        if command && key == "o" && self.overlay == Overlay::None && self.input.is_none() {
            self.open_study_switcher(window, cx);
            return;
        }
        if command && key == "n" {
            if self.input.is_some() {
                self.cancel_input(window, cx);
            }
            self.close_overlay(cx);
            self.toggle_notepad(window, cx);
            return;
        }

        if self.input.is_some() {
            match key {
                "escape" => self.cancel_input(window, cx),
                "enter" => {
                    /* handled by InputEvent::PressEnter subscription when focused; fallback */
                    self.commit_input(window, cx);
                }
                _ => {} // let focused Input component handle text editing
            }
            if key == "escape" || key == "enter" {
                return;
            }
            // For other keys, allow propagation/handling by focused elements where possible;
            // but root handler may still run. We avoid custom char insertion.
            if !ctrl {
                return;
            }
        }

        if self.overlay != Overlay::None {
            self.handle_overlay_key(key, ctrl, shift, window, cx);
            return;
        }

        if ctrl && key == "b" && self.screen == Screen::Reader {
            self.toggle_study_split(cx);
            return;
        }
        if ctrl && key == "c" {
            // Copy a mouse selection when one exists; Ctrl+C is still the
            // quit shortcut when nothing is selected.
            let selected = TextSelection::selected_text(window, cx);
            if selected.trim().is_empty() {
                let _ = self.store_study_editor(true, cx);
                cx.quit();
            } else {
                cx.write_to_clipboard(ClipboardItem::new_string(selected));
                self.set_status("Copied selection", cx);
            }
            return;
        }
        if ctrl && shift && key == "d" {
            self.cycle_dock(cx);
            return;
        }
        if ctrl && key == "d" {
            self.page(1, cx);
            return;
        }
        if ctrl && key == "u" {
            self.page(-1, cx);
            return;
        }

        if key == "g" && !shift && !ctrl {
            if self.pending_g {
                self.pending_g = false;
                self.go_top(cx);
            } else {
                self.pending_g = true;
            }
            return;
        }
        self.pending_g = false;

        // Vim-style visual mode: movement extends the range and the usual
        // yank/bookmark/highlight keys act on the whole selection.
        if self.has_multi_selection() && key == "escape" {
            self.clear_visual();
            self.set_status("Selection cleared", cx);
            return;
        }
        if self.visual_anchor.is_some() {
            match key {
                "v" | "V" => {
                    self.toggle_visual(cx);
                    return;
                }
                "j" | "down" => {
                    self.move_down(cx);
                    return;
                }
                "k" | "up" => {
                    self.move_up(cx);
                    return;
                }
                "y" if !ctrl => {
                    self.copy_current_verse(cx);
                    return;
                }
                "m" if !shift => {
                    self.toggle_bookmark(cx);
                    return;
                }
                "h" if shift => {
                    self.open_highlight(cx);
                    return;
                }
                "M" if !ctrl => {
                    self.open_note_for_current(window, cx);
                    return;
                }
                "a" if !ctrl && !shift => {
                    self.open_add_to_study(window, cx);
                    return;
                }
                "A" | "a" if !ctrl => {
                    self.pick_study_for_selection(cx);
                    return;
                }
                "i" if !ctrl && !shift => {
                    self.new_study_from_selection(window, cx);
                    return;
                }
                _ => {
                    // Any other action leaves visual mode and runs normally.
                    self.visual_anchor = None;
                }
            }
        }

        // Deleting a study takes two presses in a row.
        if !matches!(key, "x" | "delete") {
            self.study_delete_armed = None;
        }

        if matches!(self.screen, Screen::Plans | Screen::Plan)
            && self.handle_plans_key(key, shift, cx)
        {
            return;
        }

        match key {
            "q" if self.screen == Screen::Reader => {
                let _ = self.store_study_editor(true, cx);
                self.save_position();
                cx.quit();
            }
            "q" | "escape" => {
                if self.screen == Screen::Downloads && self.download.is_some() && key == "escape" {
                    if let Some(d) = &self.download {
                        d.control.cancel();
                    }
                    self.status = "Cancelling download…".into();
                    cx.notify();
                } else if self.screen == Screen::Reader {
                    self.clear_search();
                    cx.notify();
                } else {
                    self.close_screen(cx);
                }
            }
            "j" | "down" => self.move_down(cx),
            "k" | "up" => self.move_up(cx),
            "h" if shift && self.screen == Screen::Reader => self.open_highlight(cx),
            "h" | "left" if !shift => self.move_left(cx),
            "right" | "tab" => self.move_right(cx),
            "l" if !shift => {
                if self.screen == Screen::Downloads {
                    self.open_languages(cx);
                } else {
                    self.move_right(cx);
                }
            }
            "[" => {
                if self.screen == Screen::Reader {
                    self.prev_chapter(cx);
                }
            }
            "]" => {
                if self.screen == Screen::Reader {
                    self.next_chapter(cx);
                }
            }
            "pagedown" => self.page(1, cx),
            "pageup" => self.page(-1, cx),
            "home" => self.go_top(cx),
            "end" | "G" => self.go_bottom(cx),
            "g" if shift => self.go_bottom(cx),
            "enter" if self.screen == Screen::Studies => self.open_selected_study(window, cx),
            "n" if self.screen == Screen::Studies && !shift && !ctrl => self.new_study(window, cx),
            "x" | "delete" if self.screen == Screen::Studies => self.delete_selected_study(cx),
            "enter" => {
                if self.screen == Screen::Reader {
                    self.open_navigator(cx);
                } else {
                    self.activate_screen_item(cx);
                }
            }
            "v" | "V" if self.screen == Screen::Reader && !ctrl => self.toggle_visual(cx),
            "space" | " " if self.screen == Screen::Reader && !ctrl => self.open_wheel(None, cx),
            "/" if !shift => {
                if self.screen == Screen::Reader {
                    self.open_search(window, cx);
                } else {
                    self.open_filter(window, cx);
                }
            }
            "/" | "?" => self.open_help(cx),
            "n" if self.screen == Screen::Reader && !shift => self.next_match(true, cx),
            "n" | "N" if self.screen == Screen::Reader && shift => self.next_match(false, cx),
            "y" if self.screen == Screen::Reader && !shift && !ctrl => self.copy_current_verse(cx),
            "m" if self.screen == Screen::Reader && !shift => self.toggle_bookmark(cx),
            "m" | "M" if self.screen == Screen::Reader && shift => {
                self.open_note_for_current_smart(window, cx)
            }
            "M" if self.screen == Screen::Reader => self.open_note_for_current_smart(window, cx),
            "o" if self.screen == Screen::Reader => self.open_navigator(cx),
            "r" if self.screen == Screen::Reader && !shift => {
                self.open_explore(ExploreTab::References, cx)
            }
            "c" if self.screen == Screen::Reader && !shift => {
                self.open_explore(ExploreTab::Commentary, cx)
            }
            "w" if self.screen == Screen::Reader && !shift => self.open_word(None, cx),
            "t" if shift => self.open_themes(self.screen, cx),
            "T" => self.open_themes(self.screen, cx),
            "t" => self.open_translations(self.screen, cx),
            "d" if shift => self.open_downloads(self.screen, cx),
            "D" => self.open_downloads(self.screen, cx),
            "s" if shift => self.open_study(cx),
            "S" => self.open_study(cx),
            "s" if !ctrl => self.open_studies(cx),
            "p" if self.screen == Screen::Reader && !shift && !ctrl => self.open_plans(cx),
            "a" if self.screen == Screen::Reader && !shift && !ctrl => {
                self.open_add_to_study(window, cx)
            }
            "A" | "a" if self.screen == Screen::Reader && !ctrl => {
                self.pick_study_for_selection(cx)
            }
            "i" if self.screen == Screen::Reader && !shift && !ctrl => {
                self.new_study_from_selection(window, cx)
            }
            "," => self.open_settings_sheet(cx),
            "M" if self.screen == Screen::Study => {
                self.open_notes_for_selected_bookmark(window, cx)
            }
            "x" if self.screen == Screen::Study => self.remove_selected_bookmark(cx),
            "r" if self.screen == Screen::Downloads => self.refresh_catalog(cx),
            "u" if !ctrl && self.screen == Screen::Downloads => self.start_download(true, cx),
            _ => {}
        }
    }

    // --- studies ---
    pub fn filtered_studies(&self) -> Vec<&Study> {
        self.studies.filtered(&self.studies_query)
    }

    pub fn open_studies(&mut self, cx: &mut Context<Self>) {
        self.overlay = Overlay::None;
        self.study_delete_armed = None;
        self.screen = Screen::Studies;
        let count = self.filtered_studies().len();
        self.studies_selected = self.studies_selected.min(count.saturating_sub(1));
        self.screen_scroll.scroll_to_item(self.studies_selected);
        cx.notify();
    }

    fn save_studies(&mut self) {
        if let Err(error) = self.studies.save() {
            self.status = format!("Could not save studies: {error}").into();
        }
    }

    fn study_title(&self, id: u64) -> String {
        self.studies
            .get(id)
            .map(|study| study.display_title().to_string())
            .unwrap_or_default()
    }

    /// Start an empty study and open it with the title field focused.
    pub fn new_study(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.studies.create("");
        self.open_study_editor(id, true, window, cx);
    }

    fn open_selected_study(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self
            .filtered_studies()
            .get(self.studies_selected)
            .map(|study| study.id);
        match id {
            Some(id) => self.open_study_editor(id, false, window, cx),
            None => self.new_study(window, cx),
        }
    }

    /// Open a study's notepad full screen, focusing the title (new
    /// studies) or the text. A study already open is shown as it was.
    pub fn open_study_editor(
        &mut self,
        id: u64,
        focus_title: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.studies.get(id).is_none() {
            return;
        }
        // Opened from the tile workspace (sidebar, picker, an overlay over
        // the tiles), the study stays in a Notepad tile instead of taking
        // over the whole screen.
        let in_workspace = self.screen == Screen::Reader && self.settings.study_split;
        self.overlay = Overlay::None;
        self.study_pick = None;
        self.study_delete_armed = None;
        if let Some(editor) = &self.study_editor {
            if editor.id == id {
                let focus = editor.body.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
                if in_workspace {
                    self.screen = Screen::Reader;
                    self.ensure_tile(TileKind::Notepad, cx);
                } else {
                    self.screen = Screen::Notepad;
                }
                cx.notify();
                return;
            }
            // Another study was open: keep it, or drop it if left blank.
            let _ = self.store_study_editor(true, cx);
        }
        let Some(study) = self.studies.get(id) else {
            return;
        };
        let title = study.title.clone();
        let body = writing_text(&study.body);
        let title = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(title)
                .placeholder("Title")
        });
        let body = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Write your study…")
                .default_value(body)
        });
        // Enter in the title moves on to the text.
        let body_for_enter = body.clone();
        cx.subscribe_in(
            &title,
            window,
            move |this, _state, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    let focus = body_for_enter.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                }
                InputEvent::Change => this.schedule_study_save(cx),
                _ => {}
            },
        )
        .detach();
        cx.subscribe(&body, |this, _state, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.schedule_study_save(cx);
            }
        })
        .detach();
        // Writing carries on at the end of the text.
        let end = {
            let text = body.read(cx).value();
            let line = text.matches('\n').count() as u32;
            let last = text.rsplit('\n').next().unwrap_or_default();
            Position::new(line, last.encode_utf16().count() as u32)
        };
        body.update(cx, |state, cx| state.set_cursor_position(end, window, cx));
        if focus_title {
            let focus = title.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        self.study_editor = Some(StudyEditor { id, title, body });
        if in_workspace {
            self.screen = Screen::Reader;
            self.ensure_tile(TileKind::Notepad, cx);
        } else {
            self.screen = Screen::Notepad;
        }
        cx.notify();
    }

    /// Ctrl+N and the dock's notepad: from the Bible to the open study (or
    /// the one written last, or a new one), and back. In the tile workspace
    /// the notepad is a tile that Ctrl+N shows or hides.
    pub fn toggle_notepad(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.screen == Screen::Notepad {
            self.show_bible(window, cx);
            return;
        }
        if self.screen == Screen::Reader && self.settings.study_split {
            self.toggle_notepad_in_workspace(window, cx);
            return;
        }
        let id = match &self.study_editor {
            Some(editor) => Some(editor.id),
            None => self.studies.filtered("").first().map(|study| study.id),
        };
        match id {
            Some(id) => self.open_study_editor(id, false, window, cx),
            None => self.new_study(window, cx),
        }
    }

    /// Leave the notepad for the Bible. The study stays open, so `a` adds
    /// verses to it and Ctrl+N comes back.
    pub fn show_bible(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self
            .store_study_editor(false, cx)
            .map(|id| self.study_title(id));
        self.screen = Screen::Reader;
        self.overlay = Overlay::None;
        window.focus(&self.focus_handle, cx);
        if let Some(title) = title {
            self.status = format!("a adds a verse to “{title}” · Ctrl+N goes back to it").into();
        }
        cx.notify();
    }

    /// Save the notepad once typing pauses, so closing the window loses
    /// nothing.
    fn schedule_study_save(&mut self, cx: &mut Context<Self>) {
        self.study_autosave += 1;
        let generation = self.study_autosave;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(800))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.study_autosave == generation {
                    let _ = this.store_study_editor(false, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Write the open notepad back to its study and save. With `drop_blank`
    /// a study left blank is removed; the id is returned only when kept.
    pub(crate) fn store_study_editor(
        &mut self,
        drop_blank: bool,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let (id, title, body) = {
            let editor = self.study_editor.as_ref()?;
            (
                editor.id,
                editor.title.read(cx).value().to_string(),
                editor.body.read(cx).value().to_string(),
            )
        };
        let changed = self.studies.update(id, &title, &body);
        let dropped = drop_blank && self.studies.remove_if_blank(id);
        if changed || dropped {
            self.save_studies();
        }
        (!dropped).then_some(id)
    }

    /// Ctrl+S: save and keep writing.
    pub fn save_study_editor(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.store_study_editor(false, cx) {
            self.status = format!("Saved “{}”", self.study_title(id)).into();
        }
        cx.notify();
    }

    /// Save and close the notepad, and show the list of studies.
    pub fn close_study_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kept = self.store_study_editor(true, cx);
        self.study_editor = None;
        window.focus(&self.focus_handle, cx);
        self.status = match kept {
            Some(id) => format!("Saved study “{}”", self.study_title(id)),
            None => "Empty study discarded".to_string(),
        }
        .into();
        self.open_studies(cx);
    }

    /// The first press asks, a second press in a row deletes.
    pub fn delete_study(&mut self, id: u64, cx: &mut Context<Self>) {
        let title = self.study_title(id);
        if self.study_delete_armed != Some(id) {
            self.study_delete_armed = Some(id);
            self.set_status(format!("Delete “{title}”? Press again to delete it"), cx);
            return;
        }
        self.study_delete_armed = None;
        if self.studies.remove(id) {
            self.save_studies();
            self.status = format!("Deleted study “{title}”").into();
        }
        if self
            .study_editor
            .as_ref()
            .is_some_and(|editor| editor.id == id)
        {
            self.study_editor = None;
            self.refocus = true;
            if self.screen == Screen::Notepad {
                self.screen = Screen::Studies;
            }
        }
        let count = self.filtered_studies().len();
        self.studies_selected = self.studies_selected.min(count.saturating_sub(1));
        cx.notify();
    }

    fn delete_selected_study(&mut self, cx: &mut Context<Self>) {
        let id = self
            .filtered_studies()
            .get(self.studies_selected)
            .map(|study| study.id);
        if let Some(id) = id {
            self.delete_study(id, cx);
        }
    }

    /// Take a verse off the study, and its quote out of the text.
    pub fn remove_study_verse(
        &mut self,
        id: u64,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.store_study_editor(false, cx);
        if let Some(verse) = self.studies.remove_verse(id, index) {
            self.save_studies();
            self.status = format!("Removed {} from the study", verse.reference()).into();
            let text = self.studies.get(id).map(|study| writing_text(&study.body));
            if let (Some(text), Some(editor)) = (text, &self.study_editor)
                && editor.id == id
            {
                let body = editor.body.clone();
                body.update(cx, |state, cx| state.set_value(text, window, cx));
                if self.screen == Screen::Notepad {
                    let focus = body.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                }
            }
        }
        cx.notify();
    }

    /// Close the notepad and read a verse of the study.
    pub fn jump_to_study_verse(
        &mut self,
        id: u64,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(verse) = self
            .studies
            .get(id)
            .and_then(|study| study.verses.get(index))
            .cloned()
        else {
            return;
        };
        // The study stays open: Ctrl+N comes back to it.
        let _ = self.store_study_editor(false, cx);
        self.overlay = Overlay::None;
        window.focus(&self.focus_handle, cx);
        let found = self.translation().and_then(|translation| {
            let book_id = (!verse.book_id.is_empty()).then_some(verse.book_id.as_str());
            translation.passage_indices(book_id, &verse.book, verse.chapter)
        });
        let Some((book, chapter)) = found else {
            self.set_status(
                format!("{} is not in this translation", verse.reference()),
                cx,
            );
            return;
        };
        self.book_index = book;
        self.chapter_index = chapter;
        self.verse_index = verse.verse.saturating_sub(1) as usize;
        self.screen = Screen::Reader;
        self.focus = FocusPane::Verses;
        self.clamp_indices();
        self.clear_search();
        self.clear_visual();
        self.scroll_to_verse(self.verse_index);
        self.save_position();
        let message = if self.settings.study_split {
            format!("Reading {}", verse.reference())
        } else {
            format!(
                "Reading {} · Ctrl+N goes back to the study",
                verse.reference()
            )
        };
        self.set_status(message, cx);
    }

    /// Studies holding a verse of the open chapter, most recent first.
    pub fn studies_for_verse(&self, index: usize) -> Vec<&Study> {
        let (Some(translation), Some(chapter)) = (self.translation(), self.chapter()) else {
            return Vec::new();
        };
        self.studies.for_passage(
            translation,
            self.book_index,
            chapter.number,
            index as u32 + 1,
        )
    }

    /// The selected verse, or the visual range, as study verses.
    fn study_selection(&self) -> Option<Selection> {
        self.translation().and_then(|translation| {
            Selection::new(
                translation,
                self.book_index,
                self.chapter_index,
                &self.action_verse_indices(),
            )
        })
    }

    /// The `a` tool: add the selected verses to the open study and go to it,
    /// with the verses quoted where its cursor was. With no study open,
    /// choose one.
    pub fn open_add_to_study(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.study_editor.is_none() {
            self.pick_study_for_selection(cx);
            return;
        }
        let Some(selection) = self.study_selection() else {
            self.set_status("No verse selected", cx);
            return;
        };
        self.add_to_open_study(selection, window, cx);
    }

    /// Add verses to the study open in the notepad and show it.
    fn add_to_open_study(
        &mut self,
        selection: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.study_editor.as_ref().map(|editor| editor.id) else {
            return;
        };
        let Selection {
            verses,
            quote,
            label,
        } = selection;
        let _ = self.store_study_editor(false, cx);
        let added = self.studies.add_verses(id, &verses, None);
        self.clear_visual();
        let title = self.study_title(id);
        if added == 0 {
            self.set_status(format!("{label} is already in “{title}”"), cx);
            return;
        }
        if let (Some(quote), Some(editor)) = (quote, &self.study_editor) {
            let body = editor.body.clone();
            let at_line_start = body.read(cx).cursor_position().character == 0;
            let block = if at_line_start {
                format!("{quote}\n\n")
            } else {
                format!("\n\n{quote}\n\n")
            };
            body.update(cx, |state, cx| state.insert(block, window, cx));
        }
        let _ = self.store_study_editor(false, cx);
        self.save_studies();
        self.open_study_editor(id, false, window, cx);
        self.status = if self.screen == Screen::Reader && self.settings.study_split {
            format!("Added {label} · write about it in the Notepad tile").into()
        } else {
            format!("Added {label} · write about it, Ctrl+N goes back to the Bible").into()
        };
        cx.notify();
    }

    /// `i`: start a new study from the selected verses.
    pub fn new_study_from_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Selection {
            verses,
            quote,
            label,
        }) = self.study_selection()
        else {
            self.set_status("No verse selected", cx);
            return;
        };
        let id = self.studies.create("");
        self.studies.add_verses(id, &verses, quote.as_deref());
        self.save_studies();
        self.clear_visual();
        self.open_study_editor(id, true, window, cx);
        self.status = format!("New study from {label} · give it a title").into();
        cx.notify();
    }

    /// `A`: choose which study gets the selected verses.
    pub fn pick_study_for_selection(&mut self, cx: &mut Context<Self>) {
        let Some(Selection {
            verses,
            quote,
            label,
        }) = self.study_selection()
        else {
            self.set_status("No verse selected", cx);
            return;
        };
        self.study_pick = Some(StudyPick::Add {
            verses,
            quote,
            label,
        });
        self.study_pick_selected = 0;
        self.overlay = Overlay::StudyPicker;
        cx.notify();
    }

    /// Ctrl+O and the wheel: a quick list of every study to switch to.
    pub fn open_study_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.store_study_editor(false, cx);
        self.study_pick = Some(StudyPick::Switch);
        let open = self.study_editor.as_ref().map(|editor| editor.id);
        self.study_pick_selected = open
            .and_then(|id| self.study_pick_ids().iter().position(|other| *other == id))
            .map_or(0, |index| index + 1);
        self.overlay = Overlay::StudyPicker;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    /// Open the studies holding a verse: straight away when there is one.
    pub fn open_studies_with(
        &mut self,
        ids: Vec<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match ids.as_slice() {
            [] => {}
            [id] => self.open_study_editor(*id, false, window, cx),
            _ => {
                self.study_pick = Some(StudyPick::Open(ids));
                self.study_pick_selected = 0;
                self.overlay = Overlay::StudyPicker;
                cx.notify();
            }
        }
    }

    /// Studies the picker lists (after its "New study" row when adding).
    pub fn study_pick_ids(&self) -> Vec<u64> {
        match &self.study_pick {
            Some(StudyPick::Add { .. } | StudyPick::Switch) => self
                .studies
                .filtered("")
                .iter()
                .map(|study| study.id)
                .collect(),
            Some(StudyPick::Open(ids)) => ids.clone(),
            None => Vec::new(),
        }
    }

    fn study_pick_rows(&self) -> usize {
        let new_row = usize::from(matches!(
            self.study_pick,
            Some(StudyPick::Add { .. } | StudyPick::Switch)
        ));
        self.study_pick_ids().len() + new_row
    }

    pub fn apply_study_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.study_pick_ids();
        let selected = self.study_pick_selected;
        let Some(pick) = self.study_pick.take() else {
            return;
        };
        self.overlay = Overlay::None;
        match pick {
            StudyPick::Open(_) => match ids.get(selected) {
                Some(id) => self.open_study_editor(*id, false, window, cx),
                None => self.close_overlay(cx),
            },
            StudyPick::Switch => match selected.checked_sub(1).and_then(|index| ids.get(index)) {
                Some(id) => self.open_study_editor(*id, false, window, cx),
                None => self.new_study(window, cx),
            },
            StudyPick::Add {
                verses,
                quote,
                label,
            } => {
                if selected == 0 {
                    let id = self.studies.create("");
                    self.studies.add_verses(id, &verses, quote.as_deref());
                    self.save_studies();
                    self.clear_visual();
                    self.open_study_editor(id, true, window, cx);
                    self.status = format!("New study from {label} · give it a title").into();
                    cx.notify();
                } else if let Some(id) = ids.get(selected - 1) {
                    // Open that study, then add to it like `a` does.
                    self.open_study_editor(*id, false, window, cx);
                    self.add_to_open_study(
                        Selection {
                            verses,
                            quote,
                            label,
                        },
                        window,
                        cx,
                    );
                } else {
                    self.close_overlay(cx);
                }
            }
        }
    }

    // --- rendering helpers ---
    fn screen_title(&self) -> &'static str {
        match self.screen {
            Screen::Reader => "Reader",
            Screen::Translations => "Translations",
            Screen::Themes => "Themes",
            Screen::Downloads => "Downloads",
            Screen::Languages => "Languages",
            Screen::Study => "Study & Bookmarks",
            Screen::Studies => "Studies",
            Screen::Notepad => "Notepad",
            Screen::Plans => "Reading plans",
            Screen::Plan => "Reading plan",
            Screen::Help => "Help",
        }
    }
}

/// A study's text as the notepad opens it: after a closing quote the
/// cursor starts on a fresh line, not glued to the reference.
pub(crate) fn writing_text(body: &str) -> String {
    match body.rsplit('\n').next() {
        Some(last) if last.starts_with('>') => format!("{body}\n\n"),
        _ => body.to_string(),
    }
}

/// `> “text” — Book 3:16-18` for verses of one chapter.
fn quote(
    book: &str,
    chapter: &oma_bible_core::bible::Chapter,
    indices: &[usize],
) -> Option<String> {
    chapter.quote(book, indices)
}

/// Insert a quoted block at the editor's cursor, on its own line.
fn insert_block(
    body: &Entity<TextareaState>,
    text: &str,
    window: &mut Window,
    cx: &mut Context<OmaBibleApp>,
) {
    let block = format!("{text}\n");
    body.update(cx, |state, cx| state.insert(block, window, cx));
}

fn step(index: usize, delta: isize, count: usize) -> usize {
    if count == 0 {
        return 0;
    }
    index.saturating_add_signed(delta).min(count - 1)
}

impl Render for OmaBibleApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.refocus) {
            match (&self.study_editor, self.screen) {
                (Some(editor), Screen::Notepad) => {
                    let focus = editor.body.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                }
                _ => window.focus(&self.focus_handle, cx),
            }
        }
        self.poll_worker(cx);
        self.viewport_height = f32::from(window.viewport_size().height);
        self.clamp_indices();
        self.track_plan_reading();

        if self.screen == Screen::Reader && self.settings.study_split {
            self.sync_split_target(cx);
        }
        let body: AnyElement = match self.screen {
            Screen::Reader if self.settings.study_split => crate::study_split::render(self, cx),
            Screen::Reader => IntoElement::into_any_element(ReaderView::new(cx.entity())),
            Screen::Notepad => render_notepad(self, cx),
            Screen::Plans | Screen::Plan => reading_plans::render_screen(self, cx),
            _ => render_simple_screen(self, cx).into_any_element(),
        };

        let input_bar = self.input.as_ref().map(|prompt| {
            h_flex()
                .w_full()
                .justify_center()
                .px(px(24.))
                .pb(px(10.))
                .child(
                    h_flex()
                        .w_full()
                        .max_w(px(720.))
                        .items_center()
                        .gap(px(10.))
                        .px(px(14.))
                        .py(px(10.))
                        .rounded(px(12.))
                        .bg(cx.theme().popover)
                        .border_1()
                        .border_color(cx.theme().border)
                        .shadow_md()
                        .child(
                            Icon::new(IconName::Search)
                                .size(px(16.))
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&prompt.state).cleanable(true)),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(cx.theme().muted_foreground)
                                .child("Enter · Esc"),
                        ),
                )
        });

        let status_bar = render_status_bar(self, cx);
        let overlay = render_overlay(self, cx);
        let on_reader = self.screen == Screen::Reader;
        let dock = on_reader.then(|| chrome::render_dock(self, cx)).flatten();
        let notes = on_reader
            .then(|| chrome::render_notes_stack(self, cx))
            .flatten();

        let mut content = v_flex()
            .relative()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                v_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex_1().min_h_0().child(body))
                    .children(input_bar)
                    .children(notes)
                    .children(dock),
            )
            .child(status_bar);
        if self.screen == Screen::Reader && !self.settings.study_split {
            content = content
                .on_drop(
                    cx.listener(|this, drag: &TileDrag, _, cx| this.drop_tile_on_reader(drag, cx)),
                )
                .drag_over::<TileDrag>(|style, _, _, cx| {
                    style
                        .border_2()
                        .border_color(cx.theme().accent.opacity(0.6))
                });
        }

        div()
            .id("oma-bible-root")
            .key_context("OmaBible")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.end_drag()),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    let viewport = window.viewport_size();
                    let center = chrome::clamp_wheel_center(event.position, viewport);
                    this.open_wheel(Some(center), cx);
                }),
            )
            .relative()
            .size_full()
            .child(content)
            .children(overlay)
    }
}

/// Keep the page scrolling when the pointer is over the chrome instead of
/// the reading column.
fn scroll_reading_by(
    app: &mut OmaBibleApp,
    event: &ScrollEvent,
    window: &mut Window,
    cx: &mut Context<OmaBibleApp>,
) {
    let delta = event.delta.pixel_delta(window.line_height());
    let offset = app.reading_scroll.offset();
    let max = app.reading_scroll.max_offset();
    let next = (offset.y + delta.y).clamp(-max.y, px(0.));
    app.reading_scroll.set_offset(point(offset.x, next));
    cx.notify();
}

fn render_status_bar(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let note_words = (app.screen == Screen::Notepad)
        .then_some(app.study_editor.as_ref())
        .flatten()
        .map(|editor| editor.body.read(cx).value().split_whitespace().count());
    let word_count: usize = note_words.unwrap_or_else(|| {
        app.chapter()
            .map(|chapter| {
                chapter
                    .verses
                    .iter()
                    .map(|verse| verse.split_whitespace().count())
                    .sum()
            })
            .unwrap_or(0)
    });
    let visual_count = app.has_multi_selection().then(|| app.selection_count());
    let status = if let Some(count) = visual_count {
        Some(
            format!(
                "{count} verse{} selected",
                if count == 1 { "" } else { "s" }
            )
            .into(),
        )
    } else {
        (app.status.as_ref() != "Ready").then_some(app.status.clone())
    };

    h_flex()
        .w_full()
        .items_center()
        .px(px(18.))
        .py(px(5.))
        .on_scroll(cx.listener(scroll_reading_by))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.))
                .text_color(cx.theme().muted_foreground)
                .children(
                    (app.screen == Screen::Reader)
                        .then(|| app.plan_reading_label())
                        .flatten(),
                ),
        )
        .child(
            div()
                .flex_1()
                .text_center()
                .text_size(px(11.))
                .text_color(if visual_count.is_some() {
                    cx.theme().accent
                } else {
                    cx.theme().muted_foreground
                })
                .children(status),
        )
        .child(
            div()
                .flex_1()
                .text_right()
                .text_size(px(11.))
                .text_color(cx.theme().muted_foreground)
                .child(format!("{word_count} words")),
        )
        .into_any_element()
}

fn render_overlay(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> Option<AnyElement> {
    match app.overlay {
        Overlay::None => None,
        Overlay::Navigator => Some(render_navigator(app, cx)),
        Overlay::Settings => Some(render_settings_sheet(app, cx)),
        Overlay::Highlight => Some(render_highlight_sheet(app, cx)),
        Overlay::NoteDetail => Some(render_note_detail(app, cx)),
        Overlay::NoteEditor => Some(render_note_editor(app, cx)),
        Overlay::Explore => Some(explore::render_explore(app, cx)),
        Overlay::Wheel => Some(chrome::render_wheel(app, cx)),
        Overlay::StudyPicker => Some(render_study_picker(app, cx)),
        Overlay::StudyCommentary => Some(explore::render_study_commentary(app, cx)),
        Overlay::PlanStart => Some(reading_plans::render_plan_start(app, cx)),
    }
}

/// A small rounded label used for a study's verses and tags.
pub(crate) fn chip(id: SharedString, cx: &mut Context<OmaBibleApp>) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_shrink_0()
        .items_center()
        .gap(px(5.))
        .pl(px(10.))
        .pr(px(8.))
        .py(px(4.))
        .rounded_full()
        .bg(cx.theme().muted)
        .text_size(px(12.))
        .text_color(cx.theme().foreground)
}

/// The study notepad, full screen like the reading column: a big title,
/// the text filling the page, then the verses and tags it holds. A small
/// pill where the dock sits flips back to the Bible.
fn render_notepad(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let Some(editor) = app.study_editor.as_ref() else {
        return div().into_any_element();
    };
    let id = editor.id;
    let Some(study) = app.studies.get(id) else {
        return div().into_any_element();
    };
    let verses: Vec<String> = study.verses.iter().map(StudyVerse::reference).collect();
    // Tags follow the text as it is typed, before it is saved.
    let mut tags = oma_bible_core::studies::parse_tags(&editor.title.read(cx).value());
    for tag in oma_bible_core::studies::parse_tags(&editor.body.read(cx).value()) {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    let updated = format!("Edited {}", format_note_date(study.updated));
    let muted = cx.theme().muted_foreground;
    let hover = cx.theme().selection;

    let mut verse_row = h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .child(
            Icon::new(IconName::BookOpen)
                .size(px(14.))
                .text_color(muted),
        );
    if verses.is_empty() {
        verse_row = verse_row.child(
            div()
                .text_size(px(12.))
                .text_color(muted)
                .child("No verses yet · Ctrl+N opens the Bible, a on a verse brings it here"),
        );
    }
    for (index, reference) in verses.into_iter().enumerate() {
        verse_row = verse_row.child(
            chip(SharedString::from(format!("study-verse-{index}")), cx)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.jump_to_study_verse(id, index, window, cx);
                }))
                .child(reference)
                .child(
                    div()
                        .id(SharedString::from(format!("study-verse-remove-{index}")))
                        .rounded_full()
                        .text_color(muted)
                        .hover(|style| style.text_color(cx.theme().foreground))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.remove_study_verse(id, index, window, cx);
                        }))
                        .child(Icon::new(IconName::X).size(px(12.))),
                ),
        );
    }

    let mut tag_row = h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(px(6.))
        .child(Icon::new(IconName::Tag).size(px(14.)).text_color(muted));
    if tags.is_empty() {
        tag_row = tag_row.child(
            div()
                .text_size(px(12.))
                .text_color(muted)
                .child("Write #tags anywhere to group your studies"),
        );
    }
    for tag in tags {
        let query = format!("#{tag}");
        tag_row = tag_row.child(
            chip(SharedString::from(format!("study-tag-{tag}")), cx)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.studies_query = query.clone();
                    this.studies_selected = 0;
                    this.close_study_editor(window, cx);
                }))
                .child(format!("#{tag}")),
        );
    }

    let column = v_flex()
        .w_full()
        .max_w(px(760.))
        .h_full()
        .px(px(40.))
        .pt(px(48.))
        .pb(px(76.))
        .child(
            h_flex()
                .items_center()
                .gap(px(6.))
                .px(px(2.))
                .text_size(px(11.))
                .text_color(muted)
                .child(Icon::new(IconName::NotebookText).size(px(13.)))
                .child("STUDY")
                .child("·")
                .child(updated),
        )
        .child(
            div().pt(px(10.)).child(
                Input::new(&editor.title)
                    .appearance(false)
                    .h(px(52.))
                    .text_size(px(30.))
                    .line_height(px(42.)),
            ),
        )
        .child(
            div().flex().flex_1().min_h_0().pt(px(6.)).child(
                Textarea::new(&editor.body)
                    .appearance(false)
                    .h_full()
                    .text_size(px(18.))
                    .line_height(px(29.)),
            ),
        )
        .child(
            v_flex()
                .w_full()
                .gap(px(8.))
                .px(px(2.))
                .pt(px(14.))
                .child(verse_row)
                .child(tag_row),
        );

    div()
        .relative()
        .size_full()
        .child(h_flex().size_full().justify_center().child(column))
        .child(render_notepad_dock(app, id, cx))
        .into_any_element()
}

/// The notepad's bottom pill, where the reader's dock sits: back to the
/// Bible, the commentary on the study's verses, the list of studies, a new
/// study, delete.
fn render_notepad_dock(app: &OmaBibleApp, id: u64, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    type Action = fn(&mut OmaBibleApp, u64, &mut Window, &mut Context<OmaBibleApp>);
    let border = cx.theme().border;
    let armed = app.study_delete_armed == Some(id);
    let button = |key: &'static str,
                  icon: IconName,
                  label: &'static str,
                  tip: &'static str,
                  active: bool,
                  cx: &mut Context<OmaBibleApp>,
                  action: Action| {
        let hover_bg = cx.theme().selection;
        let hover_fg = cx.theme().foreground;
        h_flex()
            .id(key)
            .h(px(32.))
            .px(px(10.))
            .gap(px(6.))
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded_full()
            .cursor_pointer()
            .text_size(px(12.))
            .text_color(if active {
                cx.theme().accent
            } else {
                cx.theme().muted_foreground
            })
            .hover(move |style| style.bg(hover_bg).text_color(hover_fg))
            .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| action(this, id, window, cx)))
            .child(Icon::new(icon).size(px(16.)))
            .child(label)
            .into_any_element()
    };
    let bible = button(
        "notepad-bible",
        IconName::BookOpen,
        "Bible",
        "Back to the Bible · Ctrl+N or Esc · press a on a verse there to bring it here",
        false,
        cx,
        |this, _, window, cx| this.show_bible(window, cx),
    );
    let commentary = button(
        "notepad-commentary",
        IconName::BookText,
        "Commentary",
        "What the commentary says about this study's verses · Ctrl+R",
        false,
        cx,
        |this, _, window, cx| this.open_study_commentary(window, cx),
    );
    let all = button(
        "notepad-all",
        IconName::LibraryBig,
        "Studies",
        "Switch to another study · Ctrl+O",
        false,
        cx,
        |this, _, window, cx| this.open_study_switcher(window, cx),
    );
    let new = button(
        "notepad-new",
        IconName::Plus,
        "New",
        "Start a new study",
        false,
        cx,
        |this, _, window, cx| this.new_study(window, cx),
    );
    let delete = button(
        "notepad-delete",
        IconName::Trash,
        if armed { "Delete?" } else { "Delete" },
        "Delete this study · click twice",
        armed,
        cx,
        |this, id, _, cx| this.delete_study(id, cx),
    );
    let rule = || div().w(px(1.)).h(px(16.)).mx(px(3.)).bg(border);
    let pill = h_flex()
        .id("notepad-dock")
        .items_center()
        .gap(px(2.))
        .p(px(4.))
        .rounded_full()
        .bg(cx.theme().popover)
        .border_1()
        .border_color(border)
        .shadow_md()
        .child(bible)
        .child(rule())
        .child(commentary)
        .child(all)
        .child(rule())
        .child(new)
        .child(delete);
    div()
        .absolute()
        .bottom(px(14.))
        .left_0()
        .right_0()
        .flex()
        .justify_center()
        .child(pill)
        .into_any_element()
}

/// Pick a study: to add the selected verses to, or to open.
fn render_study_picker(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let (eyebrow, title, new_row) = match &app.study_pick {
        Some(StudyPick::Add { label, .. }) => (
            "ADD TO STUDY",
            label.clone(),
            Some("Start one with these verses"),
        ),
        Some(StudyPick::Open(_)) => ("IN YOUR STUDIES", "Open a study".to_string(), None),
        Some(StudyPick::Switch) => (
            "YOUR STUDIES",
            "Open a study".to_string(),
            Some("Start an empty one"),
        ),
        None => return overlay_shell(cx, 520., div()),
    };
    let adding = matches!(app.study_pick, Some(StudyPick::Add { .. }));
    let open = app.study_editor.as_ref().map(|editor| editor.id);
    let mut rows: Vec<(IconName, String, String)> = Vec::new();
    if let Some(detail) = new_row {
        rows.push((IconName::Plus, "New study".to_string(), detail.to_string()));
    }
    for id in app.study_pick_ids() {
        if let Some(study) = app.studies.get(id) {
            let verses = match study.verses.len() {
                1 => "1 verse".to_string(),
                n => format!("{n} verses"),
            };
            let tags = study
                .tags()
                .iter()
                .take(3)
                .map(|tag| format!("#{tag}"))
                .collect::<Vec<_>>()
                .join(" ");
            let mut detail = if tags.is_empty() {
                verses
            } else {
                format!("{verses} · {tags}")
            };
            if open == Some(id) {
                detail = format!("Open now · {detail}");
            }
            rows.push((
                IconName::NotebookText,
                study.display_title().to_string(),
                detail,
            ));
        }
    }

    let list = v_flex()
        .id("study-pick-list")
        .w_full()
        .max_h(px(360.))
        .overflow_y_scroll()
        .px(px(12.))
        .pb(px(10.))
        .gap(px(2.))
        .children(
            rows.into_iter()
                .enumerate()
                .map(|(index, (icon, name, detail))| {
                    let picked = index == app.study_pick_selected;
                    h_flex()
                        .id(SharedString::from(format!("study-pick-{index}")))
                        .w_full()
                        .items_center()
                        .gap(px(12.))
                        .px(px(12.))
                        .py(px(10.))
                        .rounded(px(10.))
                        .cursor_pointer()
                        .when(picked, |row| row.bg(cx.theme().selection))
                        .hover(|style| style.bg(cx.theme().muted))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.study_pick_selected = index;
                            this.apply_study_pick(window, cx);
                        }))
                        .child(
                            Icon::new(icon)
                                .size(px(16.))
                                .text_color(cx.theme().muted_foreground),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(1.))
                                .child(div().text_size(px(14.)).truncate().child(name))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(cx.theme().muted_foreground)
                                        .truncate()
                                        .child(detail),
                                ),
                        )
                }),
        );

    let hint = if adding {
        "j/k choose · Enter add · n new study · Esc close"
    } else if new_row.is_some() {
        "j/k choose · Enter open · n new study · Esc close"
    } else {
        "j/k choose · Enter open · Esc close"
    };
    let card = v_flex()
        .w_full()
        .rounded(px(18.))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_xl()
        .overflow_hidden()
        .child(sheet_header(eyebrow, title, String::new(), cx))
        .child(list)
        .child(sheet_footer(
            hint,
            text_button(
                "study-pick-all",
                IconName::NotebookText,
                "All studies",
                false,
                cx,
                |this, _, cx| this.open_studies(cx),
            ),
            cx,
        ));

    overlay_shell(cx, 520., card)
}

/// The verse's notes, each on its own card, with a button for a new one.
fn render_note_detail(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let Some(target) = app.note_detail.clone() else {
        return overlay_shell(
            cx,
            540.,
            div()
                .p(px(24.))
                .text_size(px(15.))
                .child("These notes are no longer available."),
        );
    };
    let notes: Vec<(u64, String, u64)> = app
        .verse_notes(&target)
        .iter()
        .map(|note| (note.id, note.body.clone(), note.updated.max(note.created)))
        .collect();
    let reference = format!("{} {}:{}", target.book, target.chapter, target.verse);
    let count = notes.len();

    let cards = notes
        .into_iter()
        .enumerate()
        .map(|(index, (id, body, date))| {
            let picked = index == app.note_selected;
            v_flex()
                .id(SharedString::from(format!("note-card-{id}")))
                .w_full()
                .gap(px(10.))
                .px(px(16.))
                .py(px(14.))
                .rounded(px(12.))
                .bg(cx.theme().background)
                .border_1()
                .border_color(if picked {
                    cx.theme().accent.opacity(0.7)
                } else {
                    cx.theme().border
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.note_selected = index;
                    cx.notify();
                }))
                .child(note_body(&body, 15., cx))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(cx.theme().muted_foreground)
                                .child(format_note_date(date)),
                        )
                        .child(
                            h_flex()
                                .gap(px(2.))
                                .child(icon_button(
                                    SharedString::from(format!("note-edit-{id}")),
                                    IconName::Pencil,
                                    cx,
                                    move |this, window, cx| this.edit_note(id, window, cx),
                                ))
                                .child(icon_button(
                                    SharedString::from(format!("note-delete-{id}")),
                                    IconName::Trash,
                                    cx,
                                    move |this, _, cx| this.delete_note(id, cx),
                                )),
                        ),
                )
        })
        .collect::<Vec<_>>();

    let card = v_flex()
        .w_full()
        .rounded(px(18.))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_xl()
        .overflow_hidden()
        .child(sheet_header("NOTES", reference, count.to_string(), cx))
        .child(
            v_flex()
                .id("note-detail-cards")
                .w_full()
                .max_h(px(460.))
                .overflow_y_scroll()
                .gap(px(10.))
                .px(px(18.))
                .pb(px(16.))
                .children(cards)
                .when(count == 0, |list| {
                    list.child(
                        div()
                            .py(px(18.))
                            .text_size(px(14.))
                            .text_color(cx.theme().muted_foreground)
                            .child("No notes on this verse yet."),
                    )
                }),
        )
        .child(sheet_footer(
            "n new · e edit · x delete · j/k move · Esc close",
            text_button(
                "note-new",
                IconName::Plus,
                "New note",
                true,
                cx,
                |this, window, cx| this.new_note_from_detail(window, cx),
            ),
            cx,
        ));

    overlay_shell(cx, 620., card)
}

/// Writing a note: a roomy text area, then ways to pull scripture in.
fn render_note_editor(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let Some(editor) = app.note_editor.as_ref() else {
        return overlay_shell(cx, 540., div());
    };
    let target = &editor.target;
    let reference = format!("{} {}:{}", target.book, target.chapter, target.verse);
    let title = if editor.id.is_some() {
        "EDIT NOTE"
    } else {
        "NEW NOTE"
    };

    let card = v_flex()
        .w_full()
        .rounded(px(18.))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_xl()
        .overflow_hidden()
        .child(sheet_header(title, reference, String::new(), cx))
        .child(
            div()
                .px(px(18.))
                .text_size(px(15.))
                .line_height(px(24.))
                .child(Textarea::new(&editor.body)),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap(px(8.))
                .px(px(18.))
                .pt(px(10.))
                .pb(px(14.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&editor.reference).cleanable(true)),
                )
                .child(text_button(
                    "note-insert-typed",
                    IconName::Plus,
                    "Insert",
                    false,
                    cx,
                    |this, window, cx| this.insert_typed_reference(window, cx),
                ))
                .child(text_button(
                    "note-insert-selected",
                    IconName::TextQuote,
                    "Quote verse",
                    false,
                    cx,
                    |this, window, cx| this.insert_selected_verses(window, cx),
                )),
        )
        .child(sheet_footer(
            "Ctrl+Enter save · Ctrl+I quote verse · Esc cancel",
            text_button(
                "note-save",
                IconName::Check,
                "Save",
                true,
                cx,
                |this, window, cx| this.save_note_editor(window, cx),
            ),
            cx,
        ));

    overlay_shell(cx, 660., card)
}

/// Note text with `> ` lines set apart as quoted scripture.
pub fn note_body(text: &str, size: f32, cx: &App) -> AnyElement {
    let mut column = v_flex().w_full().gap(px(6.));
    for line in text.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        column = match line.strip_prefix('>') {
            Some(quoted) => column.child(
                div()
                    .w_full()
                    .pl(px(12.))
                    .border_l_2()
                    .border_color(cx.theme().accent.opacity(0.6))
                    .text_size(px(size - 1.))
                    .line_height(px((size - 1.) * 1.55))
                    .text_color(cx.theme().muted_foreground)
                    .child(quoted.trim_start().to_string()),
            ),
            None => column.child(
                div()
                    .w_full()
                    .text_size(px(size))
                    .line_height(px(size * 1.6))
                    .text_color(cx.theme().foreground)
                    .child(line.to_string()),
            ),
        };
    }
    column.into_any_element()
}

pub(crate) fn sheet_header(
    eyebrow: &'static str,
    title: String,
    aside: String,
    cx: &mut Context<OmaBibleApp>,
) -> AnyElement {
    h_flex()
        .w_full()
        .items_start()
        .justify_between()
        .px(px(24.))
        .pt(px(20.))
        .pb(px(14.))
        .child(
            v_flex()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(cx.theme().muted_foreground)
                        .child(eyebrow),
                )
                .child(div().text_size(px(18.)).child(title)),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(cx.theme().muted_foreground)
                .child(aside),
        )
        .into_any_element()
}

pub(crate) fn sheet_footer(
    hint: &'static str,
    action: impl IntoElement,
    cx: &mut Context<OmaBibleApp>,
) -> AnyElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .px(px(18.))
        .py(px(10.))
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .pl(px(6.))
                .text_size(px(11.))
                .text_color(cx.theme().muted_foreground)
                .child(hint),
        )
        .child(action)
        .into_any_element()
}

pub(crate) fn text_button(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    primary: bool,
    cx: &mut Context<OmaBibleApp>,
    action: impl Fn(&mut OmaBibleApp, &mut Window, &mut Context<OmaBibleApp>) + 'static,
) -> AnyElement {
    let (bg, fg, hover) = if primary {
        (
            cx.theme().accent,
            cx.theme().accent_foreground,
            cx.theme().accent.opacity(0.85),
        )
    } else {
        (
            cx.theme().muted,
            cx.theme().foreground,
            cx.theme().selection,
        )
    };
    h_flex()
        .id(id)
        .flex_shrink_0()
        .items_center()
        .gap(px(6.))
        .px(px(12.))
        .py(px(6.))
        .rounded(px(10.))
        .cursor_pointer()
        .bg(bg)
        .text_color(fg)
        .text_size(px(12.))
        .hover(move |style| style.bg(hover))
        .on_click(cx.listener(move |this, _, window, cx| action(this, window, cx)))
        .child(Icon::new(icon).size(px(14.)))
        .child(label)
        .into_any_element()
}

fn icon_button(
    id: SharedString,
    icon: IconName,
    cx: &mut Context<OmaBibleApp>,
    action: impl Fn(&mut OmaBibleApp, &mut Window, &mut Context<OmaBibleApp>) + 'static,
) -> AnyElement {
    let hover_bg = cx.theme().muted;
    let hover_fg = cx.theme().foreground;
    div()
        .id(id)
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .cursor_pointer()
        .text_color(cx.theme().muted_foreground)
        .hover(move |style| style.bg(hover_bg).text_color(hover_fg))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            action(this, window, cx);
        }))
        .child(Icon::new(icon).size(px(14.)))
        .into_any_element()
}

/// Civil date from a Unix timestamp, without pulling in a date crate:
/// `9 Nov 2026`.
pub fn format_note_date(seconds: u64) -> String {
    oma_bible_core::storage::format_date(seconds)
}

pub(crate) fn overlay_shell(
    cx: &mut Context<OmaBibleApp>,
    max_width: f32,
    card: impl IntoElement,
) -> AnyElement {
    div()
        .id("overlay-scrim")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00000066))
        // Swallow clicks and scrolling so the page behind stays put.
        .occlude()
        .on_click(cx.listener(|this, _, _, cx| this.close_overlay(cx)))
        .child(
            div()
                .id("overlay-card")
                .w_full()
                .max_w(px(max_width))
                .px(px(20.))
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(card),
        )
        .into_any_element()
}

fn render_navigator(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let books = app
        .translation()
        .map(|translation| {
            translation
                .books
                .iter()
                .map(|book| book.name.clone())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let chapters = app
        .nav_book()
        .map(|book| {
            book.chapters
                .iter()
                .map(|chapter| chapter.number)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let book_name = books
        .get(app.nav_book_index)
        .cloned()
        .unwrap_or_else(|| "Choose a book".into());
    let translation_name = app
        .translation()
        .map(|translation| translation.name.clone())
        .unwrap_or_else(|| "No translation".into());

    let card = v_flex()
        .w_full()
        .max_w(px(780.))
        // A definite height lets the book and chapter panes become the
        // scrollable region; `max_h` alone lets their content overflow the
        // card and get clipped instead of scrolling.
        .h(px(620.))
        .rounded(px(18.))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_xl()
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .px(px(24.))
                .py(px(18.))
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    v_flex()
                        .gap(px(2.))
                        .child(div().text_size(px(18.)).child("Book & chapter"))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("{translation_name} · {book_name}")),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(cx.theme().muted_foreground)
                        .child("Esc"),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .overflow_hidden()
                .child(
                    v_flex()
                        .id("navigator-books")
                        .w(px(272.))
                        .flex_shrink_0()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&app.nav_book_scroll)
                        .p(px(8.))
                        .gap(px(2.))
                        .children(books.into_iter().enumerate().map(|(index, name)| {
                            let selected = index == app.nav_book_index;
                            let mut row = div()
                                .id(SharedString::from(format!("navigator-book-{index}")))
                                .w_full()
                                .px(px(12.))
                                .py(px(7.))
                                .rounded(px(8.))
                                .text_size(px(14.))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.nav_select_book(index, cx);
                                    cx.notify();
                                }))
                                .child(name);
                            if selected {
                                row = row
                                    .bg(cx.theme().selection)
                                    .text_color(cx.theme().foreground);
                            } else {
                                row = row
                                    .text_color(cx.theme().muted_foreground)
                                    .hover(|style| style.bg(cx.theme().muted));
                            }
                            row
                        })),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .px(px(22.))
                                .pt(px(18.))
                                .pb(px(10.))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(cx.theme().muted_foreground)
                                        .child("CHAPTER"),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("{} chapters", chapters.len())),
                                ),
                        )
                        // A row-wrapping box lays the chapters out as a grid
                        // and keeps each button a direct child of the scroll
                        // container, so `scroll_to_item` can reveal it.
                        .child(
                            h_flex()
                                .id("navigator-chapters")
                                .w_full()
                                .flex_1()
                                .min_h_0()
                                .items_start()
                                .flex_wrap()
                                .content_start()
                                .overflow_y_scroll()
                                .track_scroll(&app.nav_chapter_scroll)
                                .px(px(22.))
                                .pb(px(22.))
                                .gap(px(8.))
                                .children(chapters.into_iter().enumerate().map(
                                    |(index, number)| {
                                        let selected = index == app.nav_chapter_index;
                                        let mut chapter = div()
                                            .id(SharedString::from(format!(
                                                "navigator-chapter-{index}"
                                            )))
                                            .w(px(48.))
                                            .h(px(42.))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded(px(9.))
                                            .text_size(px(14.))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.nav_chapter_index = index;
                                                this.apply_navigator(cx);
                                            }))
                                            .child(number.to_string());
                                        if selected {
                                            chapter = chapter
                                                .bg(cx.theme().accent)
                                                .text_color(cx.theme().accent_foreground);
                                        } else {
                                            chapter = chapter
                                                .bg(cx.theme().secondary)
                                                .text_color(cx.theme().foreground)
                                                .hover(|style| style.bg(cx.theme().selection));
                                        }
                                        chapter
                                    },
                                )),
                        ),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .px(px(24.))
                .py(px(12.))
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(cx.theme().muted_foreground)
                        .child("o opens this sheet"),
                ),
        );

    overlay_shell(cx, 780., card)
}

/// The theme Omarchy is on right now, for the "Follow Omarchy" row.
fn omarchy_theme_name(app: &OmaBibleApp) -> String {
    if app.themes.is_following_omarchy() {
        app.themes.active().name.clone()
    } else {
        omarchy_theme_title().unwrap_or_else(|| "unknown".to_string())
    }
}

fn render_settings_sheet(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let theme_label = if app.themes.is_following_omarchy() {
        format!("{} · Omarchy", app.themes.active().name)
    } else {
        app.themes.active().name.clone()
    };
    let translation = app
        .translation()
        .map(|translation| format!("{} ({})", translation.name, translation.abbreviation))
        .unwrap_or_else(|| "None".into());
    let rows: Vec<(IconName, &'static str, String, bool)> = vec![
        (IconName::Palette, "Theme", theme_label, true),
        (IconName::Languages, "Translation", translation, true),
        (
            IconName::CloudDownload,
            "Downloads",
            "Free Use Bible API".into(),
            true,
        ),
        (
            IconName::BookMarked,
            "Study & bookmarks",
            format!("{} saved", app.bookmarks.len()),
            true,
        ),
        (
            IconName::Hash,
            "Verse numbers",
            if app.settings.show_verse_numbers {
                "On".into()
            } else {
                "Off".into()
            },
            false,
        ),
        (
            IconName::ALargeSmall,
            "Text size",
            format!("{:.0} px", app.reader_font_size()),
            false,
        ),
        (
            IconName::PanelBottom,
            "Dock",
            app.settings.dock.label().into(),
            false,
        ),
        (
            IconName::BookText,
            "Commentary",
            app.commentary_options()
                .and_then(|list| list.iter().find(|c| c.id == app.commentary_id()))
                .map(|c| c.title().to_string())
                .unwrap_or_else(|| app.commentary_id()),
            false,
        ),
        (
            IconName::NotebookText,
            "Studies",
            match app.studies.len() {
                1 => "1 study".to_string(),
                n => format!("{n} studies"),
            },
            true,
        ),
        (
            IconName::CalendarDays,
            "Reading plans",
            match app.plans.len() {
                0 => "Start one".to_string(),
                n => format!("Following {n}"),
            },
            true,
        ),
        (IconName::CircleQuestionMark, "Help", String::new(), true),
    ];

    let card = v_flex()
        .w_full()
        .max_w(px(560.))
        .rounded(px(18.))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_xl()
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .px(px(24.))
                .py(px(18.))
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    v_flex()
                        .gap(px(2.))
                        .child(div().text_size(px(18.)).child("Reading settings"))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(cx.theme().muted_foreground)
                                .child(if app.themes.is_following_omarchy() {
                                    "Theme follows Omarchy"
                                } else {
                                    "Theme, library and reading comfort"
                                }),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(cx.theme().muted_foreground)
                        .child("Esc"),
                ),
        )
        .child(
            v_flex()
                .id("settings-rows")
                .w_full()
                .max_h(px(520.))
                .overflow_y_scroll()
                .p(px(8.))
                .children(rows.into_iter().enumerate().map(
                    |(index, (icon, label, value, chevron))| {
                        let selected = index == app.settings_selected;
                        let mut row = h_flex()
                            .id(SharedString::from(format!("settings-row-{index}")))
                            .w_full()
                            .items_center()
                            .gap(px(12.))
                            .px(px(14.))
                            .py(px(12.))
                            .rounded(px(10.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.settings_selected = index;
                                this.activate_settings_sheet_item(cx);
                            }))
                            .child(
                                Icon::new(icon)
                                    .size(px(16.))
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(div().flex_shrink_0().text_size(px(14.)).child(label))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_right()
                                    .text_size(px(12.))
                                    .text_color(cx.theme().muted_foreground)
                                    .child(value),
                            )
                            .when(chevron, |this| {
                                this.child(
                                    Icon::new(IconName::ChevronRight)
                                        .size(px(14.))
                                        .text_color(cx.theme().muted_foreground),
                                )
                            })
                            .when(index == 7, |this| {
                                this.child(
                                    Icon::new(if app.commentary_open {
                                        IconName::ChevronUp
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .size(px(14.))
                                    .text_color(cx.theme().muted_foreground),
                                )
                            });
                        if selected && !(index == 7 && app.commentary_open) {
                            row = row.bg(cx.theme().selection);
                        } else {
                            row = row.hover(|style| style.bg(cx.theme().muted));
                        }
                        let row = row.into_any_element();
                        if index == 7 && app.commentary_open {
                            v_flex()
                                .w_full()
                                .child(row)
                                .child(commentary_dropdown(app, cx))
                                .into_any_element()
                        } else {
                            row
                        }
                    },
                )),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .px(px(24.))
                .py(px(12.))
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(cx.theme().muted_foreground)
                        .child(if app.commentary_open {
                            "j/k move · Enter use commentary · Esc close list"
                        } else {
                            "j/k move · Enter choose · +/- text size"
                        }),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(cx.theme().muted_foreground)
                        .child(", opens settings"),
                ),
        );

    overlay_shell(cx, 560., card)
}

/// The commentaries the API offers, as a list under the settings row.
fn commentary_dropdown(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    // Indented under the row's label. The indent is padding on a full-width
    // wrapper: a full-width list with a left margin would run past the
    // sheet's right edge and be clipped.
    let shell = v_flex()
        .flex_1()
        .min_w_0()
        .p(px(4.))
        .rounded(px(12.))
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border);
    let Some(list) = app.commentary_options() else {
        let shell = shell.child(
            div()
                .px(px(12.))
                .py(px(10.))
                .text_size(px(13.))
                .text_color(cx.theme().muted_foreground)
                .child(match &app.explore.commentary_list {
                    Some(explore::Fetch::Failed(error)) => {
                        format!("Could not load commentaries: {error}")
                    }
                    _ => "Loading commentaries…".to_string(),
                }),
        );
        return h_flex()
            .w_full()
            .pt(px(4.))
            .pb(px(6.))
            .pl(px(42.))
            .pr(px(4.))
            .child(shell)
            .into_any_element();
    };
    let current = app.commentary_id();
    let list = shell.children(list.iter().enumerate().map(|(index, commentary)| {
        let id = commentary.id.clone();
        let active = commentary.id == current;
        let picked = index == app.commentary_pick;
        // One highlight only: hovering moves the keyboard pick.
        h_flex()
            .id(SharedString::from(format!("commentary-option-{index}")))
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(10.))
            .px(px(12.))
            .py(px(8.))
            .rounded(px(9.))
            .cursor_pointer()
            .when(picked, |row| row.bg(cx.theme().selection))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if *hovered && this.commentary_pick != index {
                    this.commentary_pick = index;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.choose_commentary(&id, cx);
                this.commentary_open = false;
            }))
            .child(
                div()
                    .w(px(14.))
                    .child(
                        Icon::new(IconName::Check)
                            .size(px(14.))
                            .text_color(if active {
                                cx.theme().accent
                            } else {
                                transparent_black()
                            }),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(if active {
                        cx.theme().accent
                    } else {
                        cx.theme().foreground
                    })
                    .child(commentary.title().to_string()),
            )
    }));
    h_flex()
        .w_full()
        .min_w_0()
        .pt(px(4.))
        .pb(px(6.))
        .pl(px(42.))
        .pr(px(4.))
        .child(list)
        .into_any_element()
}

fn render_highlight_sheet(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> AnyElement {
    let reference = app
        .current_reference()
        .map(|(_, book, chapter, verse)| format!("{book} {chapter}:{verse}"))
        .unwrap_or_else(|| "No verse selected".to_string());
    let current = app
        .current_reference()
        .and_then(|(translation, book, chapter, verse)| {
            app.highlights.find(&translation, &book, chapter, verse)
        })
        .map(|highlight| highlight.color);

    let card = v_flex()
        .w_full()
        .max_w(px(440.))
        .rounded(px(18.))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_xl()
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .px(px(24.))
                .py(px(18.))
                .border_b_1()
                .border_color(cx.theme().border)
                .child(
                    v_flex()
                        .gap(px(2.))
                        .child(div().text_size(px(18.)).child("Highlight"))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(cx.theme().muted_foreground)
                                .child(reference),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(cx.theme().muted_foreground)
                        .child("Esc"),
                ),
        )
        .child(
            v_flex().w_full().p(px(8.)).gap(px(2.)).children(
                HighlightColor::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(index, color)| {
                        let selected = index == app.highlight_selected;
                        let swatch = app_theme::highlight(color, cx);
                        let mut row = h_flex()
                            .id(SharedString::from(format!("highlight-color-{index}")))
                            .w_full()
                            .items_center()
                            .gap(px(12.))
                            .px(px(14.))
                            .py(px(10.))
                            .rounded(px(9.))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.choose_highlight(index, cx)),
                            )
                            .child(div().size(px(16.)).rounded(px(4.)).bg(swatch))
                            .child(div().flex_1().text_size(px(14.)).child(color.label()));
                        if current == Some(color) {
                            row = row.child(
                                Icon::new(IconName::Check)
                                    .size(px(14.))
                                    .text_color(cx.theme().accent),
                            );
                        }
                        if selected {
                            row = row.bg(cx.theme().selection);
                        } else {
                            row = row.hover(|style| style.bg(cx.theme().muted));
                        }
                        row
                    })
                    .chain(std::iter::once({
                        let index = HighlightColor::ALL.len();
                        let selected = index == app.highlight_selected;
                        let mut row = h_flex()
                            .id("highlight-remove")
                            .w_full()
                            .items_center()
                            .gap(px(12.))
                            .px(px(14.))
                            .py(px(10.))
                            .rounded(px(9.))
                            .cursor_pointer()
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.choose_highlight(index, cx)),
                            )
                            .child(
                                Icon::new(IconName::Ban)
                                    .size(px(16.))
                                    .text_color(cx.theme().muted_foreground),
                            )
                            .child(div().flex_1().text_size(px(14.)).child("No highlight"));
                        if selected {
                            row = row.bg(cx.theme().selection);
                        } else {
                            row = row.hover(|style| style.bg(cx.theme().muted));
                        }
                        row
                    })),
            ),
        )
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .px(px(24.))
                .py(px(12.))
                .border_t_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(cx.theme().muted_foreground)
                        .child("j/k move · Enter apply · x remove"),
                )
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(cx.theme().muted_foreground)
                        .child("H opens this sheet"),
                ),
        );

    overlay_shell(cx, 440., card)
}

/// Buttons for what list screens otherwise only offer by key: the language
/// filter, the search field and refresh.
fn screen_toolbar(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> Option<AnyElement> {
    let query = match app.screen {
        Screen::Downloads => &app.download_query,
        Screen::Translations => &app.translation_query,
        Screen::Languages => &app.language_query,
        Screen::Studies => &app.studies_query,
        _ => return None,
    };
    let placeholder = match app.screen {
        Screen::Downloads => "Search translations",
        Screen::Languages => "Search languages",
        Screen::Studies => "Search studies, or #tag",
        _ => "Filter translations",
    };
    let border = cx.theme().border;
    let hover = cx.theme().muted;
    let surface = cx.theme().popover;
    let muted = cx.theme().muted_foreground;
    let pill = move |id: &'static str| {
        h_flex()
            .id(id)
            .flex_shrink_0()
            .h(px(34.))
            .items_center()
            .gap(px(8.))
            .px(px(12.))
            .rounded(px(10.))
            .cursor_pointer()
            .bg(surface)
            .border_1()
            .border_color(border)
            .text_size(px(13.))
            .hover(move |style| style.bg(hover))
    };

    let mut bar = h_flex().w_full().items_center().gap(px(8.)).pb(px(14.));

    if app.screen == Screen::Downloads {
        let language = app
            .download_language
            .as_deref()
            .and_then(|code| {
                app.language_options()
                    .into_iter()
                    .find(|(option, _, _)| option.as_deref() == Some(code))
                    .map(|(_, label, _)| label)
            })
            .unwrap_or_else(|| "All languages".to_string());
        bar = bar.child(
            pill("toolbar-language")
                .on_click(cx.listener(|this, _, _, cx| this.open_languages(cx)))
                .child(Icon::new(IconName::Globe).size(px(14.)).text_color(muted))
                .child(language)
                .child(
                    Icon::new(IconName::ChevronDown)
                        .size(px(12.))
                        .text_color(muted),
                ),
        );
    }

    let has_query = !query.trim().is_empty();
    bar = bar.child(
        pill("toolbar-search")
            .flex_1()
            .min_w_0()
            .on_click(cx.listener(|this, _, window, cx| this.open_filter(window, cx)))
            .child(Icon::new(IconName::Search).size(px(14.)).text_color(muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(if has_query {
                        cx.theme().foreground
                    } else {
                        muted
                    })
                    .child(if has_query {
                        query.clone()
                    } else {
                        placeholder.to_string()
                    }),
            )
            .when(has_query, |search| {
                search.child(
                    div()
                        .id("toolbar-clear")
                        .rounded_full()
                        .p(px(3.))
                        .hover(move |style| style.bg(border))
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.clear_filter(cx);
                        }))
                        .child(Icon::new(IconName::X).size(px(12.)).text_color(muted)),
                )
            })
            .child(div().text_size(px(11.)).text_color(muted).child("/")),
    );

    if app.screen == Screen::Downloads {
        bar = bar.child(
            pill("toolbar-refresh")
                .on_click(cx.listener(|this, _, _, cx| this.refresh_catalog(cx)))
                .child(
                    Icon::new(IconName::RefreshCw)
                        .size(px(14.))
                        .text_color(muted),
                )
                .child("Refresh"),
        );
    }
    if app.screen == Screen::Studies {
        bar = bar.child(
            pill("toolbar-new-study")
                .on_click(cx.listener(|this, _, window, cx| this.new_study(window, cx)))
                .child(Icon::new(IconName::Plus).size(px(14.)).text_color(muted))
                .child("New study"),
        );
        // The tags in use, most used first; a click filters by one.
        let tags = app.studies.tag_counts();
        if !tags.is_empty() {
            let accent = cx.theme().accent;
            let selection = cx.theme().selection;
            let row = h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .pb(px(12.))
                .child(Icon::new(IconName::Tag).size(px(14.)).text_color(muted))
                .children(tags.into_iter().take(12).map(|(tag, count)| {
                    let query = format!("#{tag}");
                    let active = app.studies_query.eq_ignore_ascii_case(&query);
                    chip(SharedString::from(format!("toolbar-tag-{tag}")), cx)
                        .cursor_pointer()
                        .when(active, |chip| chip.text_color(accent).bg(selection))
                        .hover(move |style| style.bg(selection))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.studies_query = if active { String::new() } else { query.clone() };
                            this.studies_selected = 0;
                            cx.notify();
                        }))
                        .child(format!("#{tag}"))
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(muted)
                                .child(count.to_string()),
                        )
                }));
            return Some(v_flex().w_full().child(bar).child(row).into_any_element());
        }
    }
    Some(bar.into_any_element())
}

fn render_simple_screen(app: &OmaBibleApp, cx: &mut Context<OmaBibleApp>) -> impl IntoElement {
    let title = app.screen_title();
    let subtitle = match app.screen {
        Screen::Downloads => {
            "The Free Use Bible API catalogue. / filter · l language · r refresh · Enter download or open · u download again · Esc back"
        }
        Screen::Languages => {
            "Choose a language for the download catalogue. / filter · Enter apply · Esc back"
        }
        Screen::Translations => {
            "Choose an installed translation. / filter · Enter apply · Esc back"
        }
        Screen::Themes => {
            if app.themes.is_on_omarchy() {
                "Follow Omarchy, or pick a palette just for Oma Bible. Enter apply · Esc back"
            } else {
                "Choose a palette for the reader. Enter apply · Esc back"
            }
        }
        Screen::Study => "Bookmarks and notes. Enter jump · M notes · x remove · Esc back",
        Screen::Studies => {
            "Your study notepads. n new · Enter open · / search or #tag · x delete · Esc back"
        }
        Screen::Help => "Keyboard shortcuts and usage. Esc or q to close",
        Screen::Plans | Screen::Plan | Screen::Reader | Screen::Notepad => "",
    };

    let items: Vec<(String, bool, bool)> = match app.screen {
        Screen::Translations => {
            let current = app.translation().map(|t| t.abbreviation.as_str());
            app.filtered_translations()
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    (
                        format!("{} ({}) · {}", t.name, t.abbreviation, t.language),
                        Some(t.abbreviation.as_str()) == current,
                        i == app.translation_selected,
                    )
                })
                .collect()
        }
        Screen::Themes => {
            let current = app.themes.choice_index();
            app.themes
                .choices()
                .into_iter()
                .enumerate()
                .map(|(i, choice)| {
                    let label = match choice {
                        ThemeChoice::FollowOmarchy => {
                            format!("Follow Omarchy · now {}", omarchy_theme_name(app))
                        }
                        ThemeChoice::Theme(t) => format!(
                            "{}{}",
                            t.name,
                            if t.mode.is_dark() {
                                " · dark"
                            } else {
                                " · light"
                            }
                        ),
                    };
                    (label, i == current, i == app.theme_selected)
                })
                .collect()
        }
        Screen::Downloads => {
            let downloading = app.download.as_ref().map(|d| d.id.as_str());
            if let Some(err) = &app.catalog_error {
                vec![(format!("Could not load catalogue: {err}"), false, false)]
            } else if app.catalog_loading {
                vec![(
                    "Loading translations from bible.helloao.org…".to_string(),
                    false,
                    false,
                )]
            } else {
                let mut rows = vec![];
                if let Some(d) = &app.download {
                    rows.push((
                        format!(
                            "Downloading {} · {} · Esc to cancel",
                            d.name,
                            d.control.progress_label()
                        ),
                        true,
                        false,
                    ));
                }
                rows.extend(app.filtered_remote().iter().enumerate().map(|(i, t)| {
                    (
                        format!(
                            "{} · {} · {} ({}){}",
                            t.title(),
                            t.language_label(),
                            t.english_title(),
                            t.id,
                            if downloading == Some(t.id.as_str()) {
                                " · downloading"
                            } else if app.library.contains(&t.id) {
                                " · installed"
                            } else {
                                ""
                            }
                        ),
                        false,
                        i == app.download_selected,
                    )
                }));
                if rows.is_empty() {
                    rows.push((
                        "No translations match the current filter.".to_string(),
                        false,
                        false,
                    ));
                }
                rows
            }
        }
        Screen::Languages => app
            .language_options()
            .iter()
            .enumerate()
            .map(|(i, (code, label, count))| {
                let cur = app.download_language.as_deref() == code.as_deref();
                (
                    format!("{} ({count})", label),
                    cur,
                    i == app.language_selected,
                )
            })
            .collect(),
        Screen::Study => {
            if app.bookmarks.is_empty() {
                vec![(
                    "No bookmarks yet. Press m on a verse in the Reader to bookmark it."
                        .to_string(),
                    false,
                    false,
                )]
            } else {
                app.bookmarks
                    .items()
                    .iter()
                    .rev()
                    .enumerate()
                    .map(|(i, bm)| {
                        let count = app
                            .notes
                            .for_verse(&bm.translation, &bm.book, bm.chapter, bm.verse)
                            .len();
                        let note = match count {
                            0 => String::new(),
                            1 => " — 1 note".to_string(),
                            n => format!(" — {n} notes"),
                        };
                        (
                            format!("{} {}{}", bm.translation, bm.reference(), note),
                            false,
                            i == app.study_selected,
                        )
                    })
                    .collect()
            }
        }
        Screen::Studies => {
            let rows: Vec<(String, bool, bool)> = app
                .filtered_studies()
                .iter()
                .enumerate()
                .map(|(i, study)| {
                    let mut label = study.display_title().to_string();
                    match study.verses.len() {
                        0 => {}
                        1 => label.push_str(" · 1 verse"),
                        n => label.push_str(&format!(" · {n} verses")),
                    }
                    let tags = study.tags();
                    if !tags.is_empty() {
                        label.push_str(" · ");
                        label.push_str(
                            &tags
                                .iter()
                                .take(4)
                                .map(|tag| format!("#{tag}"))
                                .collect::<Vec<_>>()
                                .join(" "),
                        );
                    }
                    label.push_str(&format!(" · {}", format_note_date(study.updated)));
                    (label, false, i == app.studies_selected)
                })
                .collect();
            if rows.is_empty() {
                let empty = if app.studies.is_empty() {
                    "No studies yet. Press n to start one, or a on a verse in the reader."
                } else {
                    "No studies match. Press / to search again or Esc to clear."
                };
                vec![(empty.to_string(), false, false)]
            } else {
                rows
            }
        }
        Screen::Help => vec![
            ("o · book & chapter selector".to_string(), false, false),
            (
                "j/k · previous/next verse · h/l · previous/next chapter".to_string(),
                false,
                false,
            ),
            (
                "gg/Home · first verse · G/End · last verse · Ctrl+u/d · page".to_string(),
                false,
                false,
            ),
            (
                "/ · search this chapter · n/N · next/previous match".to_string(),
                false,
                false,
            ),
            (
                "v · visual mode · y copy · m bookmark · H highlight · Esc exits".to_string(),
                false,
                false,
            ),
            (
                "m · bookmark · M · note · H · highlight · y · copy · S · study".to_string(),
                false,
                false,
            ),
            (
                "t · translations · T · themes · D · downloads · , · settings".to_string(),
                false,
                false,
            ),
            (
                "Ctrl+N · notepad ↔ Bible · a · add verse to the open study and go to it (A picks one) · i · new study from verse · Ctrl+O · switch study · Ctrl+R · commentary on the study · write #tags to group them".to_string(),
                false,
                false,
            ),
            (
                "p · reading plans · Space marks a day done · reading to a chapter's end counts"
                    .to_string(),
                false,
                false,
            ),
            (
                "Ctrl+B · tile workspace (sidebar, reader, interlinear, word study and study tools as resizable tiles) · drag tools from the dock onto a column to tile them · × closes a tile · click a word or use the arrows to study it".to_string(),
                false,
                false,
            ),
            (
                "drag to select text · Ctrl+C copies · Ctrl+Shift+D moves the shortcut dock"
                    .to_string(),
                false,
                false,
            ),
            (
                "Space · action wheel when selected in settings · click a note to read it"
                    .to_string(),
                false,
                false,
            ),
            (
                "? · this help · q · quit and remember the reading position".to_string(),
                false,
                false,
            ),
        ],
        Screen::Plans | Screen::Plan | Screen::Reader | Screen::Notepad => vec![],
    };

    v_flex().size_full().items_center().child(
        v_flex()
            .w_full()
            .max_w(px(860.))
            .flex_1()
            .min_h_0()
            .px(px(32.))
            .pt(px(30.))
            .pb(px(12.))
            .gap(px(18.))
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .id("screen-back")
                            .size(px(34.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(9.))
                            .cursor_pointer()
                            .text_color(cx.theme().muted_foreground)
                            .hover(|style| {
                                style
                                    .bg(cx.theme().selection)
                                    .text_color(cx.theme().foreground)
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.close_screen(cx)))
                            .child(Icon::new(IconName::ArrowLeft).size(px(18.))),
                    )
                    .child(
                        v_flex()
                            .gap(px(3.))
                            .child(div().text_size(px(22.)).child(title))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(cx.theme().muted_foreground)
                                    .child(subtitle),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(cx.theme().muted_foreground)
                            .child("Esc"),
                    ),
            )
            .children(screen_toolbar(app, cx))
            .child(
                v_flex()
                    .id("screen-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&app.screen_scroll)
                    .gap(px(2.))
                    .children(items.into_iter().enumerate().map(
                        |(i, (label, current, selected))| {
                            let screen = app.screen;
                            let mut row = div()
                                .id(SharedString::from(format!(
                                    "screen-row-{}-{i}",
                                    screen as usize
                                )))
                                .w_full()
                                .px(px(14.))
                                .py(px(11.))
                                .rounded(px(9.))
                                .text_size(px(14.))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if this.screen == Screen::Help {
                                        return;
                                    }
                                    if this.screen == Screen::Studies {
                                        if this.filtered_studies().is_empty() {
                                            if this.studies.is_empty() {
                                                this.new_study(window, cx);
                                            }
                                            return;
                                        }
                                        this.studies_selected = i;
                                        this.open_selected_study(window, cx);
                                        return;
                                    }
                                    match this.screen {
                                        Screen::Themes => this.theme_selected = i,
                                        Screen::Translations => this.translation_selected = i,
                                        Screen::Downloads => this.download_selected = i,
                                        Screen::Languages => this.language_selected = i,
                                        Screen::Study => this.study_selected = i,
                                        _ => {}
                                    }
                                    this.activate_screen_item(cx);
                                }))
                                .child(label);
                            if selected {
                                row = row
                                    .bg(cx.theme().selection)
                                    .text_color(cx.theme().foreground);
                            } else if current {
                                row = row.text_color(cx.theme().accent);
                            } else {
                                row = row
                                    .text_color(cx.theme().foreground)
                                    .hover(|style| style.bg(cx.theme().muted));
                            }
                            row
                        },
                    )),
            ),
    )
}

impl OmaBibleApp {
    /// Height for a sheet's scrolling body: `preferred`, or less in a short
    /// window so the sheet's header and footer stay on screen.
    pub(crate) fn sheet_body_height(&self, preferred: f32) -> Pixels {
        px((self.viewport_height - 220.).clamp(140., preferred))
    }
}
