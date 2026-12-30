//! Rendering of the application state.
//!
//! Every screen has a toolbar (file commands, Close; for Markdown and plain
//! text also Save and the document status, for Markdown the view-mode
//! buttons too; for PDF the page and zoom controls), then the bars that
//! apply: the unsaved-changes prompt, the hot-exit bars (a restored file
//! changed on disk; a document from the last session is parked), a notice
//! and the error message. Then the body:
//!
//! - no document: says so, with New and Open buttons, how to open a file,
//!   the version of this build, which a click copies to the clipboard, and
//!   a link to the About page;
//! - the About page ([`about`]): what the project is, its license, where
//!   its source is and how to report a bug;
//! - Markdown: editor and live preview, side by side with a draggable divider
//!   (a `pane_grid`), or either one alone;
//! - plain text: the editor alone, there is nothing to preview;
//! - PDF: the page viewer ([`pdf_view`](crate::pdf_view)), or a loading or
//!   error view;
//! - unsupported files: a placeholder naming the document.
//!
//! With a folder open, the sidebar ([`sidebar`]) sits left of
//! the body, under the toolbar and the bars, unless it is collapsed.
//!
//! Over all of it, when a file the application cannot open was
//! double-clicked in the sidebar: a dialog asking whether to open it with
//! the default application, on a backdrop that keeps clicks from what is
//! under it.

use std::path::Path;

use iced::widget::{
    Column, Row, Stack, button, center, column, container, markdown, mouse_area, opaque, pane_grid,
    row, scrollable, space, text, text_editor, tooltip,
};
use iced::{Border, Center, Color, Element, Fill, Font, Shadow, Theme, Vector};

use crate::app::{App, Message, Pane, PendingAction, Screen, ViewMode};
use crate::document::Document;
use crate::markdown_doc::MarkdownDoc;
use crate::session::{Conflict, StoredDoc};
use crate::settled::settled;
use crate::sidebar::{self, OPEN_FOLDER, SIDEBAR};
use crate::{about, pdf_view, preview, shortcuts};

/// The headline of the empty screen, shown when no document is open.
pub const NO_DOCUMENT: &str = "No document is currently loaded";

/// Label of the buttons that start a new document.
pub const NEW: &str = "New";

/// Label of the buttons that open a file.
pub const OPEN: &str = "Open";

/// Label of the toolbar button that closes the open document.
pub const CLOSE: &str = "Close";

/// Text shown in the empty state to explain how to open a file.
#[cfg(not(target_os = "macos"))]
pub const OPEN_HINT: &str = "Press Ctrl+N for a new Markdown document, Ctrl+O to open a file or \
     Ctrl+Shift+O to open a folder, or from the command line:";

/// Text shown in the empty state to explain how to open a file. The
/// shortcuts use Cmd on macOS (`Modifiers::COMMAND`), so the hint says so.
#[cfg(target_os = "macos")]
pub const OPEN_HINT: &str = "Press Cmd+N for a new Markdown document, Cmd+O to open a file or \
     Cmd+Shift+O to open a folder, or from the command line:";

/// Example command shown under [`OPEN_HINT`].
pub const OPEN_EXAMPLE: &str = "mahku path/to/notes.md";

/// Tooltip of the version line (on the empty screen and the About page): a
/// click copies it.
pub const COPY_VERSION: &str = "Click to copy";

/// Shown in place of the version for a moment after a click copied it.
pub const VERSION_COPIED: &str = "Copied to clipboard";

/// Shown on the empty screen while a folder is open.
pub const PICK_FROM_SIDEBAR: &str = "Or pick a document in the sidebar.";

/// Keyboard help shown on the empty and placeholder screens.
pub const KEYS_HINT: &str = "F11 toggles fullscreen. Esc leaves fullscreen.";

/// Shown under a file of an unsupported type.
pub const UNSUPPORTED_HINT: &str =
    "Mahku Docs opens Markdown (.md), PDF (.pdf) and plain text files.";

/// Shown in the toolbar while the document has unsaved changes.
pub const MODIFIED: &str = "Modified";

/// Shown in the empty editor of a Markdown document.
pub const EDITOR_PLACEHOLDER: &str = "Type Markdown here.";

/// Shown in the empty editor of a plain text document.
pub const TEXT_PLACEHOLDER: &str = "Type text here.";

/// The widget id of the editor (Markdown and plain text).
pub const EDITOR_ID: &str = "markdown-editor";

/// Label of the prompt button that saves before continuing.
pub const SAVE_CHANGES: &str = "Save changes";

/// Label of the prompt button that discards changes and continues.
pub const DISCARD_CHANGES: &str = "Discard changes";

/// Label of the prompt button that cancels.
pub const CANCEL: &str = "Cancel";

/// Label of the dialog button that opens a file with the system's default
/// application.
pub const OPEN_EXTERNALLY: &str = "Open with default application";

/// Shown in the dialog under its question.
pub const OPEN_EXTERNALLY_HINT: &str = "Mahku Docs cannot open this file. Your system picks the      application that opens files of its kind.";

/// The widget id of the dialog.
pub const OPEN_EXTERNALLY_DIALOG_ID: &str = "open-externally-dialog";

/// Label of the button that hides the error message.
pub const DISMISS: &str = "Dismiss";

/// Label of the button that hides the notice.
pub const HIDE: &str = "Hide";

/// Conflict bar: keep the restored unsaved edits.
pub const KEEP_EDITS: &str = "Keep my unsaved edits";

/// Conflict bar: load the file from disk instead.
pub const LOAD_DISK: &str = "Load the version on disk";

/// Parked-document bar: restore the document from the last session.
pub const RESTORE_PARKED: &str = "Restore it";

/// Parked-document bar: discard the document from the last session.
pub const DISCARD_PARKED: &str = "Discard it";

/// Notice shown when another instance owns the hot-exit session.
pub const SECOND_INSTANCE: &str = "Another Mahku Docs window keeps the unsaved work for the next \
     start. This one does not: closing it asks to save.";

/// Notice shown when there is no state directory to keep unsaved work in.
pub const NO_STATE_DIR: &str = "Unsaved work is not kept when closing: no state directory \
     (set MAHKU_STATE_DIR or HOME). Closing asks to save.";

