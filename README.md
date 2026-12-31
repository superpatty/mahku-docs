# Mahku Docs

A native desktop app for Markdown, PDF and plain text documents, written in Rust with
[iced](https://iced.rs).

- **Markdown** opens in a split view: editor on the left, live preview on the right.
- **PDF** opens read-only in a page viewer rendered with [PDFium](https://pdfium.googlesource.com/pdfium/).
- **Plain text** in any format (`.txt`, `.log`, `.csv`, `.json`, source code, a
  `LICENSE` without an extension) opens in the editor, without a preview.
- **A folder** opens in a sidebar that lists its files and subfolders and follows
  changes made outside the app. Files the app cannot open are marked; a double click
  offers to open one with the system's default application.
- Unsaved work survives closing the window ([hot exit](#hot-exit)).

Runs on Linux, macOS and Windows. Developed and tested first on Ubuntu 26.04
(Wayland/GNOME). The app makes no network requests of its own and collects nothing.

Website: [mahkudocs.com](https://mahkudocs.com). Found a bug?
[Report it there](https://mahkudocs.com/report-a-bug). Source code:
[github.com/superpatty/mahku-docs](https://github.com/superpatty/mahku-docs).

![A folder in the sidebar, with a Markdown document open in the split view: editor in the middle, rendered preview on the right](docs/screenshots/sidebar.png)

## Contents

- [Features](#features)
- [Folder sidebar](#folder-sidebar)
- [Install](#install)
- [Upgrading](#upgrading)
- [Run](#run)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [PDF support](#pdf-support)
- [Hot exit](#hot-exit)
- [Known limitations](#known-limitations)
- [Screenshots](#screenshots)
- [Development](#development)
- [License](#license)

## Features

Markdown:

- Editor and preview side by side with a draggable divider, or either one alone.
- The preview re-renders on every keystroke: CommonMark plus GFM tables,
  strikethrough and task lists; fenced code blocks are syntax highlighted.
- Links in the preview open in the system browser (relative links open the file with
  its default program). File links may be percent-encoded: `[x](my%20notes.md)` opens
  `my notes.md`, and a `#section` or `?query` after the file name is ignored
  (`guide.md#install` opens `guide.md`; write `%23` for a `#` in the name). URLs with a
  scheme (`https:`, `mailto:`, `file:`) are passed on unchanged.
- New, Open, Save and Save As. Unsaved changes show as `*` in the window title and
  "Modified" in the toolbar. New and Open ask before replacing a document with unsaved
  changes (save, discard or cancel).
- Files are saved byte for byte: line endings (`\n`, `\r\n`, `\r`), a byte-order mark
  and the presence or absence of a final newline are kept. New lines typed with Enter
  are `\n`. Files must be UTF-8; anything else is refused with an error rather than
  converted.
- Recognized extensions: `.md`, `.markdown`, `.mdown`, `.mkd`, `.mkdn`.
- The editor has the keys of a standard text editor: selecting with Shift, moving and
  deleting by word, copy, cut and paste with the system clipboard, undo and redo, Tab
  and Shift+Tab. See [In the editor](#in-the-editor).

Plain text:

- Any text file that is not Markdown or PDF opens in the editor alone: no preview and no
  view modes, and nothing in it is read as Markdown.
- Editing and saving work as for Markdown: the same [editor keys](#in-the-editor), Save
  and Save As, `*` and "Modified" for unsaved changes, the prompt before a document with
  unsaved changes is replaced or closed, [hot exit](#hot-exit), and byte-for-byte saving.
- What counts as text is decided by the file's content, not by a list of extensions: a
  file is plain text when its first 8 KiB are valid UTF-8 with no NUL byte. So `.csv`,
  `.json`, `.yaml`, `.toml`, `.xml`, `.ini`, `.conf`, source files and files without an
  extension (`LICENSE`, `Makefile`) all open, and binary files (`.png`, `.zip`) do not.
  Well-known text extensions (`.txt`, `.log` and the like) skip the check. Only that
  first part is ever read to decide, however large the file is.
- Text must be UTF-8. UTF-16 and other encodings count as binary.
- Saving under a Markdown name (Save As `notes.md`) turns the preview on; saving a
  Markdown document under another name turns it off.

PDF:

- Pages scroll continuously. The toolbar shows "Page N of M" (the page at the top of
  the view), Previous / Next, the zoom level, zoom out / zoom in, and Fit width.
- Zoom steps from 25% to 500%. Fit width (the default) sizes the widest page to the
  window and follows window resizes. Zooming keeps your place on the current page.
- Click the zoom percentage to type one: the field opens with the current value
  selected. Enter (or Tab, or Shift+Tab) applies a whole number from 25 to 500 (a
  trailing `%` is fine; values outside the range are clamped) and leaves Fit width, like
  the zoom buttons. Esc, or clicking elsewhere, cancels; anything that is not a number
  is ignored and the field shows the zoom in effect again.
- Pages render in the background, only around what is on screen, at the screen's scale
  factor so text stays sharp on high-DPI displays. Rendered pages are cached up to
  256 MiB; very large pages are rendered at no more than 4096 x 4096 pixels and scaled.
- A missing, damaged or non-PDF file shows an error in the viewer. If PDFium itself
  cannot be loaded, the viewer says how to get it (see [PDF support](#pdf-support)).

Everywhere:

- Open files from the command line, with Ctrl+O (native file dialog; on Linux it uses
  the XDG desktop portal), or by dropping a file on the window. Other file types show a
  placeholder.
- A dropped file goes through the same path as Open, including the unsaved-changes
  prompt. If several files are dropped at once, the first one opens and the rest are
  ignored (one document per window). See [Known limitations](#known-limitations) for
  Wayland.
- Close the document with Ctrl+W or the Close button: the window stays open and shows
  "No document is currently loaded" with New and Open buttons. A document with unsaved
  changes asks first (save, discard or cancel). A closed document is not restored at the
  next start.
- Hot exit: closing the window never loses unsaved work and does not ask.
- A folder sidebar (Ctrl+Shift+O): see [Folder sidebar](#folder-sidebar).
- An About page: the "About Mahku Docs" link on the empty screen, under the version,
  shows what the project is, its license, a link to the source code, how to report a bug
  (a link to the bug report form), a link to the website and the version of the build. A
  click on a link opens it in the system browser; if the browser cannot be started, the
  error bar says why. Back, Esc or Close (Ctrl+W) returns to the empty screen. New, Open,
  the sidebar and a dropped file work there as on the empty screen. The page is not
  remembered: the next start shows the empty screen.
- Windowed or fullscreen (F11). In a narrow window the toolbar wraps onto more lines
  instead of hiding buttons.
- File errors (missing file, permission denied, invalid UTF-8) show in an error bar.

## Folder sidebar

Open a folder with Ctrl+Shift+O, the Open Folder button (toolbar or empty screen), or
from the command line (`mahku path/to/folder`). It shows in a sidebar left of the
document, on every screen.

- **What is listed.** Subfolders, then every file, each sorted case-insensitively with
  numbers in natural order (`2` before `10`). Files and folders whose names start with a
  dot are hidden. `MD`, `PDF` and `TXT` tags tell Markdown, PDF and plain text documents
  apart (see [Features](#features) for what counts as each). A file the app cannot open
  (an image, an archive, any other binary file) has a small page-with-a-cross icon in
  place of the tag, and its name is dimmed. An empty folder, or one with nothing to
  list, says so.
- **Browsing.** Click a folder to expand or collapse it; click a document to open it.
  The open document is highlighted. Opening from the sidebar works like Open: a document
  with unsaved changes asks first (save, discard or cancel). The app still shows one
  document at a time. Long names are cut off at the sidebar's edge; the tree scrolls.
- **Files the app cannot open.** A single click on one does nothing: the open document
  stays as it is. A double click shows a dialog asking whether to open the file with the
  default application; resting the pointer on the file says so. "Open with default
  application" hands the file to the system (`xdg-open` or its like on Linux, `open` on
  macOS, `start` on Windows), which picks the application, and closes the dialog.
  Cancel, Esc or a click outside the dialog closes it and does nothing else. While the
  dialog shows, nothing under it reacts and the keyboard shortcuts are off, except F11.
  If the system's launcher cannot be started, the error bar says why.
- **Collapse and resize.** Ctrl+B or the Sidebar button in the toolbar hides the sidebar
  completely and brings it back, with the tree as it was. Drag the sidebar's right edge
  to resize it (160 to 640 pixels, and never so wide that the document gets less than
  240).
- **Changes on disk.** Files and folders created, renamed or deleted outside the app
  show up within about a second; a burst of changes (a `git checkout`) causes one
  refresh. If the open document is deleted or renamed, its text stays open and can be
  saved again. F5 or Refresh reads the folder again at any time. If the folder cannot be
  watched (for example, the system's inotify watch limit is reached), the sidebar says
  so, and Refresh retries.
- **Large folders.** Folders are read in the background, one level at a time: the
  folder itself when it opens, a subfolder when it is expanded. Nothing below a
  collapsed folder is read or watched. A folder that cannot be read shows the error in
  its place.
- **Symlinks.** Symlinked files and folders are listed like the real thing (broken links
  are not), and symlinked folders get live updates too, as does a folder opened through
  a symlink; paths are shown and remembered as opened, not resolved. A symlinked folder
  that points back to a folder above it would repeat the tree forever, so it is listed
  with "(link to a parent folder)" and does not expand.
- **Remembered.** The open folder, its expanded subfolders, and the sidebar's collapsed
  state and width come back at the next start, also when a document is given on the
  command line. A folder on the command line replaces the remembered one. If the remembered folder no longer exists, the app starts without it
  and a note says so. Close Folder forgets it. This is stored next to the
  [hot-exit](#hot-exit) data, in `folder.json`.

## Install

There are no prebuilt packages yet. Build from source, or on Linux use the install
script, which builds and installs in one step.

### Linux: install script

`scripts/install-linux.sh` builds a release binary and installs it for the current user,
without sudo. It needs what [From source](#from-source) needs, plus `curl` and `tar`.
Before it builds anything, it checks for all of these (Rust 1.85 or newer, a C compiler
that links, the download tools) and lists everything that is missing at once, with the
command that installs the system packages on Debian/Ubuntu, Fedora, Arch and openSUSE.
`scripts/install-linux.sh --check` runs only that check.
Do not run it with `sudo`: it refuses to run as root, because under sudo it cannot find
rustup's `cargo` and would install into `/root`. Only the system packages it reports as
missing need `sudo`.

```sh
git clone <repository-url> mahku-docs
cd mahku-docs
scripts/install-linux.sh
```

It installs under `~/.local` (change it with `--prefix DIR`):

| Path | What |
|------|------|
| `bin/mahku` | The app |
| `lib/mahku-docs/libpdfium.so` | PDFium, with its `LICENSE`, `licenses/` and `VERSION` |
| `share/applications/mahku-docs.desktop` | Launcher; offers Mahku Docs for `.md` and `.pdf` files |
| `share/icons/hicolor/scalable/apps/mahku-docs.svg` and `256x256/apps/mahku-docs.png` | App icon |
| `share/doc/mahku-docs/` | README, changelog, licenses and third-party notices |

The script downloads PDFium with `scripts/fetch-pdfium.sh` if it is not there yet
(checksum-verified, see [PDF support](#pdf-support)) and refreshes the desktop database
when `update-desktop-database` is installed. The launcher starts the installed binary by
its full path, so it works even before `~/.local/bin` is on your `PATH`.

To make Mahku Docs the default app for Markdown or PDF files, use your desktop's
"Open With" settings, or:

```sh
xdg-mime default mahku-docs.desktop text/markdown application/pdf
```

Other options: `--no-build` installs the existing `target/release/mahku`;
`--uninstall` removes everything listed above (pass the same `--prefix`). Uninstalling
leaves the [hot-exit data](#hot-exit) alone.
Running the script again upgrades in place; see [Upgrading](#upgrading).

The script supports Linux x86_64, the Linux platform with a pinned PDFium build.

### From source

You need a recent stable Rust toolchain (edition 2024, via [rustup](https://rustup.rs))
and a C linker (on Ubuntu: `sudo apt install build-essential`). No other development
packages are needed: the Wayland, X11 and xkbcommon libraries are loaded at runtime from
the desktop.

```sh
scripts/fetch-pdfium.sh      # PDFium for the PDF viewer (see PDF support)
cargo build --release
```

The binary is `target/release/mahku`. A release build does not look in `vendor/`; it
finds PDFium next to the binary or in `lib/mahku-docs/` beside the binary's directory
(see [PDF support](#pdf-support)). To run it from the build directory, copy the library
next to it:

```sh
cp vendor/pdfium/lib/libpdfium.so target/release/     # Linux
cp vendor/pdfium/lib/libpdfium.dylib target/release/  # macOS
cp vendor/pdfium/bin/pdfium.dll target/release/       # Windows
```

Debug builds (`cargo run`) find `vendor/pdfium/` on their own.

## Upgrading

Update the checkout and run the install script again, with the same `--prefix` if you
used one:

```sh
cd mahku-docs
git pull
scripts/install-linux.sh
```

It prints the version it replaces and the version it installed:

```text
Replacing: mahku 0.1.0 (a38949d 2026-12-10)
Installed: mahku 0.1.0 (c44b77f 2026-12-11)
```

- **What is replaced.** Everything the script installs: the `mahku` binary, the PDFium
  library with its license files (`lib/mahku-docs/`), the launcher, the icons and the
  docs (`share/doc/mahku-docs/`). Files are overwritten in place; nothing needs to be
  uninstalled first.
- **What is kept.** The [hot-exit](#hot-exit) directory, `~/.local/state/mahku-docs/`,
  with unsaved documents (`session.json`) and the remembered folder (`folder.json`). The
  script never touches it.
- **Restart the app.** A window that is already open keeps running the old build. Close
  it and start Mahku Docs again to get the new one; unsaved work carries over through
  hot exit.
- **Which build is installed.** `mahku --version` prints the version, the git commit it
  was built from and that commit's date (UTC). The empty screen shows the same line
  under the app name, and so does the About page; click it there to copy it to the
  clipboard, for a bug report.
  `-dirty` after the commit means the build had uncommitted changes
  to tracked files. A build from a source tarball, without git, shows just the version
  (`mahku 0.1.0`).
- **Downgrading is not supported** across a change of the hot-exit file format.
  `session.json` and `folder.json` carry a format number; an older build that finds a
  number it does not know treats the file as unreadable. It renames the file with a
  `.corrupt-<time>` suffix and shows a note saying where it went. The data is not
  deleted, but the older build does not restore it, and going back to the newer build
  does not pick it up again unless you rename the file back.

## Run

```sh
mahku                     # empty window, or the document kept by hot exit
mahku notes.md            # open a Markdown file
mahku server.log          # open a plain text file
mahku notes/              # show a folder in the sidebar
mahku --fullscreen paper.pdf
```

```text
Usage: mahku [OPTIONS] [PATH]

Arguments:
  [PATH]  Markdown (.md), PDF (.pdf) or plain text document to open, or
          a folder to show in the sidebar

Options:
  -f, --fullscreen  Start in fullscreen mode
  -h, --help        Print help
  -V, --version     Print version
```

`mahku --help` also lists the keyboard shortcuts.

## Keyboard shortcuts

On macOS, use Cmd instead of Ctrl.

| Key | Action |
|-----|--------|
| Ctrl+N | New Markdown document |
| Ctrl+O | Open a file |
| Ctrl+Shift+O | Open a folder in the sidebar |
| Ctrl+B | Collapse or restore the sidebar |
| F5 | Read the folder in the sidebar again |
| Ctrl+S | Save |
| Ctrl+Shift+S | Save As |
| Ctrl+W | Close the document, or the About page (the window stays open) |
| Ctrl+E | Cycle the view: split, editor only, preview only |
| Page Down / Page Up | Next / previous PDF page |
| Home / End | First / last PDF page |
| Down / Up | Scroll the PDF down / up a little |
| Ctrl+= or Ctrl++ (with or without Shift) | Zoom the PDF in |
| Ctrl+- | Zoom the PDF out |
| Ctrl+0 | Fit the PDF page width to the window |
| F11 | Toggle fullscreen |
| Esc | Leave fullscreen, or cancel the unsaved-changes prompt, the typed PDF zoom or the "open with the default application?" dialog, or go back from the About page |
| Enter, Tab or Shift+Tab | Apply the typed PDF zoom |

The Ctrl shortcuts, F5 and F11 work while the editor has focus. Page Down/Up, Home/End,
Down/Up and Esc go to the editor first when it has focus (they move the cursor; Esc
releases focus) and act on the window otherwise. Holding a key down does not repeat a
shortcut. The editor's own keys are listed under [In the editor](#in-the-editor).

### In the editor

These work in the editor while it has focus (click in it), the same for Markdown and
plain text. On macOS, use Cmd instead of Ctrl for copy, cut, paste, select all, undo and
redo, and Option instead of Ctrl for the keys that work by word or go to the ends of the
document.

| Key | Action |
|-----|--------|
| Left / Right / Up / Down | Move the caret |
| Ctrl+Left / Ctrl+Right | Move to the previous / next word |
| Home / End | Move to the start / end of the line |
| Ctrl+Home / Ctrl+End | Move to the start / end of the document |
| Page Up / Page Down | Move a screen up / down |
| Shift + any of the keys above | Extend the selection instead (Ctrl+Shift+Left selects by word, Ctrl+Shift+End to the end of the document) |
| Ctrl+A | Select everything |
| Ctrl+C / Ctrl+X / Ctrl+V | Copy / cut / paste, with the system clipboard |
| Ctrl+Insert / Shift+Delete / Shift+Insert | Copy / cut / paste (not on macOS) |
| Ctrl+Z | Undo |
| Ctrl+Y or Ctrl+Shift+Z | Redo |
| Backspace / Delete | Delete the character before / after the caret, or the selection |
| Ctrl+Backspace / Ctrl+Delete | Delete to the start / end of the word, or the selection |
| Enter | Start a new line |
| Tab | Insert a tab character; with a selection that spans lines, indent those lines by a tab |
| Shift+Tab | Outdent the line, or every line of the selection: one tab, or up to 4 spaces |
| Esc | Let go of the editor's focus |

Undo and redo:

- One undo takes back one step. Typing is a step per word (the word and the spaces or
  line breaks typed after it); a run of Backspace or of Delete presses is one step;
  a paste, a cut, a deleted word or selection and an indent are each one step. Moving
  the caret or saving ends the step, so what you type after that is undone separately.
- Undo puts the caret and the selection back where they were before the step.
- Redo is available until the next edit: editing after an undo drops what was undone.
- Undoing back to the text of the file clears "Modified" and the `*` in the title.
  Saving keeps the history: undoing past a save marks the document modified again,
  because the file then holds the newer text.
- The history holds the last 1000 steps and at most 8 MiB of changed text; older steps
  are forgotten first. It belongs to the open document: opening a file, loading it again
  from disk, or restarting the app (see [Hot exit](#hot-exit)) starts with an empty
  history.

While you type a PDF zoom percentage, Enter, Tab and Shift+Tab apply it, Esc cancels
the typing (it does not leave fullscreen), Left/Right/Home/End move the cursor in the
field, and Page Down/Up and Down/Up do nothing until you press Enter, Tab or Esc. Tab
with Ctrl, Alt or Super held does nothing. The Ctrl shortcuts still work.

While the dialog asks whether to open a file with the default application, Esc answers
no and F11 still toggles fullscreen; no other key does anything until the dialog is
answered.

On the About page, Esc goes back to the empty screen; in fullscreen, a second Esc then
leaves fullscreen.

Closing the window keeps unsaved work for the next start (see [Hot exit](#hot-exit)).
Ctrl+W closes only the document, and asks first if it has unsaved changes.

## PDF support

PDFs are rendered with PDFium, Google's PDF library (also used by Chromium). It is not
compiled into Mahku Docs: the app loads the shared library (`libpdfium.so`,
`libpdfium.dylib` or `pdfium.dll`) at runtime, the first time you open a PDF. Markdown
works without it.

Get it with the fetch script, which downloads a prebuilt library from
[bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries) (the release is
pinned in the script and its SHA-256 is checked) into `vendor/pdfium/`:

```sh
scripts/fetch-pdfium.sh      # Linux x64, macOS arm64/x64, Windows x64 (Git Bash)
```

`vendor/` is gitignored. The app looks for the library in this order and uses the first
one that loads:

1. `MAHKU_PDFIUM_LIB`: the path of the library file, or of a directory containing it.
2. The directory of the `mahku` executable.
3. `lib/mahku-docs/` under the executable's prefix: for `~/.local/bin/mahku`, that is
   `~/.local/lib/mahku-docs/`. The install script puts it here.
4. `vendor/pdfium/` in the source tree (debug builds only), where the fetch script puts
   it.
5. The system library search path (`LD_LIBRARY_PATH`, `DYLD_LIBRARY_PATH`, `PATH`, ...).

If none loads, opening a PDF shows an error that lists every location tried.

Shipping PDFium with a build: the library is licensed separately from Mahku Docs (PDFium
is BSD-3-Clause and includes FreeType, ICU, libjpeg-turbo, libpng, zlib, OpenJPEG,
Little CMS, Abseil and others). Ship `vendor/pdfium/LICENSE` and `vendor/pdfium/licenses/`
with the library, as the install script does. See
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

## Hot exit

Close the window with an unsaved document, new or edited, and Mahku Docs keeps it
instead of asking. Start the app again without arguments and the document is back: same
text, still untitled (or still pointing at its file), still marked modified, with the
view mode and cursor where you left them.

- **When it is written.** About a second after you stop typing (at the latest every 5
  seconds while you keep typing), and when you close the window. A crash or `kill -9`
  loses at most the last couple of seconds. Text is kept byte for byte, like a save.
- **When it is removed.** Saving the document, discarding it from the New/Open/Close
  prompt, closing it (Ctrl+W), or undoing every change removes the kept copy. An empty
  new document keeps nothing. After closing the document, the next start is empty.
- **Undo.** The kept copy is the text, not the undo history: a restored document has
  its unsaved text, and nothing to undo until you edit it again.
- **Edited files.** If the file changed on disk after your edits were kept, a bar says
  so: keep your unsaved edits, or load the version on disk. If the file was deleted,
  your edits are shown and saving creates it again.
- **A file on the command line.** `mahku notes.md` restores the kept edits if they
  belong to `notes.md`. If the kept document is another one, it stays kept and a bar
  offers to restore or discard it. Until you choose, closing asks to save the open
  document, so neither is lost. Closing the open document with Ctrl+W leaves the kept
  one alone: its bar stays on the empty screen.
- **Two windows.** The first running instance owns the kept document. A second instance
  says so in a note and does not touch it; closing that window asks to save as before.
  The second window also neither restores nor remembers the folder sidebar.
- **Damaged data.** Data that cannot be read is moved aside (renamed with a
  `.corrupt-<time>` suffix, not deleted) and a note says where. If writing fails, an
  error says so and editing goes on; if the final write on close fails, the app asks to
  save instead of exiting.

Where it lives (`session.json`, plus a `lock` file; the [folder
sidebar](#folder-sidebar) is remembered in `folder.json` next to them):

| Platform | Directory |
|----------|-----------|
| Linux | `$XDG_STATE_HOME/mahku-docs/`, by default `~/.local/state/mahku-docs/` |
| macOS | `~/Library/Application Support/mahku-docs/` |
| Windows | `%LOCALAPPDATA%\mahku-docs\` |

Set `MAHKU_STATE_DIR` to use another directory, for example a temporary one for a trial
run. On Linux and macOS the directory is created with mode 0700 and the files with 0600.
Writes go to a temporary file that is renamed into place, so a crash never leaves a
half-written copy.

Closing or discarding the document removes `session.json` but leaves `folder.json`, so
the folder stays open across restarts. A `session.json` written by an earlier version
still restores.

To clear it, quit Mahku Docs and delete the directory (or just `session.json`):

```sh
rm -r ~/.local/state/mahku-docs
```

Privacy: the kept copy is plain text on your disk, readable by your user only. Nothing
leaves the machine.

## Known limitations

- **Drag and drop does not work on native Wayland** (GNOME and KDE Wayland sessions).
  The windowing library, winit 0.30, does not deliver drops there. It works on X11,
  macOS and Windows. On Wayland, open files with Ctrl+O, the command line or the file
  manager's "Open With", or run through XWayland with `WAYLAND_DISPLAY= mahku` (the
  window may look blurry with fractional scaling).
- **Window icon on Wayland.** GNOME takes the icon from the installed desktop entry
  (matched by the app id `mahku-docs`). Run without installing, the window shows a
  generic icon there.
- **PDFs are view-only.** No text selection, search, annotations, forms or outline.
  Password-protected PDFs are not supported yet and say so.
- **Markdown preview** (iced's Markdown widget): images show their alt text only, raw
  HTML is dropped (inline HTML keeps its text), footnotes and bare `www.` autolinks are
  not supported, in-page `#anchor` links do nothing, and indented code blocks inside
  lists or quotes do not render as code (top-level ones do).
- **One document per window**, no tabs. Text files must be UTF-8.
- **Plain text** has no syntax highlighting, and a text file in another encoding
  (UTF-16, Latin-1) is treated as binary. A file with a well-known text extension that
  is not UTF-8 text is listed in the sidebar but refused with an error when opened.
- **Folder sidebar.** One folder at a time. There is no option to show hidden files, and
  there are no file operations (new, rename, delete, move). A file the app cannot open
  can only be handed to the system's default application: the app does not choose or
  remember another one, and once the system's launcher has started the app does not
  learn what became of the file (for example, that no application is registered for
  it). Only the folders on screen are watched: changes inside a collapsed
  folder show when it is expanded. Network file systems (NFS, SMB) and some virtual ones
  may not report changes; use F5 there. A symlinked folder that leads back into the tree
  through a longer chain of links expands one level per click, like any other folder.
- **Windows: a console window** opens next to the app window. Hiding it
  (`windows_subsystem = "windows"`) would also make `mahku --help` and `--version` print
  nothing in a terminal, and reattaching to the terminal's console needs `unsafe` Win32
  calls, which this project does not allow.
- **macOS and Windows** are built and tested in CI only, not yet by hand. The install
  script is Linux-only.

## Screenshots

A folder in the sidebar with a subfolder expanded and a Markdown document open (the same
as the image at the top):

![Folder sidebar with a Markdown document](docs/screenshots/sidebar.png)

Markdown, split view, without a folder:

![Markdown split view](docs/screenshots/markdown.png)

PDF viewer, showing the test fixture:

![PDF viewer showing page 1 of 3](docs/screenshots/pdf.png)

These are headless renders made by the test suite with iced's tiny-skia renderer, so
they use the system's fonts and have no window decorations. Regenerate them with:

```sh
MAHKU_SNAPSHOT_DIR=/tmp/shots cargo test snapshot_of
cp /tmp/shots/sidebar-markdown-tiny-skia.png docs/screenshots/sidebar.png
cp /tmp/shots/markdown-tiny-skia.png docs/screenshots/markdown.png
cp /tmp/shots/pdf-tiny-skia.png docs/screenshots/pdf.png
```

## Development

```sh
scripts/fetch-pdfium.sh      # once: the PDF tests render with the real PDFium
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
scripts/coverage.sh          # fails under 95% line coverage
```

Tests run headless; no display server is needed, and they never touch your real state
directory (hot-exit tests use temporary directories). A few tests watch temporary folders
with the real file system watcher. See
[CONTRIBUTING.md](CONTRIBUTING.md) for the code layout and the coverage rules, and
[CHANGELOG.md](CHANGELOG.md) for what changed.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or
  <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for
inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual
licensed as above, without any additional terms or conditions.

Binary builds contain third-party code and data under other permissive licenses, and
PDFium ships next to the binary under its own; see
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
