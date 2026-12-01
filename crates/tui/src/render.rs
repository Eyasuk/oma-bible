use oma_bible_core::storage::format_date;
use oma_bible_core::studies::parse_tags;
use oma_bible_core::theme::{Rgb, ThemeChoice, omarchy_theme_title};
use oma_bible_core::user_data_dir;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Clear, List, ListItem, ListState, Paragraph},
};

use crate::app::{App, Focus, Screen};
use crate::bidi;
use crate::notepad::NotepadFocus;

pub(crate) fn ui(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let background = app.theme().background;
    frame
        .buffer_mut()
        .set_style(area, Style::new().bg(color(background)));

    match app.screen {
        Screen::Reader => render_reader(frame, area, app),
        _ => render_screen(frame, area, app),
    }

    if let Some(prompt) = &app.input {
        render_input(frame, area, app, prompt);
    }
}

fn render_reader(frame: &mut Frame, area: Rect, app: &mut App) {
    let [header_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(area);

    render_header(frame, header_area, app);

    let [books_area, chapters_area, verses_area] = Layout::horizontal([
        Constraint::Percentage(26),
        Constraint::Length(7),
        Constraint::Min(0),
    ])
    .areas(body_area);

    render_books(frame, books_area, app);
    render_chapters(frame, chapters_area, app);
    render_verses(frame, verses_area, app);
    render_footer(frame, footer_area, app);
}

fn render_header(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let mut spans = vec![Span::styled(
        " Oma Bible ",
        Style::new()
            .fg(color(theme.background))
            .bg(color(theme.accent))
            .add_modifier(Modifier::BOLD),
    )];

    if let Some(translation) = app.translation() {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            bidi::visual(&translation.name).into_owned(),
            Style::new()
                .fg(color(theme.foreground))
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::raw(format!(" ({})  ", translation.abbreviation)));
        spans.push(Span::styled(
            translation.language.as_str(),
            Style::new().fg(color(theme.muted)),
        ));
    } else {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            "No translations installed · Press D to add one",
            Style::new().fg(color(theme.muted)),
        ));
    }

    if let Some(label) = app.plan_reading_label() {
        spans.push(Span::styled(
            format!("  ·  {label}"),
            Style::new().fg(color(theme.accent)),
        ));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_books(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let items = app
        .translation()
        .map(|translation| {
            translation
                .books
                .iter()
                .map(|book| ListItem::new(bidi::visual(&book.name).into_owned()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let list = List::new(items)
        .block(panel_block(theme, " Books ", app.focus == Focus::Books))
        .highlight_style(selection_style(theme, app.focus == Focus::Books))
        .highlight_symbol("> ");

    let mut state = ListState::default().with_selected(Some(app.book_index));
    frame.render_stateful_widget(list, area, &mut state);
}

fn render_chapters(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let items = app
        .book()
        .map(|book| {
            book.chapters
                .iter()
                .map(|chapter| ListItem::new(chapter.number.to_string()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let list = List::new(items)
        .block(panel_block(theme, " Ch ", app.focus == Focus::Chapters))
        .highlight_style(selection_style(theme, app.focus == Focus::Chapters))
        .highlight_symbol("> ");

    let mut state = ListState::default().with_selected(Some(app.chapter_index));
    frame.render_stateful_widget(list, area, &mut state);
}

fn render_verses(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = app.theme();
    let block = panel_block(theme, verse_title(app), app.focus == Focus::Verses);
    let inner = block.inner(area);
    let mut lines = Vec::new();
    let mut verse_starts = Vec::new();
    let show_numbers = app.settings.show_verse_numbers;
    // Right-to-left translations are wrapped in reading order, then each
    // line is reordered for the terminal and set against the right edge
    // with the verse number on the right.
    let rtl = app
        .translation()
        .is_some_and(|translation| translation.direction().is_rtl());
    // Verses added to a study get a dot beside the number.
    let studied: Vec<bool> = app
        .chapter()
        .map(|chapter| {
            (0..chapter.verse_count())
                .map(|index| !app.studies_for_verse(index).is_empty())
                .collect()
        })
        .unwrap_or_default();

    if let Some(chapter) = app.chapter() {
        if chapter.verse_count() == 0 {
            lines.push(Line::from(Span::styled(
                "This chapter has no verses.",
                Style::new().fg(color(theme.muted)),
            )));
        }

        for index in 0..chapter.verse_count() {
            let Some(verse) = chapter.verse(index as u32 + 1) else {
                continue;
            };

            let selected = index == app.verse_index;
            let matched = app.search_matches.contains(&index);
            let verse_style = if selected {
                Style::new()
                    .fg(color(theme.bright_foreground))
                    .bg(color(theme.selection))
                    .add_modifier(Modifier::BOLD)
            } else if matched {
                Style::new()
                    .fg(color(theme.foreground))
                    .bg(color(theme.lighter_background))
            } else {
                Style::new().fg(color(theme.foreground))
            };
            let number = match (show_numbers, rtl) {
                (true, true) => format!("{:<3}", index + 1),
                (true, false) => format!("{:>3}", index + 1),
                (false, _) => String::new(),
            };
            let mark = if studied.get(index).copied().unwrap_or(false) {
                "•"
            } else {
                " "
            };
            let mark_style = verse_style.fg(color(theme.accent));
            // Number, study dot and a space: the gutter before the text.
            let gutter = number.chars().count() + 2;
            let continuation = " ".repeat(gutter);
            let width = (inner.width as usize).saturating_sub(gutter).max(1);
            let wrapped = textwrap::wrap(verse, width);

            verse_starts.push(lines.len());
            for (part_index, part) in wrapped.iter().enumerate() {
                let gutter_spans = if part_index > 0 {
                    vec![Span::styled(continuation.clone(), verse_style)]
                } else if rtl {
                    vec![
                        Span::styled(" ", verse_style),
                        Span::styled(mark, mark_style),
                        Span::styled(number.clone(), verse_style),
                    ]
                } else {
                    vec![
                        Span::styled(number.clone(), verse_style),
                        Span::styled(mark, mark_style),
                        Span::styled(" ", verse_style),
                    ]
                };
                if rtl {
                    let shown = bidi::visual(part);
                    let pad = " ".repeat(width.saturating_sub(bidi::width(&shown)));
                    let mut spans = vec![
                        Span::raw(pad),
                        Span::styled(shown.into_owned(), verse_style),
                    ];
                    spans.extend(gutter_spans);
                    lines.push(Line::from(spans));
                } else {
                    let mut spans = gutter_spans;
                    spans.push(Span::styled(part.to_string(), verse_style));
                    lines.push(Line::from(spans));
                }
            }

            lines.push(Line::from(""));
        }
    } else {
        lines.push(Line::from(Span::styled(
            "No chapter selected",
            Style::new().fg(color(theme.muted)),
        )));
    }

    let height = inner.height.max(1) as usize;
    let max_scroll = lines.len().saturating_sub(height).min(u16::MAX as usize) as u16;

    if app.focus == Focus::Verses
        && let Some(&start) = verse_starts.get(app.verse_index)
    {
        let scroll = app.scroll as usize;
        if start < scroll {
            app.scroll = start.min(u16::MAX as usize) as u16;
        } else if start >= scroll.saturating_add(height) {
            app.scroll = start
                .saturating_sub(height.saturating_sub(1))
                .min(u16::MAX as usize) as u16;
        }
    }

    app.scroll = app.scroll.min(max_scroll);
    app.visible_verses = visible_verse_count(&verse_starts, app.scroll as usize, height);

    let paragraph = Paragraph::new(lines).block(block).scroll((app.scroll, 0));
    frame.render_widget(paragraph, area);
}

fn visible_verse_count(starts: &[usize], scroll: usize, height: usize) -> usize {
    if starts.is_empty() || height == 0 {
        return 0;
    }

    let end = scroll.saturating_add(height);
    starts
        .iter()
        .filter(|&&start| start >= scroll && start < end)
        .count()
        .max(1)
}

fn render_footer(frame: &mut Frame, area: Rect, app: &App) {
    let hints = match app.focus {
        Focus::Books => {
            "Books: j/k · h/l switch pane · Enter: chapters · [/] chapter · m mark · / search · s studies · p plans · ^N notepad · S bookmarks · D add · t translations · T theme · , settings · ? help · q quit"
        }
        Focus::Chapters => {
            "Chapters: j/k · h/l switch pane · Enter: verses · [/] chapter · m mark · / search · s studies · p plans · ^N notepad · S bookmarks · D add · t translations · T theme · , settings · ? help · q quit"
        }
        Focus::Verses => {
            "Verses: j/k · h/l switch pane · Ctrl+d/u page · gg/G top/bottom · a add to study · i new study · p plans · ^N notepad · s studies · m mark · M note · / search · n/N next/prev · [/] chapter · S bookmarks · D add · q quit"
        }
    };
    let text = match &app.message {
        Some(message) => format!(" {message}  ·  {hints}"),
        None => format!(" {hints}"),
    };

    frame.render_widget(
        Paragraph::new(text).style(Style::new().fg(color(app.theme().muted))),
        area,
    );
}

fn verse_title(app: &App) -> String {
    match (app.book(), app.chapter()) {
        (Some(book), Some(chapter)) => {
            bidi::visual(&format!(" {} {} ", book.name, chapter.number)).into_owned()
        }
        _ => " Verses ".to_string(),
    }
}

fn panel_block(
    theme: &oma_bible_core::theme::Theme,
    title: impl Into<Line<'static>>,
    active: bool,
) -> Block<'static> {
    let border_color = if active { theme.accent } else { theme.muted };

    Block::bordered()
        .title(title)
        .border_style(Style::new().fg(color(border_color)))
        .style(Style::new().bg(color(theme.background)))
}

fn selection_style(theme: &oma_bible_core::theme::Theme, active: bool) -> Style {
    if active {
        Style::new()
            .fg(color(theme.bright_foreground))
            .bg(color(theme.selection))
            .add_modifier(Modifier::BOLD)
    } else {
        Style::new().fg(color(theme.foreground))
    }
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);

    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

pub(crate) fn color(value: Rgb) -> Color {
    Color::Rgb(value.red, value.green, value.blue)
}

fn render_screen(frame: &mut Frame, area: Rect, app: &mut App) {
    let [header_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(area);

    render_screen_header(frame, header_area, app);

    match app.screen {
        Screen::Themes => render_themes(frame, body_area, app),
        Screen::Translations => render_translations(frame, body_area, app),
        Screen::Download => render_download(frame, body_area, app),
        Screen::Languages => render_languages(frame, body_area, app),
        Screen::Study => render_study(frame, body_area, app),
        Screen::Studies => render_studies(frame, body_area, app),
        Screen::StudyPicker => render_study_picker(frame, body_area, app),
        Screen::Notepad => render_notepad(frame, body_area, app),
        Screen::Plans => crate::plans::render_plans(frame, body_area, app),
        Screen::Plan => crate::plans::render_plan(frame, body_area, app),
        Screen::Settings => render_settings(frame, body_area, app),
        Screen::Help => render_help(frame, body_area, app),
        Screen::Reader => {}
    }

    render_screen_footer(frame, footer_area, app);
}

fn render_screen_header(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let mut spans = vec![
        Span::styled(
            " Oma Bible ",
            Style::new()
                .fg(color(theme.background))
                .bg(color(theme.accent))
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(
            screen_title(app.screen),
            Style::new()
                .fg(color(theme.foreground))
                .add_modifier(Modifier::BOLD),
        ),
    ];

    if let Some(translation) = app.translation() {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(
            format!("{} ({})", translation.name, translation.abbreviation),
            Style::new().fg(color(theme.muted)),
        ));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn screen_title(screen: Screen) -> &'static str {
    match screen {
        Screen::Reader => "Reader",
        Screen::Themes => "Appearance",
        Screen::Translations => "Translations",
        Screen::Download => "Add a translation",
        Screen::Languages => "Languages",
        Screen::Study => "Bookmarks & study",
        Screen::Studies => "Studies",
        Screen::StudyPicker => "Add to study",
        Screen::Notepad => "Study",
        Screen::Plans => "Reading plans",
        Screen::Plan => "Reading plan",
        Screen::Settings => "Settings",
        Screen::Help => "Keyboard shortcuts",
    }
}

fn render_themes(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let current = app.themes.choice_index();
    let item = |active: bool, name: String, detail: String| {
        let marker = if active { "● " } else { "  " };
        let mut line = vec![
            Span::styled(marker, Style::new().fg(color(theme.accent))),
            Span::styled(
                name,
                Style::new()
                    .fg(color(theme.foreground))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(detail, Style::new().fg(color(theme.muted))),
        ];
        if active {
            line.push(Span::styled(
                "  active",
                Style::new().fg(color(theme.green)),
            ));
        }
        ListItem::new(Line::from(line))
    };

    let items = app
        .themes
        .choices()
        .into_iter()
        .enumerate()
        .map(|(index, choice)| match choice {
            ThemeChoice::FollowOmarchy => {
                let now = if app.themes.is_following_omarchy() {
                    Some(app.themes.active().name.clone())
                } else {
                    omarchy_theme_title()
                };
                item(
                    index == current,
                    "Follow Omarchy".to_string(),
                    now.map(|name| format!("  now {name}")).unwrap_or_default(),
                )
            }
            ThemeChoice::Theme(candidate) => {
                let mut detail = format!("  {}", candidate.mode.label());
                if candidate.slug != candidate.name {
                    detail.push_str(&format!("  ·  {}", candidate.slug));
                }
                item(index == current, candidate.name.clone(), detail)
            }
        })
        .collect::<Vec<_>>();

    let subtitle = if app.themes.is_following_omarchy() {
        String::from("Following the Omarchy theme · pick another to use it just here")
    } else if app.themes.is_on_omarchy() {
        String::from("Using a theme picked here · choose Follow Omarchy to follow the desktop")
    } else {
        String::from("Not running under Omarchy · the selected theme is remembered")
    };

    let [note_area, list_area] =
        Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(area);
    frame.render_widget(
        Paragraph::new(subtitle).style(Style::new().fg(color(theme.muted))),
        note_area,
    );

    render_list(
        frame,
        list_area,
        theme,
        " Themes ",
        items,
        Some(app.theme_selected),
        "No Omarchy themes found. Oma Dark is always available.",
    );
}

fn render_translations(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let translations = app.filtered_translations();

    let items = translations
        .iter()
        .map(|translation| {
            let chapters = translation
                .books
                .iter()
                .map(|book| book.chapter_count())
                .sum::<usize>();
            ListItem::new(Line::from(vec![
                Span::styled(
                    translation.name.clone(),
                    Style::new()
                        .fg(color(theme.foreground))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  ({})", translation.abbreviation),
                    Style::new().fg(color(theme.accent)),
                ),
                Span::styled(
                    format!(
                        "  ·  {}  ·  {} books, {} chapters",
                        translation.language,
                        translation.books.len(),
                        chapters
                    ),
                    Style::new().fg(color(theme.muted)),
                ),
            ]))
        })
        .collect::<Vec<_>>();

    let (note_area, list_area) = filter_note(area, &app.translation_query);
    if let Some(note_area) = note_area {
        frame.render_widget(
            Paragraph::new(app.translation_query.clone())
                .style(Style::new().fg(color(theme.accent))),
            note_area,
        );
    }

    render_list(
        frame,
        list_area,
        theme,
        " Translations ",
        items,
        Some(app.translation_selected),
        "No translations installed. Press D to add one from the Bible API.",
    );
}

fn render_download(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let mut note_lines = Vec::new();

    if let Some(download) = &app.download {
        note_lines.push(Line::from(vec![
            Span::styled(
                format!("Downloading {} ({}) ", download.name, download.id),
                Style::new()
                    .fg(color(theme.foreground))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    "· {} downloaded · Esc cancels",
                    download.control.progress_label()
                ),
                Style::new().fg(color(theme.accent)),
            ),
        ]));
    } else if app.catalog_loading {
        note_lines.push(Line::from(Span::styled(
            "Contacting bible.helloao.org for the translation catalogue…",
            Style::new().fg(color(theme.muted)),
        )));
    } else if let Some(error) = &app.catalog_error {
        note_lines.push(Line::from(Span::styled(
            format!("Catalogue unavailable: {error}"),
            Style::new().fg(color(theme.red)),
        )));
        note_lines.push(Line::from(Span::styled(
            "Press r to try again.",
            Style::new().fg(color(theme.muted)),
        )));
    } else if let Some(catalog) = &app.catalog {
        note_lines.push(Line::from(vec![
            Span::styled(
                format!(
                    "{} translation{}",
                    catalog.translations().len(),
                    if catalog.translations().len() == 1 {
                        ""
                    } else {
                        "s"
                    }
                ),
                Style::new().fg(color(theme.foreground)),
            ),
            Span::styled(
                format!("  ·  Language: {}", language_filter_label(app)),
                Style::new().fg(color(theme.accent)),
            ),
            Span::styled(
                "  ·  l filter · r refresh",
                Style::new().fg(color(theme.muted)),
            ),
        ]));
    } else {
        note_lines.push(Line::from(Span::styled(
            "No catalogue loaded.",
            Style::new().fg(color(theme.muted)),
        )));
    }

    if !app.download_query.is_empty() || !app.catalog_loading {
        let query = app.download_query.trim();
        if !query.is_empty() && app.download.is_none() {
            note_lines.push(Line::from(Span::styled(
                format!("Search: {query}"),
                Style::new().fg(color(theme.muted)),
            )));
        }
    }

    let note_height = note_lines.len().max(1) as u16;
    let [note_area, list_area] =
        Layout::vertical([Constraint::Length(note_height), Constraint::Min(1)]).areas(area);
    frame.render_widget(Paragraph::new(note_lines), note_area);

    let items = app
        .filtered_remote()
        .iter()
        .map(|translation| {
            let mut spans = vec![
                Span::styled(
                    translation.title().to_string(),
                    Style::new()
                        .fg(color(theme.foreground))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  ({})", translation.id),
                    Style::new().fg(color(theme.accent)),
                ),
            ];

            if !translation.english_name.trim().is_empty()
                && translation.english_name.trim() != translation.title()
            {
                spans.push(Span::styled(
                    format!("  ·  {}", translation.english_name.trim()),
                    Style::new().fg(color(theme.muted)),
                ));
            }

            spans.push(Span::styled(
                format!(
                    "  ·  {}  ·  {} books  ·  {} verses",
                    translation.language_label(),
                    translation.number_of_books,
                    translation.total_number_of_verses
                ),
                Style::new().fg(color(theme.muted)),
            ));

            if app.library.contains(&translation.id) {
                spans.push(Span::styled(
                    "  ·  installed",
                    Style::new().fg(color(theme.accent)),
                ));
            }

            ListItem::new(Line::from(spans))
        })
        .collect::<Vec<_>>();

    render_list(
        frame,
        list_area,
        theme,
        " Available from Bible API ",
        items,
        Some(app.download_selected),
        if app.catalog_loading {
            "Loading…"
        } else {
            "No translations match. Press / to search or l to filter by language."
        },
    );
}

fn render_languages(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let options = app.language_options();

    let items = options
        .iter()
        .map(|option| {
            let active = option.code == app.download_language;
            let marker = if active { "● " } else { "  " };
            ListItem::new(Line::from(vec![
                Span::styled(marker, Style::new().fg(color(theme.accent))),
                Span::styled(
                    option.label.clone(),
                    Style::new()
                        .fg(color(theme.foreground))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!(
                        "  ·  {} translation{}",
                        option.count,
                        if option.count == 1 { "" } else { "s" }
                    ),
                    Style::new().fg(color(theme.muted)),
                ),
            ]))
        })
        .collect::<Vec<_>>();

    let (note_area, list_area) = filter_note(area, &app.language_query);
    if let Some(note_area) = note_area {
        frame.render_widget(
            Paragraph::new(app.language_query.clone()).style(Style::new().fg(color(theme.accent))),
            note_area,
        );
    }

    render_list(
        frame,
        list_area,
        theme,
        " Filter by language ",
        items,
        Some(app.language_selected),
        "The catalogue is still loading.",
    );
}

fn render_study(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let items = app
        .bookmarks
        .items()
        .iter()
        .rev()
        .map(|bookmark| {
            let mut line = vec![
                Span::styled(
                    bookmark.reference(),
                    Style::new()
                        .fg(color(theme.foreground))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  {}", bookmark.translation),
                    Style::new().fg(color(theme.accent)),
                ),
            ];

            if !bookmark.note.is_empty() {
                line.push(Span::styled(
                    format!("  ·  {}", bookmark.note),
                    Style::new().fg(color(theme.muted)),
                ));
            }

            ListItem::new(Line::from(line))
        })
        .collect::<Vec<_>>();

    render_list(
        frame,
        area,
        theme,
        format!(" Bookmarks ({}) ", app.bookmarks.len()),
        items,
        Some(app.study_selected),
        "No bookmarks yet. Press m on a verse in the reader to mark it.",
    );
}

/// `#grace #love` for the first few tags of a study.
fn tag_summary(tags: &[String], limit: usize) -> String {
    tags.iter()
        .take(limit)
        .map(|tag| format!("#{tag}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn study_item(
    study: &oma_bible_core::studies::Study,
    theme: &oma_bible_core::theme::Theme,
) -> ListItem<'static> {
    let mut spans = vec![Span::styled(
        study.display_title().to_string(),
        Style::new()
            .fg(color(theme.foreground))
            .add_modifier(Modifier::BOLD),
    )];
    let verses = match study.verses.len() {
        0 => String::new(),
        1 => String::from("  ·  1 verse"),
        count => format!("  ·  {count} verses"),
    };
    spans.push(Span::styled(verses, Style::new().fg(color(theme.muted))));
    let tags = tag_summary(&study.tags(), 4);
    if !tags.is_empty() {
        spans.push(Span::styled(
            format!("  {tags}"),
            Style::new().fg(color(theme.accent)),
        ));
    }
    spans.push(Span::styled(
        format!("  ·  {}", format_date(study.updated)),
        Style::new().fg(color(theme.muted)),
    ));
    ListItem::new(Line::from(spans))
}

fn render_studies(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let mut notes = Vec::new();
    let tags = app.studies.tag_counts();
    if !tags.is_empty() {
        let mut spans = vec![Span::styled("Tags  ", Style::new().fg(color(theme.muted)))];
        for (tag, count) in tags.iter().take(10) {
            spans.push(Span::styled(
                format!("#{tag}"),
                Style::new().fg(color(theme.accent)),
            ));
            spans.push(Span::styled(
                format!(" {count}   "),
                Style::new().fg(color(theme.muted)),
            ));
        }
        notes.push(Line::from(spans));
    }
    if !app.studies_query.trim().is_empty() {
        notes.push(Line::from(Span::styled(
            format!("Search: {}  ·  / to change", app.studies_query.trim()),
            Style::new().fg(color(theme.muted)),
        )));
    }
    let [note_area, list_area] =
        Layout::vertical([Constraint::Length(notes.len() as u16), Constraint::Min(1)]).areas(area);
    frame.render_widget(Paragraph::new(notes), note_area);

    let items = app
        .filtered_studies()
        .into_iter()
        .map(|study| study_item(study, theme))
        .collect::<Vec<_>>();
    let placeholder = if app.studies.is_empty() {
        "No studies yet. Press n to start one, or a on a verse in the reader."
    } else {
        "No studies match. Press / to search again."
    };
    render_list(
        frame,
        list_area,
        theme,
        format!(" Studies ({}) ", app.studies.len()),
        items,
        Some(app.studies_selected),
        placeholder,
    );
}

fn render_study_picker(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let label = app
        .study_pick
        .as_ref()
        .map(|selection| selection.label.clone())
        .unwrap_or_default();
    let mut items = vec![ListItem::new(Line::from(vec![
        Span::styled("+ New study", Style::new().fg(color(theme.accent))),
        Span::styled(
            "  ·  start one with this verse",
            Style::new().fg(color(theme.muted)),
        ),
    ]))];
    items.extend(
        app.study_pick_ids()
            .into_iter()
            .filter_map(|id| app.studies.get(id))
            .map(|study| study_item(study, theme)),
    );
    render_list(
        frame,
        area,
        theme,
        format!(" Add {label} to… "),
        items,
        Some(app.study_pick_selected),
        "",
    );
}

fn render_notepad(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = app.theme().clone();
    let Some(notepad) = app.notepad.as_ref() else {
        return;
    };
    let study = app.studies.get(notepad.id);
    let verses: Vec<String> = study
        .map(|study| study.verses.iter().map(|verse| verse.reference()).collect())
        .unwrap_or_default();
    let updated = study
        .map(|study| format_date(study.updated))
        .unwrap_or_default();
    let mut tags = parse_tags(&notepad.title);
    for tag in parse_tags(&notepad.body.text()) {
        if !tags.contains(&tag) {
            tags.push(tag);
        }
    }

    let verse_height = (verses.len().clamp(1, 5) + 2) as u16;
    let [title_area, body_area, verses_area, tags_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Min(4),
        Constraint::Length(verse_height),
        Constraint::Length(1),
    ])
    .areas(area);

    let focus = notepad.focus;
    let muted = Style::new().fg(color(theme.muted));

    // Title.
    let title_block = panel_block(&theme, " Title ", focus == NotepadFocus::Title)
        .title_top(Line::from(format!(" Edited {updated} ")).right_aligned());
    let title_inner = title_block.inner(title_area);
    let title_line = if notepad.title.is_empty() {
        Line::from(Span::styled("Untitled study", muted))
    } else {
        Line::from(Span::styled(
            notepad.title.clone(),
            Style::new()
                .fg(color(theme.bright_foreground))
                .add_modifier(Modifier::BOLD),
        ))
    };
    frame.render_widget(Paragraph::new(title_line).block(title_block), title_area);
    if focus == NotepadFocus::Title {
        let x = unicode_width::UnicodeWidthStr::width(notepad.title.as_str()) as u16;
        frame.set_cursor_position((
            (title_inner.x + x).min(title_inner.right().saturating_sub(1)),
            title_inner.y,
        ));
    }

    // Text.
    let body_block = panel_block(&theme, " Study ", focus == NotepadFocus::Body);
    let body_inner = body_block.inner(body_area);
    let width = body_inner.width.max(1) as usize;
    let height = body_inner.height.max(1) as usize;
    let Some(notepad) = app.notepad.as_mut() else {
        return;
    };
    notepad.body.width = width;
    let rows = notepad.body.rows(width);
    let cursor_row = notepad.body.cursor_row(&rows);
    if cursor_row < notepad.scroll {
        notepad.scroll = cursor_row;
    } else if cursor_row >= notepad.scroll + height {
        notepad.scroll = cursor_row + 1 - height;
    }
    notepad.scroll = notepad.scroll.min(rows.len().saturating_sub(1));
    let empty = rows.len() == 1 && rows[0].end == 0;
    let body_lines: Vec<Line> = if empty && focus != NotepadFocus::Body {
        vec![Line::from(Span::styled(
            "Write your study… #tags group studies. Press a on a verse in the reader to add it here.",
            muted,
        ))]
    } else {
        rows.iter()
            .skip(notepad.scroll)
            .take(height)
            .map(|row| {
                let text = notepad.body.row_text(*row);
                // Quoted scripture (`> …`) is set apart, as in the desktop app.
                let quoted = notepad.body.line_text(row.line).starts_with('>');
                let style = if quoted {
                    Style::new()
                        .fg(color(theme.muted))
                        .add_modifier(Modifier::ITALIC)
                } else {
                    Style::new().fg(color(theme.foreground))
                };
                Line::from(Span::styled(text, style))
            })
            .collect()
    };
    frame.render_widget(Paragraph::new(body_lines).block(body_block), body_area);
    if focus == NotepadFocus::Body {
        let row = rows[cursor_row];
        let (line, column) = notepad.body.cursor();
        let x = notepad.body.width_of(line, row.start, column) as u16;
        let y = (cursor_row - notepad.scroll) as u16;
        frame.set_cursor_position((
            (body_inner.x + x).min(body_inner.right().saturating_sub(1)),
            body_inner.y + y,
        ));
    }

    // Verses.
    let verse_items: Vec<ListItem> = verses.into_iter().map(ListItem::new).collect();
    let verse_selected = (focus == NotepadFocus::Verses).then_some(notepad.verse_selected);
    let count = verse_items.len();
    render_list(
        frame,
        verses_area,
        &theme,
        format!(" Verses ({count}) "),
        verse_items,
        verse_selected,
        "None yet · press a on a verse in the reader to add it",
    );

    // Tags.
    let tag_line = if tags.is_empty() {
        Line::from(Span::styled(
            " Tags: write #tags anywhere to group your studies",
            muted,
        ))
    } else {
        Line::from(vec![
            Span::styled(" Tags: ", muted),
            Span::styled(tag_summary(&tags, 12), Style::new().fg(color(theme.accent))),
        ])
    };
    frame.render_widget(Paragraph::new(tag_line), tags_area);
}

fn render_settings(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let translation = app
        .translation()
        .map(|translation| format!("{} ({})", translation.name, translation.abbreviation))
        .unwrap_or_else(|| String::from("None"));
    let downloads = user_data_dir().display().to_string();

    let rows: [(String, String); 9] = [
        (String::from("Theme"), app.themes.active().name.clone()),
        (
            String::from("Verse numbers"),
            String::from(if app.settings.show_verse_numbers {
                "On"
            } else {
                "Off"
            }),
        ),
        (String::from("Translation"), translation),
        (
            String::from("Add a translation"),
            String::from("Download from bible.helloao.org"),
        ),
        (
            String::from("Bookmarks"),
            format!("{} saved", app.bookmarks.len()),
        ),
        (
            String::from("Studies"),
            match app.studies.len() {
                1 => String::from("1 study"),
                count => format!("{count} studies"),
            },
        ),
        (
            String::from("Reading plans"),
            match app.plans.len() {
                0 => String::from("Start one"),
                count => format!("Following {count}"),
            },
        ),
        (String::from("Downloads folder"), downloads),
        (
            String::from("Keyboard shortcuts"),
            String::from("Open help"),
        ),
    ];

    let items = rows
        .iter()
        .map(|(label, value)| {
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("{label:<22}"),
                    Style::new().fg(color(theme.foreground)),
                ),
                Span::styled(value.clone(), Style::new().fg(color(theme.muted))),
            ]))
        })
        .collect::<Vec<_>>();

    render_list(
        frame,
        area,
        theme,
        " Settings ",
        items,
        Some(app.settings_selected),
        "",
    );
}

fn render_help(frame: &mut Frame, area: Rect, app: &App) {
    let theme = app.theme();
    let keys = [
        ("Reader", "Navigate"),
        ("j / k", "Move down / up in the focused pane"),
        ("h / l, Tab", "Move between books, chapters and verses"),
        ("gg / G", "Jump to the first or last item"),
        ("Ctrl+d / Ctrl+u", "Move half a page"),
        ("[ / ]", "Previous / next chapter"),
        ("Enter", "Move focus forward"),
        ("/", "Search this chapter"),
        ("n / N", "Next / previous search match"),
        ("m", "Toggle a bookmark on the selected verse"),
        ("M", "Add or edit a note for the selected verse"),
        ("a", "Add the verse to the open study, or pick one"),
        ("A", "Pick which study gets the verse"),
        ("i", "Start a new study from the verse"),
        ("Ctrl+N", "Notepad ↔ Bible: open your study, then back"),
        ("s", "Your studies (titled notepads)"),
        ("p", "Reading plans: today's reading and progress"),
        ("S", "Bookmarks & study screen"),
        ("t", "Switch translations"),
        ("D", "Add a translation from the Bible API"),
        ("T", "Choose a theme"),
        (",", "Settings"),
        ("?", "This help screen"),
        ("q / Esc", "Leave the current screen or quit"),
    ];

    let mut lines = Vec::new();
    for (key, description) in keys {
        if description == "Navigate" {
            lines.push(Line::from(Span::styled(
                key,
                Style::new()
                    .fg(color(theme.accent))
                    .add_modifier(Modifier::BOLD),
            )));
        } else {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {key:<16}"),
                    Style::new().fg(color(theme.foreground)),
                ),
                Span::styled(description, Style::new().fg(color(theme.muted))),
            ]));
        }
    }

    lines.push(Line::from(""));
    for (key, description) in [
        ("Study", "Bookmarks"),
        ("j / k, Enter", "Select and jump to a bookmark"),
        ("x", "Remove the selected bookmark"),
        ("M", "Edit the selected bookmark's note"),
        ("Studies", "Your studies"),
        ("n, Enter", "New study · open the selected one"),
        ("/ #tag", "Search titles, text and verses, or tags"),
        ("x x", "Delete the selected study"),
        ("Tab", "Notepad: title, text, verses · Esc to the Bible"),
        ("Plans", "Reading plans"),
        ("Enter", "Start a plan, or read the selected day"),
        ("Space / x", "Mark the selected day done or unread"),
        ("p · t", "Pause or resume · jump to today"),
        ("R R · X X", "Restart from day 1 · stop the plan"),
        ("]", "In the reader: next chapter of the day's reading"),
        ("API", "Add a translation"),
        (
            "j / k, Enter",
            "Download a translation, or open it when installed",
        ),
        ("u", "Download an installed translation again"),
        ("/ / l / r", "Search · language filter · refresh"),
        ("Esc", "Cancel a download or leave the screen"),
    ] {
        if matches!(
            description,
            "Bookmarks" | "Your studies" | "Reading plans" | "Add a translation"
        ) {
            lines.push(Line::from(Span::styled(
                key,
                Style::new()
                    .fg(color(theme.accent))
                    .add_modifier(Modifier::BOLD),
            )));
        } else {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {key:<16}"),
                    Style::new().fg(color(theme.foreground)),
                ),
                Span::styled(description, Style::new().fg(color(theme.muted))),
            ]));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "These shortcuts also work in the GTK app.",
        Style::new().fg(color(theme.muted)),
    )));

    let block = panel_block(theme, " Keys ", true);
    frame.render_widget(Paragraph::new(Text::from(lines)).block(block), area);
}

