# Contributing to Mahku Docs

Bug reports, fixes and features are welcome. Open an issue first for anything larger
than a small fix so we can agree on the approach.

## Before you open a pull request

All of these must pass; CI runs the same checks.

```sh
scripts/fetch-pdfium.sh      # once: the PDF tests render with the real PDFium
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
scripts/coverage.sh
```

`scripts/coverage.sh` needs [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov):

```sh
cargo install cargo-llvm-cov
rustup component add llvm-tools-preview
```

## Code layout

The `mahku` binary (`src/main.rs`) only parses arguments and starts the app. Everything
else lives in the library so it can be tested without a display.

| Module | Purpose |
|--------|---------|
| `src/lib.rs` | `application()`: wires state, update, view and subscription into an iced app; window settings |
| `src/cli.rs` | Command-line parsing, `--help` and `--version` text |
| `src/version.rs` | The version string: crate version plus the commit stamp from `build.rs`, the commit date in UTC |
| `src/app.rs` | `App` state, `Message`, `update`, `view`, `subscription` |
| `src/app/sidebar_tests.rs` | Tests of the folder sidebar's part of `App` (opening, browsing, watching, remembering) |
| `src/app/plain_text_tests.rs` | Tests of plain text documents in `App` (what opens as plain text, editing, saving, hot exit) |
| `src/app/unsupported_tests.rs` | Tests of files the app cannot open, through the real view: the sidebar's mark, the double click, the dialog and handing the file to the default application |
| `src/app/about_tests.rs` | Tests of the About page, through the real view: the link on the empty screen, what the page says (checked against the README and `Cargo.toml`), its links, the ways back, and that it is not kept by hot exit |
| `src/app/editor_focus_tests.rs` | Tests, through the real view, that the editor has the keyboard after a document is created or opened and keeps it when the view mode, the sidebar or a bar changes the view; and that it does not take it from the zoom field or the dialog |
| `src/view.rs` | Rendering: toolbar, prompts, empty screen, editor/preview split, placeholders, where the sidebar goes, the "open with the default application?" dialog |
| `src/settled.rs` | `Settled`: wraps the split view's `pane_grid` so its panes keep their widget state from the first frame (iced 0.14 replaces it on the second) |
| `src/about.rs` | The About page: its text, its links (license, source repository and website come from `Cargo.toml`) and its rendering |
| `src/sidebar.rs` | Rendering of the folder sidebar: header, tree rows (documents, and files the app cannot open with their mark, tooltip and double click), notes, the resize handle and its drag events |
| `src/folder.rs` | The open folder's tree: lazy directory reads (`read_dir`), what each file is listed as, sorting, hidden names, symlink loops, expanded folders, stale-read checks |
| `src/watcher.rs` | Watching the folder: `WatchBackend` trait (real impl: `notify`), the debounce, the stream behind the watch subscription |
| `src/workspace.rs` | `folder.json`: the remembered folder, expanded subfolders, sidebar collapsed state and width |
| `src/document.rs` | Document paths and their kind (Markdown, PDF, plain text, unsupported), including the text sniff |
| `src/markdown_doc.rs` | An open text document, Markdown or plain text: editor buffer, saved baseline, dirty state, preview (Markdown only) |
| `src/preview.rs` | Markdown preview parsing and settings; where clicked links go |
| `src/pdf_doc.rs` | An open PDF: page layout, scrolling, current page, zoom, which pages to render, the image cache |
| `src/pdf_engine.rs` | `PdfEngine` trait (open, render, close) and its types: the seam to the PDF library |
| `src/pdfium_engine.rs` | `PdfiumEngine`: the real engine on a background thread; finding and loading libpdfium |
| `src/pdf_view.rs` | Rendering of the PDF screen: toolbar controls, page sheets, loading and error views |
| `src/file_io.rs` | Byte-exact text file reading and writing, as functions and iced tasks |
| `src/session.rs` | Hot exit: the state directory, the lock, `session.json` (atomic writes, corrupt data moved aside), checks against the file on disk, the write debounce (`Writer`) and its timer |
| `src/platform.rs` | `Platform` trait: file and folder dialogs, opening links, and opening a file with the system's default application (real impl: `rfd`, `open`) |
| `src/shortcuts.rs` | Keyboard shortcuts, dropped files and close requests mapped to messages; which keys work while a dialog asks |
| `src/icon.rs` | The app icon as shapes: written as SVG, rasterized for the window icon and the PNG. The sidebar's mark for files the app cannot open is drawn the same way |
| `src/window_mode.rs` | Tasks that switch between windowed and fullscreen |

The app follows iced's Elm-style architecture. `App::update` must not perform side
effects directly: return an iced `Task` and let the runtime run it. That keeps update
logic testable, and the tests in `src/test_support.rs` show how to drive a task against a
fake window. Dialogs, links and files opened in other applications go through the
`Platform` trait; tests use the `FakePlatform` in `src/test_support.rs`, which records
the request and starts nothing, and file I/O is tested against temp files.

