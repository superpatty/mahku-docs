//! Global keyboard shortcuts.
//!
//! - F11 toggles fullscreen, even when a widget (such as a future text editor)
//!   has focus and consumed the key event.
//! - Esc leaves fullscreen, but only when no widget handled it, so a focused
//!   widget can use Esc for its own purposes first.
//!
//! Shortcuts with modifier keys held, and auto-repeated key presses, are
//! ignored so holding F11 does not flicker the window.

use iced::event::{self, Event};
use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::window;

use crate::app::Message;

/// Maps a runtime event to a shortcut message, if it is one.
///
/// The signature matches [`iced::event::listen_with`].
#[must_use]
#[allow(
    clippy::needless_pass_by_value,
    reason = "signature fixed by `listen_with`"
)]
pub fn from_event(event: Event, status: event::Status, _window: window::Id) -> Option<Message> {
    match event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            modifiers,
            repeat: false,
            ..
        }) => from_key(&key, modifiers, status),
        _ => None,
    }
}

/// Maps a key press to a shortcut message, if it is one.
#[must_use]
pub fn from_key(key: &Key, modifiers: Modifiers, status: event::Status) -> Option<Message> {
    if !modifiers.is_empty() {
        return None;
    }

    match key {
        Key::Named(Named::F11) => Some(Message::ToggleFullscreen),
        Key::Named(Named::Escape) if status == event::Status::Ignored => {
            Some(Message::ExitFullscreen)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::event::Status::{Captured, Ignored};
    use iced::keyboard::{Location, key::Physical};

    fn press(key: Key, modifiers: Modifiers, repeat: bool) -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Unidentified(keyboard::key::NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat,
        })
    }

    fn shortcut(event: Event, status: event::Status) -> Option<Message> {
        from_event(event, status, window::Id::unique())
    }

    const F11: Key = Key::Named(Named::F11);
    const ESC: Key = Key::Named(Named::Escape);

    #[test]
    fn f11_toggles_fullscreen_even_when_captured() {
        let event = press(F11, Modifiers::empty(), false);
        assert_eq!(
            shortcut(event.clone(), Ignored),
            Some(Message::ToggleFullscreen)
        );
        assert_eq!(shortcut(event, Captured), Some(Message::ToggleFullscreen));
    }

    #[test]
    fn escape_exits_fullscreen_only_when_not_captured() {
        let event = press(ESC, Modifiers::empty(), false);
        assert_eq!(
            shortcut(event.clone(), Ignored),
            Some(Message::ExitFullscreen)
        );
        assert_eq!(shortcut(event, Captured), None);
    }

    #[test]
    fn repeats_and_modifiers_are_ignored() {
        assert_eq!(
            shortcut(press(F11, Modifiers::empty(), true), Ignored),
            None
        );
        assert_eq!(shortcut(press(F11, Modifiers::SHIFT, false), Ignored), None);
        assert_eq!(shortcut(press(ESC, Modifiers::CTRL, false), Ignored), None);
    }

    #[test]
    fn other_keys_and_events_are_ignored() {
        let a = Key::Character("a".into());
        assert_eq!(shortcut(press(a, Modifiers::empty(), false), Ignored), None);
        assert_eq!(
            shortcut(
                press(Key::Named(Named::F10), Modifiers::empty(), false),
                Ignored
            ),
            None
        );

        let released = Event::Keyboard(keyboard::Event::KeyReleased {
            key: F11,
            modified_key: F11,
            physical_key: Physical::Unidentified(keyboard::key::NativeCode::Unidentified),
            location: Location::Standard,
            modifiers: Modifiers::empty(),
        });
        assert_eq!(shortcut(released, Ignored), None);
        assert_eq!(
            shortcut(Event::Window(window::Event::Focused), Ignored),
            None
        );
    }
}
