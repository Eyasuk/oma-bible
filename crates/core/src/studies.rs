//! Studies: titled notepads that collect verses and `#topic` tags.
//!
//! A study is free text plus the verses added to it from the reader. The
//! verses are kept as references so the reader can mark them; the text keeps
//! a quoted copy so the study reads well on its own. Stored in
//! `studies.json` beside the other state files.

use std::{
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::bible::Translation;
use crate::storage::{now_seconds, write_json};

/// Title given to a study saved without one.
pub const UNTITLED: &str = "Untitled study";

/// One verse added to a study.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyVerse {
    /// Translation it was added from; the passage matches in any translation.
    pub translation: String,
    /// USFM book code (`JHN`), so the verse is found across translations
    /// whose book names differ. Empty when the translation has none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub book_id: String,
    pub book: String,
    pub chapter: u32,
    pub verse: u32,
}

impl StudyVerse {
    /// `John 3:16`.
    pub fn reference(&self) -> String {
        format!("{} {}:{}", self.book, self.chapter, self.verse)
    }

    /// Whether this is the given verse. Books match by code when both sides
    /// have one, else by name.
    pub fn is(&self, book_id: Option<&str>, book: &str, chapter: u32, verse: u32) -> bool {
        if self.chapter != chapter || self.verse != verse {
            return false;
        }
        match book_id.filter(|id| !id.is_empty()) {
            Some(id) if !self.book_id.is_empty() => self.book_id.eq_ignore_ascii_case(id),
            _ => self.book.eq_ignore_ascii_case(book),
        }
    }
}

/// Verses picked in the reader, ready to add to a study.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub verses: Vec<StudyVerse>,
    /// The verses quoted for the study's text.
    pub quote: Option<String>,
    /// `John 3:16-18`, for messages.
    pub label: String,
}

impl Selection {
    /// The verses at 0-based `indices` of a chapter. Empty verses are left
    /// out; `None` when nothing is left.
    pub fn new(
        translation: &Translation,
        book_index: usize,
        chapter_index: usize,
        indices: &[usize],
    ) -> Option<Self> {
        let book = translation.books.get(book_index)?;
        let chapter = book.chapters.get(chapter_index)?;
        let book_id = translation.book_id(book_index).unwrap_or_default();
        let mut indices: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|index| {
                chapter
                    .verses
                    .get(*index)
                    .is_some_and(|verse| !verse.trim().is_empty())
            })
            .collect();
        indices.sort_unstable();
        indices.dedup();
        if indices.is_empty() {
            return None;
        }
        let verses = indices
            .iter()
            .map(|index| StudyVerse {
                translation: translation.abbreviation.clone(),
                book_id: book_id.clone(),
                book: book.name.clone(),
                chapter: chapter.number,
                verse: *index as u32 + 1,
            })
            .collect();
        let quote = chapter.quote(&book.name, &indices);
        let label = quote
            .as_deref()
            .and_then(|quote| quote.rsplit(" — ").next())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} {}", book.name, chapter.number));
        Some(Self {
            verses,
            quote,
            label,
        })
    }
}

/// A titled notepad.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Study {
    pub id: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub verses: Vec<StudyVerse>,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub updated: u64,
}

impl Study {
    /// The title, or a placeholder for an untitled study.
    pub fn display_title(&self) -> &str {
        let title = self.title.trim();
        if title.is_empty() { UNTITLED } else { title }
    }

