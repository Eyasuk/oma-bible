# Oma Bible

Your own quiet place to read Scripture. A native Rust Bible reader for Linux,
desktop and terminal, with Hebrew & Greek word study, cross-references,
commentary and right-to-left scripts. It follows your Omarchy theme live. The
King James Version is built in, so it works offline from the first start.

**Oma** is Estonian for *one's own*, as in *oma kodu*, "one's own home".
Oma Bible is meant to feel like that: nothing on the page but Scripture until
you reach for a study tool. The name also nods to Omarchy, the desktop it
grew up on.

The interface follows the quiet, document-first look of
[Omawrite](https://github.com/omacom/omawrite): theme colours, restrained
chrome, a centred reading column, and a muted footer.

## Workspace

| Crate | Purpose |
|---|---|
| `crates/core` | Bible data model, JSON loading, HelloAO downloads, themes, persistence (`oma-bible-core`) |
| `crates/tui` | Terminal reader (`oma-bible-tui`) |
| `crates/bundle` | Rebuilds the built-in KJV data packs (`oma-bible-bundle`) |
| `crates/gpui` | GPU-accelerated desktop app (package `oma-bible-gpui`, binary `oma-bible`; GPUI + gpui-kit/components) |

The core crate has no UI dependencies, so front ends share the same models,
loaders, download client, settings, bookmarks, and theme catalog.

## Install

**Any Linux:** the [Releases](https://github.com/Eyasuk/oma-bible/releases) page has one download per app.
Take one or both; they work on their own and share your library, bookmarks and
settings when both are installed.

| Download | Program | What it is |
|---|---|---|
| `oma-bible-<version>-x86_64-linux.tar.gz` | `oma-bible` | The desktop app (GPUI) |
| `oma-bible-tui-<version>-x86_64-linux.tar.gz` | `oma-bible-tui` | The terminal app |

```bash
tar -xzf oma-bible-0.1.2-x86_64-linux.tar.gz
cd oma-bible-0.1.2-x86_64-linux
./install.sh
```

`install.sh` puts the program in `~/.local/bin` and adds it to the app launcher;
no `sudo` needed. The King James Version and its study data are built into each
app, so it works offline straight away.

**Arch / Omarchy:** build it from a clone; each app has its own PKGBUILD, so you
can build and install either one (or both) as a proper Arch package:

```bash
git clone https://github.com/Eyasuk/oma-bible.git
cd oma-bible/packaging/arch/oma-bible      # desktop app
makepkg -si
cd ../oma-bible-tui                         # terminal app
makepkg -si
```

`makepkg -s` installs the build tools it needs, including Rust (1.92 or
newer). The build uses the `stable` toolchain; if you use rustup, run
`rustup update stable` first so it is new enough. Remove an app again with
`sudo pacman -R oma-bible` or `sudo pacman -R oma-bible-tui`.

## Run from source

Desktop (binary `oma-bible`):

```bash
cargo run -p oma-bible-gpui
```

Terminal (binary `oma-bible-tui`):

```bash
cargo run -p oma-bible-tui
```

The GPUI app is the primary desktop frontend: a single centred reading column,
small icon-only chrome, and popup overlays for book/chapter navigation,
settings, themes, downloads, and study.

## Keys

The TUI and GPUI apps share the same Neovim-style reading keys. The TUI also
uses `h` / `l` and `Tab` to move between its books, chapters, and verses panes;
in GPUI, `h` / `l` change chapters directly.

| Key | Action |
|---|---|
| `j` / `k`, `Down` / `Up` | Next or previous verse |
| `h` / `l`, `Left` / `Right` | Previous or next chapter |
| `gg` / `G`, `Home` / `End` | First or last verse |
| `Ctrl+d` / `Ctrl+u`, `PgDn` / `PgUp` | Page down or up |
| `o` / `Enter` | Open the book and chapter navigator (GPUI) |
| `/` | Search the current chapter |
| `n` / `N` | Next or previous search match |
| `y` | Copy the selected verse (GPUI) |
| `Ctrl+C` | Copy selected text; quit when nothing is selected (GPUI) |
| `m` | Toggle a bookmark on the selected verse |
| `M` | Open the selected verse's notes, or write a new one (GPUI: a verse can hold many notes) |
| `H` | Highlight the selected verse (GPUI) |
| `r` | Study the selected verse: cross-references, commentary, footnotes (GPUI) |
| `c` | Open the study sheet on the commentary tab (GPUI) |
| `w` / double-click a word | Original Hebrew or Greek words of the verse, with the lexicon (GPUI) |
| `Ctrl+Shift+D` | Move the shortcut dock to the next edge, or hide it (GPUI) |
| `Space` / right-click | Open the action wheel (GPUI) |
| `Ctrl+N` | Notepad ↔ Bible: open your study full screen, and back |
| `a` | Add the selected verse (GPUI: or visual range) to the open study, or pick one |
| `A` | Pick which study gets the selected verse |
| `i` | Start a new study from the selected verse |
| `Ctrl+O` | Switch to another study (GPUI) |
| `Ctrl+R` | In the notepad: commentary on the study's verses (GPUI) |
| `s` | Your studies: titled notepads |
| `S` | Bookmarks and study screen |
| `t` | Installed translations |
| `T` | Themes |
| `D` | Add a translation from the Bible API |
| `p` | Reading plans: today's reading, progress and streak |
| `,` | Settings overlay (GPUI) |
| `?` | Keyboard shortcut help |
| `q` / `Esc` | Leave the current screen, or quit |

Inside the navigator: `j` / `k` select a book, `h` / `l` select a chapter,
and `Enter` applies the selection.

In the GPUI reader, `y` copies the selected verse. To copy part of the text,
drag across it — a selection can span several verses — or double-click a word,
then press `Ctrl+C`. `Ctrl+C` with no selection quits.

To change chapter with the mouse, click the `BOOK 1 ⌄` title above the text to
open the book and chapter navigator, or use the `‹` / `›` arrows beside it for
the previous or next chapter. The Chapters button in the dock and wheel opens
the navigator too.

To act on several verses at once, drag across them, Shift+click to extend from
the selected verse, or Ctrl+click to pick verses one by one (they need not be
next to each other). Bookmark, highlight, and copy then apply to every selected
verse; `M` writes one note that starts with all selected verses quoted. `Esc`
clears the selection. Highlights are drawn as a marker stroke under each line of
words and stay visible while a verse is selected.

The small pill at the bottom is the shortcut dock: bookmark, note, highlight,
copy, study verse, chapters, notepad, and settings. Hover a button to see its
name and key. `Ctrl+Shift+D` (or the Dock row in settings) moves it to the
left, top, or right edge, or hides it; the choice is saved.

Right-click anywhere in the text to open the action wheel around the pointer;
the verse under the pointer becomes the selected one. `Space` opens it in the
middle of the window. The wheel holds the study tools (the everyday verse
actions are in the dock): **Add to study**, **New study from verse**, **Add to
another study**, **Study verse**, **Your studies** and **Notepad**. It is a ring
cut into segments with a hole in the middle; pointing anywhere in a segment
picks it, and a label under the ring names the picked tool and its key. Circle
the ring with `l` / `j` / `→` / `↓` / `Tab` (clockwise) or `h` / `k` / `←` / `↑`
/ `Shift+Tab`, then press `Enter`. `1`–`6` or a tool's own key (`a`, `i`, `A`,
`r`, `s`) runs one directly. `Esc`, `Space` or a click in the hole closes it.

Notes in the open chapter lie in a loose pile at the middle of the right edge
(the left edge when the dock is on the right), the back cards scattered at
random angles. Hover it to spread every note out as its own card; click one to
jump to that verse and open its notes.

A verse can carry any number of notes (GPUI). The notes sheet shows each note as
a card: `j` / `k` pick one, `e` or `Enter` edits it, `x` deletes it, `n` writes
a new one. In the note editor, `Enter` starts a new line, `Ctrl+Enter` saves,
`Esc` cancels, and `Ctrl+I` quotes the note's verse (or the reader selection).
Type a reference such as `John 3:16-18` in the field under the text and press
`Enter` to quote any verse from the open translation. Quoted verses are lines
starting with `>`. Notes live in `notes.json`; the first time it is missing, the
notes already kept on bookmarks are copied in.

The study sheet (`r`, `c`, or **Study verse** on the wheel) has four tabs:
**Cross-references** from the open-cross-ref dataset, strongest first, shown in
the open translation (click one or press `Enter` to go there); **Commentary**
from one of the API's commentaries (Matthew Henry by default; `c` or the
commentary button switches, and **Settings → Commentary** opens a dropdown of
every commentary; the choice is saved), showing the section that
covers the verse; **Footnotes** from the translation itself; and **Original**,
the verse word by word in Hebrew or Greek. `Tab`, `h` / `l` or `1`–`4` switch
tabs. Study data is fetched once per chapter and cached in
`$XDG_CACHE_HOME/oma-bible/api` for offline use. Section headings from the
translation appear above the verses they introduce.

