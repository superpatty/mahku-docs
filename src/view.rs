//! Rendering of the application state.
//!
//! Every screen has a toolbar (file commands, and for Markdown the document
//! status and view-mode buttons), then the unsaved-changes prompt and the
//! error message when there is one, then the body:
//!
//! - no document: a welcome screen explaining how to open one;
//! - Markdown: editor and live preview, side by side with a draggable divider
//!   (a `pane_grid`), or either one alone;
//! - PDF or unsupported files: a placeholder naming the document.

use iced::widget::{
    Column, button, column, container, markdown, pane_grid, row, scrollable, space, text,
    text_editor,
};
use iced::{Center, Element, Fill, Font};

use crate::app::{App, Message, Pane, PendingAction, Screen, ViewMode};
use crate::document::{Document, DocumentKind};
use crate::markdown_doc::MarkdownDoc;
use crate::{preview, shortcuts};

/// Text shown in the empty state to explain how to open a file.
pub const OPEN_HINT: &str =
    "Press Ctrl+N for a new Markdown document or Ctrl+O to open a file, or from the command line:";

/// Example command shown under [`OPEN_HINT`].
pub const OPEN_EXAMPLE: &str = "mahku path/to/notes.md";

/// Keyboard help shown on the welcome and placeholder screens.
pub const KEYS_HINT: &str = "F11 toggles fullscreen. Esc leaves fullscreen.";

/// Shown under a supported document until its viewer exists.
pub const NOT_YET_LOADED: &str = "Viewing this document is not implemented yet.";

/// Shown under a file of an unsupported type.
pub const UNSUPPORTED_HINT: &str = "Mahku Docs opens Markdown (.md) and PDF (.pdf) files.";

/// Shown in the toolbar while the document has unsaved changes.
pub const MODIFIED: &str = "Modified";

/// Shown in the empty editor.
pub const EDITOR_PLACEHOLDER: &str = "Type Markdown here.";

/// The widget id of the Markdown editor.
pub const EDITOR_ID: &str = "markdown-editor";

/// Label of the prompt button that saves before continuing.
pub const SAVE_CHANGES: &str = "Save changes";

/// Label of the prompt button that discards changes and continues.
pub const DISCARD_CHANGES: &str = "Discard changes";

/// Label of the prompt button that cancels.
pub const CANCEL: &str = "Cancel";

/// Label of the button that hides the error message.
pub const DISMISS: &str = "Dismiss";

/// Renders the whole window.
#[must_use]
pub fn view(app: &App) -> Element<'_, Message> {
    let mut page = column![toolbar(app)];

    if let Some(action) = app.pending() {
        page = page.push(prompt(app, action));
    }
    if let Some(error) = app.error() {
        page = page.push(error_banner(error));
    }

    let body = match app.screen() {
        Screen::Empty => centered(empty_state()),
        Screen::Markdown(doc) => markdown_body(app, doc),
        Screen::Other(document) => centered(placeholder(document)),
    };

    page.push(body).into()
}

/// The `prompt` text for an action held by the unsaved-changes guard.
#[must_use]
pub fn prompt_text(app: &App, action: PendingAction) -> String {
    let name = app
        .markdown()
        .map_or_else(|| "the document".to_owned(), MarkdownDoc::display_name);
    format!("Save changes to {name} before {}?", action.description())
}

fn toolbar(app: &App) -> Element<'_, Message> {
    let doc = app.markdown();
    let can_save = doc.is_some();

    let mut bar = row![
        button("New").on_press(Message::New),
        button("Open").on_press(Message::Open),
        button("Save").on_press_maybe(can_save.then_some(Message::Save)),
        button("Save As").on_press_maybe(can_save.then_some(Message::SaveAs)),
    ]
    .spacing(6)
    .align_y(Center);

    if let Some(doc) = doc {
        bar = bar.push(space::horizontal());
        bar = bar.push(text(doc.display_name()).font(Font::MONOSPACE));
        if doc.is_dirty() {
            bar = bar.push(text(MODIFIED).style(text::warning));
        }
        bar = bar.push(space::horizontal());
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

    container(bar).padding([6, 8]).width(Fill).into()
}

