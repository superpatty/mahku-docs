# Contributing to Mahku Docs

Bug reports, fixes and features are welcome. Open an issue first for anything larger
than a small fix so we can agree on the approach.

## Before you open a pull request

All of these must pass; CI runs the same checks.

```sh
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
| `src/app.rs` | `App` state, `Message`, `update`, `view`, `subscription` |
| `src/view.rs` | Rendering: toolbar, prompts, welcome screen, editor/preview split, placeholders |
| `src/document.rs` | Document paths and their kind (Markdown, PDF, unsupported) |
| `src/markdown_doc.rs` | An open Markdown document: editor buffer, saved baseline, dirty state, preview |
| `src/preview.rs` | Markdown preview parsing and settings; where clicked links go |
| `src/file_io.rs` | Byte-exact text file reading and writing, as functions and iced tasks |
| `src/platform.rs` | `Platform` trait: file dialogs and opening links (real impl: `rfd`, `open`) |
| `src/shortcuts.rs` | Keyboard shortcuts and close requests mapped to messages |
| `src/window_mode.rs` | Tasks that switch between windowed and fullscreen |

The app follows iced's Elm-style architecture. `App::update` must not perform side
effects directly: return an iced `Task` and let the runtime run it. That keeps update
logic testable, and the tests in `src/test_support.rs` show how to drive a task against a
fake window. Dialogs and links go through the `Platform` trait; tests use the
`FakePlatform` in `src/test_support.rs`, and file I/O is tested against temp files.

## Tests and coverage

- Line coverage must stay at or above 95%. The only file excluded from the report is the
  `src/main.rs` launcher.
- Do not use coverage-off attributes or extra exclusions to reach the number. Write tests.
- Test views too: build the `Element` and inspect it with the `iced_test` simulator
  (see `src/view.rs`). Widget tests use the tiny-skia CPU renderer, set via
  `.cargo/config.toml`, so they run the same with or without a GPU.
- Tests must not need a display server.

## Style

- `rustfmt.toml` and the lint table in `Cargo.toml` are the source of truth. Clippy
  `pedantic` is on; if you `#[allow]` a lint, add a `reason`.
- Public items need doc comments (`missing_docs` is on).
- No `unsafe` (`unsafe_code` is forbidden).
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/):
  `feat: ...`, `fix: ...`, `docs: ...`, `test: ...`, `chore: ...`.

## License

By contributing, you agree that your contributions are dual licensed under the
[MIT](LICENSE-MIT) and [Apache-2.0](LICENSE-APACHE) licenses, as described in the
[README](README.md#license).