### Studies

A study is a titled notepad for working through a topic. It opens full screen,
like the reading page: a big title, your text filling the page, and the verses
and tags it holds underneath.

Press `Ctrl+N` (or the **notepad** button in the bottom dock) to open it, and
`Ctrl+N` again (or `Esc`, or **Bible** in its bottom pill) to go back to the
Bible. The study stays open while you read, so you can flip back and forth as
often as you like. With no study open, `Ctrl+N` opens the one you wrote in last,
or starts a new one. The pill also has **Commentary**, **Studies** (switch to
another study, also `Ctrl+O`), **New** and **Delete** (press twice); hover a
button to see what it does. What you write is saved as you type.

- **Add verses.** While a study is open, press `a` on a verse or a visual range
  in the Bible (or **Add to study** on the wheel): the verses are added, quoted
  where your cursor was, and you are back in the note to write about them. With
  no study open, or with `A`, you pick a study instead.
- **Start a study from a verse.** `i` (or **New study from verse** on the
  wheel) starts a new study with the selected verses quoted in it; type a title
  and write.
- **Take a verse off.** The verses are listed under the text: click one to read
  it, `×` to take it off. Its quote leaves the text too (a quote of several
  verses stays until none of them is left).
- **Commentary on your study.** `Ctrl+R` (or **Commentary**) shows what the
  commentary says about every verse in the study, one card per passage. `c`
  switches commentary, and **Quote** (or `1`–`9`) puts the start of a passage
  into your study with its source.