/// Start of the error shown when the hot-exit session cannot be written.
pub const KEEP_FAILED: &str = "Could not keep unsaved changes for the next start";

/// Below this window width (logical pixels) the toolbar wraps.
pub const COMPACT_TOOLBAR_WIDTH: f32 = 960.0;

/// Start of the error shown when the remembered sidebar cannot be written.
pub const REMEMBER_FAILED: &str = "Could not remember the open folder for the next start";

/// Renders the whole window.
#[must_use]
pub fn view(app: &App) -> Element<'_, Message> {
    // The document keeps its place in the widget tree whatever else shows:
    // a widget that moves in the tree starts over with a new state, and the
    // editor would lose the keyboard focus (the PDF its scroll position)
    // whenever a bar or the sidebar came or went. So the bars have a column
    // of their own, empty or not, and the sidebar's two places are always
    // taken.
    let mut bars = Column::new();
    if let Some(action) = app.pending() {
        bars = bars.push(prompt(app, action));
    }
    if let Some(conflict) = app.disk_conflict() {
        bars = bars.push(conflict_bar(app, conflict));
    }
    if let Some(parked) = app.parked() {
        bars = bars.push(parked_bar(parked));
    }
    if let Some(notice) = app.notice() {
        bars = bars.push(notice_bar(notice));
    }
    if let Some(error) = app.error() {
        bars = bars.push(error_banner(error));
    }

    let body = match app.screen() {
        Screen::Empty => centered(empty_state(app.folder().is_some(), app.version_copied())),
        Screen::Markdown(doc) => markdown_body(app, doc),
        Screen::Pdf(doc) => pdf_view::body(doc),
        Screen::Other(document) => centered(placeholder(document)),
        Screen::About => about::page(app.version_copied()),
    };

    let (panel, handle) = match app.folder() {
        Some(folder) if !app.sidebar_collapsed() => {
            let current = app
                .document_path()
                .map(|path| std::path::absolute(path).unwrap_or_else(|_| path.to_owned()));
            (
                sidebar::panel(
                    folder,
                    app.sidebar_width(),
                    current.as_deref(),
                    app.watch_error(),
                ),
                sidebar::handle(),
            )
        }
        _ => (space().into(), space().into()),
    };
    let page = column![toolbar(app), bars, row![panel, handle, body].height(Fill)];

    // Always a stack, so the widgets under the dialog keep their state
    // (scroll positions, the editor's focus) when it opens and closes.
    let mut layers = Stack::new().width(Fill).height(Fill).push(page);
    if let Some(path) = app.asking_to_open() {
        layers = layers.push(open_externally_dialog(path));
    }
    layers.into()
}

/// The dialog's question about the file at `path`.
#[must_use]
pub fn open_externally_text(path: &Path) -> String {
    format!(
        "Open {} with the default application?",
        crate::document::display_name(path)
    )
}

/// The dialog asking whether to open the file at `path` with the default
/// application, in the middle of a backdrop that covers the window. The
/// backdrop takes every click; one outside the dialog answers no.
fn open_externally_dialog<'a>(path: &Path) -> Element<'a, Message> {
    let dialog = container(
        column![
            text(open_externally_text(path)).size(18),
            text(OPEN_EXTERNALLY_HINT).style(text::secondary),
            row![
                space::horizontal(),
                button(CANCEL)
                    .style(button::secondary)
                    .on_press(Message::CancelOpenExternally),
                button(OPEN_EXTERNALLY).on_press(Message::OpenExternally),
            ]
            .spacing(8),
        ]
        .spacing(12),
    )
    .id(OPEN_EXTERNALLY_DIALOG_ID)
    .padding(16)
    .max_width(480)
    .style(dialog_style);

    opaque(
        mouse_area(center(opaque(dialog)).padding(24).style(backdrop_style))
            .on_press(Message::CancelOpenExternally),
    )
}

/// The dialog's box: the window's background, a border and a shadow.
fn dialog_style(theme: &Theme) -> container::Style {
    let palette = theme.extended_palette();
    container::Style::default()
        .background(palette.background.base.color)
        .color(palette.background.base.text)
        .border(Border {
            color: palette.background.strong.color,
            width: 1.0,
            radius: 8.0.into(),
        })
        .shadow(Shadow {
            color: Color::BLACK.scale_alpha(0.3),
            offset: Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        })
}

/// The backdrop: dims the window under the dialog.
fn backdrop_style(_theme: &Theme) -> container::Style {
    container::Style::default().background(Color::BLACK.scale_alpha(0.5))
}

/// The `prompt` text for an action held by the unsaved-changes guard.
#[must_use]
pub fn prompt_text(app: &App, action: &PendingAction) -> String {
    let name = app
        .markdown()
        .map_or_else(|| "the document".to_owned(), MarkdownDoc::display_name);
    format!("Save changes to {name} before {}?", action.description())
}

/// The conflict bar's text for the document `name`.
#[must_use]
pub fn conflict_text(name: &str, conflict: &Conflict) -> String {
    match conflict {
        Conflict::Changed => format!(
            "{name} changed on disk after your unsaved edits were kept. Showing your edits."
        ),
        Conflict::Missing => format!(
            "{name} no longer exists on disk. Showing your unsaved edits; save to create it again."
        ),
        Conflict::Unreadable(error) => {
            format!("{name} could not be read from disk ({error}). Showing your unsaved edits.")
        }
    }
}

/// The parked-document bar's text.
#[must_use]
pub fn parked_text(parked: &StoredDoc) -> String {
    format!(
        "Unsaved changes to {} from your last session are kept. Until you restore or discard \
         them, closing asks to save this document.",
        parked.display_name()
    )
}

