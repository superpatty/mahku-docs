//! Global keyboard shortcuts.
//!
//! - F11 toggles fullscreen, even when a widget (such as the text editor) has
//!   focus and consumed the key event.
//! - Esc leaves fullscreen, but only when no widget handled it, so a focused
//!   widget can use Esc for its own purposes first. When the unsaved-changes
//!   prompt is showing, Esc cancels it instead (see `App::update`).
//! - Ctrl (Cmd on macOS) + N / O / S / Shift+S / E: new, open, save, save as,
//!   cycle the view mode. These work while the editor has focus: the editor's
//!   key binding ([`editor_binding`]) leaves them alone.
//! - A window close request becomes [`Message::CloseRequested`], so unsaved
//!   changes can be guarded.
//!
//! Auto-repeated key presses are ignored, so holding a key does not flicker
//! the window or open a dialog repeatedly.

use iced::event::{self, Event};
use iced::keyboard::{self, Key, Modifiers, key::Named, key::Physical};
use iced::widget::text_editor;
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
            physical_key,
            modifiers,
            repeat: false,
            ..
        }) => from_key(&key, physical_key, modifiers, status),
        Event::Window(window::Event::CloseRequested) => Some(Message::CloseRequested),
        _ => None,
    }
}

/// Maps a key press to a shortcut message, if it is one.
#[must_use]
pub fn from_key(
    key: &Key,
    physical_key: Physical,
    modifiers: Modifiers,
    status: event::Status,
) -> Option<Message> {
    if let Some(message) = command(key, physical_key, modifiers) {
        return Some(message);
    }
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

/// Maps Ctrl (Cmd on macOS) + letter commands to messages.
///
/// Letters are matched by their Latin equivalent, so the shortcuts also work
/// with non-Latin keyboard layouts.
#[must_use]
pub fn command(key: &Key, physical_key: Physical, modifiers: Modifiers) -> Option<Message> {
    if !modifiers.command() || modifiers.alt() {
        return None;
    }

    match (
        key.to_latin(physical_key)?.to_ascii_lowercase(),
        modifiers.shift(),
    ) {
        ('n', false) => Some(Message::New),
        ('o', false) => Some(Message::Open),
        ('s', false) => Some(Message::Save),
        ('s', true) => Some(Message::SaveAs),
        ('e', false) => Some(Message::CycleViewMode),
        _ => None,
    }
}

/// The text editor's key binding: iced's default, except that application
/// commands are left for [`from_event`] instead of being typed or consumed.
#[must_use]
pub fn editor_binding(press: text_editor::KeyPress) -> Option<text_editor::Binding<Message>> {
    if command(&press.key, press.physical_key, press.modifiers).is_some() {
        return None;
    }
    text_editor::Binding::from_key_press(press)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::event::Status::{Captured, Ignored};
    use iced::keyboard::Location;
    use iced::keyboard::key::{Code, NativeCode};

    const UNIDENTIFIED: Physical = Physical::Unidentified(NativeCode::Unidentified);

    fn press_with(key: Key, physical_key: Physical, modifiers: Modifiers, repeat: bool) -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key,
            location: Location::Standard,
            modifiers,
            text: None,
            repeat,
        })
    }

    fn press(key: Key, modifiers: Modifiers, repeat: bool) -> Event {
        press_with(key, UNIDENTIFIED, modifiers, repeat)
    }

    fn shortcut(event: Event, status: event::Status) -> Option<Message> {
        from_event(event, status, window::Id::unique())
    }

    fn letter(c: &str) -> Key {
        Key::Character(c.into())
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
        assert_eq!(
            shortcut(press(letter("s"), Modifiers::COMMAND, true), Ignored),
            None
        );
    }

    #[test]
    fn file_and_view_commands() {
        let cases = [
            ("n", Modifiers::COMMAND, Message::New),
            ("o", Modifiers::COMMAND, Message::Open),
            ("s", Modifiers::COMMAND, Message::Save),
            ("s", Modifiers::COMMAND | Modifiers::SHIFT, Message::SaveAs),
            ("S", Modifiers::COMMAND | Modifiers::SHIFT, Message::SaveAs),
            ("e", Modifiers::COMMAND, Message::CycleViewMode),
        ];
        for (key, modifiers, expected) in cases {
            // Commands work even when the editor captured the key.
            for status in [Ignored, Captured] {
                assert_eq!(
                    shortcut(press(letter(key), modifiers, false), status),
                    Some(expected.clone()),
                    "{key} {modifiers:?}"
                );
            }
        }
    }

    #[test]
    fn commands_need_exactly_the_right_modifiers() {
        for (key, modifiers) in [
            ("s", Modifiers::empty()),
            ("s", Modifiers::SHIFT),
            ("s", Modifiers::COMMAND | Modifiers::ALT),
            ("n", Modifiers::COMMAND | Modifiers::SHIFT),
            ("q", Modifiers::COMMAND),
        ] {
            assert_eq!(
                shortcut(press(letter(key), modifiers, false), Ignored),
                None,
                "{key} {modifiers:?}"
            );
        }
        assert_eq!(
            command(&Key::Named(Named::Enter), UNIDENTIFIED, Modifiers::COMMAND),
            None
        );
    }

    #[test]
    fn commands_follow_the_physical_key_on_non_latin_layouts() {
        let cyrillic = press_with(
            letter("ы"),
            Physical::Code(Code::KeyS),
            Modifiers::COMMAND,
            false,
        );
        assert_eq!(shortcut(cyrillic, Ignored), Some(Message::Save));
    }

    #[test]
    fn close_requests_are_guarded() {
        assert_eq!(
            shortcut(Event::Window(window::Event::CloseRequested), Ignored),
            Some(Message::CloseRequested)
        );
    }

    #[test]
    fn other_keys_and_events_are_ignored() {
        let a = letter("a");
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
            physical_key: UNIDENTIFIED,
            location: Location::Standard,
            modifiers: Modifiers::empty(),
        });
        assert_eq!(shortcut(released, Ignored), None);
        assert_eq!(
            shortcut(Event::Window(window::Event::Focused), Ignored),
            None
        );
    }

    fn key_press(key: Key, modifiers: Modifiers, text: Option<&str>) -> text_editor::KeyPress {
        text_editor::KeyPress {
            key: key.clone(),
            modified_key: key,
            physical_key: UNIDENTIFIED,
            modifiers,
            text: text.map(Into::into),
            status: text_editor::Status::Focused { is_hovered: false },
        }
    }

    #[test]
    fn editor_leaves_app_commands_alone() {
        for (key, modifiers) in [
            ("s", Modifiers::COMMAND),
            ("s", Modifiers::COMMAND | Modifiers::SHIFT),
            ("o", Modifiers::COMMAND),
            ("n", Modifiers::COMMAND),
            ("e", Modifiers::COMMAND),
        ] {
            assert_eq!(
                editor_binding(key_press(letter(key), modifiers, Some(key))),
                None
            );
        }
    }

    #[test]
    fn editor_keeps_its_default_bindings() {
        assert_eq!(
            editor_binding(key_press(letter("a"), Modifiers::empty(), Some("a"))),
            Some(text_editor::Binding::Insert('a'))
        );
        assert_eq!(
            editor_binding(key_press(letter("a"), Modifiers::COMMAND, None)),
            Some(text_editor::Binding::SelectAll)
        );
        assert_eq!(
            editor_binding(key_press(ESC, Modifiers::empty(), None)),
            Some(text_editor::Binding::Unfocus)
        );
        assert_eq!(
            editor_binding(key_press(F11, Modifiers::empty(), None)),
            None
        );
    }
}