- **Marker in the reader.** Verses in any study show a small notepad icon.
  Hover it to see which studies; click it to open the study (or choose one when
  the verse is in several). Verses are matched by book code, so the marker shows
  in every translation.
- **#topic tags.** Write `#grace`, `#prayer` and so on anywhere in a study.
  The list shows each study's tags, the tags above the list filter with a click,
  and `/` searches titles, text and verses; start the search with `#` to match
  tags (`#gra` finds `#grace`).

The list (`s`, or **Settings → Studies**) shows every study: `n` starts one,
`Enter` opens one and `x` twice deletes one. A new study left completely empty
is discarded when you open another. Studies live in
`studies.json`, shared by both apps.

**In the terminal app** studies work the same way, with the keyboard: `Ctrl+N`
flips between the notepad and the Bible, `a` adds the selected verse to the
open study and goes to it (`A` picks one), `i` starts a study from the verse,
`s` opens the list (also **Settings → Studies**),
and studies show a `•` beside the verse number. The notepad has three parts, title, text and
verses; `Tab` / `Shift+Tab` move between them. The text is a small editor
(arrows, `Home` / `End`, `PgUp` / `PgDn`, `Enter` for a new line). In the verse
list, `Enter` reads a verse and `x` takes it off, with its quote. `Esc` or `Ctrl+N` saves and
goes to the Bible, `Ctrl+S` saves as you go, and quitting keeps what you wrote.

### Original Hebrew and Greek words

Double-click a word in the reader (or press `w` for the selected verse) to open
the **Original** tab. It lists the verse's words in Hebrew (right to left) or
Greek, each with its transliteration and English gloss. The picked word shows
its Strong's number, full parsing ("Verb – Qal – Perfect – third person
masculine singular") and its lexicon entry with every sense. Click a word or
press `w` / `b` to move to the next or previous one.

A double-clicked word is linked to its original word like this:

- **English translations**: the word is matched to the interlinear's English
  glosses (`heaven` finds הַשָּׁמַיִם "the heavens"). When a word appears more
  than once, the one at the same place in the sentence wins. An older word with
  no matching gloss (KJV "firmament", BSB "expanse") falls back to the word at
  the same place.
- **Hebrew and Greek translations**: matched on the original text, ignoring
  vowel points and accents.
- **Other languages** (Amharic, Arabic and so on): the sheet opens on the verse
  and asks you to pick the word. Without word-alignment data for those
  translations, a guess would be wrong more often than right.

