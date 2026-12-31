# Changelog

All notable changes to Mahku Docs are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - Unreleased

First version. Nothing has been published yet.

### Added

- Native desktop app (`mahku`) built with iced 0.14, for Linux, macOS and Windows;
  developed and tested first on Ubuntu 26.04 (Wayland/GNOME).
- Markdown editor with a live preview side by side, a draggable divider, and editor-only
  and preview-only views (Ctrl+E). CommonMark plus GFM tables, strikethrough and task
  lists; syntax-highlighted fenced code blocks; links open in the system browser.
- New, Open (native file dialog, XDG portal on Linux), Save and Save As. Files are saved
  byte for byte (line endings, BOM, final newline kept). An unsaved-changes prompt guards
  New, Open and Close.
- Plain text files in any format open in the editor, without a preview: `.txt`, `.log`,
  `.csv`, `.json`, `.yaml`, `.toml`, `.xml`, `.ini`, `.conf`, source code and files
  without an extension (`LICENSE`, `Makefile`). A file that is not Markdown or PDF is
  plain text when its first 8 KiB are valid UTF-8 with no NUL byte, so binary files
  (`.png`, `.zip`) stay unsupported and no file is read whole to classify it. Editing,
  saving, the unsaved-changes prompt and hot exit work as for Markdown. The Open dialog
  has a "Plain text" filter and the sidebar tags these files `TXT`.
- The editor has the keys of a standard text editor, the same for Markdown and plain
  text. Undo and redo (Ctrl+Z; Ctrl+Y or Ctrl+Shift+Z): typing is undone a word at a
  time, a run of Backspace or Delete presses, a paste, a cut, a deleted word and an
  indent each in one step, and the caret and selection go back where they were. Undoing
  back to the text of the file clears "Modified"; the history holds the last 1000 steps
  and at most 8 MiB of changed text, and starts empty when a file is opened, loaded
  again from disk, or restored after a restart. Ctrl+Backspace and Ctrl+Delete delete
  to the start and the end of the word. Tab inserts a tab character, or indents the
  selected lines; Shift+Tab outdents by a tab or up to 4 spaces. Ctrl+Insert,
  Shift+Insert and Shift+Delete copy, paste and cut on Linux and Windows. Moving and
  selecting (arrows, Home/End, Page Up/Down, by word and to the ends of the document
  with Ctrl, extending the selection with Shift), Ctrl+A and Ctrl+C / Ctrl+X / Ctrl+V
  with the system clipboard already worked and are now covered by tests. On macOS, Cmd
  replaces Ctrl for the commands and Option for the keys that work by word.
- Read-only PDF viewer rendered with PDFium, loaded at runtime: continuous scrolling,
  page navigation (Page Up/Down, Home/End, arrow keys), zoom from 25% to 500% and fit
  width, background rendering at the screen's scale factor with a bounded page cache.
- PDF zoom can be typed: click the zoom percentage, type a whole number (25 to 500,
  clamped; a trailing `%` is accepted) and press Enter, Tab or Shift+Tab. Esc or
  clicking elsewhere cancels, invalid input is ignored, and zooming any other way
  replaces the typed value.
- Close the document (Ctrl+W, Close button) without closing the window. The empty
  screen says "No document is currently loaded" and has New and Open buttons. Unsaved
  changes are asked about first; a closed document is not restored at the next start,
  and a closed PDF is released by PDFium.
- Hot exit: closing the window keeps unsaved work, without asking, and the next start
  restores it. Handles files changed on disk, a second running instance, and damaged
  state.
- Folder sidebar: open a folder (Ctrl+Shift+O, the Open Folder buttons, or
  `mahku <folder>`) and browse its subfolders and Markdown, PDF and text files in a tree
  left of the document. Opening a document from it asks about unsaved changes first. The
  sidebar collapses (Ctrl+B, the Sidebar button) and resizes by dragging its edge. Files
  created, renamed or deleted outside the app appear within about a second (watched with
  `notify`; F5 or Refresh reads it again). Folders are read lazily in the background;
  symlink loops and unreadable folders are handled. The folder, its expanded subfolders
  and the sidebar's collapsed state and width are remembered in `folder.json` next to the
  hot-exit session.
- The folder sidebar lists every file, not only the ones the app can open (names
  starting with a dot stay hidden). A file the app cannot open has an icon in place of
  the `MD` / `PDF` / `TXT` tag. A double click on it shows a dialog asking whether to
  open it with the default application: confirming hands the file to the system's
  default application, and Cancel, Esc or a click outside the dialog closes it with no
  other effect. A single click on such a file does nothing, and documents open on a
  click as before.