fn prompt(app: &App, action: PendingAction) -> Element<'_, Message> {
    container(
        row![
            text(prompt_text(app, action)),
            space::horizontal(),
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

fn error_banner(error: &str) -> Element<'_, Message> {
    container(
        row![
            text(error),
            space::horizontal(),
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

fn centered(content: Column<'_, Message>) -> Element<'_, Message> {
    container(content.push(text(KEYS_HINT).size(14).style(text::secondary)))
        .padding(24)
        .center(Fill)
        .into()
}

fn markdown_body<'a>(app: &'a App, doc: &'a MarkdownDoc) -> Element<'a, Message> {
    match app.view_mode() {
        ViewMode::Split => pane_grid(app.panes(), |_pane, kind, _maximized| {
            pane_grid::Content::new(match kind {
                Pane::Editor => editor(doc),
                Pane::Preview => preview_pane(doc),
            })
        })
        .spacing(6)
        .on_resize(10, |event| Message::PaneResized(event.split, event.ratio))
        .into(),
        ViewMode::Editor => editor(doc),
        ViewMode::Preview => preview_pane(doc),
    }
}

fn editor(doc: &MarkdownDoc) -> Element<'_, Message> {
    text_editor(doc.content())
        .id(EDITOR_ID)
        .placeholder(EDITOR_PLACEHOLDER)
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

fn empty_state<'a>() -> Column<'a, Message> {
    column![
        text(crate::APP_NAME).size(36),
        text(OPEN_HINT),
        text(OPEN_EXAMPLE).font(Font::MONOSPACE),
    ]
    .spacing(12)
    .align_x(Center)
}

fn placeholder(document: &Document) -> Column<'_, Message> {
    let note = match document.kind() {
        DocumentKind::Markdown | DocumentKind::Pdf => NOT_YET_LOADED,
        DocumentKind::Unsupported => UNSUPPORTED_HINT,
    };

    column![
        text(document.display_name()).size(28),
        text(document.kind().label()),
        text(document.path().display().to_string()).font(Font::MONOSPACE),
        text(note).style(text::secondary),
    ]
    .spacing(12)
    .align_x(Center)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Options;
    use crate::preview::plain_text;
    use crate::test_support::{app_with, send};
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

        for expected in [
            "Mahku Docs",
            OPEN_HINT,
            OPEN_EXAMPLE,
            KEYS_HINT,
            "New",
            "Open",
            "Save",
            "Save As",
        ] {
            assert!(ui.find(expected).is_ok(), "missing {expected:?}");
        }
        for absent in [NOT_YET_LOADED, "Split", MODIFIED] {
            assert!(ui.find(absent).is_err(), "unexpected {absent:?}");
        }
    }

    #[test]
    fn toolbar_buttons_send_file_commands() {
        let app = app(None);
        assert_eq!(click(&app, "New"), vec![Message::New]);
        assert_eq!(click(&app, "Open"), vec![Message::Open]);
        // Nothing to save on the welcome screen.
        assert_eq!(click(&app, "Save"), vec![]);
        assert_eq!(click(&app, "Save As"), vec![]);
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
        assert_eq!(prompt_text(&app, PendingAction::Quit), expected);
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
    fn prompt_text_without_a_document() {
        let app = app(None);
        assert_eq!(
            prompt_text(&app, PendingAction::New),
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
    fn pdf_placeholder() {
        let app = app(Some("paper.pdf"));
        let mut ui = simulator(app.view());

        for expected in ["paper.pdf", "PDF", NOT_YET_LOADED, KEYS_HINT] {
            assert!(ui.find(expected).is_ok(), "missing {expected:?}");
        }
        assert!(ui.find("Split").is_err());
    }

    #[test]
    fn unsupported_placeholder() {
        let app = app(Some("photo.png"));
        let mut ui = simulator(app.view());

        assert!(ui.find("photo.png").is_ok());
        assert!(ui.find("Unsupported file type").is_ok());
        assert!(ui.find(UNSUPPORTED_HINT).is_ok());
        assert!(ui.find(NOT_YET_LOADED).is_err());
    }

    #[test]
    fn view_emits_no_messages_on_its_own() {
        let app = app(None);
        let mut ui = simulator(app.view());
        let _ = ui.click("Mahku Docs");
        assert_eq!(ui.into_messages().count(), 0);
    }
}
