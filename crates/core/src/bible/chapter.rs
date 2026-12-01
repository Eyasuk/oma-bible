use serde::{Deserialize, Serialize};

/// A single chapter of a Bible book.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chapter {
    pub number: u32,
    /// Verses in reading order. The first item is verse 1.
    pub verses: Vec<String>,
    /// Section headings, each shown before the verse it names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headings: Vec<Heading>,
    /// Translator footnotes, attached to verses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footnotes: Vec<Footnote>,
}

/// A section heading placed before `verse` (1-based).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heading {
    pub verse: u32,
    pub text: String,
}

/// A footnote on `verse` (1-based).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Footnote {
    pub verse: u32,
    pub text: String,
}

impl Chapter {
    pub fn new(number: u32, verses: Vec<String>) -> Self {
        Self {
            number,
            verses,
            headings: Vec::new(),
            footnotes: Vec::new(),
        }
    }

    /// Headings shown before a verse (1-based).
    pub fn headings_before(&self, verse: u32) -> impl Iterator<Item = &str> {
        self.headings
            .iter()
            .filter(move |heading| heading.verse == verse)
            .map(|heading| heading.text.as_str())
    }

    /// Footnotes on a verse (1-based).
    pub fn footnotes_for(&self, verse: u32) -> impl Iterator<Item = &str> {
        self.footnotes
            .iter()
            .filter(move |note| note.verse == verse)
            .map(|note| note.text.as_str())
    }

    /// Returns the verse with the given 1-based number.
    pub fn verse(&self, number: u32) -> Option<&str> {
        let index = number.checked_sub(1)? as usize;
        self.verses.get(index).map(String::as_str)
    }

    pub fn verse_count(&self) -> usize {
        self.verses.len()
    }

    /// Verses (0-based indices) quoted as `> “text” — Book 3:16-18`. Empty
    /// verses are skipped; scattered verses are listed as `3:1,5`.
    pub fn quote(&self, book: &str, indices: &[usize]) -> Option<String> {
        let mut indices: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|index| {
                self.verses
                    .get(*index)
                    .is_some_and(|verse| !verse.trim().is_empty())
            })
            .collect();
        indices.sort_unstable();
        indices.dedup();
        let (first, last) = (*indices.first()?, *indices.last()?);
        let text = indices
            .iter()
            .map(|index| self.verses[*index].trim())
            .collect::<Vec<_>>()
            .join(" ");
        let contiguous = last - first + 1 == indices.len();
        let verses = if first == last {
            (first + 1).to_string()
        } else if contiguous {
            format!("{}-{}", first + 1, last + 1)
        } else {
            indices
                .iter()
                .map(|index| (index + 1).to_string())
                .collect::<Vec<_>>()
                .join(",")
        };
        Some(format!("> “{text}” — {book} {}:{verses}", self.number))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_chapter() -> Chapter {
        Chapter::new(1, vec![String::from("one"), String::from("two")])
    }

    #[test]
    fn verse_numbers_start_at_one() {
        let chapter = sample_chapter();

        assert_eq!(chapter.verse(1), Some("one"));
        assert_eq!(chapter.verse(2), Some("two"));
        assert_eq!(chapter.verse(0), None);
        assert_eq!(chapter.verse(3), None);
    }

    #[test]
    fn quotes_single_ranged_and_scattered_verses() {
        let chapter = Chapter::new(
            3,
            vec![
                String::from(" a "),
                String::new(),
                String::from("c"),
                String::from("d"),
            ],
        );
        assert_eq!(chapter.quote("John", &[0]).unwrap(), "> “a” — John 3:1");
        assert_eq!(
            chapter.quote("John", &[3, 2]).unwrap(),
            "> “c d” — John 3:3-4"
        );
        assert_eq!(
            chapter.quote("John", &[0, 2]).unwrap(),
            "> “a c” — John 3:1,3"
        );
        assert!(chapter.quote("John", &[1]).is_none());
    }

    #[test]
    fn verse_count_matches_the_verse_list() {
        assert_eq!(sample_chapter().verse_count(), 2);
    }
}
