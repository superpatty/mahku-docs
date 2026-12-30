//! Mahku Docs: a native desktop document viewer.
//!
//! Markdown documents open in a split view (editor and live preview); PDF
//! documents open in a read-only viewer rendered with PDFium. The `mahku`
//! binary is a thin launcher around [`cli::parse`] and [`application`];
//! everything else lives here so it can be tested without a display.

pub mod about;
pub mod activation;
pub mod app;
pub mod cli;
pub mod document;
pub mod file_io;
pub mod folder;
pub mod history;
pub mod icon;
pub mod markdown_doc;
pub mod pdf_doc;
pub mod pdf_engine;
pub mod pdf_view;
pub mod pdfium_engine;
pub mod platform;
pub mod preview;
pub mod session;
pub mod settled;
pub mod shortcuts;
pub mod sidebar;
pub mod version;
pub mod view;
pub mod watcher;
pub mod window_mode;
pub mod workspace;

#[cfg(test)]
mod test_support;

use iced::window;
use iced::{Program, Size, Task};

use crate::app::{App, Message};
use crate::cli::Options;

/// The human-readable application name.
pub const APP_NAME: &str = "Mahku Docs";

/// The application id. On Linux this is the Wayland app id / X11 class,
/// which should match the basename of the `.desktop` file.
pub const APP_ID: &str = "mahku-docs";

/// The default window size in logical pixels.
pub const DEFAULT_WINDOW_SIZE: Size = Size::new(1200.0, 800.0);

/// The smallest window size in logical pixels.
pub const MIN_WINDOW_SIZE: Size = Size::new(480.0, 320.0);

/// Builds the iced application for the given options, ready to `run()`.
///
/// Building does not open a window; only `run()` does. The launcher's
/// activation token is read from the environment here, once
/// ([`activation::token_from_env`]); the first boot activates the main window
/// with it.
pub fn application(
    options: Options,
) -> iced::Application<impl Program<State = App, Message = Message, Theme = iced::Theme>> {
    let window = window_settings(&options);
    let token = activation::token_from_env();

    let boot = move || {
        let (app, task) = App::new(&options);
        let activate = activation::startup_task(token.clone());
        (app, Task::batch([activate, task]))
    };
    iced::application(boot, App::update, App::view)
        .title(App::title)
        .subscription(App::subscription)
        .window(window)
}

/// The main window's settings for the given options.
#[must_use]
pub fn window_settings(options: &Options) -> window::Settings {
    let mut settings = window::Settings {
        size: DEFAULT_WINDOW_SIZE,
        min_size: Some(MIN_WINDOW_SIZE),
        fullscreen: options.fullscreen,
        // Close requests reach `App::update`, which keeps unsaved work
        // (hot exit) or asks to save it.
        exit_on_close_request: false,
        // Shown by X11 window managers, Windows and the like. GNOME on
        // Wayland takes the icon from the desktop entry instead.
        icon: icon::window_icon(),
        ..window::Settings::default()
    };
    set_platform_specific(&mut settings);
    settings
}

#[cfg(target_os = "linux")]
fn set_platform_specific(settings: &mut window::Settings) {
    APP_ID.clone_into(&mut settings.platform_specific.application_id);
}

#[cfg(not(target_os = "linux"))]
fn set_platform_specific(_settings: &mut window::Settings) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeWindow, drive};
    use iced::window::Mode;
    use iced_test::simulator;

    fn options(fullscreen: bool, file: Option<&str>) -> Options {
        Options {
            fullscreen,
            file: file.map(Into::into),
        }
    }

    #[test]
    fn windowed_by_default() {
        let app = application(Options::default());
        let window = Program::window(&app).expect("main window");
        assert!(!window.fullscreen);
        assert_eq!(window.size, DEFAULT_WINDOW_SIZE);
        assert_eq!(window.min_size, Some(MIN_WINDOW_SIZE));

        assert!(!window.exit_on_close_request, "close requests are guarded");
        assert!(window.icon.is_some(), "the window has the app icon");

        // The task opens the hot-exit session; it is not run here.
        let (state, _task) = Program::boot(&app);
        assert!(!state.is_fullscreen());
    }

    #[test]
    fn fullscreen_option_starts_fullscreen() {
        let app = application(options(true, None));
        assert!(Program::window(&app).expect("main window").fullscreen);
        assert!(Program::boot(&app).0.is_fullscreen());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_app_id_is_set() {
        let settings = window_settings(&Options::default());
        assert_eq!(settings.platform_specific.application_id, APP_ID);
    }

    #[test]
    fn program_wires_title_update_view_and_subscription() {
        let app = application(options(false, Some("guide.pdf")));
        let (mut state, _) = Program::boot(&app);
        let id = window::Id::unique();

        assert_eq!(Program::title(&app, &state, id), "guide.pdf - Mahku Docs");

        let _subscription = Program::subscription(&app, &state);

        {
            let mut ui = simulator(Program::view(&app, &state, id));
            assert!(ui.find("guide.pdf").is_ok());
        }

        let fake = FakeWindow::new(Mode::Windowed);
        let run = drive(
            app.update(&mut state, Message::ToggleFullscreen),
            Some(&fake),
        );
        assert_eq!(run.set_modes, vec![(fake.id, Mode::Fullscreen)]);
        for message in run.messages {
            let _ = Program::update(&app, &mut state, message);
        }
        assert!(state.is_fullscreen());
    }
}