The words come from the Berean Standard Bible interlinear (public domain) and
the definitions from the STEPBible brief lexicons (TBESH and TBESG,
STEPBible.org / Tyndale House, CC BY 4.0), both served by the Free Use Bible
API. Each chapter's words and each lexicon entry are fetched once and cached.

Some translations have empty versification gaps (for example Revelation 1:5–6 in
the Amharic text). The GPUI reader hides empty verses and `j` / `k` skip them.
An empty verse that carries a bookmark or note stays visible, with a `—`
placeholder instead of text so the annotation remains reachable.

Inside the highlight sheet: `j` / `k` or `h` / `l` choose a colour, `Enter`
applies it, and `x` removes the highlight. The number keys `1`–`4` pick a colour
directly; `5` removes it.

Inside the study panel: `j` / `k` select a bookmark, `Enter` jumps to it, `x`
or `Delete` removes it, and `M` opens its notes.

Inside the Bible API browser: `j` / `k` select a translation, `Enter`
downloads it (or opens it, when it is already installed), `u` downloads an
installed translation again, `/` searches, `l` changes the language filter, `r`
refreshes the catalogue, and `Esc` cancels an in-progress download or closes the
screen. Installed translations are marked in the list, and download progress is
shown in megabytes.

Switching translations keeps your place: the reader stays on the same book,
chapter and verse when the new translation has them.

### Reading plans

Press `p` (or **Settings → Reading plans**) for your plans. Five are built in:
**Bible in a year** (canonical order), **New Testament in 90 days**, **Psalms &
Proverbs in a month** (31 days, one chapter of Proverbs a day), **Chronological
in a year** and **Gospels in 30 days**. Pick one and choose the date of day 1
(`h` / `l` move it a day, `t` is today); several plans can run at once, and each
plan can only be followed once.

Each plan you follow shows its progress, how many days you are behind, your
streak (days in a row on which you marked a reading done) and today's reading.
Open a plan for its days: `Enter` (or a click) reads a day, `Space` / `x` (or
the circle) marks it done or unread, `t` jumps to today, `p` pauses or resumes,
`R` twice restarts from day 1 today, and `X` twice stops the plan. While paused
nothing falls behind; resuming moves the whole schedule on by the days spent
paused.

A day opened from a plan is followed in the reader: the status line shows
`Day 12 · Genesis 34–36 · 1/3 read`, the next chapter (`]`, `l`, the `›` arrow)
goes to the reading's next chapter even when it is in another book, and once
every chapter has been read to the end (scrolled to the bottom, the last verse
selected, or left with the next chapter) the day is marked done.

The terminal app has the same screens and keys; the start date is typed
(`2026-11-28`, `today` or `tomorrow`).

The days are generated, not hand-written: `crates/core/plans/gen_plans.py`
reads the book and chapter layout of the built-in KJV pack, cuts each plan into
days of whole chapters balanced by verse count, checks that every plan reads
each chapter of its books exactly once, and writes `crates/core/plans/plans.json`,
which is built into the binary. The chronological order is an approximate one
composed for Oma Bible from the usual placing of each book (Job after Genesis
11, Psalms with David, the prophets beside Kings and Chronicles, the letters
inside Acts; the Gospels are read one after another); no published plan is
copied. Run `python3 crates/core/plans/gen_plans.py --check` to confirm the file
is current.

Progress lives in `plans.json` beside the other state files, in a shape the
Android app shares:

```json
[
  {
    "id": 1,
    "plan": "bible-year",
    "start": "2026-11-28",
    "paused": "2026-12-03",
    "done": [{ "day": 1, "on": "2026-11-28" }],
    "created": 1795868800,
    "updated": 1795868800
  }
]
```

`start` is the local date of day 1, `done` lists finished days (1-based) with
the local date each was marked, and `paused` is present only while paused.

### Fonts for downloaded languages