- About page: an "About Mahku Docs" link on the empty screen opens a page that says what
  the project is, that it is open source under MIT OR Apache-2.0, and where the source
  code, the bug report form and the website are, with the version of the build (a click
  copies it). Its links open in the system browser. Back, Esc or Close (Ctrl+W) returns
  to the empty screen; documents open from the page as from the empty screen, and the
  page is not restored at the next start. `Cargo.toml` now has `repository` and
  `homepage`, which the page shows.
- Fullscreen and windowed modes (F11, Esc, `--fullscreen`). In narrow windows the
  toolbar wraps, and the unsaved-changes prompt and error bar wrap their text instead of
  pushing their buttons out of the window.
- Drag and drop: dropping a file on the window opens it like Open, including the
  unsaved-changes prompt. Only the first file of a multi-file drop opens. Works on
  X11, macOS and Windows; winit 0.30 does not deliver drops on native Wayland.
- Linux desktop integration: a `.desktop` entry for Markdown and PDF files, an app icon
  (SVG and PNG) and the window icon.
- App icon: a white page with a folded corner and a bold geometric M (for Mahku) above
  two lines of text, on a rounded blue-violet square in the app's accent color. Drawn as
  shapes in `src/icon.rs`, no font; it stays legible down to 32 px.
- `scripts/install-linux.sh`: per-user install without sudo (`--prefix`, `--uninstall`).
  It checks its prerequisites first (Rust 1.85+, a linking C compiler, curl, tar and a
  SHA-256 tool for PDFium, the checkout's files) and lists all that are missing, with
  the distribution's install command, before building anything; `--check` only checks.
  An installed `mahku` finds PDFium in `<prefix>/lib/mahku-docs/`.
- Identifiable builds: `mahku --version` prints the git commit and commit date the build
  came from, with `-dirty` for uncommitted changes to tracked files (e.g.
  `mahku 0.1.0 (a38949d 2026-12-10)`); the empty screen shows the same line. Builds
  without git (a source tarball) print the plain version, and `MAHKU_BUILD_COMMIT` /
  `MAHKU_BUILD_DATE` set the stamp for packagers. Re-running the install script upgrades
  in place and prints the version it replaces and the version it installed; the README
  has an Upgrading section.
- `scripts/fetch-pdfium.sh`: downloads a pinned, checksum-verified PDFium build.
- Third-party notices for PDFium, Rust crates and the bundled syntax definitions.

### Fixed

- Folder sidebar live updates through symlinks: when two folders on screen are the same
  directory (a symlinked subfolder and its target, both expanded), a change there now
  refreshes both. On macOS only the last one watched refreshed before, because
  `FSEvents` keeps one watch per resolved directory. A folder opened through a symlink
  (such as `/tmp` or `/var` on macOS) was already matched; tests now cover it on Linux
  and macOS instead of resolving the temp folder first.
- Percent-encoded file links in the preview open the right file: `[x](my%20notes.md)`
  opens `my notes.md`, and `%23` and `%3F` are a `#` and `?` in the file name (a plain
  `#section` or `?query` is still cut off first). Malformed escapes such as `%zz` and
  escapes that do not decode to UTF-8 are taken literally, `+` stays `+`, and a link
  that would decode to a NUL character does nothing. URLs with a scheme, `file:`
  included, are passed to the browser or opener unchanged.
- The editor keeps the keyboard. A Markdown document that was just created or opened
  (New, the Open dialog, a click in the sidebar, the command line, a dropped file, the
  document restored at the next start) can be typed into in split view without clicking
  in it first: the editor lost its focus on the frame after the document appeared,
  because a new pane grid in iced 0.14 replaces the widget state of its panes the first
  time the view is rebuilt (`src/settled.rs` wraps the grid so it does not). Changing
  the view mode (Ctrl+E, the Split / Editor / Preview buttons) leaves the keyboard in
  the editor, with the caret, the selection and the scroll position where they were,
  and coming back from the preview alone gives the editor the keyboard again. The
  editor also keeps it when the sidebar opens, collapses or shows again, when a bar
  shows or goes away above the document (an error, the unsaved-changes prompt), and
  when Save As turns a Markdown document into plain text or back. A PDF keeps its
  scroll position when a bar or the sidebar comes or goes; it jumped back to the top.
  The editor is not given the keyboard while the dialog asks whether to open a file
  with the default application, and a click outside the editor or Esc still takes it
  away.
- Launching from the GNOME launcher no longer leaves the busy cursor over the window
  until the pointer leaves it. The app now completes the launcher's startup
  notification: it activates its window with the token from `XDG_ACTIVATION_TOKEN`
  (or `DESKTOP_STARTUP_ID`) on Wayland, which iced 0.14 does not do. The desktop entry
  keeps `StartupNotify=true`. Re-run `scripts/install-linux.sh` to install the new build.