iced keeps a widget's state (keyboard focus, scroll position) by the widget's place in
the view's tree, and a widget that moves starts over. `view::view` therefore keeps the
document in the same place whatever else shows: the bars above it have a column of their
own, the sidebar's places are always taken, and a text document is always in the pane
grid, where the view mode only picks the maximized pane (`App::sync_panes`). Keep it
that way when adding something that comes and goes; `src/app/editor_focus_tests.rs`
fails if the editor moves.

The folder sidebar reads directories with `folder::read_dir` in tasks; `Folder` decides
what to read (`start_reads`) and drops results for another folder or an older read
(`finish_read`). Watching goes through the `WatchBackend` trait; the app runs it in a
subscription keyed by `WatchSpec`, and tests use the `FakeWatcher` in
`src/test_support.rs` (`app_with` and `app_with_state` install it). The real `notify`
backend is tested against temporary directories only; use them as `tempfile` gives
them, without `fs::canonicalize`, so that on macOS (where the temp dir is under the
`/var` -> `/private/var` symlink) the tests cover a folder opened through a symlink. The
watch thread resolves the watched directories itself (`DirAliases`) and reports each
change under the paths the app watches, which stay as opened. The remembered sidebar is written
by `src/workspace.rs` through the same `Store` (and lock) as hot exit, in its own file.

Hot exit goes through `src/session.rs`, whose functions take the state directory as a
parameter and do blocking I/O; `App` runs them as tasks (startup, writes) and keeps the
debounce and write ordering in the pure `session::Writer`, driven by `Message::SessionTick`.
Tests drive ticks by sending that message, so nothing sleeps.

Tests must never read or write the real state directory (`~/.local/state/mahku-docs` on
Linux), because it may hold someone's unsaved work:

- `App::with_services(.., None)` turns hot exit off; `test_support::app_with` and
  `app_with_engine` use it.
- `test_support::app_with_state(options, dir)` turns it on with a temp directory.
- `App::new` uses the real directory. Tests that call it (or `application()` and
  `Program::boot`) must not run the returned startup task.
- To try the real binary, point it at a temp directory:
  `MAHKU_STATE_DIR=$(mktemp -d) cargo run`.

PDFs go through the `PdfEngine` trait. Viewer logic (navigation, zoom, lazy rendering,
stale results) is tested against the `FakeEngine` in `src/test_support.rs`, which needs no
native library. `PdfiumEngine` and the PDF screen snapshot are tested against the real
PDFium with the fixtures in `tests/fixtures/` (generated by
`tests/fixtures/make_fixtures.py`; re-run it if you change it, the output is
deterministic). `tests/pdfium_missing.rs` checks the missing-library error in its own
process, because PDFium can only be loaded once per process.

## The build script

`build.rs` stamps the version with the git commit, so `mahku --version` identifies a
build (`mahku 0.1.0 (a38949d 2026-12-10)`). Keep it minimal: it runs `git` and passes raw
values to the crate (`MAHKU_STAMP_COMMIT`, `MAHKU_STAMP_DATE` as Unix seconds,
`MAHKU_STAMP_DIRTY`); the formatting is in `src/version.rs`, where it is tested.
`build.rs` is not in the coverage report (it is not part of any test binary).

- **No git, no problem.** Without a `git` binary, outside a git checkout, or when the
  crate is not the top of its checkout (a source tarball unpacked inside some other
  repository), the version is the plain crate version. Any git failure falls back the
  same way; the build never fails because of the stamp.
- **Override.** `MAHKU_BUILD_COMMIT=abc1234 MAHKU_BUILD_DATE=2026-12-10 cargo build`
  skips git (for packagers and CI). An empty `MAHKU_BUILD_COMMIT` gives the plain
  version.
- **When it runs again.** It tells cargo to re-run it when `.git/HEAD` changes (a branch
  switch or detached checkout; a linked worktree's own `HEAD`), when the current
  branch's ref changes (the loose ref file, or the folder above it if the branch is only
  in `packed-refs`; `packed-refs` and a `reftable/` folder are watched too), when any
  tracked file that exists changes, and when the override variables change. With
  nothing changed, `cargo build` does not run it. A re-run rebuilds this crate (not its
  dependencies), so editing a tracked file that the build does not use, such as the
  README, still costs a crate rebuild.
- **Dirty flag limits.** `-dirty` means `git status` saw changes to tracked files,
  ignoring `.beads/` (the issue tracker rewrites it on reads, so counting it would mark
  every build). Not noticed until the next re-run for another reason: a newly staged
  file, and a deleted tracked file being restored. Untracked files never count. `cargo
  clean -p mahku-docs` forces a fresh stamp.
- CI's shallow clone (`actions/checkout` with depth 1) is enough: the script needs only
  `HEAD` itself, not history.

## Tests and coverage

- Line coverage must stay at or above 95%. The only file excluded from the report is the
  `src/main.rs` launcher.
