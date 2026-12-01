use std::{
    sync::mpsc::{Receiver, Sender, TryRecvError},
    thread,
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use oma_bible_core::{
    bible::{BibleBook, Chapter, Library, Translation},
    fonts,
    plans::{Date, PlanReading, ReadingPlans},
    remote::{
        DownloadControl, RemoteCatalog, RemoteTranslation, download_translation, save_download,
    },
    storage::{Bookmark, Bookmarks, Settings},
    studies::{Selection, Studies, Study},
    theme::{Theme, ThemeCatalog},
    user_data_dir,
};

use crate::notepad::{Editor, Notepad, NotepadFocus};
use crate::plans::PlanArm;

/// Messages sent from worker threads back to the UI.
pub(crate) enum WorkerMessage {
    Catalog(Result<RemoteCatalog, String>),
    Download(Result<DownloadDone, String>),
}

pub(crate) struct DownloadDone {
    pub id: String,
    pub translation: Translation,
    pub font_notice: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Screen {
    Reader,
    Translations,
    Themes,
    Download,
    Languages,
    Study,
    Studies,
    StudyPicker,
    Notepad,
    Plans,
    Plan,
    Settings,
    Help,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Focus {
    Books,
    Chapters,
    Verses,
}

impl Focus {
    fn next(self) -> Self {
        match self {
            Self::Books => Self::Chapters,
            Self::Chapters => Self::Verses,
            Self::Verses => Self::Books,
        }
    }

    fn previous(self) -> Self {
        match self {
            Self::Books => Self::Verses,
            Self::Chapters => Self::Books,
            Self::Verses => Self::Chapters,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputKind {
    Search,
    Note,
    TranslationFilter,
    DownloadFilter,
    LanguageFilter,
    StudyFilter,
    PlanStart,
}

pub(crate) struct InputPrompt {
    pub kind: InputKind,
    pub label: String,
    pub value: String,
}

#[derive(Clone)]
pub(crate) struct NoteTarget {
    pub translation: String,
    pub book: String,
    pub chapter: u32,
    pub verse: u32,
}

pub(crate) struct DownloadState {
    pub id: String,
    pub name: String,
    pub control: DownloadControl,
}

pub(crate) struct LanguageOption {
    pub code: Option<String>,
    pub label: String,
    pub count: usize,
}

pub(crate) struct App {
    pub library: Library,
    pub themes: ThemeCatalog,
    pub settings: Settings,
    pub bookmarks: Bookmarks,

    pub translation_index: usize,
    pub book_index: usize,
    pub chapter_index: usize,
    pub verse_index: usize,
    pub scroll: u16,
    pub focus: Focus,
    pub screen: Screen,

    pub theme_selected: usize,
    pub translation_selected: usize,
    pub translation_query: String,
    pub download_selected: usize,
    pub download_query: String,
    pub download_language: Option<String>,
    pub language_selected: usize,
    pub language_query: String,
    pub study_selected: usize,
    pub settings_selected: usize,

    pub studies: Studies,
    pub studies_selected: usize,
    pub studies_query: String,
    /// A study waiting for a second delete press.
    pub study_delete_armed: Option<u64>,
    /// Verses waiting for a study to be picked.
    pub study_pick: Option<Selection>,
    pub study_pick_selected: usize,
    pub notepad: Option<Notepad>,
    studies_return: Screen,

    pub plans: ReadingPlans,
    /// Row of the plans screen: plans you follow, then plans to start.
    pub plans_selected: usize,
    /// The plan whose days are on screen.
    pub plan_open: Option<u64>,
    pub plan_day_selected: usize,
    /// Restart or stop waiting for a second press.
    pub plan_armed: Option<PlanArm>,
    /// A day's reading opened from a plan, marked done when read.
    pub plan_reading: Option<PlanReading>,
    /// Built-in plan waiting for its start date.
    pub plan_start_pick: Option<String>,
    pub plans_return: Screen,
    /// Fixed date for tests; the local date otherwise.
    pub today_override: Option<Date>,

    pub input: Option<InputPrompt>,
    pub note_target: Option<NoteTarget>,
    pending_g: bool,

    pub search_query: String,
    pub search_matches: Vec<usize>,
    pub search_index: usize,

    pub catalog: Option<RemoteCatalog>,
    pub catalog_loading: bool,
    pub catalog_error: Option<String>,
    pub download: Option<DownloadState>,
    pub message: Option<String>,

    pub visible_verses: usize,

    theme_return: Screen,
    translation_return: Screen,
    download_return: Screen,

    worker_tx: Sender<WorkerMessage>,
    worker_rx: Receiver<WorkerMessage>,
    pub quit: bool,
}

impl App {
    pub(crate) fn new(
        library: Library,
        themes: ThemeCatalog,
        settings: Settings,
        bookmarks: Bookmarks,
        worker_tx: Sender<WorkerMessage>,
        worker_rx: Receiver<WorkerMessage>,
    ) -> Self {
        let download_language = settings
            .download_language
            .clone()
            .or_else(|| Some(oma_bible_core::bundle::DEFAULT_DOWNLOAD_LANGUAGE.to_string()));
        let translation_index = library.default_index();
        let mut app = Self {
            library,
            themes,
            settings,
            bookmarks,
            translation_index,
            book_index: 0,
            chapter_index: 0,
            verse_index: 0,
            scroll: 0,
            focus: Focus::Books,
            screen: Screen::Reader,
            theme_selected: 0,
            translation_selected: 0,
            translation_query: String::new(),
            download_selected: 0,
            download_query: String::new(),
            download_language,
            language_selected: 0,
            language_query: String::new(),
            study_selected: 0,
            settings_selected: 0,
            studies: Studies::default(),
            studies_selected: 0,
            studies_query: String::new(),
            study_delete_armed: None,
            study_pick: None,
            study_pick_selected: 0,
            notepad: None,
            studies_return: Screen::Reader,
            plans: ReadingPlans::default(),
            plans_selected: 0,
            plan_open: None,
            plan_day_selected: 0,
            plan_armed: None,
            plan_reading: None,
            plan_start_pick: None,
            plans_return: Screen::Reader,
            today_override: None,
            input: None,
            note_target: None,
            pending_g: false,
            search_query: String::new(),
            search_matches: Vec::new(),
            search_index: 0,
            catalog: None,
            catalog_loading: false,
            catalog_error: None,
            download: None,
            message: None,
            visible_verses: 10,
            theme_return: Screen::Reader,
            translation_return: Screen::Reader,
            download_return: Screen::Reader,
            worker_tx,
            worker_rx,
            quit: false,
        };

        app.restore_position();

        // A theme picked in the app wins, on Omarchy too.
        let saved = app.settings.theme.clone();
        app.themes.apply_saved(saved.as_deref());

        app.theme_selected = app.themes.choice_index();
        app.translation_selected = app.translation_index;
        app
    }

    fn restore_position(&mut self) {
        let translation = self.settings.translation.clone();
        let book = self.settings.book.clone();
        let chapter = self.settings.chapter;
        let verse = self.settings.verse;

        if let Some(abbreviation) = translation
            && let Some(index) = self
                .library
                .translations()
                .iter()
                .position(|item| item.abbreviation.eq_ignore_ascii_case(&abbreviation))
        {
            self.translation_index = index;
        }

        if let Some(name) = book {
            let index = self
                .translation()
                .and_then(|translation| {
                    translation
                        .books
                        .iter()
                        .position(|item| item.name.eq_ignore_ascii_case(&name))
                })
                .unwrap_or(0);
            self.book_index = index;
        }

        if let Some(number) = chapter {
            let index = self
                .book()
                .and_then(|book| {
                    book.chapters
                        .iter()
                        .position(|chapter| chapter.number == number)
                })
                .unwrap_or(0);
            self.chapter_index = index;
        }

        if let Some(number) = verse
            && let Some(chapter) = self.chapter()
        {
            self.verse_index = (number as usize)
                .saturating_sub(1)
                .min(chapter.verse_count().saturating_sub(1));
        }
    }

    pub(crate) fn theme(&self) -> &Theme {
        self.themes.active()
    }

    /// Follow an Omarchy theme change while the reader is running.
    pub(crate) fn refresh_theme(&mut self) {
        if self.themes.refresh_active() {
            self.theme_selected = self.themes.choice_index();
        }
    }

    pub(crate) fn translation(&self) -> Option<&Translation> {
        self.library.translations().get(self.translation_index)
    }

    pub(crate) fn book(&self) -> Option<&BibleBook> {
        self.translation()?.books.get(self.book_index)
    }

    pub(crate) fn chapter(&self) -> Option<&Chapter> {
        self.book()?.chapters.get(self.chapter_index)
    }

    pub(crate) fn current_reference(&self) -> Option<(String, String, u32, u32)> {
        let translation = self.translation()?;
        let book = self.book()?;
        let chapter = self.chapter()?;

        Some((
            translation.abbreviation.clone(),
            book.name.clone(),
            chapter.number,
            self.verse_index as u32 + 1,
        ))
    }

    /// Switches translation and stays on the same passage when the new
    /// translation has it, so switching away and back keeps your place.
    pub(crate) fn set_translation(&mut self, index: usize) {
        if self.library.translations().is_empty() {
            return;
        }

        let passage = self
            .translation()
            .zip(self.chapter())
            .map(|(translation, chapter)| {
                (
                    translation.book_id(self.book_index),
                    translation.books[self.book_index].name.clone(),
                    chapter.number,
                )
            });

        self.translation_index = index.min(self.library.translations().len() - 1);
        let found = passage.and_then(|(book_id, book_name, chapter)| {
            self.translation()?
                .passage_indices(book_id.as_deref(), &book_name, chapter)
        });
        match found {
            Some((book_index, chapter_index)) => {
                self.book_index = book_index;
                self.chapter_index = chapter_index;
                let verses = self.chapter().map_or(0, |chapter| chapter.verses.len());
                self.verse_index = self.verse_index.min(verses.saturating_sub(1));
            }
            None => {
                self.book_index = 0;
                self.chapter_index = 0;
                self.verse_index = 0;
            }
        }
        self.scroll = 0;
        self.clear_search();
    }

    fn select_book(&mut self, delta: isize) {
        let count = self.translation().map(|item| item.books.len()).unwrap_or(0);
        if count == 0 {
            return;
        }

        self.book_index = step(self.book_index, delta, count);
        self.chapter_index = 0;
        self.verse_index = 0;
        self.scroll = 0;
        self.clear_search();
    }

    fn select_chapter(&mut self, delta: isize) {
        let count = self.book().map(|item| item.chapters.len()).unwrap_or(0);
        if count == 0 {
            return;
        }

        self.chapter_index = step(self.chapter_index, delta, count);
        self.verse_index = 0;
        self.scroll = 0;
        self.clear_search();
    }

    fn select_verse(&mut self, delta: isize) {
        let count = self.chapter().map(Chapter::verse_count).unwrap_or(0);
        if count == 0 {
            return;
        }

        self.verse_index = step(self.verse_index, delta, count);
    }

    fn select_book_at(&mut self, index: usize) {
        let count = self.translation().map(|item| item.books.len()).unwrap_or(0);
        if count == 0 {
            return;
        }

        self.book_index = index.min(count - 1);
        self.chapter_index = 0;
        self.verse_index = 0;
        self.scroll = 0;
        self.clear_search();
    }

    fn select_chapter_at(&mut self, index: usize) {
        let count = self.book().map(|item| item.chapters.len()).unwrap_or(0);
        if count == 0 {
            return;
        }

        self.chapter_index = index.min(count - 1);
        self.verse_index = 0;
        self.scroll = 0;
        self.clear_search();
    }

    fn previous_chapter(&mut self) {
        if self.chapter_index > 0 {
            self.chapter_index -= 1;
            self.verse_index = 0;
            self.scroll = 0;
            self.clear_search();
            return;
        }

        let mut book = self.book_index;
        while book > 0 {
            book -= 1;
            let chapters = self
                .translation()
                .and_then(|translation| translation.books.get(book))
                .map(|book| book.chapters.len())
                .unwrap_or(0);

            if chapters > 0 {
                self.book_index = book;
                self.chapter_index = chapters - 1;
                self.verse_index = 0;
                self.scroll = 0;
                self.clear_search();
                return;
            }
        }
    }

    fn next_chapter(&mut self) {
        let chapters = self.book().map(|book| book.chapters.len()).unwrap_or(0);
        if self.chapter_index + 1 < chapters {
            self.chapter_index += 1;
            self.verse_index = 0;
            self.scroll = 0;
            self.clear_search();
            return;
        }

        let books = self.translation().map(|item| item.books.len()).unwrap_or(0);
        let mut book = self.book_index + 1;
        while book < books {
            let chapters = self
                .translation()
                .and_then(|translation| translation.books.get(book))
                .map(|book| book.chapters.len())
                .unwrap_or(0);

            if chapters > 0 {
                self.book_index = book;
                self.chapter_index = 0;
                self.verse_index = 0;
                self.scroll = 0;
                self.clear_search();
                return;
            }

            book += 1;
        }
    }

    fn move_up(&mut self) {
        match self.focus {
            Focus::Books => self.select_book(-1),
            Focus::Chapters => self.select_chapter(-1),
            Focus::Verses => self.select_verse(-1),
        }
    }

    fn move_down(&mut self) {
        match self.focus {
            Focus::Books => self.select_book(1),
            Focus::Chapters => self.select_chapter(1),
            Focus::Verses => self.select_verse(1),
        }
    }

    fn page(&mut self, direction: isize) {
        if self.screen != Screen::Reader {
            let amount = 10 * direction;
            self.move_screen_selection(amount);
            return;
        }

        let amount = (self.visible_verses.max(2) / 2).max(1) as isize * direction;
        match self.focus {
            Focus::Books => self.select_book(amount),
            Focus::Chapters => self.select_chapter(amount),
            Focus::Verses => self.select_verse(amount),
        }
    }

    fn go_top(&mut self) {
        match self.screen {
            Screen::Reader => match self.focus {
                Focus::Books => self.select_book_at(0),
                Focus::Chapters => self.select_chapter_at(0),
                Focus::Verses => {
                    if self.chapter().is_some() {
                        self.verse_index = 0;
                    }
                }
            },
            _ => {
                if self.screen_item_count() > 0 {
                    self.set_screen_selected(0);
                }
            }
        }
    }

    fn go_bottom(&mut self) {
        match self.screen {
            Screen::Reader => match self.focus {
                Focus::Books => {
                    let count = self.translation().map(|item| item.books.len()).unwrap_or(0);
                    self.select_book_at(count.saturating_sub(1));
                }
                Focus::Chapters => {
                    let count = self.book().map(|item| item.chapters.len()).unwrap_or(0);
                    self.select_chapter_at(count.saturating_sub(1));
                }
                Focus::Verses => {
                    if let Some(chapter) = self.chapter() {
                        self.verse_index = chapter.verse_count().saturating_sub(1);
                    }
                }
            },
            _ => {
                let count = self.screen_item_count();
                if count > 0 {
                    self.set_screen_selected(count - 1);
                }
            }
        }
    }

    pub(crate) fn save_position(&mut self) {
        let translation = self.translation().map(|item| item.abbreviation.clone());
        let book = self.book().map(|item| item.name.clone());
        let chapter = self.chapter().map(|item| item.number);
        let verse = self.chapter().map(|_| {
            u32::try_from(self.verse_index)
                .unwrap_or(u32::MAX - 1)
                .saturating_add(1)
        });

        self.settings.translation = translation;
        self.settings.book = book;
        self.settings.chapter = chapter;
        self.settings.verse = verse;
        // The theme is saved only when it is picked.

        if let Err(error) = self.settings.save() {
            self.message = Some(format!("Could not save settings: {error}"));
        }
    }

    pub(crate) fn clear_search(&mut self) {
        self.search_query.clear();
        self.search_matches.clear();
        self.search_index = 0;
    }

    pub(crate) fn handle_key(&mut self, key: KeyEvent) {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if control && key.code == KeyCode::Char('c') {
            // Never lose an open study on the way out.
            self.store_notepad(true);
            self.quit = true;
            return;
        }

        self.message = None;

        if self.input.is_some() {
            self.handle_input_key(key);
            return;
        }

        // Ctrl+N flips between the open study and the Bible.
        if control && key.code == KeyCode::Char('n') {
            self.toggle_notepad();
            return;
        }

        if self.screen == Screen::Notepad {
            self.handle_notepad_key(key);
            return;
        }

        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('d') => self.page(1),
                KeyCode::Char('u') => self.page(-1),
                _ => {}
            }
            return;
        }

        if key.code == KeyCode::Char('g') && key.modifiers.is_empty() {
            if self.pending_g {
                self.pending_g = false;
                self.go_top();
            } else {
                self.pending_g = true;
            }
            return;
        }

        self.pending_g = false;

        if self.screen == Screen::Reader {
            self.handle_reader_key(key);
            self.track_plan_reading();
        } else {
            self.handle_screen_key(key);
        }
    }

    fn handle_reader_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Esc => {
                if self.search_query.is_empty() && self.search_matches.is_empty() {
                    self.quit = true;
                } else {
                    self.clear_search();
                }
            }
            KeyCode::Char('t') => self.open_translations(Screen::Reader),
            KeyCode::Char('T') => self.open_themes(Screen::Reader),
            KeyCode::Char('D') => self.open_download(Screen::Reader),
            KeyCode::Char('a') => self.open_add_to_study(),
            KeyCode::Char('A') => self.pick_study_for_verse(),
            KeyCode::Char('i') => self.new_study_from_verse(),
            KeyCode::Char('s') => self.open_studies(Screen::Reader),
            KeyCode::Char('p') => self.open_plans(Screen::Reader),
            KeyCode::Char('S') => {
                self.screen = Screen::Study;
                self.study_selected = 0;
            }
            KeyCode::Char(',') => {
                self.screen = Screen::Settings;
                self.settings_selected = 0;
            }
            KeyCode::Char('?') => self.screen = Screen::Help,
            KeyCode::Char('m') => self.toggle_bookmark(),
            KeyCode::Char('M') => self.open_note_for_current(),
            KeyCode::Char('/') => {
                let value = self.search_query.clone();
                self.open_input(InputKind::Search, "Search this chapter", value);
            }
            KeyCode::Char('n') => self.next_match(true),
            KeyCode::Char('N') => self.next_match(false),
            KeyCode::Char('[') => self.previous_chapter(),
            KeyCode::Char(']') => {
                if !self.next_plan_chapter() {
                    self.next_chapter();
                }
            }
            KeyCode::Char('h') | KeyCode::Left => self.focus = self.focus.previous(),
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Tab => self.focus = self.focus.next(),
            KeyCode::BackTab => self.focus = self.focus.previous(),
            KeyCode::Char('j') | KeyCode::Down => self.move_down(),
            KeyCode::Char('k') | KeyCode::Up => self.move_up(),
            KeyCode::Char('G') | KeyCode::End => self.go_bottom(),
            KeyCode::Home => self.go_top(),
            KeyCode::PageDown => self.page(1),
            KeyCode::PageUp => self.page(-1),
            KeyCode::Enter => self.focus = self.focus.next(),
            _ => {}
        }
    }

    fn handle_screen_key(&mut self, key: KeyEvent) {
        if self.screen == Screen::Download && self.download.is_some() {
            if key.code == KeyCode::Esc {
                if let Some(download) = &self.download {
                    download.control.cancel();
                }
                self.message = Some(String::from("Cancelling download…"));
            }
            return;
        }

        // Deleting a study takes two presses in a row.
        if !matches!(key.code, KeyCode::Char('x') | KeyCode::Delete) {
            self.study_delete_armed = None;
        }

        if self.screen == Screen::Plan && self.handle_plan_key(key) {
            return;
        }
        self.plan_armed = None;

        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.close_screen(),
            KeyCode::Char('j') | KeyCode::Down => self.move_screen_selection(1),
            KeyCode::Char('k') | KeyCode::Up => self.move_screen_selection(-1),
            KeyCode::Char('G') | KeyCode::End => self.go_bottom(),
            KeyCode::Home => self.go_top(),
            KeyCode::PageDown => self.move_screen_selection(10),
            KeyCode::PageUp => self.move_screen_selection(-10),
            KeyCode::Enter => self.activate_screen_item(),
            KeyCode::Char('/') => self.open_screen_filter(),
            KeyCode::Char('r') if self.screen == Screen::Download => self.refresh_catalog(),
            KeyCode::Char('u') if self.screen == Screen::Download => self.start_download(true),
            KeyCode::Char('l') if self.screen == Screen::Download => self.open_languages(),
            KeyCode::Char('d') | KeyCode::Char('D') if self.screen == Screen::Translations => {
                self.open_download(Screen::Translations);
            }
            KeyCode::Char('x') if self.screen == Screen::Study => self.remove_selected_bookmark(),
            KeyCode::Char('x') | KeyCode::Delete if self.screen == Screen::Studies => {
                self.delete_selected_study();
            }
            KeyCode::Char('n') if self.screen == Screen::Studies => self.new_study(),
            KeyCode::Char('n') if self.screen == Screen::StudyPicker => {
                self.study_pick_selected = 0;
                self.apply_study_pick();
            }
            KeyCode::Char('M') if self.screen == Screen::Study => self.note_selected_bookmark(),
            _ => {}
        }
    }

    fn close_screen(&mut self) {
        self.screen = match self.screen {
            Screen::Themes => self.theme_return,
            Screen::Translations => self.translation_return,
            Screen::Download => self.download_return,
            Screen::Languages => Screen::Download,
            Screen::Studies => self.studies_return,
            Screen::Plans => self.plans_return,
            Screen::Plan => {
                self.plan_open = None;
                self.open_plans(self.plans_return);
                Screen::Plans
            }
            Screen::StudyPicker => {
                self.study_pick = None;
                Screen::Reader
            }
            Screen::Study | Screen::Notepad | Screen::Settings | Screen::Help | Screen::Reader => {
                Screen::Reader
            }
        };
    }

    fn activate_screen_item(&mut self) {
        match self.screen {
            Screen::Themes => self.apply_theme(self.theme_selected),
            Screen::Translations => self.activate_translation(),
            Screen::Download => self.start_download(false),
            Screen::Languages => self.apply_language(),
            Screen::Study => self.jump_to_selected_bookmark(),
            Screen::Studies => self.open_selected_study(),
            Screen::StudyPicker => self.apply_study_pick(),
            Screen::Plans => self.activate_plan_row(),
            Screen::Plan | Screen::Notepad => {}
            Screen::Settings => self.activate_setting(),
            Screen::Help => self.screen = Screen::Reader,
            Screen::Reader => {}
        }
    }

    fn activate_translation(&mut self) {
        let abbreviation = self
            .filtered_translations()
            .get(self.translation_selected)
            .map(|translation| translation.abbreviation.clone());

        if let Some(abbreviation) = abbreviation
            && let Some(index) = self
                .library
                .translations()
                .iter()
                .position(|translation| translation.abbreviation == abbreviation)
        {
            self.set_translation(index);
            self.message = Some(format!(
                "Reading {}",
                self.translation()
                    .map(|translation| translation.name.as_str())
                    .unwrap_or("translation")
            ));
        }

        self.screen = self.translation_return;
    }

    fn activate_setting(&mut self) {
        match self.settings_selected {
            0 => self.open_themes(Screen::Settings),
            1 => {
                self.settings.show_verse_numbers = !self.settings.show_verse_numbers;
                let state = if self.settings.show_verse_numbers {
                    "on"
                } else {
                    "off"
                };
                self.save_settings();
                self.message = Some(format!("Verse numbers {state}"));
            }
            2 => self.open_translations(Screen::Settings),
            3 => self.open_download(Screen::Settings),
            4 => {
                self.screen = Screen::Study;
                self.study_selected = 0;
            }
            5 => self.open_studies(Screen::Settings),
            6 => self.open_plans(Screen::Settings),
            7 => self.message = Some(format!("Translations: {}", user_data_dir().display())),
            8 => self.screen = Screen::Help,
            _ => {}
        }
    }

    fn open_screen_filter(&mut self) {
        match self.screen {
            Screen::Translations => {
                let value = self.translation_query.clone();
                self.open_input(InputKind::TranslationFilter, "Filter translations", value);
            }
            Screen::Download => {
                let value = self.download_query.clone();
                self.open_input(InputKind::DownloadFilter, "Search translations", value);
            }
            Screen::Languages => {
                let value = self.language_query.clone();
                self.open_input(InputKind::LanguageFilter, "Search languages", value);
            }
            Screen::Studies => {
                let value = self.studies_query.clone();
                self.open_input(InputKind::StudyFilter, "Search studies, or #tag", value);
            }
            _ => {}
        }
    }

    fn handle_input_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Esc {
            self.input = None;
            return;
        }

        if key.code == KeyCode::Enter {
            if let Some(prompt) = self.input.take() {
                self.commit_input(prompt);
            }
            return;
        }

        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('u')
                && let Some(prompt) = self.input.as_mut()
            {
                prompt.value.clear();
            }
            return;
        }

        let Some(prompt) = self.input.as_mut() else {
            return;
        };

        match key.code {
            KeyCode::Backspace => {
                prompt.value.pop();
            }
            KeyCode::Char(character) if !key.modifiers.contains(KeyModifiers::ALT) => {
                prompt.value.push(character);
            }
            _ => {}
        }
    }

    fn commit_input(&mut self, prompt: InputPrompt) {
        match prompt.kind {
            InputKind::Search => {
                self.search_query = prompt.value.trim().to_string();
                self.update_search();
                self.message = Some(if self.search_matches.is_empty() {
                    String::from("No matches in this chapter")
                } else {
                    format!(
                        "{} matches for “{}”",
                        self.search_matches.len(),
                        self.search_query
                    )
                });
            }
            InputKind::Note => {
                let Some(target) = self.note_target.take() else {
                    return;
                };

                self.bookmarks.set_note(
                    &target.translation,
                    &target.book,
                    target.chapter,
                    target.verse,
                    &prompt.value,
                );

                if let Err(error) = self.bookmarks.save() {
                    self.message = Some(format!("Could not save bookmark: {error}"));
                } else {
                    self.message = Some(format!(
                        "Saved note for {} {}:{}",
                        target.book, target.chapter, target.verse
                    ));
                }
            }
            InputKind::TranslationFilter => {
                self.translation_query = prompt.value.trim().to_string();
                self.translation_selected = 0;
            }
            InputKind::DownloadFilter => {
                self.download_query = prompt.value.trim().to_string();
                self.download_selected = 0;
            }
            InputKind::LanguageFilter => {
                self.language_query = prompt.value.trim().to_string();
                self.language_selected = 0;
            }
            InputKind::StudyFilter => {
                self.studies_query = prompt.value.trim().to_string();
                self.studies_selected = 0;
            }
            InputKind::PlanStart => self.commit_plan_start(&prompt.value),
        }
    }

    pub(crate) fn open_input(&mut self, kind: InputKind, label: impl Into<String>, value: String) {
        self.input = Some(InputPrompt {
            kind,
            label: label.into(),
            value,
        });
    }

    fn update_search(&mut self) {
        let query = self.search_query.trim().to_lowercase();
        let matches = if query.is_empty() {
            Vec::new()
        } else {
            self.chapter()
                .map(|chapter| {
                    chapter
                        .verses
                        .iter()
                        .enumerate()
                        .filter(|(_, verse)| verse.to_lowercase().contains(&query))
                        .map(|(index, _)| index)
                        .collect()
                })
                .unwrap_or_default()
        };

        self.search_matches = matches;
        self.search_index = 0;

        if let Some(&index) = self.search_matches.first() {
            self.verse_index = index;
            self.focus = Focus::Verses;
        }
    }

    fn next_match(&mut self, forward: bool) {
        if self.search_matches.is_empty() {
            self.message = Some(String::from("No active search in this chapter"));
            return;
        }

        let count = self.search_matches.len();
        self.search_index = if forward {
            (self.search_index + 1) % count
        } else {
            (self.search_index + count - 1) % count
        };
        self.verse_index = self.search_matches[self.search_index];
        self.focus = Focus::Verses;
    }

    fn toggle_bookmark(&mut self) {
        let Some((translation, book, chapter, verse)) = self.current_reference() else {
            self.message = Some(String::from("No verse selected"));
            return;
        };

        let added = self.bookmarks.toggle(&translation, &book, chapter, verse);

        if let Err(error) = self.bookmarks.save() {
            self.message = Some(format!("Could not save bookmark: {error}"));
            return;
        }

        self.message = Some(if added {
            format!("Bookmarked {book} {chapter}:{verse}")
        } else {
            format!("Removed bookmark {book} {chapter}:{verse}")
        });
    }

    fn open_note_for_current(&mut self) {
        let Some((translation, book, chapter, verse)) = self.current_reference() else {
            self.message = Some(String::from("No verse selected"));
            return;
        };

        let note = self
            .bookmarks
            .find(&translation, &book, chapter, verse)
            .map(|bookmark| bookmark.note.clone())
            .unwrap_or_default();

        self.note_target = Some(NoteTarget {
            translation,
            book: book.clone(),
            chapter,
            verse,
        });
        self.open_input(
            InputKind::Note,
            format!("Note · {book} {chapter}:{verse}"),
            note,
        );
    }

    fn note_selected_bookmark(&mut self) {
        let bookmark = self
            .bookmarks
            .items()
            .iter()
            .rev()
            .nth(self.study_selected)
            .cloned();

        if let Some(bookmark) = bookmark {
            self.note_target = Some(NoteTarget {
                translation: bookmark.translation.clone(),
                book: bookmark.book.clone(),
                chapter: bookmark.chapter,
                verse: bookmark.verse,
            });
            self.open_input(
                InputKind::Note,
                format!("Note · {}", bookmark.reference()),
                bookmark.note,
            );
        }
    }

    fn remove_selected_bookmark(&mut self) {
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
            self.message = Some(format!("Removed {}", removed.reference()));
        }
    }

    fn jump_to_selected_bookmark(&mut self) {
        let bookmark = self
            .bookmarks
            .items()
            .iter()
            .rev()
            .nth(self.study_selected)
            .cloned();

        if let Some(bookmark) = bookmark {
            self.jump_to(&bookmark);
        }
    }

    fn jump_to(&mut self, bookmark: &Bookmark) {
        let Some((translation_index, book_index, chapter_index, verse_count)) =
            self.locate(bookmark)
        else {
            self.message = Some(format!("{} is no longer available", bookmark.reference()));
            return;
        };

        self.translation_index = translation_index;
        self.book_index = book_index;
        self.chapter_index = chapter_index;
        self.verse_index = (bookmark.verse as usize)
            .saturating_sub(1)
            .min(verse_count.saturating_sub(1));
        self.focus = Focus::Verses;
        self.screen = Screen::Reader;
        self.clear_search();
        self.message = Some(format!(
            "Jumped to {} {}",
            bookmark.translation,
            bookmark.reference()
        ));
    }

    fn locate(&self, bookmark: &Bookmark) -> Option<(usize, usize, usize, usize)> {
        let translation_index = self.library.translations().iter().position(|translation| {
            translation
                .abbreviation
                .eq_ignore_ascii_case(&bookmark.translation)
        })?;
        let translation = &self.library.translations()[translation_index];
        let book_index = translation
            .books
            .iter()
            .position(|book| book.name.eq_ignore_ascii_case(&bookmark.book))?;
        let book = &translation.books[book_index];
        let chapter_index = book
            .chapters
            .iter()
            .position(|chapter| chapter.number == bookmark.chapter)?;
        let verse_count = book.chapters[chapter_index].verse_count();

        (verse_count > 0).then_some((translation_index, book_index, chapter_index, verse_count))
    }

    pub(crate) fn open_themes(&mut self, from: Screen) {
        self.theme_return = from;
        self.theme_selected = self.themes.choice_index();
        self.screen = Screen::Themes;
    }

    fn apply_theme(&mut self, index: usize) {
        if let Some(saved) = self.themes.choose(index) {
            self.settings.theme = saved;
            self.save_settings();
            self.theme_selected = self.themes.choice_index();
            self.message = Some(if self.themes.is_following_omarchy() {
                format!("Following Omarchy · {}", self.themes.active().name)
            } else {
                format!("Theme: {}", self.themes.active().name)
            });
        }

        self.screen = self.theme_return;
    }

    fn open_translations(&mut self, from: Screen) {
        self.translation_return = from;
        self.translation_query.clear();
        self.translation_selected = self.translation_index;
        self.screen = Screen::Translations;
    }

    pub(crate) fn open_download(&mut self, from: Screen) {
        self.download_return = from;
        self.download_selected = 0;
        self.screen = Screen::Download;
        self.fetch_catalog();
    }

    fn open_languages(&mut self) {
        if self.catalog.is_none() {
            self.message = Some(String::from("Translations are still loading"));
            return;
        }

        self.language_query.clear();
        let options = self.language_options();
        self.language_selected = match &self.download_language {
            Some(code) => options
                .iter()
                .position(|option| option.code.as_deref() == Some(code.as_str()))
                .unwrap_or(0),
            None => 0,
        };
        self.screen = Screen::Languages;
    }

    fn apply_language(&mut self) {
        let options = self.language_options();
        let Some(option) = options.get(self.language_selected) else {
            return;
        };

        self.download_language = option.code.clone();
        self.settings.download_language = option.code.clone();
        self.download_selected = 0;
        self.screen = Screen::Download;
        self.save_settings();
    }

    fn refresh_catalog(&mut self) {
        if self.catalog_loading {
            return;
        }

        self.catalog = None;
        self.catalog_error = None;
        self.fetch_catalog();
    }

    fn fetch_catalog(&mut self) {
        if self.catalog.is_some() || self.catalog_loading {
            return;
        }

        self.catalog_loading = true;
        self.catalog_error = None;
        let sender = self.worker_tx.clone();

        thread::spawn(move || {
            let result = RemoteCatalog::fetch().map_err(|error| error.to_string());
            let _ = sender.send(WorkerMessage::Catalog(result));
        });
    }

    /// Downloads the selected catalogue entry. One that is already installed
    /// is opened instead, unless `again` asks for a fresh copy.
    fn start_download(&mut self, again: bool) {
        if self.download.is_some() {
            return;
        }

        let selection = self
            .filtered_remote()
            .get(self.download_selected)
            .map(|translation| (translation.id.clone(), translation.title().to_string()));
        let Some((id, name)) = selection else {
            self.message = Some(String::from("Choose a translation first"));
            return;
        };

        if !again && let Some(index) = self.library.position(&id) {
            self.set_translation(index);
            self.screen = Screen::Reader;
            self.save_position();
            self.message = Some(format!(
                "Reading {name}, already downloaded  ·  u in Downloads fetches it again"
            ));
            return;
        }

        let control = DownloadControl::new();
        self.download = Some(DownloadState {
            id: id.clone(),
            name,
            control: control.clone(),
        });

        let sender = self.worker_tx.clone();
        thread::spawn(move || {
            let result = download_translation(&id, &control)
                .and_then(|translation| {
                    let sample = fonts::sample_text(&translation);
                    save_download(&translation, &id)?;
                    let font_notice = fonts::prepare_for_text(&sample, true);
                    Ok(DownloadDone {
                        id: id.clone(),
                        translation,
                        font_notice,
                    })
                })
                .map_err(|error| error.to_string());
            let _ = sender.send(WorkerMessage::Download(result));
        });
    }

    pub(crate) fn poll_worker(&mut self) {
        loop {
            match self.worker_rx.try_recv() {
                Ok(WorkerMessage::Catalog(result)) => {
                    self.catalog_loading = false;
                    match result {
                        Ok(catalog) => {
                            self.catalog = Some(catalog);
                            self.catalog_error = None;
                            self.download_selected = 0;
                        }
                        Err(error) => self.catalog_error = Some(error),
                    }
                }
                Ok(WorkerMessage::Download(result)) => {
                    let was_cancelled = self
                        .download
                        .as_ref()
                        .is_some_and(|download| download.control.is_cancelled());
                    self.download = None;

                    match result {
                        Ok(done) => {
                            let name = done.translation.name.clone();
                            let abbreviation = done.translation.abbreviation.clone();
                            // Inserting re-sorts the library: keep pointing at
                            // the translation being read while it moves.
                            let reading = self
                                .translation()
                                .map(|translation| translation.abbreviation.clone());
                            self.library.insert_download(done.translation);
                            if let Some(index) =
                                reading.and_then(|reading| self.library.position(&reading))
                            {
                                self.translation_index = index;
                            }
                            if let Some(index) = self.library.position(&abbreviation) {
                                self.set_translation(index);
                            }
                            self.screen = Screen::Reader;
                            self.save_position();
                            let mut message = format!(
                                "Added {} from {}",
                                name,
                                oma_bible_core::remote::source_name(&done.id)
                            );
                            if let Some(notice) = done.font_notice {
                                message.push_str("  ·  ");
                                message.push_str(&notice);
                            }
                            self.message = Some(message);
                        }
                        Err(error) => {
                            self.message = Some(if was_cancelled {
                                String::from("Download cancelled")
                            } else {
                                format!("Download failed: {error}")
                            });
                        }
                    }
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
    }

    fn save_settings(&mut self) {
        if let Err(error) = self.settings.save() {
            self.message = Some(format!("Could not save settings: {error}"));
        }
    }

    pub(crate) fn filtered_translations(&self) -> Vec<&Translation> {
        let query = self.translation_query.trim().to_lowercase();

        self.library
            .translations()
            .iter()
            .filter(|translation| {
                query.is_empty()
                    || [
                        translation.name.as_str(),
                        translation.abbreviation.as_str(),
                        translation.language.as_str(),
                    ]
                    .iter()
                    .any(|value| value.to_lowercase().contains(&query))
            })
            .collect()
    }

    pub(crate) fn filtered_remote(&self) -> Vec<&RemoteTranslation> {
        self.catalog
            .as_ref()
            .map(|catalog| catalog.filter(self.download_language.as_deref(), &self.download_query))
            .unwrap_or_default()
    }

    pub(crate) fn language_options(&self) -> Vec<LanguageOption> {
        let Some(catalog) = &self.catalog else {
            return Vec::new();
        };

        let query = self.language_query.trim().to_lowercase();
        let mut options = Vec::new();

        if query.is_empty() {
            options.push(LanguageOption {
                code: None,
                label: String::from("All languages"),
                count: catalog.translations().len(),
            });
        }

        for language in catalog.languages() {
            if !query.is_empty()
                && !language.name.to_lowercase().contains(&query)
                && !language.native_name.to_lowercase().contains(&query)
                && !language.code.to_lowercase().contains(&query)
            {
                continue;
            }

            let label = if language.native_name.is_empty()
                || language.native_name.eq_ignore_ascii_case(&language.name)
            {
                language.name
            } else {
                format!("{}  ·  {}", language.name, language.native_name)
            };

            options.push(LanguageOption {
                code: Some(language.code),
                label,
                count: language.count,
            });
        }

        options
    }

    fn screen_item_count(&self) -> usize {
        match self.screen {
            Screen::Themes => self.themes.choices().len(),
            Screen::Translations => self.filtered_translations().len(),
            Screen::Download => self.filtered_remote().len(),
            Screen::Languages => self.language_options().len(),
            Screen::Study => self.bookmarks.len(),
            Screen::Studies => self.filtered_studies().len(),
            Screen::StudyPicker => self.studies.len() + 1,
            Screen::Plans => self.plan_rows().len(),
            Screen::Plan => self.plan_day_count(),
            Screen::Settings => SETTINGS_ROWS,
            Screen::Reader | Screen::Help | Screen::Notepad => 0,
        }
    }

    fn screen_selected(&self) -> usize {
        match self.screen {
            Screen::Themes => self.theme_selected,
            Screen::Translations => self.translation_selected,
            Screen::Download => self.download_selected,
            Screen::Languages => self.language_selected,
            Screen::Study => self.study_selected,
            Screen::Studies => self.studies_selected,
            Screen::StudyPicker => self.study_pick_selected,
            Screen::Plans => self.plans_selected,
            Screen::Plan => self.plan_day_selected,
            Screen::Settings => self.settings_selected,
            Screen::Reader | Screen::Help | Screen::Notepad => 0,
        }
    }

    fn set_screen_selected(&mut self, value: usize) {
        let count = self.screen_item_count();
        let value = value.min(count.saturating_sub(1));

        match self.screen {
            Screen::Themes => self.theme_selected = value,
            Screen::Translations => self.translation_selected = value,
            Screen::Download => self.download_selected = value,
            Screen::Languages => self.language_selected = value,
            Screen::Study => self.study_selected = value,
            Screen::Studies => self.studies_selected = value,
            Screen::StudyPicker => self.study_pick_selected = value,
            Screen::Plans => self.plans_selected = value,
            Screen::Plan => self.plan_day_selected = value,
            Screen::Settings => self.settings_selected = value.min(SETTINGS_ROWS - 1),
            Screen::Reader | Screen::Help | Screen::Notepad => {}
        }
    }

    // --- studies ---

    pub(crate) fn filtered_studies(&self) -> Vec<&Study> {
        self.studies.filtered(&self.studies_query)
    }

    /// Studies holding verse `index` of the open chapter, for the marker.
    pub(crate) fn studies_for_verse(&self, index: usize) -> Vec<&Study> {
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

    /// Studies the picker lists after its "New study" row.
    pub(crate) fn study_pick_ids(&self) -> Vec<u64> {
        self.studies
            .filtered("")
            .iter()
            .map(|study| study.id)
            .collect()
    }

    fn save_studies(&mut self) {
        // Tests must never overwrite the reader's own studies file.
        if cfg!(test) {
            return;
        }
        if let Err(error) = self.studies.save() {
            self.message = Some(format!("Could not save studies: {error}"));
        }
    }

    fn study_title(&self, id: u64) -> String {
        self.studies
            .get(id)
            .map(|study| study.display_title().to_string())
            .unwrap_or_default()
    }

    fn clamp_studies_selection(&mut self) {
        let count = self.filtered_studies().len();
        self.studies_selected = self.studies_selected.min(count.saturating_sub(1));
    }

    pub(crate) fn open_studies(&mut self, from: Screen) {
        self.studies_return = from;
        self.study_delete_armed = None;
        self.clamp_studies_selection();
        self.screen = Screen::Studies;
    }

    /// Start an empty study and open it on the title.
    fn new_study(&mut self) {
        let id = self.studies.create("");
        self.open_notepad(id, true);
    }

    fn open_selected_study(&mut self) {
        let id = self
            .filtered_studies()
            .get(self.studies_selected)
            .map(|study| study.id);
        match id {
            Some(id) => self.open_notepad(id, false),
            None => self.new_study(),
        }
    }

    /// Open a study's notepad. A study already open is shown as it was;
    /// another one is saved first (or dropped if left blank).
    fn open_notepad(&mut self, id: u64, focus_title: bool) {
        if self.studies.get(id).is_none() {
            return;
        }
        self.study_delete_armed = None;
        if let Some(notepad) = &self.notepad {
            if notepad.id == id {
                self.screen = Screen::Notepad;
                return;
            }
            self.store_notepad(true);
        }
        let Some(study) = self.studies.get(id) else {
            return;
        };
        self.notepad = Some(Notepad {
            id,
            title: study.title.clone(),
            body: Editor::new(&crate::notepad::writing_text(&study.body)),
            focus: if focus_title {
                NotepadFocus::Title
            } else {
                NotepadFocus::Body
            },
            verse_selected: 0,
            scroll: 0,
        });
        self.screen = Screen::Notepad;
    }

    /// Write the open notepad back to its study and save. With
    /// `drop_blank` a study left blank is removed; the id is returned only
    /// when it was kept.
    pub(crate) fn store_notepad(&mut self, drop_blank: bool) -> Option<u64> {
        let (id, title, body) = {
            let notepad = self.notepad.as_ref()?;
            (notepad.id, notepad.title.clone(), notepad.body.text())
        };
        let changed = self.studies.update(id, &title, &body);
        let dropped = drop_blank && self.studies.remove_if_blank(id);
        if dropped {
            self.notepad = None;
        }
        if changed || dropped {
            self.save_studies();
        }
        (!dropped).then_some(id)
    }

    /// Ctrl+N: from anywhere to the open study (or the one written last,
    /// or a new one), and from the study back to the Bible.
    fn toggle_notepad(&mut self) {
        if self.screen == Screen::Notepad {
            self.show_bible();
            return;
        }
        let id = match &self.notepad {
            Some(notepad) => Some(notepad.id),
            None => self.studies.filtered("").first().map(|study| study.id),
        };
        match id {
            Some(id) => self.open_notepad(id, false),
            None => self.new_study(),
        }
    }

    /// Leave the notepad for the Bible. The study stays open, so `a` adds
    /// verses to it and Ctrl+N comes back.
    fn show_bible(&mut self) {
        if let Some(id) = self.store_notepad(false) {
            self.message = Some(format!(
                "a adds a verse to “{}” · Ctrl+N goes back to it",
                self.study_title(id)
            ));
        }
        self.screen = Screen::Reader;
    }

    fn handle_notepad_key(&mut self, key: KeyEvent) {
        if key.code == KeyCode::Esc {
            self.show_bible();
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('s')
                && let Some(id) = self.store_notepad(false)
            {
                self.message = Some(format!("Saved “{}”", self.study_title(id)));
            }
            return;
        }
        let Some(id) = self.notepad.as_ref().map(|notepad| notepad.id) else {
            return;
        };
        let verse_count = self.studies.get(id).map_or(0, |study| study.verses.len());
        let typing = !key.modifiers.contains(KeyModifiers::ALT);

        enum Action {
            Jump(usize),
            Remove(usize),
        }
        let mut action = None;
        {
            let Some(notepad) = self.notepad.as_mut() else {
                return;
            };
            let next_focus = |focus: NotepadFocus, forward: bool| match (focus, forward) {
                (NotepadFocus::Title, true) => NotepadFocus::Body,
                (NotepadFocus::Body, true) if verse_count > 0 => NotepadFocus::Verses,
                (NotepadFocus::Body, true) => NotepadFocus::Title,
                (NotepadFocus::Verses, true) => NotepadFocus::Title,
                (NotepadFocus::Title, false) if verse_count > 0 => NotepadFocus::Verses,
                (NotepadFocus::Title, false) => NotepadFocus::Body,
                (NotepadFocus::Body, false) => NotepadFocus::Title,
                (NotepadFocus::Verses, false) => NotepadFocus::Body,
            };
            match key.code {
                KeyCode::Tab => notepad.focus = next_focus(notepad.focus, true),
                KeyCode::BackTab => notepad.focus = next_focus(notepad.focus, false),
                _ => match notepad.focus {
                    NotepadFocus::Title => match key.code {
                        KeyCode::Enter | KeyCode::Down => notepad.focus = NotepadFocus::Body,
                        KeyCode::Backspace => {
                            notepad.title.pop();
                        }
                        KeyCode::Char(character) if typing => notepad.title.push(character),
                        _ => {}
                    },
                    NotepadFocus::Body => {
                        let body = &mut notepad.body;
                        match key.code {
                            KeyCode::Enter => body.newline(),
                            KeyCode::Backspace => body.backspace(),
                            KeyCode::Delete => body.delete(),
                            KeyCode::Left => body.left(),
                            KeyCode::Right => body.right(),
                            KeyCode::Home => body.home(),
                            KeyCode::End => body.end(),
                            KeyCode::Up => {
                                let rows = body.rows(body.width);
                                if body.cursor_row(&rows) == 0 {
                                    notepad.focus = NotepadFocus::Title;
                                } else {
                                    body.vertical(-1);
                                }
                            }
                            KeyCode::Down => {
                                let rows = body.rows(body.width);
                                if body.cursor_row(&rows) + 1 >= rows.len() && verse_count > 0 {
                                    notepad.focus = NotepadFocus::Verses;
                                } else {
                                    body.vertical(1);
                                }
                            }
                            KeyCode::PageUp => body.vertical(-10),
                            KeyCode::PageDown => body.vertical(10),
                            KeyCode::Char(character) if typing => body.insert(character),
                            _ => {}
                        }
                    }
                    NotepadFocus::Verses => match key.code {
                        KeyCode::Char('j') | KeyCode::Down => {
                            notepad.verse_selected =
                                (notepad.verse_selected + 1).min(verse_count.saturating_sub(1));
                        }
                        KeyCode::Char('k') | KeyCode::Up => {
                            if notepad.verse_selected == 0 {
                                notepad.focus = NotepadFocus::Body;
                            } else {
                                notepad.verse_selected -= 1;
                            }
                        }
                        KeyCode::Enter => action = Some(Action::Jump(notepad.verse_selected)),
                        KeyCode::Char('x') | KeyCode::Delete => {
                            action = Some(Action::Remove(notepad.verse_selected));
                        }
                        _ => {}
                    },
                },
            }
        }

        match action {
            Some(Action::Jump(index)) => self.jump_to_study_verse(id, index),
            Some(Action::Remove(index)) => {
                self.store_notepad(false);
                if let Some(verse) = self.studies.remove_verse(id, index) {
                    self.save_studies();
                    self.message = Some(format!("Removed {} from the study", verse.reference()));
                    // Its quote left the text too.
                    let text = self
                        .studies
                        .get(id)
                        .map(|study| crate::notepad::writing_text(&study.body));
                    if let (Some(text), Some(notepad)) = (text, self.notepad.as_mut()) {
                        notepad.body = Editor::new(&text);
                    }
                }
                let left = self.studies.get(id).map_or(0, |study| study.verses.len());
                if let Some(notepad) = self.notepad.as_mut() {
                    notepad.verse_selected = notepad.verse_selected.min(left.saturating_sub(1));
                    if left == 0 {
                        notepad.focus = NotepadFocus::Body;
                    }
                }
            }
            None => {}
        }
    }

    /// Read one of the study's verses; Ctrl+N comes back to the study.
    fn jump_to_study_verse(&mut self, id: u64, index: usize) {
        let Some(verse) = self
            .studies
            .get(id)
            .and_then(|study| study.verses.get(index))
            .cloned()
        else {
            return;
        };
        self.store_notepad(false);
        let found = self.translation().and_then(|translation| {
            let book_id = (!verse.book_id.is_empty()).then_some(verse.book_id.as_str());
            translation.passage_indices(book_id, &verse.book, verse.chapter)
        });
        let Some((book_index, chapter_index)) = found else {
            self.message = Some(format!("{} is not in this translation", verse.reference()));
            return;
        };
        self.book_index = book_index;
        self.chapter_index = chapter_index;
        let verses = self.chapter().map_or(0, |chapter| chapter.verses.len());
        self.verse_index = (verse.verse as usize)
            .saturating_sub(1)
            .min(verses.saturating_sub(1));
        self.focus = Focus::Verses;
        self.screen = Screen::Reader;
        self.scroll = 0;
        self.clear_search();
        self.save_position();
        self.message = Some(format!(
            "Reading {} · Ctrl+N goes back to the study",
            verse.reference()
        ));
    }

    /// The first press asks, a second press in a row deletes.
    fn delete_selected_study(&mut self) {
        let Some(id) = self
            .filtered_studies()
            .get(self.studies_selected)
            .map(|study| study.id)
        else {
            return;
        };
        let title = self.study_title(id);
        if self.study_delete_armed != Some(id) {
            self.study_delete_armed = Some(id);
            self.message = Some(format!("Delete “{title}”? Press x again to delete it"));
            return;
        }
        self.study_delete_armed = None;
        if self.studies.remove(id) {
            self.save_studies();
            self.message = Some(format!("Deleted study “{title}”"));
        }
        if self
            .notepad
            .as_ref()
            .is_some_and(|notepad| notepad.id == id)
        {
            self.notepad = None;
        }
        self.clamp_studies_selection();
    }

    fn verse_selection(&self) -> Option<Selection> {
        self.translation().and_then(|translation| {
            Selection::new(
                translation,
                self.book_index,
                self.chapter_index,
                &[self.verse_index],
            )
        })
    }

    /// `a` in the reader: add the selected verse to the open study and go
    /// to it, quoted where its cursor was; with no study open, choose one.
    fn open_add_to_study(&mut self) {
        if self.notepad.is_none() {
            self.pick_study_for_verse();
            return;
        }
        let Some(selection) = self.verse_selection() else {
            self.message = Some(String::from("No verse selected"));
            return;
        };
        self.add_to_open_study(selection);
    }

    /// Add verses to the study open in the notepad and show it.
    fn add_to_open_study(&mut self, selection: Selection) {
        let Some(id) = self.notepad.as_ref().map(|notepad| notepad.id) else {
            return;
        };
        self.store_notepad(false);
        let added = self.studies.add_verses(id, &selection.verses, None);
        let title = self.study_title(id);
        let label = selection.label;
        if added == 0 {
            self.message = Some(format!("{label} is already in “{title}”"));
            return;
        }
        if let (Some(quote), Some(notepad)) = (selection.quote, self.notepad.as_mut()) {
            let at_line_start = notepad.body.cursor().1 == 0;
            let block = if at_line_start {
                format!("{quote}\n\n")
            } else {
                format!("\n\n{quote}\n\n")
            };
            notepad.body.insert_text(&block);
            notepad.focus = NotepadFocus::Body;
        }
        self.store_notepad(false);
        self.save_studies();
        self.screen = Screen::Notepad;
        self.message = Some(format!(
            "Added {label} · write about it, Ctrl+N goes back to the Bible"
        ));
    }

    /// `i` in the reader: start a new study from the selected verse.
    fn new_study_from_verse(&mut self) {
        let Some(selection) = self.verse_selection() else {
            self.message = Some(String::from("No verse selected"));
            return;
        };
        let id = self.studies.create("");
        self.studies
            .add_verses(id, &selection.verses, selection.quote.as_deref());
        self.save_studies();
        self.open_notepad(id, true);
        self.message = Some(format!("New study from {} · type a title", selection.label));
    }

    /// `A` in the reader: choose which study gets the selected verse.
    fn pick_study_for_verse(&mut self) {
        let Some(selection) = self.verse_selection() else {
            self.message = Some(String::from("No verse selected"));
            return;
        };
        self.study_pick = Some(selection);
        self.study_pick_selected = 0;
        self.screen = Screen::StudyPicker;
    }

    fn apply_study_pick(&mut self) {
        let ids = self.study_pick_ids();
        let selected = self.study_pick_selected;
        let Some(selection) = self.study_pick.take() else {
            self.screen = Screen::Reader;
            return;
        };
        self.screen = Screen::Reader;
        if selected == 0 {
            let id = self.studies.create("");
            self.studies
                .add_verses(id, &selection.verses, selection.quote.as_deref());
            self.save_studies();
            self.open_notepad(id, true);
            self.message = Some(format!("New study from {} · type a title", selection.label));
        } else if let Some(id) = ids.get(selected - 1) {
            // Open that study, then add to it like `a` does.
            self.open_notepad(*id, false);
            self.add_to_open_study(selection);
        }
    }

    fn move_screen_selection(&mut self, delta: isize) {
        let count = self.screen_item_count();
        if count == 0 {
            return;
        }

        let next = step(self.screen_selected(), delta, count);
        self.set_screen_selected(next);
    }
}

const SETTINGS_ROWS: usize = 9;

pub(crate) fn step(index: usize, delta: isize, count: usize) -> usize {
    if count == 0 {
        return 0;
    }

    index.saturating_add_signed(delta).min(count - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_library() -> Library {
        let mut library = Library::new();
        library.add(Translation::new(
            "First",
            "English",
            "FST",
            vec![
                BibleBook::new(
                    "Genesis",
                    vec![
                        Chapter::new(
                            1,
                            vec![
                                String::from("one"),
                                String::from("two"),
                                String::from("one"),
                            ],
                        ),
                        Chapter::new(2, vec![String::from("second chapter")]),
                    ],
                ),
                BibleBook::new(
                    "Exodus",
                    vec![Chapter::new(1, vec![String::from("exodus")])],
                ),
            ],
        ));
        library.add(Translation::new("Second", "English", "SND", Vec::new()));
        library
    }

    fn sample_app() -> App {
        let (sender, receiver) = std::sync::mpsc::channel();
        App::new(
            sample_library(),
            ThemeCatalog::fallback_only(),
            Settings::default(),
            Bookmarks::default(),
            sender,
            receiver,
        )
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(character: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(character), KeyModifiers::CONTROL)
    }

    fn kjv_app() -> App {
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut library = Library::new();
        library.add(oma_bible_core::bundle::translation().expect("built-in KJV"));
        let mut app = App::new(
            library,
            ThemeCatalog::fallback_only(),
            Settings::default(),
            Bookmarks::default(),
            sender,
            receiver,
        );
        app.today_override = Date::parse("2026-11-28");
        app
    }

    #[test]
    fn a_plan_is_started_read_and_marked_done_by_reading_to_the_end() {
        let mut app = kjv_app();
        app.handle_key(key(KeyCode::Char('p')));
        assert_eq!(app.screen, Screen::Plans);
        assert_eq!(app.plan_rows().len(), 5);

        // The last plan offered is the Gospels in 30 days; start it today.
        app.handle_key(key(KeyCode::Char('G')));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            app.input.as_ref().map(|prompt| prompt.value.as_str()),
            Some("2026-11-28")
        );
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.screen, Screen::Plan);
        let id = app.plan_open.unwrap();
        assert_eq!(app.plans.get(id).unwrap().plan, "gospels-30");

        // Day 1 is Matthew 1–5: open it, read each chapter to the end.
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.screen, Screen::Reader);
        assert_eq!(app.current_reference().unwrap().1, "Matthew");
        app.handle_key(key(KeyCode::Char('G')));
        for _ in 0..4 {
            app.handle_key(key(KeyCode::Char(']')));
        }
        assert_eq!(app.chapter().unwrap().number, 5);
        assert!(!app.plans.get(id).unwrap().is_done(1));
        app.handle_key(key(KeyCode::Char('G')));
        assert!(app.plans.get(id).unwrap().is_done(1));
        assert!(app.plan_reading.is_none());

        // Back on the plan, Space marks the next day; R and X need two presses.
        app.open_plans(Screen::Reader);
        assert_eq!(app.plan_rows()[0], crate::plans::PlanRow::Active(id));
        app.handle_key(key(KeyCode::Char('g')));
        app.handle_key(key(KeyCode::Char('g')));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.plan_day_selected, 1);
        app.handle_key(key(KeyCode::Char(' ')));
        assert!(app.plans.get(id).unwrap().is_done(2));
        app.handle_key(key(KeyCode::Char('R')));
        assert_eq!(app.plans.get(id).unwrap().done.len(), 2);
        app.handle_key(key(KeyCode::Char('R')));
        assert!(app.plans.get(id).unwrap().done.is_empty());
        app.handle_key(key(KeyCode::Char('X')));
        app.handle_key(key(KeyCode::Char('X')));
        assert!(app.plans.is_empty());
        assert_eq!(app.screen, Screen::Plans);
    }

    #[test]
    fn plan_screens_draw_progress_and_days() {
        use ratatui::{Terminal, backend::TestBackend};
        let mut app = kjv_app();
        let id = app
            .plans
            .start("bible-year", Date::parse("2026-11-20").unwrap());
        app.plans.mark(id, 1, Date::parse("2026-11-27").unwrap());
        app.plans.mark(id, 2, Date::parse("2026-11-28").unwrap());
        let mut terminal = Terminal::new(TestBackend::new(140, 30)).unwrap();
        let text = |terminal: &Terminal<TestBackend>| {
            terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
        };

        app.open_plans(Screen::Reader);
        terminal
            .draw(|frame| crate::render::ui(frame, &mut app))
            .unwrap();
        let screen = text(&terminal);
        assert!(screen.contains("Bible in a year"));
        assert!(screen.contains("Day 9 of 365 · 0% · 6 days behind · 2-day streak"));
        assert!(screen.contains("Gospels in 30 days"));

        app.handle_key(key(KeyCode::Enter));
        terminal
            .draw(|frame| crate::render::ui(frame, &mut app))
            .unwrap();
        let screen = text(&terminal);
        assert!(screen.contains("Genesis 7–10"));
        assert!(screen.contains("behind"));
    }

    #[test]
    fn plan_start_dates_accept_words_and_reject_nonsense() {
        let app = kjv_app();
        let today = Date::parse("2026-11-28").unwrap();
        assert_eq!(app.parse_start("today"), Some(today));
        assert_eq!(app.parse_start(" Tomorrow "), Some(today.add_days(1)));
        assert_eq!(app.parse_start("2026-12-01"), Date::parse("2026-12-01"));
        assert_eq!(app.parse_start("next week"), None);
    }

    #[test]
    fn step_clamps_at_both_ends() {
        assert_eq!(step(0, -1, 3), 0);
        assert_eq!(step(2, 1, 3), 2);
        assert_eq!(step(1, 1, 3), 2);
        assert_eq!(step(0, -1, 0), 0);
    }

    fn type_text(app: &mut App, text: &str) {
        for character in text.chars() {
            let code = if character == '\n' {
                KeyCode::Enter
            } else {
                KeyCode::Char(character)
            };
            app.handle_key(key(code));
        }
    }

    #[test]
    fn a_adds_the_verse_to_a_new_study_and_opens_its_notepad() {
        let mut app = sample_app();
        app.verse_index = 1;

        app.handle_key(key(KeyCode::Char('a')));
        assert_eq!(app.screen, Screen::StudyPicker);
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.screen, Screen::Notepad);
        assert_eq!(app.notepad.as_ref().unwrap().focus, NotepadFocus::Title);

        // Title, Enter to the text, then a #tag.
        type_text(&mut app, "Beginnings\nOn #creation");
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.screen, Screen::Reader);

        let study = &app.studies.items()[0];
        assert_eq!(study.title, "Beginnings");
        assert!(
            study
                .body
                .starts_with("> “two” — Genesis 1:2\n\nOn #creation")
        );
        assert!(study.body.ends_with("On #creation"));
        assert_eq!(study.tags(), ["creation"]);
        assert_eq!(app.studies_for_verse(1).len(), 1);
        assert!(app.studies_for_verse(0).is_empty());

        // The study stays open in the Bible: a adds straight to it, and
        // the same verse again changes nothing.
        app.handle_key(key(KeyCode::Char('a')));
        assert_eq!(app.screen, Screen::Reader);
        assert_eq!(app.studies.items()[0].verses.len(), 1);
        assert!(app.message.as_deref().unwrap().contains("already in"));

        // A new verse goes straight into the note, quoted after the text.
        app.verse_index = 2;
        app.handle_key(key(KeyCode::Char('a')));
        assert_eq!(app.studies.items()[0].verses.len(), 2);
        assert_eq!(app.screen, Screen::Notepad);
        let text = app.notepad.as_ref().unwrap().body.text();
        assert!(
            text.ends_with("On #creation\n\n> “one” — Genesis 1:3\n\n"),
            "{text:?}"
        );
        app.handle_key(ctrl('n'));
        assert_eq!(app.screen, Screen::Reader);

        // Taking the verse off takes its quote out of the text.
        app.handle_key(ctrl('n'));
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.notepad.as_ref().unwrap().focus, NotepadFocus::Verses);
        app.handle_key(key(KeyCode::Char('j')));
        app.handle_key(key(KeyCode::Char('x')));
        assert_eq!(app.studies.items()[0].verses.len(), 1);
        assert!(!app.studies.items()[0].body.contains("Genesis 1:3"));
        assert!(app.studies.items()[0].body.ends_with("On #creation"));
    }

    #[test]
    fn i_starts_a_study_from_the_verse() {
        let mut app = sample_app();
        app.verse_index = 1;
        app.handle_key(key(KeyCode::Char('i')));
        assert_eq!(app.screen, Screen::Notepad);
        assert_eq!(app.notepad.as_ref().unwrap().focus, NotepadFocus::Title);
        assert_eq!(app.studies.items()[0].verses.len(), 1);
        assert!(app.studies.items()[0].body.contains("Genesis 1:2"));
    }

    #[test]
    fn a_blank_study_is_dropped_when_another_opens_and_delete_takes_two_presses() {
        let mut app = sample_app();
        app.handle_key(key(KeyCode::Char('s')));
        assert_eq!(app.screen, Screen::Studies);
        app.handle_key(key(KeyCode::Char('n')));
        // Esc goes to the Bible and keeps the (still blank) study open.
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.screen, Screen::Reader);
        assert_eq!(app.studies.len(), 1);

        // A new study replaces it, and the blank one is dropped.
        app.handle_key(key(KeyCode::Char('s')));
        app.handle_key(key(KeyCode::Char('n')));
        type_text(&mut app, "Keep");
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.studies.len(), 1);
        assert_eq!(app.studies.items()[0].title, "Keep");

        app.handle_key(key(KeyCode::Char('s')));
        app.handle_key(key(KeyCode::Char('x')));
        assert_eq!(app.studies.len(), 1);
        app.handle_key(key(KeyCode::Char('x')));
        assert!(app.studies.is_empty());
        assert!(app.notepad.is_none());
    }

    #[test]
    fn studies_are_filtered_by_tag() {
        let mut app = sample_app();
        let grace = app.studies.create("Grace");
        app.studies.update(grace, "Grace", "#grace");
        app.studies.create("Other");
        app.studies_query = String::from("#gra");
        assert_eq!(app.filtered_studies().len(), 1);
        assert_eq!(app.filtered_studies()[0].id, grace);
    }

    #[test]
    fn switching_translations_keeps_the_passage() {
        let mut library = sample_library();
        library.add(Translation::new(
            "Third",
            "English",
            "THD",
            vec![BibleBook::new(
                "Exodus",
                vec![Chapter::new(1, vec![String::from("a"), String::from("b")])],
            )],
        ));
        let (sender, receiver) = std::sync::mpsc::channel();
        let mut app = App::new(
            library,
            ThemeCatalog::fallback_only(),
            Settings::default(),
            Bookmarks::default(),
            sender,
            receiver,
        );
        app.translation_index = 0;
        app.book_index = 1;
        app.chapter_index = 0;
        app.verse_index = 0;

        // Exodus 1 exists in the third translation.
        app.set_translation(2);
        assert_eq!((app.book_index, app.chapter_index), (0, 0));
        assert_eq!(app.book().unwrap().name, "Exodus");

        // And back again lands on Exodus 1, not Genesis 1.
        app.set_translation(0);
        assert_eq!(app.book().unwrap().name, "Exodus");

        // A translation without the passage starts from the top.
        app.set_translation(1);
        assert_eq!(
            (app.book_index, app.chapter_index, app.verse_index),
            (0, 0, 0)
        );
    }

    #[test]
    fn restores_the_saved_position() {
        let settings = Settings {
            translation: Some(String::from("FST")),
            book: Some(String::from("Exodus")),
            chapter: Some(1),
            verse: Some(1),
            ..Settings::default()
        };

        let (sender, receiver) = std::sync::mpsc::channel();
        let app = App::new(
            sample_library(),
            ThemeCatalog::fallback_only(),
            settings,
            Bookmarks::default(),
            sender,
            receiver,
        );

        assert_eq!(app.translation_index, 0);
        assert_eq!(app.book_index, 1);
        assert_eq!(app.chapter_index, 0);
        assert_eq!(app.verse_index, 0);
    }

    #[test]
    fn gg_and_shift_g_jump_within_the_chapter() {
        let mut app = sample_app();
        app.focus = Focus::Verses;
        app.verse_index = 1;

        app.handle_key(key(KeyCode::Char('g')));
        app.handle_key(key(KeyCode::Char('g')));
        assert_eq!(app.verse_index, 0);

        app.handle_key(key(KeyCode::Char('G')));
        assert_eq!(app.verse_index, 2);
    }

    #[test]
    fn ctrl_d_moves_by_half_a_page() {
        let mut app = sample_app();
        app.focus = Focus::Verses;
        app.visible_verses = 4;
        app.verse_index = 0;

        app.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));

        assert_eq!(app.verse_index, 2);
    }

    #[test]
    fn search_enters_and_cycles_matches() {
        let mut app = sample_app();

        app.handle_key(key(KeyCode::Char('/')));
        for character in "one".chars() {
            app.handle_key(key(KeyCode::Char(character)));
        }
        app.handle_key(key(KeyCode::Enter));

        assert_eq!(app.search_matches, vec![0, 2]);
        assert_eq!(app.verse_index, 0);

        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(app.verse_index, 2);

        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(app.verse_index, 0);
    }

    #[test]
    fn settings_screen_escape_returns_to_the_reader() {
        let mut app = sample_app();

        app.handle_key(key(KeyCode::Char(',')));
        assert_eq!(app.screen, Screen::Settings);
        assert_eq!(app.screen_item_count(), SETTINGS_ROWS);

        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.screen, Screen::Reader);
    }
}