    /// `#topic` tags in the title and text, lower-cased, first use first.
    pub fn tags(&self) -> Vec<String> {
        let mut tags = parse_tags(&self.title);
        for tag in parse_tags(&self.body) {
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        tags
    }

    pub fn has_verse(&self, book_id: Option<&str>, book: &str, chapter: u32, verse: u32) -> bool {
        self.verses
            .iter()
            .any(|item| item.is(book_id, book, chapter, verse))
    }

    /// A query starting with `#` matches tags by prefix (`#gra` finds
    /// `#grace`); anything else matches the title, text or a verse.
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return true;
        }
        if let Some(tag) = query.strip_prefix('#') {
            return self
                .tags()
                .iter()
                .any(|candidate| candidate.starts_with(tag));
        }
        self.title.to_lowercase().contains(&query)
            || self.body.to_lowercase().contains(&query)
            || self
                .verses
                .iter()
                .any(|verse| verse.reference().to_lowercase().contains(&query))
    }

    fn is_blank(&self) -> bool {
        self.title.trim().is_empty() && self.body.trim().is_empty() && self.verses.is_empty()
    }
}

/// `#word` after the start of the text, a space or an opening bracket. A tag
/// starts with a letter and runs over letters, digits, `-` and `_`, so
/// Markdown headings (`# Title`) and numbers (`#3`) are not tags.
pub fn parse_tags(text: &str) -> Vec<String> {
    let mut tags = Vec::new();
    let mut previous: Option<char> = None;
    let mut chars = text.char_indices().peekable();
    while let Some((start, character)) = chars.next() {
        let at_boundary =
            previous.is_none_or(|before| before.is_whitespace() || "([{\"'“‘".contains(before));
        previous = Some(character);
        if character != '#' || !at_boundary {
            continue;
        }
        if !chars.peek().is_some_and(|(_, next)| next.is_alphabetic()) {
            continue;
        }
        let mut end = start + 1;
        while let Some(&(index, next)) = chars.peek() {
            if next.is_alphanumeric() || next == '-' || next == '_' {
                end = index + next.len_utf8();
                previous = Some(next);
                chars.next();
            } else {
                break;
            }
        }
        let tag = text[start + 1..end]
            .trim_end_matches(['-', '_'])
            .to_lowercase();
        if !tag.is_empty() && !tags.contains(&tag) {
            tags.push(tag);
        }
    }
    tags
}

/// Every study, in the order they were made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Studies {
    items: Vec<Study>,
}

impl Studies {
    pub fn load() -> Self {
        Self::load_from(studies_path()).unwrap_or_default()
    }