- Do not use coverage-off attributes or extra exclusions to reach the number. Write tests.
- Test views too: build the `Element` and inspect it with the `iced_test` simulator
  (see `src/view.rs`). The simulator is one frame; for interactions that span frames
  (focus, typing into a field the app updates, widget operations from tasks, events
  that reach the shortcut subscription), use `test_support::Harness` (see the zoom field
  tests in `src/pdf_view.rs`). Widget tests use the tiny-skia CPU renderer, set via
  `.cargo/config.toml`, so they run the same with or without a GPU.
- Tests must not need a display server.
- Tests that render real PDFs need PDFium (`scripts/fetch-pdfium.sh`). Without it they
  **fail** with a message that says to run the script; they do not skip. A silent skip
  would hide the lost coverage and let PDF rendering break unnoticed. CI runs the script
  on Linux, macOS and Windows before the tests.
- `MAHKU_SNAPSHOT_DIR=dir cargo test snapshot_of` writes headless snapshots of the
  Markdown split view, the PDF screen and the empty screen to
  `dir/markdown-tiny-skia.png`, `dir/pdf-tiny-skia.png` and `dir/empty-tiny-skia.png`,
  and of the folder sidebar to `dir/sidebar-markdown-tiny-skia.png`,
  `dir/sidebar-collapsed-tiny-skia.png` and `dir/sidebar-narrow-tiny-skia.png` (480
  pixels wide), of the PDF zoom field being edited to
  `dir/zoom-field-tiny-skia.png`, of the dialog that asks whether to open a file
  with the default application to `dir/open-externally-tiny-skia.png`, and of the About
  page to `dir/about-tiny-skia.png` and `dir/about-smallest-tiny-skia.png` (the smallest
  window), for a visual check. `sidebar-markdown`, `markdown` and `pdf` are the
  README screenshots in `docs/screenshots/` (`sidebar.png`, `markdown.png`, `pdf.png`).

## Packaging files

- `assets/linux/mahku-docs.desktop` is the desktop entry. Check it with
  `desktop-file-validate` after editing. Its basename, `StartupWMClass` and the app id
  set in `src/lib.rs` (`APP_ID`) must stay `mahku-docs`.
- The desktop entry has `StartupNotify=true`, and the app completes the startup
  sequence itself (`src/activation.rs`; `tests/desktop_entry.rs` checks the key). The
  launcher (GNOME Shell) starts a sequence and passes its id in `XDG_ACTIVATION_TOKEN`
  and `DESKTOP_STARTUP_ID`; until a window is activated with it
  (`xdg_activation_v1.activate`) or a 15 s timeout passes, mutter shows the busy cursor,
  over our window too, and the cursor can stay stuck after the timeout until the pointer
  leaves the window. iced 0.14 builds winit's window attributes without the token
  (winit only sends the request for `WindowAttributesExtStartupNotify::with_activation_token`),
  so at startup the app reads the token and sends the request on winit's Wayland
  connection from `src/activation/wayland.rs`, the crate's only `unsafe` code (the lint
  is `deny`, allowed in that module alone). Remove that module once iced passes the
  token to the window itself; watch iced-rs/iced#3317. To check a launch, install to a
  temporary prefix and run `WAYLAND_DEBUG=1 gtk-launch mahku-docs` with
  `XDG_DATA_DIRS` pointing at it: the app's trace must show
  `xdg_activation_v1.activate("<token>", wl_surface#…)`.
- `assets/linux/mahku-docs.svg` and `.png` are generated from `src/icon.rs`; a test
  fails if they drift. After changing the icon, run `MAHKU_WRITE_ICONS=1 cargo test icon`.
  Shapes are filled with a solid color, a translucent color or a vertical gradient; each
  fill is written to the SVG and drawn by tiny-skia, so keep the two in step when adding
  one. Check the result at 32 and 16 px, where thin details disappear.
- `scripts/install-linux.sh` installs per user. Try it with
  `--prefix "$(mktemp -d)"`, never against your real home directory while testing.
- `THIRD-PARTY-NOTICES.md` is maintained by hand; `docs/licenses/` holds generated
  lists (each file says how it was made). Review them when dependencies or the PDFium
  release change.

## Style

- `rustfmt.toml` and the lint table in `Cargo.toml` are the source of truth. Clippy
  `pedantic` is on; if you `#[allow]` a lint, add a `reason`.
- Public items need doc comments (`missing_docs` is on).
- No `unsafe` (`unsafe_code` is denied). The one exception is `src/activation/wayland.rs`,
  which allows it for the module alone; every `unsafe` block there has a `// SAFETY:`
  comment. Do not add another.
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/):
  `feat: ...`, `fix: ...`, `docs: ...`, `test: ...`, `chore: ...`.

## License

By contributing, you agree that your contributions are dual licensed under the
[MIT](LICENSE-MIT) and [Apache-2.0](LICENSE-APACHE) licenses, as described in the
[README](README.md#license).