fn toolbar(app: &App) -> Element<'_, Message> {
    // Close closes the document, or the About page.
    let can_close = !matches!(app.screen(), Screen::Empty);
    let mut bar = Row::new().spacing(6).align_y(Center);
    if app.folder().is_some() {
        // Primary while the sidebar shows; the way back when collapsed.
        let style = if app.sidebar_collapsed() {
            button::secondary
        } else {
            button::primary
        };
        bar = bar.push(
            button(SIDEBAR)
                .style(style)
                .on_press(Message::ToggleSidebar),
        );
    }
    let bar = bar
        .push(button(NEW).on_press(Message::New))
        .push(button(OPEN).on_press(Message::Open))
        .push(button(OPEN_FOLDER).on_press(Message::OpenFolder))
        .push(button(CLOSE).on_press_maybe(can_close.then_some(Message::CloseDocument)));

    // In a narrow window the toolbar wraps onto more lines instead of
    // pushing buttons out of sight; the gaps are then fixed, not flexible.
    let compact = app.window_width() < COMPACT_TOOLBAR_WIDTH;

    // PDFs are read-only: no Save buttons at all.
    let bar = if let Screen::Pdf(doc) = app.screen() {
        pdf_view::toolbar_controls(bar, doc, compact)
    } else {
        markdown_controls(app, bar, compact)
    };

    if compact {
        container(bar.wrap()).padding([6, 8]).width(Fill).into()
    } else {
        container(bar).padding([6, 8]).width(Fill).into()
    }
}

/// A gap in the toolbar: flexible, or fixed in a `compact` (wrapping)
/// toolbar.
pub(crate) fn gap<'a>(compact: bool) -> Element<'a, Message> {
    if compact {
        space().width(12).into()
    } else {
        space::horizontal().into()
    }
}

fn markdown_controls<'a>(app: &'a App, bar: Row<'a, Message>, compact: bool) -> Row<'a, Message> {
    let doc = app.markdown();
    let can_save = doc.is_some();

    let mut bar = bar
        .push(button("Save").on_press_maybe(can_save.then_some(Message::Save)))
        .push(button("Save As").on_press_maybe(can_save.then_some(Message::SaveAs)));

    if let Some(doc) = doc {
        bar = bar.push(gap(compact));
        bar = bar.push(text(doc.display_name()).font(Font::MONOSPACE));
        if doc.is_dirty() {
            bar = bar.push(text(MODIFIED).style(text::warning));
        }
        // Plain text has one view, the editor: no view-mode buttons.
        if doc.is_markdown() {
            bar = bar.push(gap(compact));
            for mode in ViewMode::ALL {
                let style = if mode == app.view_mode() {
                    button::primary
                } else {
                    button::secondary
                };
                bar = bar.push(
                    button(mode.label())
                        .style(style)
                        .on_press(Message::SetViewMode(mode)),
                );
            }
        }
    }
    bar
}

fn prompt<'a>(app: &'a App, action: &PendingAction) -> Element<'a, Message> {
    container(
        row![
            // Fill: long text wraps instead of pushing the buttons out.
            text(prompt_text(app, action)).width(Fill),
            button(SAVE_CHANGES).on_press(Message::SaveAndContinue),
            button(DISCARD_CHANGES)
                .style(button::danger)
                .on_press(Message::DiscardAndContinue),
            button(CANCEL)
                .style(button::secondary)
                .on_press(Message::CancelPending),
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding([6, 8])
    .width(Fill)
    .style(container::warning)
    .into()
}

fn conflict_bar<'a>(app: &'a App, conflict: &'a Conflict) -> Element<'a, Message> {
    let name = app
        .markdown()
        .map_or_else(|| "The document".to_owned(), MarkdownDoc::display_name);
    let mut bar = row![
        // Fill: long text wraps instead of pushing the buttons out.
        text(conflict_text(&name, conflict)).width(Fill),
        button(KEEP_EDITS).on_press(Message::KeepMyEdits),
    ];
    if *conflict == Conflict::Changed {
        bar = bar.push(
            button(LOAD_DISK)
                .style(button::danger)
                .on_press(Message::LoadDiskVersion),
        );
    }
    container(bar.spacing(8).align_y(Center))
        .padding([6, 8])
        .width(Fill)
        .style(container::warning)
        .into()
}

fn parked_bar(parked: &StoredDoc) -> Element<'_, Message> {
    container(
        row![
            text(parked_text(parked)).width(Fill),
            button(RESTORE_PARKED).on_press(Message::RestoreParked),
            button(DISCARD_PARKED)
                .style(button::danger)
                .on_press(Message::DiscardParked),
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding([6, 8])
    .width(Fill)
    .style(container::secondary)
    .into()
}

fn notice_bar(notice: &str) -> Element<'_, Message> {
    container(
        row![
            text(notice).width(Fill),
            button(HIDE)
                .style(button::secondary)
                .on_press(Message::DismissNotice),
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding([6, 8])
    .width(Fill)
    .style(container::secondary)
    .into()
}

fn error_banner(error: &str) -> Element<'_, Message> {
    container(
        row![
            text(error).width(Fill),
            button(DISMISS)
                .style(button::secondary)
                .on_press(Message::DismissError),
        ]
        .spacing(8)
        .align_y(Center),
    )
    .padding([6, 8])
    .width(Fill)
    .style(container::danger)
    .into()
}

/// `content` in the middle of the window, followed by the keyboard hint.
pub(crate) fn centered(content: Column<'_, Message>) -> Element<'_, Message> {
    container(content.push(text(KEYS_HINT).size(14).style(text::secondary)))
        .padding(24)
        .center(Fill)
        .into()
}

/// The body for the document in the editor: the panes the view mode asks
/// for, or just the editor for plain text, whatever the view mode.
///
/// Always the pane grid, in which a pane that shows alone is the maximized
/// one ([`App::panes`] says which): the editor is then the same widget in
/// the same place in every view mode, and keeps its state (the keyboard
/// focus) when the mode changes. A hidden pane gets no events and is not
/// drawn; a hidden preview is not even built.
fn markdown_body<'a>(app: &'a App, doc: &'a MarkdownDoc) -> Element<'a, Message> {
    let shown_alone = app.panes().maximized();
    let grid = pane_grid(app.panes(), |pane, kind, _maximized| {
        let hidden = shown_alone.is_some_and(|shown| shown != pane);
        pane_grid::Content::new(match kind {
            Pane::Editor => editor(doc),
            Pane::Preview if hidden => space().into(),
            Pane::Preview => preview_pane(doc),
        })
    })
    .spacing(6)
    .on_resize(10, |event| Message::PaneResized(event.split, event.ratio));
    settled(grid).into()
}

/// What the empty editor of `doc` shows.
fn editor_placeholder(doc: &MarkdownDoc) -> &'static str {
    if doc.is_markdown() {
        EDITOR_PLACEHOLDER
    } else {
        TEXT_PLACEHOLDER
    }
}

fn editor(doc: &MarkdownDoc) -> Element<'_, Message> {
    text_editor(doc.content())
        .id(EDITOR_ID)
        .placeholder(editor_placeholder(doc))
        .on_action(Message::Edit)
        .key_binding(shortcuts::editor_binding)
        .font(Font::MONOSPACE)
        .padding(12)
        .height(Fill)
        .into()
}

fn preview_pane(doc: &MarkdownDoc) -> Element<'_, Message> {
    let rendered = markdown::view(doc.preview(), preview::settings()).map(Message::LinkClicked);

    scrollable(container(rendered).padding(16).width(Fill))
        .width(Fill)
        .height(Fill)
        .into()
}

