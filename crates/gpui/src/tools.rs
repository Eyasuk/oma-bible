//! The reader's quick actions, shared by the floating dock and the
//! right-click wheel. Adding a tool here makes it available to both; each
//! surface picks the subset it shows.

use gpui_kit::assets::IconName;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Chapters,
    Bookmark,
    Note,
    Highlight,
    Copy,
    Explore,
    AddToStudy,
    NewStudy,
    PickStudy,
    Studies,
    Notepad,
    Settings,
}

impl Tool {
    /// The dock stays minimal: verse actions, then navigation and settings
    /// after a divider.
    pub const DOCK: [Self; 8] = [
        Self::Bookmark,
        Self::Note,
        Self::Highlight,
        Self::Copy,
        Self::Explore,
        Self::Chapters,
        Self::Notepad,
        Self::Settings,
    ];

    /// The wheel is for studying, clockwise from the top; the everyday
    /// verse actions live in the dock.
    pub const WHEEL: [Self; 6] = [
        Self::AddToStudy,
        Self::NewStudy,
        Self::PickStudy,
        Self::Explore,
        Self::Studies,
        Self::Notepad,
    ];

    pub fn icon(self) -> IconName {
        match self {
            Self::Chapters => IconName::BookOpen,
            Self::Bookmark => IconName::Bookmark,
            Self::Note => IconName::StickyNote,
            Self::Highlight => IconName::Highlighter,
            Self::Copy => IconName::Copy,
            Self::Explore => IconName::Waypoints,
            Self::AddToStudy => IconName::NotebookPen,
            Self::NewStudy => IconName::BookPlus,
            Self::PickStudy => IconName::ListPlus,
            Self::Studies => IconName::LibraryBig,
            Self::Notepad => IconName::NotebookText,
            Self::Settings => IconName::Settings,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Chapters => "Chapters",
            Self::Bookmark => "Bookmark",
            Self::Note => "Note",
            Self::Highlight => "Highlight",
            Self::Copy => "Copy",
            Self::Explore => "Study verse",
            Self::AddToStudy => "Add to study",
            Self::NewStudy => "New study from verse",
            Self::PickStudy => "Add to another study",
            Self::Studies => "Your studies",
            Self::Notepad => "Notepad",
            Self::Settings => "Settings",
        }
    }

    /// The reader shortcut that does the same thing, shown as a hint.
    pub fn key(self) -> &'static str {
        match self {
            Self::Chapters => "o",
            Self::Bookmark => "m",
            Self::Note => "M",
            Self::Highlight => "H",
            Self::Copy => "y",
            Self::Explore => "r",
            Self::AddToStudy => "a",
            Self::NewStudy => "i",
            Self::PickStudy => "A",
            Self::Studies => "s",
            Self::Notepad => "Ctrl+N",
            Self::Settings => ",",
        }
    }

    /// Navigation and settings are app chrome, not verse actions; the dock
    /// separates them.
    pub fn is_verse_action(self) -> bool {
        !matches!(
            self,
            Self::Chapters | Self::Studies | Self::Notepad | Self::Settings
        )
    }
}