    pub fn load_from(path: impl AsRef<Path>) -> Option<Self> {
        let contents = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&contents).ok()
    }

    pub fn save(&self) -> io::Result<()> {
        self.save_to(studies_path())
    }

    pub fn save_to(&self, path: impl AsRef<Path>) -> io::Result<()> {
        write_json(path.as_ref(), self)
    }

    pub fn items(&self) -> &[Study] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, id: u64) -> Option<&Study> {
        self.items.iter().find(|study| study.id == id)
    }

    /// Starts a study and returns its id.
    pub fn create(&mut self, title: &str) -> u64 {
        let id = self.items.iter().map(|study| study.id).max().unwrap_or(0) + 1;
        let now = now_seconds();
        self.items.push(Study {
            id,
            title: title.trim().to_string(),
            body: String::new(),
            verses: Vec::new(),
            created: now,
            updated: now,
        });
        id
    }

    /// Replaces a study's title and text. Returns `false` when nothing
    /// changed or the study is gone.
    pub fn update(&mut self, id: u64, title: &str, body: &str) -> bool {
        let Some(study) = self.items.iter_mut().find(|study| study.id == id) else {
            return false;
        };
        let (title, body) = (title.trim(), body.trim_end());
        if study.title == title && study.body == body {
            return false;
        }
        study.title = title.to_string();
        study.body = body.to_string();
        study.updated = now_seconds();
        true
    }

    /// Adds verses not yet in the study and, when any were new, appends
    /// `quote` to its text. Returns how many verses were new.
    pub fn add_verses(&mut self, id: u64, verses: &[StudyVerse], quote: Option<&str>) -> usize {
        let Some(study) = self.items.iter_mut().find(|study| study.id == id) else {
            return 0;
        };
        let mut added = 0;
        for verse in verses {
            let id = (!verse.book_id.is_empty()).then_some(verse.book_id.as_str());
            if !study.has_verse(id, &verse.book, verse.chapter, verse.verse) {
                study.verses.push(verse.clone());
                added += 1;
            }
        }
        if added == 0 {
            return 0;
        }
        if let Some(quote) = quote.map(str::trim).filter(|quote| !quote.is_empty()) {
            let body = study.body.trim_end();
            study.body = if body.is_empty() {
                quote.to_string()
            } else {
                format!("{body}\n\n{quote}")
            };
        }
        study.updated = now_seconds();
        added
    }

    /// Takes one verse off a study, with the quote that brought it in once
    /// no other verse of that quote is left.
    pub fn remove_verse(&mut self, id: u64, index: usize) -> Option<StudyVerse> {
        let study = self.items.iter_mut().find(|study| study.id == id)?;
        if index >= study.verses.len() {
            return None;
        }
        study.updated = now_seconds();
        let verse = study.verses.remove(index);
        study.body = without_quote(&study.body, &verse, &study.verses);
        Some(verse)
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|study| study.id != id);
        before != self.items.len()
    }

    /// Drops a study that was opened and left empty. Returns `true` when it
    /// was removed.
    pub fn remove_if_blank(&mut self, id: u64) -> bool {
        if self.get(id).is_some_and(Study::is_blank) {
            self.remove(id)
        } else {
            false
        }
    }

    /// Studies matching a query (see [`Study::matches`]), most recently
    /// changed first.
    pub fn filtered(&self, query: &str) -> Vec<&Study> {
        let mut studies: Vec<&Study> = self
            .items
            .iter()
            .filter(|study| study.matches(query))
            .collect();
        studies.sort_by(|left, right| {
            right
                .updated
                .cmp(&left.updated)
                .then_with(|| right.id.cmp(&left.id))
        });
        studies
    }

    /// Studies holding a verse, most recently changed first.
    pub fn containing(
        &self,
        book_id: Option<&str>,
        book: &str,
        chapter: u32,
        verse: u32,
    ) -> Vec<&Study> {
        self.filtered("")
            .into_iter()
            .filter(|study| study.has_verse(book_id, book, chapter, verse))
            .collect()
    }

    /// Studies holding a verse of a translation's book, most recent first.
    pub fn for_passage(
        &self,
        translation: &Translation,
        book_index: usize,
        chapter: u32,
        verse: u32,
    ) -> Vec<&Study> {
        let Some(book) = translation.books.get(book_index) else {
            return Vec::new();
        };
        let book_id = translation.book_id(book_index);
        self.containing(book_id.as_deref(), &book.name, chapter, verse)
    }

    /// Every tag with the number of studies using it, most used first.
    pub fn tag_counts(&self) -> Vec<(String, usize)> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for study in &self.items {
            for tag in study.tags() {
                match counts.iter_mut().find(|(name, _)| *name == tag) {
                    Some((_, count)) => *count += 1,
                    None => counts.push((tag, 1)),
                }
            }
        }
        counts.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
        counts
    }
}

pub fn studies_path() -> PathBuf {
    crate::state_dir().join("studies.json")
}

/// The study text without the quote lines (`> “…” — Book 3:16-18`) that
/// cite `removed`, unless one of their other verses is still in `kept`. A
/// blank line left doubled by the removal goes too.
fn without_quote(body: &str, removed: &StudyVerse, kept: &[StudyVerse]) -> String {
    let lines: Vec<&str> = body.split('\n').collect();
    let mut out: Vec<&str> = Vec::with_capacity(lines.len());
    for line in lines {
        let drop = quote_verses(line, &removed.book, removed.chapter).is_some_and(|verses| {
            verses.contains(&removed.verse)
                && !verses.iter().any(|verse| {
                    kept.iter().any(|other| {
                        other.book == removed.book
                            && other.chapter == removed.chapter
                            && other.verse == *verse
                    })
                })
        });
        if drop {
            // Also drop the blank line that separated the quote.
            if out.last().is_some_and(|last| last.trim().is_empty()) {
                out.pop();
            }
            continue;
        }
        out.push(line);
    }
    while out.first().is_some_and(|first| first.trim().is_empty()) {
        out.remove(0);
    }
    out.join("\n").trim_end().to_string()
}

