//! Tasks that switch the main window between windowed and fullscreen.
//!
//! Each task asks the runtime for the window's current mode before changing
//! it, so the app never acts on a stale copy of the window state (for example
//! after the compositor changed the mode on its own). Once a mode is applied,
//! the task reports it back with [`Message::WindowModeChanged`].

use iced::Task;
use iced::window::{self, Mode};

use crate::app::Message;

/// The mode that toggling fullscreen moves to from `current`.
#[must_use]
pub fn toggled(current: Mode) -> Mode {
    match current {
        Mode::Fullscreen => Mode::Windowed,
        Mode::Windowed | Mode::Hidden => Mode::Fullscreen,
    }
}

/// Toggles the main window between windowed and fullscreen.
pub fn toggle() -> Task<Message> {
    with_current_mode(|id, current| apply(id, toggled(current)))
}

/// Leaves fullscreen; does nothing if the window is not fullscreen.
pub fn exit_fullscreen() -> Task<Message> {
    with_current_mode(|id, current| {
        if current == Mode::Fullscreen {
            apply(id, Mode::Windowed)
        } else {
            Task::none()
        }
    })
}

fn with_current_mode(
    f: impl Fn(window::Id, Mode) -> Task<Message> + Clone + Send + 'static,
) -> Task<Message> {
    window::latest().and_then(move |id| {
        let f = f.clone();
        window::mode(id).then(move |current| f(id, current))
    })
}

fn apply(id: window::Id, mode: Mode) -> Task<Message> {
    window::set_mode(id, mode).chain(Task::done(Message::WindowModeChanged(mode)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeWindow, TaskRun, drive};

    #[test]
    fn toggled_flips_between_windowed_and_fullscreen() {
        assert_eq!(toggled(Mode::Windowed), Mode::Fullscreen);
        assert_eq!(toggled(Mode::Fullscreen), Mode::Windowed);
        assert_eq!(toggled(Mode::Hidden), Mode::Fullscreen);
    }

    #[test]
    fn toggle_from_windowed_enters_fullscreen() {
        let window = FakeWindow::new(Mode::Windowed);
        let run = drive(toggle(), Some(&window));
        assert_eq!(run.set_modes, vec![(window.id, Mode::Fullscreen)]);
        assert_eq!(
            run.messages,
            vec![Message::WindowModeChanged(Mode::Fullscreen)]
        );
    }

    #[test]
    fn toggle_from_fullscreen_returns_to_windowed() {
        let window = FakeWindow::new(Mode::Fullscreen);
        let run = drive(toggle(), Some(&window));
        assert_eq!(run.set_modes, vec![(window.id, Mode::Windowed)]);
        assert_eq!(
            run.messages,
            vec![Message::WindowModeChanged(Mode::Windowed)]
        );
    }

    #[test]
    fn exit_fullscreen_from_fullscreen() {
        let window = FakeWindow::new(Mode::Fullscreen);
        let run = drive(exit_fullscreen(), Some(&window));
        assert_eq!(run.set_modes, vec![(window.id, Mode::Windowed)]);
        assert_eq!(
            run.messages,
            vec![Message::WindowModeChanged(Mode::Windowed)]
        );
    }

    #[test]
    fn exit_fullscreen_when_windowed_does_nothing() {
        let window = FakeWindow::new(Mode::Windowed);
        let run = drive(exit_fullscreen(), Some(&window));
        assert_eq!(run, TaskRun::default());
    }

    #[test]
    fn no_window_means_no_mode_change() {
        let run = drive(toggle(), None);
        assert_eq!(run, TaskRun::default());
    }
}
