//! The study notepad: a small multi-line text editor for the terminal.
//!
//! Text is kept as logical lines of characters. For display each line is
//! word-wrapped into rows of the panel's width; the cursor moves through
//! those rows, so Up and Down step through a long paragraph a row at a time.

use unicode_width::UnicodeWidthChar;

/// Which part of the notepad has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotepadFocus {
    Title,
    Body,
    Verses,
}

/// An open study: its title, its text and the picked verse chip.
pub(crate) struct Notepad {
    pub id: u64,
    pub title: String,
    pub body: Editor,
    pub focus: NotepadFocus,
    pub verse_selected: usize,
    /// First display row shown, kept by the renderer.
    pub scroll: usize,
}

/// A row of a wrapped line: characters `start..end` of line `line`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

/// Multi-line text with a cursor at a character position.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Editor {
    lines: Vec<Vec<char>>,
    /// Cursor line and character column.
    line: usize,
    column: usize,
    /// Display width rows were last laid out for; Up/Down use it.
    pub width: usize,
}

impl Editor {
    /// Text with the cursor at the end.
    pub fn new(text: &str) -> Self {
        let mut lines: Vec<Vec<char>> = text
            .split('\n')
            .map(|line| line.chars().collect())
            .collect();
        if lines.is_empty() {
            lines.push(Vec::new());
        }
        let line = lines.len() - 1;
        let column = lines[line].len();
        Self {
            lines,
            line,
            column,
            width: 60,
        }
    }

    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|line| line.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn line_text(&self, index: usize) -> String {
        self.lines
            .get(index)
            .map(|line| line.iter().collect())
            .unwrap_or_default()
    }

    pub fn cursor(&self) -> (usize, usize) {
        (self.line, self.column)
    }

    pub fn insert(&mut self, character: char) {
        self.lines[self.line].insert(self.column, character);
        self.column += 1;
    }

    /// Insert text at the cursor; `\n` starts a new line.
    pub fn insert_text(&mut self, text: &str) {
        for character in text.chars() {
            if character == '\n' {
                self.newline();
            } else {
                self.insert(character);
            }
        }
    }

    pub fn newline(&mut self) {
        let rest = self.lines[self.line].split_off(self.column);
        self.line += 1;
        self.lines.insert(self.line, rest);
        self.column = 0;
    }

    pub fn backspace(&mut self) {
        if self.column > 0 {
            self.column -= 1;
            self.lines[self.line].remove(self.column);
        } else if self.line > 0 {
            let current = self.lines.remove(self.line);
            self.line -= 1;
            self.column = self.lines[self.line].len();
            self.lines[self.line].extend(current);
        }
    }

    pub fn delete(&mut self) {
        if self.column < self.lines[self.line].len() {
            self.lines[self.line].remove(self.column);
        } else if self.line + 1 < self.lines.len() {
            let next = self.lines.remove(self.line + 1);
            self.lines[self.line].extend(next);
        }
    }

    pub fn left(&mut self) {
        if self.column > 0 {
            self.column -= 1;
        } else if self.line > 0 {
            self.line -= 1;
            self.column = self.lines[self.line].len();
        }
    }

    pub fn right(&mut self) {
        if self.column < self.lines[self.line].len() {
            self.column += 1;
        } else if self.line + 1 < self.lines.len() {
            self.line += 1;
            self.column = 0;
        }
    }

    /// Start or end of the display row the cursor is on.
    pub fn home(&mut self) {
        let rows = self.rows(self.width);
        let row = rows[self.cursor_row(&rows)];
        self.column = row.start;
    }

    pub fn end(&mut self) {
        let rows = self.rows(self.width);
        let index = self.cursor_row(&rows);
        let row = rows[index];
        let last_of_line = rows.get(index + 1).is_none_or(|next| next.line != row.line);
        // A wrapped row ends where the next begins; stay before that point.
        self.column = if last_of_line {
            row.end
        } else {
            row.end.saturating_sub(1).max(row.start)
        };
    }

    /// Move `delta` display rows, keeping the cursor's column on screen.
    pub fn vertical(&mut self, delta: isize) {
        let rows = self.rows(self.width);
        let current = self.cursor_row(&rows);
        let x = self.width_of(self.line, rows[current].start, self.column);
        let target = current
            .saturating_add_signed(delta)
            .min(rows.len().saturating_sub(1));
        if target == current {
            return;
        }
        let row = rows[target];
        let last_of_line = rows
            .get(target + 1)
            .is_none_or(|next| next.line != row.line);
        let limit = if last_of_line {
            row.end
        } else {
            row.end.saturating_sub(1).max(row.start)
        };
        let mut column = row.start;
        let mut used = 0;
        while column < limit {
            let width = char_width(self.lines[row.line][column]);
            if used + width > x {
                break;
            }
            used += width;
            column += 1;
        }
        self.line = row.line;
        self.column = column;
    }