/// The version line of the empty screen and the About page: which build
/// this is, as `mahku --version` prints it. It reads as small secondary
/// text, brighter under the pointer; a click copies it (the tooltip says
/// so) and `copied` swaps it for a confirmation of the same height, without
/// the tooltip: "Click to copy" beside "Copied to clipboard" reads wrong.
pub(crate) fn version_line<'a>(copied: bool) -> Element<'a, Message> {
    if copied {
        return version_button(VERSION_COPIED).into();
    }
    tooltip(
        version_button(crate::cli::version()),
        container(text(COPY_VERSION).size(11))
            .padding([2, 6])
            .style(container::rounded_box),
        // Beside the line, clear of the app name and the headline.
        tooltip::Position::Right,
    )
    .into()
}

/// The clickable text of the [`version_line`], without its tooltip.
fn version_button<'a>(label: impl text::IntoFragment<'a>) -> button::Button<'a, Message> {
    button(text(label).size(11))
        .padding(0)
        .style(version_style)
        .on_press(Message::CopyVersion)
}

/// Secondary text, like the app name above it; the normal text color under
/// the pointer.
fn version_style(theme: &Theme, status: button::Status) -> button::Style {
    let palette = theme.extended_palette();
    let text_color = match status {
        button::Status::Hovered | button::Status::Pressed => palette.background.base.text,
        button::Status::Active | button::Status::Disabled => palette.secondary.base.color,
    };
    button::Style {
        text_color,
        ..button::Style::default()
    }
}

/// A link: text in the accent color, stronger under the pointer, with
/// nothing drawn around it.
pub(crate) fn link_style(theme: &Theme, status: button::Status) -> button::Style {
    let palette = theme.extended_palette();
    let text_color = match status {
        button::Status::Hovered | button::Status::Pressed => palette.primary.strong.color,
        button::Status::Active | button::Status::Disabled => palette.primary.base.color,
    };
    button::Style {
        text_color,
        ..button::Style::default()
    }
}

fn empty_state<'a>(folder_open: bool, version_copied: bool) -> Column<'a, Message> {
    let mut content = column![
        // The link to the About page is up here, not under the hints: in a
        // small window the end of this column is cut off, the top is not.
        column![
            text(crate::APP_NAME).size(14).style(text::secondary),
            version_line(version_copied),
            button(text(about::TITLE).size(12))
                .padding(0)
                .style(link_style)
                .on_press(Message::ShowAbout),
        ]
        .spacing(2)
        .align_x(Center),
        text(NO_DOCUMENT).size(28),
        row![
            button(text(NEW).size(18))
                .padding([8, 20])
                .on_press(Message::New),
            button(text(OPEN).size(18))
                .padding([8, 20])
                .on_press(Message::Open),
            button(text(OPEN_FOLDER).size(18))
                .padding([8, 20])
                .on_press(Message::OpenFolder),
        ]
        .spacing(12),
    ];
    if folder_open {
        content = content.push(text(PICK_FROM_SIDEBAR).style(text::secondary));
    }
    content
        .push(space().height(4))
        .push(text(OPEN_HINT).style(text::secondary).align_x(Center))
        .push(text(OPEN_EXAMPLE).font(Font::MONOSPACE))
        .spacing(12)
        .align_x(Center)
}

fn placeholder(document: &Document) -> Column<'_, Message> {
    column![
        text(document.display_name()).size(28),
        text(document.kind().label()),
        text(document.path().display().to_string()).font(Font::MONOSPACE),
        text(UNSUPPORTED_HINT).style(text::secondary),
    ]
    .spacing(12)
    .align_x(Center)
}