/// The verses a quote line cites in `book` `chapter`: `3:16`, `3:16-18` or
/// `3:1,3`.
fn quote_verses(line: &str, book: &str, chapter: u32) -> Option<Vec<u32>> {
    let line = line.trim();
    if !line.starts_with('>') {
        return None;
    }
    let (_, reference) = line.rsplit_once(" — ")?;
    let spec = reference
        .trim()
        .strip_prefix(book)?
        .trim_start()
        .strip_prefix(&format!("{chapter}:"))?;
    let mut verses = Vec::new();
    for part in spec.split(',') {
        match part.split_once('-') {
            Some((from, to)) => {
                let (from, to): (u32, u32) = (from.trim().parse().ok()?, to.trim().parse().ok()?);
                verses.extend(from..=to);
            }
            None => verses.push(part.trim().parse().ok()?),
        }
    }
    Some(verses)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verse(book_id: &str, book: &str, chapter: u32, verse: u32) -> StudyVerse {
        StudyVerse {
            translation: String::from("KJV"),
            book_id: book_id.to_string(),
            book: book.to_string(),
            chapter,
            verse,
        }
    }

    #[test]
    fn tags_are_words_after_a_hash() {
        assert_eq!(
            parse_tags("On #Grace and #faith-works, (#prayer) #grace again"),
            ["grace", "faith-works", "prayer"]
        );
        // Headings, numbers, anchors inside words and trailing dashes.
        assert_eq!(parse_tags("# Heading\n#3 issue#tag #love-"), ["love"]);
        assert_eq!(parse_tags("#ጸሎት ጸጋ"), ["ጸሎት"]);
    }

    #[test]
    fn verses_match_by_book_code_across_translations() {
        let added = verse("JHN", "John", 3, 16);
        assert!(added.is(Some("JHN"), "ዮሐንስ", 3, 16));
        assert!(!added.is(Some("JHN"), "John", 3, 17));
        assert!(!added.is(Some("MRK"), "John", 3, 16));
        // Without a code on either side, the name decides.
        assert!(verse("", "John", 3, 16).is(Some("JHN"), "john", 3, 16));
        assert!(added.is(None, "John", 3, 16));
    }

    #[test]
    fn adding_verses_skips_duplicates_and_appends_the_quote() {
        let mut studies = Studies::default();
        let id = studies.create("  Grace ");
        assert_eq!(studies.get(id).unwrap().title, "Grace");

        let first = [verse("JHN", "John", 3, 16)];
        assert_eq!(
            studies.add_verses(id, &first, Some("> “For God…” — John 3:16")),
            1
        );
        assert_eq!(studies.add_verses(id, &first, Some("> again")), 0);
        let both = [verse("JHN", "John", 3, 16), verse("JHN", "John", 3, 17)];
        assert_eq!(studies.add_verses(id, &both, Some("> both")), 1);
        let study = studies.get(id).unwrap();
        assert_eq!(study.verses.len(), 2);
        assert_eq!(study.body, "> “For God…” — John 3:16\n\n> both");

        assert_eq!(studies.containing(Some("JHN"), "John", 3, 16).len(), 1);
        assert!(studies.containing(Some("JHN"), "John", 3, 18).is_empty());
        assert!(studies.remove_verse(id, 0).is_some());
        assert!(studies.remove_verse(id, 5).is_none());
        assert!(studies.containing(Some("JHN"), "John", 3, 16).is_empty());
    }

    #[test]
    fn a_selection_quotes_its_verses_and_finds_them_again() {
        use crate::bible::{BibleBook, Chapter};
        let translation = Translation::new(
            "Test",
            "English",
            "TST",
            vec![
                BibleBook::new(
                    "John",
                    vec![Chapter::new(
                        3,
                        vec![String::from("a"), String::new(), String::from("c")],
                    )],
                )
                .with_id("JHN"),
            ],
        );
        assert!(Selection::new(&translation, 0, 0, &[1]).is_none());
        let selection = Selection::new(&translation, 0, 0, &[2, 0, 1]).unwrap();
        assert_eq!(selection.label, "John 3:1,3");
        assert_eq!(selection.verses.len(), 2);
        assert_eq!(selection.verses[0].book_id, "JHN");

        let mut studies = Studies::default();
        let id = studies.create("Test");
        studies.add_verses(id, &selection.verses, selection.quote.as_deref());
        assert_eq!(studies.for_passage(&translation, 0, 3, 3).len(), 1);
        assert!(studies.for_passage(&translation, 0, 3, 2).is_empty());
        assert!(studies.for_passage(&translation, 9, 3, 3).is_empty());
    }

    #[test]
    fn queries_match_text_or_tag_prefix() {
        let mut studies = Studies::default();
        let grace = studies.create("Grace");
        studies.update(grace, "Grace", "Notes on #grace and #gratitude");
        let prayer = studies.create("Prayer");
        studies.update(prayer, "Prayer", "#prayer in the Psalms");

        assert_eq!(studies.filtered("#gra").len(), 1);
        assert_eq!(studies.filtered("psalms")[0].id, prayer);
        assert_eq!(studies.filtered("").len(), 2);
        assert!(studies.filtered("#nothing").is_empty());
        assert_eq!(studies.tag_counts().len(), 3);
    }

    #[test]
    fn blank_studies_are_dropped_and_untitled_ones_get_a_name() {
        let mut studies = Studies::default();
        let blank = studies.create("");
        assert_eq!(studies.get(blank).unwrap().display_title(), UNTITLED);
        assert!(studies.remove_if_blank(blank));

        let kept = studies.create("");
        studies.update(kept, "", "some thoughts");
        assert!(!studies.remove_if_blank(kept));
        assert!(!studies.update(kept, "", "some thoughts"));
    }

    #[test]
    fn studies_round_trip_through_a_file() {
        let path =
            std::env::temp_dir().join(format!("oma-bible-{}-studies.json", std::process::id()));
        let mut studies = Studies::default();
        let id = studies.create("Grace");
        studies.add_verses(id, &[verse("JHN", "John", 3, 16)], None);

        studies.save_to(&path).unwrap();
        let loaded = Studies::load_from(&path).unwrap();
        std::fs::remove_file(path).unwrap();

        assert_eq!(loaded, studies);
        // Older or hand-written files without the optional fields still load.
        let minimal: Studies = serde_json::from_str(r#"[{"id": 1}]"#).unwrap();
        assert_eq!(minimal.items()[0].display_title(), UNTITLED);
    }

    #[test]
    fn removing_a_verse_removes_its_quote() {
        let verse = |number| StudyVerse {
            translation: String::from("KJV"),
            book_id: String::from("JHN"),
            book: String::from("John"),
            chapter: 3,
            verse: number,
        };
        let mut studies = Studies::default();
        let id = studies.create("Love");
        studies.update(id, "Love", "Intro");
        studies.add_verses(id, &[verse(16)], Some("> “For God” — John 3:16"));
        studies.add_verses(
            id,
            &[verse(17), verse(18)],
            Some("> “For God sent” — John 3:17-18"),
        );
        studies.update(
            id,
            "Love",
            &format!("{}\n\nMy thoughts", studies.get(id).unwrap().body),
        );

        studies.remove_verse(id, 0);
        assert_eq!(
            studies.get(id).unwrap().body,
            "Intro\n\n> “For God sent” — John 3:17-18\n\nMy thoughts"
        );
        // A range quote stays while one of its verses is left.
        studies.remove_verse(id, 0);
        assert!(studies.get(id).unwrap().body.contains("John 3:17-18"));
        studies.remove_verse(id, 0);
        assert_eq!(studies.get(id).unwrap().body, "Intro\n\nMy thoughts");
    }
}
