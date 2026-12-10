//! The application: state, messages, update, view and subscription.
//!
//! This follows iced's Elm-style architecture. [`App::update`] does not
//! perform side effects itself: anything that touches the outside world (the
//! window, later the file system) is returned as an iced [`Task`] for the
//! runtime to execute, which keeps the logic unit-testable.

use iced::window::Mode;
use iced::{Element, Subscription, Task, event};

use crate::cli::Options;
use crate::document::Document;
use crate::{shortcuts, view, window_mode};

/// Everything that can happen in the application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    /// Switch between windowed and fullscreen (F11).
    ToggleFullscreen,
    /// Leave fullscreen if the window is fullscreen (Esc).
    ExitFullscreen,
    /// The window mode was changed to the given mode.
    WindowModeChanged(Mode),
}

/// The application state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    document: Option<Document>,
    fullscreen: bool,
}

impl App {
    /// Creates the initial state from the command-line options.
    #[must_use]
    pub fn new(options: &Options) -> Self {
        Self {
            document: options.file.clone().map(Document::new),
            fullscreen: options.fullscreen,
        }
    }

    /// The document requested on the command line, if any.
    #[must_use]
    pub fn document(&self) -> Option<&Document> {
        self.document.as_ref()
    }

    /// Whether the window is (as far as the app knows) fullscreen.
    #[must_use]
    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen
    }

    /// The window title.
    #[must_use]
    pub fn title(&self) -> String {
        match &self.document {
            Some(document) => format!("{} - {}", document.display_name(), crate::APP_NAME),
            None => crate::APP_NAME.to_owned(),
        }
    }

    /// Applies a message to the state and returns any follow-up work.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "iced's update signature takes the message by value"
    )]
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleFullscreen => window_mode::toggle(),
            Message::ExitFullscreen => window_mode::exit_fullscreen(),
            Message::WindowModeChanged(mode) => {
                self.fullscreen = mode == Mode::Fullscreen;
                Task::none()
            }
        }
    }

    /// Renders the state.
    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        view::view(self)
    }

    /// Listens for events from outside the widget tree (keyboard shortcuts).
    pub fn subscription(&self) -> Subscription<Message> {
        event::listen_with(shortcuts::from_event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::DocumentKind;
    use crate::test_support::{FakeWindow, TaskRun, drive};
    use std::path::Path;

    fn options(fullscreen: bool, file: Option<&str>) -> Options {
        Options {
            fullscreen,
            file: file.map(Into::into),
        }
    }

    #[test]
    fn starts_windowed_with_no_document_by_default() {
        let app = App::new(&Options::default());
        assert!(!app.is_fullscreen());
        assert!(app.document().is_none());
        assert_eq!(app.title(), "Mahku Docs");
    }

    #[test]
    fn fullscreen_option_starts_fullscreen() {
        assert!(App::new(&options(true, None)).is_fullscreen());
    }

    #[test]
    fn file_option_is_classified() {
        let app = App::new(&options(false, Some("/home/me/notes.md")));
        let document = app.document().expect("document");
        assert_eq!(document.path(), Path::new("/home/me/notes.md"));
        assert_eq!(document.kind(), DocumentKind::Markdown);
        assert_eq!(app.title(), "notes.md - Mahku Docs");
    }

    #[test]
    fn toggle_fullscreen_returns_a_window_task_and_leaves_state_alone() {
        let mut app = App::new(&Options::default());
        let window = FakeWindow::new(Mode::Windowed);

        let run = drive(app.update(Message::ToggleFullscreen), Some(&window));

        assert!(
            !app.is_fullscreen(),
            "state changes only when the mode is applied"
        );
        assert_eq!(run.set_modes, vec![(window.id, Mode::Fullscreen)]);
        for message in run.messages {
            let _ = app.update(message);
        }
        assert!(app.is_fullscreen());
    }

    #[test]
    fn exit_fullscreen_round_trip() {
        let mut app = App::new(&options(true, None));
        let window = FakeWindow::new(Mode::Fullscreen);

        let run = drive(app.update(Message::ExitFullscreen), Some(&window));

        assert_eq!(run.set_modes, vec![(window.id, Mode::Windowed)]);
        for message in run.messages {
            let _ = app.update(message);
        }
        assert!(!app.is_fullscreen());
    }

    #[test]
    fn window_mode_changed_updates_state_without_further_work() {
        let mut app = App::new(&Options::default());

        let run = drive(
            app.update(Message::WindowModeChanged(Mode::Fullscreen)),
            None,
        );
        assert!(app.is_fullscreen());
        assert_eq!(run, TaskRun::default());

        let _ = app.update(Message::WindowModeChanged(Mode::Hidden));
        assert!(!app.is_fullscreen());
    }

    #[test]
    fn subscription_and_view_build() {
        let app = App::new(&Options::default());
        let _subscription = app.subscription();
        let _element = app.view();
    }
}