/// A short document that shows off the preview, for the README
/// screenshot.
#[cfg(test)]
pub(crate) const SAMPLE: &str = "# Field notes\n\nMahku Docs shows **Markdown** with a *live* preview.\n\n\
    ## To do\n\n- [x] Draft the outline\n- [ ] Add ~~old~~ new figures\n\n\
    | Site | Samples |\n|------|--------:|\n| North | 12 |\n| South | 9 |\n\n\
    ```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n\n\
    > Saved byte for byte. See [the docs](https://example.org).\n";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Options;
    use crate::preview::plain_text;
    use crate::test_support::{Harness, app_with, app_with_state, send};
    use iced_test::{selector, simulator};
    use std::fs;
    use std::path::Path;

    fn app(file: Option<&str>) -> App {
        app_with(&Options {
            fullscreen: false,
            file: file.map(Into::into),
        })
        .0
    }

    fn markdown_app(contents: &str) -> (App, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.md");
        fs::write(&path, contents).unwrap();
        let app = app_with(&Options {
            fullscreen: false,
            file: Some(path),
        })
        .0;
        (app, dir)
    }

    /// Clicks the text `label` and returns the messages produced.
    fn click(app: &App, label: &str) -> Vec<Message> {
        let mut ui = simulator(app.view());
        let _ = ui.click(label).unwrap_or_else(|_| panic!("no {label:?}"));
        ui.into_messages().collect()
    }

    #[test]
    fn empty_state_explains_how_to_open_a_file() {
        let app = app(None);
        let mut ui = simulator(app.view());

        let version = crate::cli::version();
        for expected in [
            NO_DOCUMENT,
            "Mahku Docs",
            version.as_str(),
            OPEN_HINT,
            OPEN_EXAMPLE,
            KEYS_HINT,
            NEW,
            OPEN,
            CLOSE,
            "Save",
            "Save As",
        ] {
            assert!(ui.find(expected).is_ok(), "missing {expected:?}");
        }
        // The hint names the key the shortcuts use on this platform.
        let command = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        for key in ["+N", "+O", "+Shift+O"] {
            assert!(OPEN_HINT.contains(&format!("{command}{key}")), "{key}");
        }
        for absent in [UNSUPPORTED_HINT, "Split", MODIFIED] {
            assert!(ui.find(absent).is_err(), "unexpected {absent:?}");
        }
    }

    #[test]
    fn toolbar_buttons_send_file_commands() {
        let app = app(None);
        assert_eq!(click(&app, "New"), vec![Message::New]);
        assert_eq!(click(&app, "Open"), vec![Message::Open]);
        // Nothing to save or close on the empty screen.
        assert_eq!(click(&app, "Save"), vec![]);
        assert_eq!(click(&app, "Save As"), vec![]);
        assert_eq!(click(&app, CLOSE), vec![]);
    }

    #[test]
    fn the_empty_screen_has_its_own_new_and_open_buttons() {
        assert_eq!(NO_DOCUMENT, "No document is currently loaded");
        // The body alone, without the toolbar's buttons of the same name.
        for (label, message) in [
            (NEW, Message::New),
            (OPEN, Message::Open),
            (OPEN_FOLDER, Message::OpenFolder),
        ] {
            let mut ui = simulator(empty_state(false, false));
            assert!(ui.find(NO_DOCUMENT).is_ok());
            let _ = ui.click(label).unwrap_or_else(|_| panic!("no {label:?}"));
            assert_eq!(ui.into_messages().collect::<Vec<_>>(), vec![message]);
        }
    }

    #[test]
    fn the_empty_screen_links_to_the_about_page() {
        let mut ui = simulator(empty_state(false, false));
        let _ = ui.click(about::TITLE).expect("the link");
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            vec![Message::ShowAbout]
        );
    }

    #[test]
    fn the_about_page_has_the_toolbar_with_close() {
        let mut app = app(None);
        let _ = send(&mut app, Message::ShowAbout);
        let mut ui = simulator(app.view());
        for expected in [
            about::TITLE,
            about::BACK,
            NEW,
            OPEN,
            CLOSE,
            "Save",
            "Save As",
        ] {
            assert!(ui.find(expected).is_ok(), "missing {expected:?}");
        }
        assert!(ui.find(NO_DOCUMENT).is_err());
        drop(ui);
        // Close leaves the page; there is nothing to save.
        assert_eq!(click(&app, CLOSE), vec![Message::CloseDocument]);
        assert_eq!(click(&app, about::BACK), vec![Message::CloseAbout]);
        assert_eq!(click(&app, "Save"), vec![]);
        assert_eq!(click(&app, "Save As"), vec![]);
    }

    #[test]
    fn links_are_in_the_accent_color_and_stronger_under_the_pointer() {
        let theme = Theme::Light;
        let palette = theme.extended_palette();
        let color = |status| link_style(&theme, status).text_color;
        for status in [button::Status::Active, button::Status::Disabled] {
            assert_eq!(color(status), palette.primary.base.color);
        }
        for status in [button::Status::Hovered, button::Status::Pressed] {
            assert_eq!(color(status), palette.primary.strong.color);
        }
        assert_ne!(palette.primary.base.color, palette.primary.strong.color);
        assert!(
            link_style(&theme, button::Status::Hovered)
                .background
                .is_none()
        );
    }

    #[test]
    fn clicking_the_version_line_asks_to_copy_it() {
        let app = app(None);
        assert_eq!(
            click(&app, crate::cli::version().as_str()),
            vec![Message::CopyVersion]
        );
    }

    #[test]
    fn clicking_the_version_line_copies_exactly_what_it_shows() {
        let version = crate::cli::version();
        let mut ui = Harness::new(app(None));
        assert!(ui.find(version.as_str()).is_some());

        let _ = ui.click(version.as_str());

        assert_eq!(ui.sent, vec![Message::CopyVersion]);
        assert_eq!(ui.clipboard, [version]);
        assert!(ui.find(VERSION_COPIED).is_some());
    }

    #[test]
    fn the_version_line_confirms_the_copy_until_it_expires() {
        let version = crate::cli::version();
        let mut app = app(None);
        let _ = send(&mut app, Message::CopyVersion);
        {
            let mut ui = simulator(app.view());
            assert!(ui.find(VERSION_COPIED).is_ok());
            assert!(ui.find(version.as_str()).is_err());
            // The headline and the buttons stay.
            assert!(ui.find(NO_DOCUMENT).is_ok());
        }

        let _ = send(&mut app, Message::VersionCopyExpired(1));
        let mut ui = simulator(app.view());
        assert!(ui.find(VERSION_COPIED).is_err());
        assert!(ui.find(version.as_str()).is_ok());
    }

    #[test]
    fn the_confirmation_takes_the_room_of_the_version_line() {
        let headline = |copied| {
            let mut ui = simulator(empty_state(false, copied));
            ui.find(NO_DOCUMENT).unwrap().bounds()
        };
        assert_eq!(headline(true), headline(false));
    }

    #[test]
    fn the_version_line_is_secondary_text_that_brightens_under_the_pointer() {
        let theme = Theme::Light;
        let palette = theme.extended_palette();
        let color = |status| version_style(&theme, status).text_color;
        for status in [button::Status::Active, button::Status::Disabled] {
            assert_eq!(color(status), palette.secondary.base.color);
        }
        for status in [button::Status::Hovered, button::Status::Pressed] {
            assert_eq!(color(status), palette.background.base.text);
        }
        assert!(
            version_style(&theme, button::Status::Hovered)
                .background
                .is_none()
        );
    }

    /// The tooltip is an overlay, which selectors do not reach, so this
    /// only checks that the pointer changes what is drawn (the brighter
    /// line and the tooltip). `MAHKU_SNAPSHOT_DIR=dir cargo test
    /// hovering_the_version` writes `dir/version-hover-tiny-skia.png` to
    /// look at.
    #[test]
    fn hovering_the_version_line_changes_what_is_drawn() {
        use iced::{Event, Point, mouse};

        let (dir, _temp) = crate::test_support::snapshot_dir();
        for name in ["version-rest", "version-hover"] {
            let _ = fs::remove_file(dir.join(format!("{name}-tiny-skia.png")));
        }
        let mut ui = simulator(empty_state(false, false));
        let line = ui.find(crate::cli::version().as_str()).unwrap().bounds();
        let rest = ui.snapshot(&Theme::Light).unwrap();
        assert!(rest.matches_image(dir.join("version-rest.png")).unwrap());

        ui.point_at(line.center());
        let _ = ui.simulate([Event::Mouse(mouse::Event::CursorMoved {
            position: Point::ORIGIN,
        })]);
        let hover = ui.snapshot(&Theme::Light).unwrap();
        assert!(hover.matches_image(dir.join("version-hover.png")).unwrap());
        assert!(
            !hover.matches_image(dir.join("version-rest.png")).unwrap(),
            "the hover cue is drawn"
        );
    }

    /// What is drawn with the pointer on `label` in `element`, compared
    /// with (or, first, written to) the snapshot `name`.
    fn hovered_matches(element: Element<'_, Message>, label: &str, name: &Path) -> bool {
        use iced::{Event, Point, mouse};

        let mut ui = simulator(element);
        let line = ui.find(label).unwrap().bounds();
        ui.point_at(line.center());
        let _ = ui.simulate([Event::Mouse(mouse::Event::CursorMoved {
            position: Point::ORIGIN,
        })]);
        let hover = ui.snapshot(&Theme::Light).unwrap();
        hover.matches_image(name).unwrap()
    }

    #[test]
    fn the_tooltip_hides_while_the_line_says_copied() {
        let (dir, _temp) = crate::test_support::snapshot_dir();
        for name in ["bare-copied", "bare-version"] {
            let _ = fs::remove_file(dir.join(format!("{name}-tiny-skia.png")));
        }
        let (copied, bare) = (dir.join("bare-copied.png"), dir.join("bare-version.png"));
        let version = crate::cli::version();

        // The confirmation under the pointer is the bare line: no tooltip.
        assert!(hovered_matches(
            version_button(VERSION_COPIED).into(),
            VERSION_COPIED,
            &copied
        ));
        assert!(hovered_matches(version_line(true), VERSION_COPIED, &copied));

        // The version under the pointer is more than the bare line: the
        // tooltip is drawn beside it.
        assert!(hovered_matches(
            version_button(version.as_str()).into(),
            version.as_str(),
            &bare
        ));
        assert!(!hovered_matches(
            version_line(false),
            version.as_str(),
            &bare
        ));
    }

    #[test]
    fn close_button_on_every_document_screen() {
        let (markdown, _dir) = markdown_app("text");
        for app in [markdown, app(Some("photo.png"))] {
            let mut ui = simulator(app.view());
            assert!(ui.find(NO_DOCUMENT).is_err());
            // The version is only on the empty screen and the About page.
            assert!(ui.find(crate::cli::version().as_str()).is_err());
            drop(ui);
            assert_eq!(click(&app, CLOSE), vec![Message::CloseDocument]);
        }
    }

    #[test]
    fn closing_from_the_button_shows_the_empty_screen() {
        let (mut app, _dir) = markdown_app("text");
        for message in click(&app, CLOSE) {
            let _ = send(&mut app, message);
        }
        let mut ui = simulator(app.view());
        assert!(ui.find(NO_DOCUMENT).is_ok());
        assert!(ui.find("notes.md").is_err());
        drop(ui);
        for message in click(&app, OPEN) {
            assert_eq!(message, Message::Open);
        }
    }

    #[test]
    fn markdown_split_view_shows_editor_preview_and_controls() {
        let (app, _dir) = markdown_app("# Notes\n");
        let mut ui = simulator(app.view());

        for expected in ["notes.md", "Split", "Editor", "Preview", "Save", "Save As"] {
            assert!(ui.find(expected).is_ok(), "missing {expected:?}");
        }
        assert!(ui.find(selector::id(EDITOR_ID)).is_ok());
        assert!(ui.find(MODIFIED).is_err(), "clean after open");
        assert!(ui.find(OPEN_HINT).is_err());
        drop(ui);

        assert_eq!(click(&app, "Save"), vec![Message::Save]);
        assert_eq!(click(&app, "Save As"), vec![Message::SaveAs]);
        assert_eq!(
            click(&app, "Preview"),
            vec![Message::SetViewMode(ViewMode::Preview)]
        );
    }

    #[test]
    fn typing_in_the_editor_updates_the_preview() {
        let (mut app, _dir) = markdown_app("");

        let messages: Vec<Message> = {
            let mut ui = simulator(app.view());
            let _ = ui.click(selector::id(EDITOR_ID)).expect("editor");
            let _ = ui.typewrite("# Hi there");
            ui.into_messages().collect()
        };
        assert!(messages.iter().any(|m| matches!(m, Message::Edit(_))));
        for message in messages {
            let _ = send(&mut app, message);
        }

        let doc = app.markdown().unwrap();
        assert_eq!(doc.text(), "# Hi there");
        assert_eq!(plain_text(doc.preview()), "Hi there");

        let mut ui = simulator(app.view());
        assert!(ui.find(MODIFIED).is_ok(), "dirty indicator after typing");
    }

    #[test]
    fn app_shortcuts_typed_in_the_editor_are_not_inserted() {
        use iced::keyboard::{self, Key, Modifiers};

        let (app, _dir) = markdown_app("");
        let mut ui = simulator(app.view());
        let _ = ui.click(selector::id(EDITOR_ID)).expect("editor");
        let _ = ui.simulate([iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character("s".into()),
            modified_key: Key::Character("s".into()),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::KeyS),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::COMMAND,
            text: Some("s".into()),
            repeat: false,
        })]);
        let edits: Vec<Message> = ui
            .into_messages()
            .filter(|m| matches!(m, Message::Edit(text_editor::Action::Edit(_))))
            .collect();
        assert!(edits.is_empty(), "{edits:?}");
    }

    #[test]
    fn ctrl_w_typed_in_the_editor_inserts_nothing_and_closes() {
        use iced::keyboard::{self, Key, Modifiers};

        let (mut app, _dir) = markdown_app("text");
        let ctrl_w = iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Character("w".into()),
            modified_key: Key::Character("w".into()),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::KeyW),
            location: keyboard::Location::Standard,
            modifiers: Modifiers::COMMAND,
            text: Some("w".into()),
            repeat: false,
        });
        let messages: Vec<Message> = {
            let mut ui = simulator(app.view());
            let _ = ui.click(selector::id(EDITOR_ID)).expect("editor");
            let _ = ui.simulate([ctrl_w.clone()]);
            ui.into_messages().collect()
        };
        let edits: Vec<&Message> = messages
            .iter()
            .filter(|m| matches!(m, Message::Edit(text_editor::Action::Edit(_))))
            .collect();
        assert!(edits.is_empty(), "{edits:?}");
        for message in messages {
            let _ = send(&mut app, message);
        }
        assert_eq!(app.markdown().unwrap().text(), "text");
        assert!(!app.is_dirty());

        // The editor captured the key; the shortcut still closes the document.
        let shortcut = shortcuts::from_event(
            ctrl_w,
            iced::event::Status::Captured,
            iced::window::Id::unique(),
        );
        assert_eq!(shortcut, Some(Message::CloseDocument));
        let _ = send(&mut app, Message::CloseDocument);
        assert!(matches!(app.screen(), Screen::Empty));
    }

    #[test]
    fn single_pane_modes() {
        let (mut app, _dir) = markdown_app("text");

        let _ = send(&mut app, Message::SetViewMode(ViewMode::Editor));
        let mut ui = simulator(app.view());
        assert!(ui.find(selector::id(EDITOR_ID)).is_ok());
        drop(ui);

        let _ = send(&mut app, Message::SetViewMode(ViewMode::Preview));
        let mut ui = simulator(app.view());
        assert!(ui.find(selector::id(EDITOR_ID)).is_err());
        assert!(ui.find("Preview").is_ok());
    }

    /// An app with `contents` loaded from `name` in a fresh temp dir.
    fn file_app(name: &str, contents: &str) -> (App, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        fs::write(&path, contents).unwrap();
        let app = app_with(&Options {
            fullscreen: false,
            file: Some(path),
        })
        .0;
        (app, dir)
    }

    #[test]
    fn plain_text_shows_the_editor_without_a_preview() {
        for name in ["notes.txt", "SERVER.LOG", "LICENSE"] {
            let (mut app, _dir) = file_app(name, "# Not a heading\n");
            // Whatever the view mode, there is the editor and nothing else.
            for mode in ViewMode::ALL {
                let _ = send(&mut app, Message::SetViewMode(mode));
                let mut ui = simulator(app.view());
                assert!(ui.find(selector::id(EDITOR_ID)).is_ok(), "{name} {mode:?}");
                for expected in [name, "Save", "Save As", CLOSE] {
                    assert!(ui.find(expected).is_ok(), "{name}: missing {expected:?}");
                }
                // No view-mode buttons, no rendered heading, no placeholder.
                for absent in [
                    "Split",
                    "Editor",
                    "Preview",
                    "Not a heading",
                    MODIFIED,
                    UNSUPPORTED_HINT,
                    NO_DOCUMENT,
                ] {
                    assert!(ui.find(absent).is_err(), "{name}: unexpected {absent:?}");
                }
            }
            assert_eq!(click(&app, "Save"), vec![Message::Save]);
            assert_eq!(click(&app, "Save As"), vec![Message::SaveAs]);
            assert_eq!(click(&app, CLOSE), vec![Message::CloseDocument]);
        }
    }

    #[test]
    fn typing_in_a_plain_text_document_marks_it_modified() {
        let (mut app, _dir) = file_app("notes.txt", "");
        let messages: Vec<Message> = {
            let mut ui = simulator(app.view());
            let _ = ui.click(selector::id(EDITOR_ID)).expect("editor");
            let _ = ui.typewrite("# Hi there");
            ui.into_messages().collect()
        };
        for message in messages {
            let _ = send(&mut app, message);
        }

        let doc = app.markdown().unwrap();
        assert_eq!(doc.text(), "# Hi there");
        assert!(doc.preview().is_empty());
        let mut ui = simulator(app.view());
        assert!(ui.find(MODIFIED).is_ok(), "dirty indicator after typing");
        assert!(ui.find("Hi there").is_err(), "nothing is rendered");
    }

    #[test]
    fn the_empty_editor_says_what_to_type() {
        let (markdown, _dir) = markdown_app("");
        assert_eq!(
            editor_placeholder(markdown.markdown().unwrap()),
            EDITOR_PLACEHOLDER
        );
        let (text, _dir) = file_app("notes.txt", "");
        assert_eq!(
            editor_placeholder(text.markdown().unwrap()),
            TEXT_PLACEHOLDER
        );
        assert_ne!(EDITOR_PLACEHOLDER, TEXT_PLACEHOLDER);
    }

    #[test]
    fn rich_preview_builds() {
        let (app, _dir) = markdown_app(
            "# T\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n- [x] done\n\n```rust\nfn x() {}\n```\n\n[link](https://iced.rs) ~~old~~\n\n    indented\n",
        );
        let mut ui = simulator(app.view());
        assert!(ui.find("notes.md").is_ok());
    }

    #[test]
    fn unsaved_changes_prompt() {
        let (mut app, _dir) = markdown_app("text");
        let _ = send(
            &mut app,
            Message::Edit(text_editor::Action::Edit(text_editor::Edit::Insert('!'))),
        );
        let _ = send(&mut app, Message::CloseRequested);

        let expected = "Save changes to notes.md before closing?";
        assert_eq!(prompt_text(&app, &PendingAction::Quit), expected);
        let mut ui = simulator(app.view());
        assert!(ui.find(expected).is_ok());
        drop(ui);

        assert_eq!(click(&app, SAVE_CHANGES), vec![Message::SaveAndContinue]);
        assert_eq!(
            click(&app, DISCARD_CHANGES),
            vec![Message::DiscardAndContinue]
        );
        assert_eq!(click(&app, CANCEL), vec![Message::CancelPending]);
    }

    #[test]
    fn closing_prompt_names_the_document() {
        let (app, _dir) = markdown_app("text");
        assert_eq!(
            prompt_text(&app, &PendingAction::Close),
            "Save changes to notes.md before closing it?"
        );
    }

    #[test]
    fn prompt_text_without_a_document() {
        let app = app(None);
        assert_eq!(
            prompt_text(&app, &PendingAction::New),
            "Save changes to the document before starting a new document?"
        );
    }

    #[test]
    fn error_banner() {
        let app = app(Some(Path::new("/definitely/not/here.md").to_str().unwrap()));
        let error = app.error().expect("error").to_owned();
        let mut ui = simulator(app.view());
        assert!(ui.find(error.as_str()).is_ok());
        drop(ui);
        assert_eq!(click(&app, DISMISS), vec![Message::DismissError]);
    }

    #[test]
    fn unsupported_placeholder() {
        let app = app(Some("photo.png"));
        let mut ui = simulator(app.view());

        assert!(ui.find("photo.png").is_ok());
        assert!(ui.find("Unsupported file type").is_ok());
        assert!(ui.find(UNSUPPORTED_HINT).is_ok());
    }

    /// A state dir whose stored edits of `notes.md` ("base" plus "!") are
    /// followed by `change` to the file on disk.
    fn conflicted(change: impl FnOnce(&Path)) -> (App, tempfile::TempDir, tempfile::TempDir) {
        let (state, docs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let path = docs.path().join("notes.md");
        fs::write(&path, "base").unwrap();
        let (mut app, _) = app_with_state(
            &Options {
                fullscreen: false,
                file: Some(path.clone()),
            },
            state.path(),
        );
        let _ = send(
            &mut app,
            Message::Edit(text_editor::Action::Edit(text_editor::Edit::Insert('!'))),
        );
        assert!(send(&mut app, Message::CloseRequested));
        drop(app);
        change(&path);
        let (app, _) = app_with_state(&Options::default(), state.path());
        (app, state, docs)
    }

    #[test]
    fn conflict_bar_offers_both_versions() {
        let (app, _state, _docs) = conflicted(|path| fs::write(path, "theirs").unwrap());
        let expected = conflict_text("notes.md", &Conflict::Changed);
        let mut ui = simulator(app.view());
        assert!(ui.find(expected.as_str()).is_ok());
        drop(ui);
        assert_eq!(click(&app, KEEP_EDITS), vec![Message::KeepMyEdits]);
        assert_eq!(click(&app, LOAD_DISK), vec![Message::LoadDiskVersion]);
    }

    #[test]
    fn conflict_bar_for_a_missing_file_only_keeps() {
        let (app, _state, _docs) = conflicted(|path| fs::remove_file(path).unwrap());
        let expected = conflict_text("notes.md", &Conflict::Missing);
        let mut ui = simulator(app.view());
        assert!(ui.find(expected.as_str()).is_ok());
        assert!(ui.find(KEEP_EDITS).is_ok());
        assert!(ui.find(LOAD_DISK).is_err());
    }

    #[test]
    fn conflict_texts() {
        assert_eq!(
            conflict_text("a.md", &Conflict::Changed),
            "a.md changed on disk after your unsaved edits were kept. Showing your edits."
        );
        assert!(conflict_text("a.md", &Conflict::Missing).starts_with("a.md no longer exists"));
        let unreadable = Conflict::Unreadable(crate::file_io::FileError::PermissionDenied);
        assert_eq!(
            conflict_text("a.md", &unreadable),
            "a.md could not be read from disk (permission denied). Showing your unsaved edits."
        );
    }

    #[test]
    fn parked_bar_offers_restore_and_discard() {
        let state = tempfile::tempdir().unwrap();
        let (mut app, _) = app_with_state(&Options::default(), state.path());
        let _ = send(&mut app, Message::New);
        let _ = send(
            &mut app,
            Message::Edit(text_editor::Action::Edit(text_editor::Edit::Insert('x'))),
        );
        assert!(send(&mut app, Message::CloseRequested));
        drop(app);

        let (app, _) = app_with_state(
            &Options {
                fullscreen: false,
                file: Some("photo.png".into()),
            },
            state.path(),
        );
        let parked = app.parked().expect("parked");
        let expected = parked_text(parked);
        assert!(expected.starts_with("Unsaved changes to Untitled from your last session"));
        let mut ui = simulator(app.view());
        assert!(ui.find(expected.as_str()).is_ok());
        drop(ui);
        assert_eq!(click(&app, RESTORE_PARKED), vec![Message::RestoreParked]);
        assert_eq!(click(&app, DISCARD_PARKED), vec![Message::DiscardParked]);
    }

    #[test]
    fn notice_bar_can_be_hidden() {
        let state = tempfile::tempdir().unwrap();
        let (_first, _) = app_with_state(&Options::default(), state.path());
        let (second, _) = app_with_state(&Options::default(), state.path());
        let mut ui = simulator(second.view());
        assert!(ui.find(SECOND_INSTANCE).is_ok());
        drop(ui);
        assert_eq!(click(&second, HIDE), vec![Message::DismissNotice]);
    }

    /// `MAHKU_SNAPSHOT_DIR=dir cargo test snapshot_of_the_markdown` writes
    /// `dir/markdown-tiny-skia.png`, the README's Markdown screenshot.
    #[test]
    fn snapshot_of_the_markdown_split_view() {
        let (app, _dir) = markdown_app(SAMPLE);
        let (dir, _temp) = crate::test_support::snapshot_dir();
        let _ = fs::remove_file(dir.join("markdown-tiny-skia.png"));
        assert!(plain_text(app.markdown().unwrap().preview()).starts_with("Field notes\n"));
        let mut ui = simulator(app.view());
        let snapshot = ui.snapshot(&Theme::Light).unwrap();
        assert!(snapshot.matches_image(dir.join("markdown.png")).unwrap());
        assert!(dir.join("markdown-tiny-skia.png").exists());
    }

    /// `MAHKU_SNAPSHOT_DIR=dir cargo test snapshot_of_the_empty` writes
    /// `dir/empty-tiny-skia.png`, the empty screen.
    #[test]
    fn snapshot_of_the_empty_screen() {
        let app = app(None);
        let (dir, _temp) = crate::test_support::snapshot_dir();
        let _ = fs::remove_file(dir.join("empty-tiny-skia.png"));
        let mut ui = simulator(app.view());
        let snapshot = ui.snapshot(&Theme::Light).unwrap();
        assert!(snapshot.matches_image(dir.join("empty.png")).unwrap());
        assert!(dir.join("empty-tiny-skia.png").exists());
    }

    #[test]
    fn view_emits_no_messages_on_its_own() {
        let app = app(None);
        let mut ui = simulator(app.view());
        let _ = ui.click("Mahku Docs");
        assert_eq!(ui.into_messages().count(), 0);
    }
}