pub(crate) fn render_list(
    frame: &mut Frame,
    area: Rect,
    theme: &oma_bible_core::theme::Theme,
    title: impl Into<Line<'static>>,
    items: Vec<ListItem<'static>>,
    selected: Option<usize>,
    placeholder: &str,
) {
    let block = panel_block(theme, title, true);

    if items.is_empty() {
        frame.render_widget(
            Paragraph::new(placeholder.to_string())
                .block(block)
                .style(Style::new().fg(color(theme.muted))),
            area,
        );
        return;
    }

    let list = List::new(items)
        .block(block)
        .highlight_style(selection_style(theme, true))
        .highlight_symbol("› ");
    let mut state = ListState::default().with_selected(selected);
    frame.render_stateful_widget(list, area, &mut state);
}

fn render_screen_footer(frame: &mut Frame, area: Rect, app: &App) {
    let hints = match app.screen {
        Screen::Themes => "j/k move · Enter select · Esc back",
        Screen::Translations => "j/k move · Enter read · / filter · D add · Esc back",
        Screen::Download => {
            if app.download.is_some() {
                "Esc cancel"
            } else {
                "j/k move · Enter download/open · u download again · / search · l language · r refresh · Esc back"
            }
        }
        Screen::Languages => "j/k move · Enter select · / search · Esc back",
        Screen::Study => "j/k move · Enter jump · x remove · M edit note · Esc back",
        Screen::Studies => {
            "j/k move · Enter open · n new · / search or #tag · x twice delete · Esc back"
        }
        Screen::StudyPicker => "j/k move · Enter add · n new study · Esc cancel",
        Screen::Notepad => match app.notepad.as_ref().map(|notepad| notepad.focus) {
            Some(NotepadFocus::Verses) => {
                "Verses: j/k move · Enter read · x remove · Tab next · Esc/^N Bible"
            }
            _ => {
                "Tab title/text/verses · write #tags · Ctrl+S save · Esc/^N Bible (a there adds a verse)"
            }
        },
        Screen::Plans => "j/k move · Enter open a plan or start one · Esc back",
        Screen::Plan => {
            "j/k day · Enter read · Space/x done · t today · p pause/resume · R R restart · X X stop · Esc back"
        }
        Screen::Settings => "j/k move · Enter open/change · Esc back",
        Screen::Help => "Esc back",
        Screen::Reader => "",
    };
    let text = match &app.message {
        Some(message) => format!(" {message}  ·  {hints}"),
        None => format!(" {hints}"),
    };

    frame.render_widget(
        Paragraph::new(text).style(Style::new().fg(color(app.theme().muted))),
        area,
    );
}

