//! Rendering of the application state.
//!
//! For now there are two screens: an empty state when no document was given,
//! and a placeholder that names the requested document and its kind. The
//! Markdown split view and the PDF viewer replace the placeholder in later
//! releases.

use iced::widget::{Column, column, container, text};
use iced::{Center, Element, Fill, Font};

use crate::app::{App, Message};
use crate::document::{Document, DocumentKind};

/// Text shown in the empty state to explain how to open a file.
pub const OPEN_HINT: &str = "Open a Markdown or PDF file from the command line:";

/// Example command shown under [`OPEN_HINT`].
pub const OPEN_EXAMPLE: &str = "mahku path/to/notes.md";

/// Keyboard help shown on every screen.
pub const KEYS_HINT: &str = "F11 toggles fullscreen. Esc leaves fullscreen.";

/// Shown under a supported document until its viewer exists.
pub const NOT_YET_LOADED: &str = "Viewing this document is not implemented yet.";

/// Shown under a file of an unsupported type.
pub const UNSUPPORTED_HINT: &str = "Mahku Docs opens Markdown (.md) and PDF (.pdf) files.";

/// Renders the whole window.
#[must_use]
pub fn view(app: &App) -> Element<'_, Message> {
    let content = match app.document() {
        Some(document) => placeholder(document),
        None => empty_state(),
    };

    container(content.push(text(KEYS_HINT).size(14).style(text::secondary)))
        .padding(24)
        .center(Fill)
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
    use iced_test::simulator;

    fn app(file: Option<&str>) -> App {
        App::new(&Options {
            fullscreen: false,
            file: file.map(Into::into),
        })
    }

    #[test]
    fn empty_state_explains_how_to_open_a_file() {
        let app = app(None);
        let mut ui = simulator(app.view());

        for expected in ["Mahku Docs", OPEN_HINT, OPEN_EXAMPLE, KEYS_HINT] {
            assert!(ui.find(expected).is_ok(), "missing {expected:?}");
        }
        assert!(ui.find(NOT_YET_LOADED).is_err());
    }

    #[test]
    fn markdown_placeholder() {
        let app = app(Some("docs/notes.md"));
        let mut ui = simulator(app.view());

        for expected in [
            "notes.md",
            "Markdown",
            "docs/notes.md",
            NOT_YET_LOADED,
            KEYS_HINT,
        ] {
            assert!(ui.find(expected).is_ok(), "missing {expected:?}");
        }
        assert!(ui.find(OPEN_HINT).is_err());
    }

    #[test]
    fn pdf_placeholder() {
        let app = app(Some("paper.pdf"));
        let mut ui = simulator(app.view());

        assert!(ui.find("PDF").is_ok());
        assert!(ui.find(NOT_YET_LOADED).is_ok());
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