When a translation is downloaded, Oma Bible checks whether the system has a
font for its script. Ethiopic (Amharic, Tigrinya, Ge'ez) is set up
automatically: if no Ethiopic font is installed, the app downloads Noto Sans
Ethiopic Condensed into `~/.local/share/fonts/oma-bible/` and refreshes the font cache.
It also writes
`~/.config/fontconfig/conf.d/60-oma-bible-ethiopic.conf`, which asks
fontconfig to prefer the narrower condensed face so Ethiopic letters fit the
fixed cell grid of a terminal. Restart the terminal once after the first
Amharic download to pick up the new font. Other scripts use the fonts already
installed by the system; when one is missing the app names the script so the
right package can be installed.

### Right-to-left languages

Arabic, Hebrew, Persian, Urdu, Syriac and other right-to-left translations are
detected from their text and read from the right: lines wrap in reading order
and line up against the right edge, and the verse number, cursor bar and
section headings move to the right side. The desktop app keeps the full
vowel marks and highlights.

Most terminals (Alacritty, Ghostty, foot, kitty) neither reorder right-to-left
text nor join Arabic letters, so the TUI does both itself. Terminal fonts
cannot draw vowel points on a letter, so the TUI shows Arabic and Hebrew
without harakat or niqqud. Set `OMA_BIBLE_TERMINAL_MARKS=1` to keep them, and
`OMA_BIBLE_TERMINAL_BIDI=1` in a terminal that does its own bidi (GNOME
Terminal/VTE, Konsole, mlterm) so the text is not reversed twice.

## Themes

Open the theme screen with `T` (or **Settings → Theme**).

**On Omarchy** the first row is **Follow Omarchy**, the default. While it is
on, both apps use the current Omarchy theme and redraw within a second when you
run `omarchy theme set <name>`, with no restart. Pick any other theme to use it
just in Oma Bible; the desktop's changes are then ignored until you pick
**Follow Omarchy** again. The choice is saved.

**Off Omarchy** every row is a theme, and the one you pick is saved:

- **TUI:** opens the theme picker at startup until a theme has been picked.
- **GPUI:** until a theme is picked, starts with a palette matching the system
  light/dark appearance and follows it.

Themes are discovered from:

1. `~/.config/omarchy/themes/*/colors.toml` — user themes
2. `$OMARCHY_PATH/themes/*/colors.toml` — stock themes
3. `/usr/share/omarchy/themes/*/colors.toml` — stock fallback

User themes win when a slug exists in both places. `Oma Dark` and `Oma Light`
are always available, so a machine without Omarchy still has a dark and a
light choice.

## Bible API downloads

The **Add a translation** screen reads the catalogue from
[bible.helloao.org](https://bible.helloao.org/) and lists every available
translation, grouped and filterable by language. Downloads are streamed to disk
and can be cancelled at any time. In the desktop app a toolbar above the list has a
language button (same as `l`), a search field (same as `/`, with a clear
button) and Refresh (same as `r`).

- Catalogue: `GET /api/available_translations.json`
- Translation: `GET /api/{id}/complete.simple.json`
- Downloads are saved as JSON in the user data directory. The King James
  Version is built in (see below), so a fresh install opens on it; a
  downloaded `eng_kjv` replaces the built-in copy.
- The language filter starts on English and then remembers the last choice.

Downloaded translations survive restarts. The reader shows exactly what the API
provides; some API translations are incomplete (for example `amh_amh`, shown as
**አዲስ ኪዳን**, is the New Testament only and is missing verses in the source
data).

The catalogue also lists **መጽሐፍ ቅዱስ** (`amh_full`), the complete Amharic
Bible, Old and New Testament. It is not from the API: it is downloaded from
[magna25/amharic-bible-json](https://github.com/magna25/amharic-bible-json)
(converted from wordproject.org). The Amharic Bible joins some verses in print
("2-3"); the reader labels those as ranges. Psalm titles show as headings.

Translations downloaded before book codes, headings and footnotes were added
still read normally; download them again (`u` in the browser) to get cross-references for unusual
book layouts, headings and footnotes.

## Data

Translations are stored as JSON files in the user data directory. The file
shape matches the Rust structs:

```json
{
  "name": "King James Version",
  "language": "English",
  "abbreviation": "KJV",
  "books": [
    {
      "name": "Genesis",
      "chapters": [
        { "number": 1, "verses": ["In the beginning..."] }
      ]
    }
  ]
}
```

Every `*.json` file in the data directory is loaded, then translations are
sorted by name. Small sample files for the tests live in
`crates/core/tests/fixtures` and are not loaded by the app.

### Storage locations

| What | Default path | Override |
|---|---|---|
| Downloaded translations | `$XDG_DATA_HOME/oma-bible` | `OMA_BIBLE_DOWNLOAD_DIR` |
| Settings | `$XDG_CONFIG_HOME/oma-bible/settings.json` | `OMA_BIBLE_CONFIG_DIR` |
| Bookmarks and notes | `$XDG_STATE_HOME/oma-bible/bookmarks.json` | `OMA_BIBLE_STATE_DIR` |
| Verse highlights (GPUI) | `$XDG_STATE_HOME/oma-bible/highlights.json` | `OMA_BIBLE_STATE_DIR` |
| Study notes (GPUI) | `$XDG_STATE_HOME/oma-bible/notes.json` | `OMA_BIBLE_STATE_DIR` |
| Studies | `$XDG_STATE_HOME/oma-bible/studies.json` | `OMA_BIBLE_STATE_DIR` |
| Reading plan progress | `$XDG_STATE_HOME/oma-bible/plans.json` | `OMA_BIBLE_STATE_DIR` |
| Cross-references and commentaries | `$XDG_CACHE_HOME/oma-bible/api` | `OMA_BIBLE_CACHE_DIR` |

`OMA_BIBLE_DATA_DIR` also redirects downloads so a single override can point the
whole app at a test library.

## Built-in data

The King James Version and its study data are built into both apps, so they
work offline from the first start:

| Pack (`crates/core/bundle/`) | Contents |
|---|---|
| `kjv.pack` | King James Version |
| `cross-references.pack` | open-cross-ref cross-references for every chapter |
| `commentary.pack` | Matthew Henry's commentary (the default) and the commentary list |
| `interlinear.pack` | BSB interlinear: the original Hebrew and Greek words |
| `lexicon.pack` | STEPBible brief lexicons (TBESH, TBESG) |

Each pack is an index plus separately compressed entries, so opening a chapter
inflates only that chapter. Study lookups try the built-in packs first, then
the disk cache, then the API, so other commentaries still download on demand.

To refresh the packs from the Free Use Bible API (about 21,700 requests, six
at a time; raw downloads are kept in `target/bundle-cache` so a stopped run
resumes), then rebuild the apps:

```bash
cargo run --release -p oma-bible-bundle
```

## Releasing

Releases are built by `.github/workflows/release.yml`:

1. Set the version in `Cargo.toml` (`[workspace.package] version`) and in
   `flake.nix`, and commit.
2. Tag and push: `git tag -a v0.2.0 -m "Oma Bible 0.2.0" && git push origin main v0.2.0`.
3. GitHub Actions runs the tests, builds both apps on Ubuntu 22.04 and attaches
   one download per app (`oma-bible-…` and `oma-bible-tui-…`, each with a
   `.sha256`) to a **draft** release with generated notes. The packing is
   `packaging/package.sh`, which also runs locally after `cargo build --release`.
4. Edit the notes on GitHub and press **Publish release**.
5. `packaging/aur/PKGBUILD` is ready for an AUR package of the prebuilt
   downloads, but it has not been published there yet. Keep its `pkgver` and
   checksums in step with the release (see the comments at its top).

## Checks

```bash
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Credits and licences

Oma Bible's code is released under the [MIT License](LICENSE).

The Bible texts and study data keep their own licences:

| Data | Source | Licence |
|---|---|---|
| King James Version (built in) | [eBible.org](https://ebible.org/Scriptures/details.php?id=eng-kjv2006) via the Free Use Bible API | Public domain |
| Original Hebrew and Greek words (built in) | [Berean Standard Bible](https://berean.bible/) interlinear | Public domain |
| Lexicon (built in) | [STEPBible.org](https://github.com/STEPBible/STEPBible-Data) / Tyndale House, Cambridge: Translators Brief lexicons of Extended Strongs (TBESH, TBESG) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Cross-references (built in) | [OpenBible.info](https://www.openbible.info/labs/cross-references/) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| Matthew Henry's commentary (built in) | Matthew Henry (1706–1721) via the Free Use Bible API | Public domain |
| Other translations and commentaries | Downloaded on demand from the [Free Use Bible API](https://bible.helloao.org/) | Each one's own; see the API catalogue |
| Complete Amharic Bible (download) | [magna25/amharic-bible-json](https://github.com/magna25/amharic-bible-json), from wordproject.org | MIT (conversion) |

The built-in data was reformatted to fit the app (unused fields removed,
compressed into packs). The desktop app is built on
[GPUI](https://github.com/zed-industries/zed) and gpui-kit (Apache-2.0); the
terminal app on [ratatui](https://ratatui.rs) (MIT). Thanks to everyone who
made these texts and tools free to use.