fn render_input(frame: &mut Frame, area: Rect, app: &App, prompt: &crate::app::InputPrompt) {
    let theme = app.theme();
    let overlay = centered_rect(64.min(area.width), 3, area);
    frame.render_widget(Clear, overlay);

    let block = Block::bordered()
        .title(format!(" {} ", prompt.label))
        .border_style(Style::new().fg(color(theme.accent)))
        .style(Style::new().bg(color(theme.background)));

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                prompt.value.clone(),
                Style::new().fg(color(theme.bright_foreground)),
            ),
            Span::styled("▏", Style::new().fg(color(theme.accent))),
        ]))
        .block(block),
        overlay,
    );
}

fn filter_note(area: Rect, query: &str) -> (Option<Rect>, Rect) {
    if query.trim().is_empty() {
        return (None, area);
    }

    let [note_area, list_area] =
        Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(area);
    (Some(note_area), list_area)
}

fn language_filter_label(app: &App) -> String {
    match &app.download_language {
        None => String::from("all"),
        Some(code) => app
            .catalog
            .as_ref()
            .and_then(|catalog| {
                catalog
                    .languages()
                    .into_iter()
                    .find(|language| &language.code == code)
                    .map(|language| language.name)
            })
            .unwrap_or_else(|| code.clone()),
    }
}