    /// Word-wrapped rows for a display width.
    pub fn rows(&self, width: usize) -> Vec<Row> {
        let width = width.max(1);
        let mut rows = Vec::new();
        for (index, line) in self.lines.iter().enumerate() {
            if line.is_empty() {
                rows.push(Row {
                    line: index,
                    start: 0,
                    end: 0,
                });
                continue;
            }
            let mut start = 0;
            while start < line.len() {
                let mut used = 0;
                let mut end = start;
                let mut last_break = None;
                while end < line.len() {
                    let width_here = char_width(line[end]);
                    if used + width_here > width && end > start {
                        break;
                    }
                    used += width_here;
                    if line[end] == ' ' {
                        last_break = Some(end + 1);
                    }
                    end += 1;
                }
                if end < line.len() && line[end] == ' ' {
                    // A word that fills the row exactly keeps its space,
                    // rather than starting the next row with it.
                    while end < line.len() && line[end] == ' ' {
                        end += 1;
                    }
                } else if end < line.len()
                    && let Some(at) = last_break.filter(|at| *at > start)
                {
                    end = at;
                }
                rows.push(Row {
                    line: index,
                    start,
                    end,
                });
                start = end;
            }
        }
        rows
    }

    /// Index into `rows` of the row holding the cursor.
    pub fn cursor_row(&self, rows: &[Row]) -> usize {
        let mut found = 0;
        for (index, row) in rows.iter().enumerate() {
            if row.line != self.line {
                continue;
            }
            found = index;
            if self.column < row.end {
                break;
            }
            let last_of_line = rows.get(index + 1).is_none_or(|next| next.line != row.line);
            if last_of_line {
                break;
            }
        }
        found
    }

    /// Display width of characters `from..to` of a line.
    pub fn width_of(&self, line: usize, from: usize, to: usize) -> usize {
        self.lines[line][from..to.min(self.lines[line].len())]
            .iter()
            .map(|character| char_width(*character))
            .sum()
    }

    pub fn row_text(&self, row: Row) -> String {
        self.lines[row.line][row.start..row.end].iter().collect()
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

fn char_width(character: char) -> usize {
    character.width().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_and_joining_lines() {
        let mut editor = Editor::new("ab");
        editor.newline();
        editor.insert('c');
        assert_eq!(editor.text(), "ab\nc");
        editor.left();
        editor.backspace();
        assert_eq!(editor.text(), "abc");
        assert_eq!(editor.cursor(), (0, 2));
        editor.delete();
        assert_eq!(editor.text(), "ab");
        editor.backspace();
        editor.backspace();
        editor.backspace();
        assert_eq!(editor.text(), "");
    }

    #[test]
    fn long_lines_wrap_at_spaces() {
        let editor = Editor::new("one two three");
        let rows = editor.rows(8);
        let texts: Vec<String> = rows.iter().map(|row| editor.row_text(*row)).collect();
        assert_eq!(texts, ["one two ", "three"]);
        // A word longer than the width is broken.
        let long = Editor::new("abcdefghij");
        assert_eq!(long.rows(4).len(), 3);
        // A word that fills a row keeps the space after it.
        let exact = Editor::new("aaaa bbbb");
        let texts: Vec<String> = exact
            .rows(4)
            .iter()
            .map(|row| exact.row_text(*row))
            .collect();
        assert_eq!(texts, ["aaaa ", "bbbb"]);
    }

    #[test]
    fn up_and_down_move_through_wrapped_rows() {
        let mut editor = Editor::new("one two three\nfour");
        editor.width = 8;
        // The cursor starts at the end of "four".
        editor.vertical(-1);
        assert_eq!(editor.cursor(), (0, 12));
        editor.vertical(-1);
        assert_eq!(editor.cursor(), (0, 4));
        editor.vertical(1);
        assert_eq!(editor.cursor(), (0, 12));
        editor.home();
        assert_eq!(editor.cursor(), (0, 8));
        editor.vertical(-1);
        editor.end();
        assert_eq!(editor.cursor(), (0, 7));
    }

    #[test]
    fn the_cursor_row_follows_wrapping() {
        let mut editor = Editor::new("one two three");
        let rows = editor.rows(8);
        assert_eq!(editor.cursor_row(&rows), 1);
        editor.column = 8;
        assert_eq!(editor.cursor_row(&rows), 1);
        editor.column = 7;
        assert_eq!(editor.cursor_row(&rows), 0);
    }
}
