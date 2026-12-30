//! Global keyboard shortcuts and window events.
//!
//! - F11 toggles fullscreen, even when a widget (such as the text editor) has
//!   focus and consumed the key event.
//! - Esc leaves fullscreen, but only when no widget handled it, so a focused
//!   widget can use Esc for its own purposes first. When the unsaved-changes
//!   prompt is showing, Esc cancels it instead, and on the About page it
//!   goes back to the empty screen instead (see `App::update`).
//! - Ctrl (Cmd on macOS) + N / O / S / Shift+S / W / E: new, open, save,
//!   save as, close the document, cycle the view mode. Ctrl + Shift+O / B:
//!   open a folder, collapse or restore the sidebar. F5 refreshes the folder. Ctrl + `=` (or `+`) / `-` / `0`: zoom the PDF in,
//!   out, or to fit the width. These work while the editor has focus: the
//!   editor's key binding ([`editor_binding`]) leaves them alone.
//! - PageDown / PageUp / Home / End: next, previous, first and last PDF page,
//!   when no widget handled the key (the editor uses them for the cursor).
//!   Up / Down scroll the PDF a little, likewise.
//! - A window close request becomes [`Message::CloseRequested`], so unsaved
//!   changes can be kept (hot exit) or guarded, and a scale-factor change becomes
//!   [`Message::ScaleFactorChanged`], so PDF pages stay sharp. The window's size
//!   becomes [`Message::WindowResized`], which bounds the sidebar's width.
//! - A file dropped on the window becomes [`Message::FileDropped`]; files
//!   dragged over the window or leaving it become [`Message::FilesDragged`],
//!   which marks the start of a new drop.
//!
//! - While the PDF zoom percentage is being typed ([`while_editing_zoom`]),
//!   Tab and Shift+Tab apply it like Enter, Esc cancels the typing instead
//!   of leaving fullscreen, the page keys do not move the PDF, and every
//!   pointer press checks whether the zoom field still has focus. Everything
//!   else works as above.
//!
//! - While the dialog asks whether to open a file with the default
//!   application ([`while_asking`]), Esc answers no and no other key does
//!   anything, except F11.
//!
//! Auto-repeated key presses are ignored, so holding a key does not flicker
//! the window or open a dialog repeatedly.

use iced::event::{self, Event};
use iced::keyboard::{self, Key, Modifiers, key::Named, key::Physical};
use iced::widget::text_editor;
use iced::{mouse, touch, window};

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
        Event::Window(window::Event::Rescaled(scale_factor)) => {
            Some(Message::ScaleFactorChanged(scale_factor))
        }
        Event::Window(window::Event::FileDropped(path)) => Some(Message::FileDropped(path)),
        Event::Window(window::Event::FileHovered(_) | window::Event::FilesHoveredLeft) => {
            Some(Message::FilesDragged)
        }
        Event::Window(window::Event::Resized(size) | window::Event::Opened { size, .. }) => {
            Some(Message::WindowResized(size))
        }
        _ => None,
    }
}

/// [`from_event`] while the zoom percentage is being typed.
///
/// The zoom field (an iced `text_input`) handles Esc itself: it releases
/// focus and captures the key but reports nothing, so Esc here becomes
/// [`Message::CancelZoomEdit`] whether or not it was captured, and never
/// [`Message::ExitFullscreen`]. The field moves its cursor with Left, Right,
/// Home and End, but does not use Page Up/Down or Up/Down; none of these
/// move the PDF while typing. A pointer press anywhere becomes
/// [`Message::CheckZoomFocus`], because the field has no "focus lost"
/// event.
///
/// The field ignores Tab (it types no control characters, and iced moves
/// no focus on Tab by itself), so Tab and Shift+Tab become
/// [`Message::SubmitZoom`], the same as Enter. Tab with Ctrl, Alt or the
/// logo key held, and auto-repeated Tabs, are left to [`from_event`],
/// which maps none of them.
#[must_use]
#[allow(
    clippy::needless_pass_by_value,
    reason = "signature fixed by `listen_with`"
)]
pub fn while_editing_zoom(
    event: Event,
    status: event::Status,
    window: window::Id,
) -> Option<Message> {
    match &event {
        Event::Mouse(mouse::Event::ButtonPressed(_))
        | Event::Touch(touch::Event::FingerPressed { .. }) => Some(Message::CheckZoomFocus),
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Tab),
            modifiers,
            repeat: false,
            ..
        }) if !modifiers.intersects(Modifiers::CTRL | Modifiers::ALT | Modifiers::LOGO) => {
            Some(Message::SubmitZoom)
        }
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(named),
            modifiers,
            ..
        }) if modifiers.is_empty() => match named {
            Named::Escape => Some(Message::CancelZoomEdit),
            Named::PageDown
            | Named::PageUp
            | Named::Home
            | Named::End
            | Named::ArrowUp
            | Named::ArrowDown => None,
            _ => from_event(event, status, window),
        },
        _ => from_event(event, status, window),
    }
}

/// [`from_event`] while the dialog asks whether to open a file with the
/// system's default application.
///
/// The dialog is modal: Esc (captured or not) answers no with
/// [`Message::CancelOpenExternally`], F11 still toggles fullscreen, and no
/// other key press reaches the application, so no shortcut changes what is
/// under the dialog. Window events (close requests, sizes, dropped files)
/// are handled as usual.
#[must_use]
#[allow(
    clippy::needless_pass_by_value,
    reason = "signature fixed by `listen_with`"
)]
pub fn while_asking(event: Event, status: event::Status, window: window::Id) -> Option<Message> {
    match &event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            modifiers,
            ..
        }) if modifiers.is_empty() => Some(Message::CancelOpenExternally),
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::F11),
            ..
        }) => from_event(event, status, window),
        Event::Keyboard(_) => None,
        _ => from_event(event, status, window),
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
        Key::Named(Named::F5) => Some(Message::RefreshFolder),
        Key::Named(named) if status == event::Status::Ignored => match named {
            Named::Escape => Some(Message::ExitFullscreen),
            Named::PageDown => Some(Message::NextPage),
            Named::PageUp => Some(Message::PreviousPage),
            Named::Home => Some(Message::FirstPage),
            Named::End => Some(Message::LastPage),
            Named::ArrowUp => Some(Message::ScrollUp),
            Named::ArrowDown => Some(Message::ScrollDown),
            _ => None,
        },
        _ => None,
    }
}

/// Maps Ctrl (Cmd on macOS) + key commands to messages.
///
/// Letters are matched by their Latin equivalent, so the shortcuts also work
/// with non-Latin keyboard layouts. Zoom in accepts `=` and `+` with or
/// without Shift, so it works on layouts where `+` needs Shift and on the
/// numeric keypad.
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
        ('o', true) => Some(Message::OpenFolder),
        ('b', false) => Some(Message::ToggleSidebar),
        ('s', false) => Some(Message::Save),
        ('s', true) => Some(Message::SaveAs),
        ('w', false) => Some(Message::CloseDocument),
        ('e', false) => Some(Message::CycleViewMode),
        ('=' | '+', _) => Some(Message::ZoomIn),
        ('-', false) => Some(Message::ZoomOut),
        ('0', false) => Some(Message::ZoomFitWidth),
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
    fn while_asking_only_esc_and_f11_do_anything() {
        let asking = |event, status| while_asking(event, status, window::Id::unique());

        // Esc answers no, whether or not a widget took it.
        let esc = press(ESC, Modifiers::empty(), false);
        for status in [Ignored, Captured] {
            assert_eq!(
                asking(esc.clone(), status),
                Some(Message::CancelOpenExternally)
            );
        }
        assert_eq!(asking(press(ESC, Modifiers::SHIFT, false), Ignored), None);
        assert_eq!(
            asking(press(F11, Modifiers::empty(), false), Captured),
            Some(Message::ToggleFullscreen)
        );

        // No other key reaches the application.
        for (key, modifiers) in [
            (letter("n"), Modifiers::COMMAND),
            (letter("o"), Modifiers::COMMAND),
            (letter("o"), Modifiers::COMMAND | Modifiers::SHIFT),
            (letter("b"), Modifiers::COMMAND),
            (letter("w"), Modifiers::COMMAND),
            (letter("s"), Modifiers::COMMAND),
            (Key::Named(Named::F5), Modifiers::empty()),
            (Key::Named(Named::PageDown), Modifiers::empty()),
        ] {
            let event = press(key.clone(), modifiers, false);
            assert!(shortcut(event.clone(), Ignored).is_some(), "{key:?}");
            assert_eq!(asking(event, Ignored), None, "{key:?}");
        }
        // Enter is not yes: opening another program takes a click.
        let enter = press(Key::Named(Named::Enter), Modifiers::empty(), false);
        assert_eq!(asking(enter, Ignored), None);
        let released = Event::Keyboard(keyboard::Event::KeyReleased {
            key: ESC,
            modified_key: ESC,
            physical_key: UNIDENTIFIED,
            location: Location::Standard,
            modifiers: Modifiers::empty(),
        });
        assert_eq!(asking(released, Ignored), None);

        // The window is still listened to.
        assert_eq!(
            asking(Event::Window(window::Event::CloseRequested), Ignored),
            Some(Message::CloseRequested)
        );
        let size = iced::Size::new(800.0, 600.0);
        assert_eq!(
            asking(Event::Window(window::Event::Resized(size)), Ignored),
            Some(Message::WindowResized(size))
        );
    }

    #[test]
    fn f5_refreshes_the_folder_even_when_captured() {
        let event = press(Key::Named(Named::F5), Modifiers::empty(), false);
        assert_eq!(
            shortcut(event.clone(), Ignored),
            Some(Message::RefreshFolder)
        );
        assert_eq!(shortcut(event, Captured), Some(Message::RefreshFolder));
        let ctrl = press(Key::Named(Named::F5), Modifiers::CTRL, false);
        assert_eq!(shortcut(ctrl, Ignored), None);
    }

    #[test]
    fn window_sizes_are_reported() {
        let size = iced::Size::new(800.0, 600.0);
        assert_eq!(
            shortcut(Event::Window(window::Event::Resized(size)), Ignored),
            Some(Message::WindowResized(size))
        );
        let opened = window::Event::Opened {
            position: None,
            size,
        };
        assert_eq!(
            shortcut(Event::Window(opened), Ignored),
            Some(Message::WindowResized(size))
        );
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
            (
                "o",
                Modifiers::COMMAND | Modifiers::SHIFT,
                Message::OpenFolder,
            ),
            (
                "O",
                Modifiers::COMMAND | Modifiers::SHIFT,
                Message::OpenFolder,
            ),
            ("b", Modifiers::COMMAND, Message::ToggleSidebar),
            ("s", Modifiers::COMMAND, Message::Save),
            ("s", Modifiers::COMMAND | Modifiers::SHIFT, Message::SaveAs),
            ("S", Modifiers::COMMAND | Modifiers::SHIFT, Message::SaveAs),
            ("w", Modifiers::COMMAND, Message::CloseDocument),
            ("W", Modifiers::COMMAND, Message::CloseDocument),
            ("e", Modifiers::COMMAND, Message::CycleViewMode),
            ("=", Modifiers::COMMAND, Message::ZoomIn),
            ("+", Modifiers::COMMAND | Modifiers::SHIFT, Message::ZoomIn),
            ("+", Modifiers::COMMAND, Message::ZoomIn),
            ("-", Modifiers::COMMAND, Message::ZoomOut),
            ("0", Modifiers::COMMAND, Message::ZoomFitWidth),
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
            ("w", Modifiers::empty()),
            ("w", Modifiers::COMMAND | Modifiers::SHIFT),
            ("b", Modifiers::COMMAND | Modifiers::SHIFT),
            ("b", Modifiers::empty()),
            ("o", Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT),
            ("q", Modifiers::COMMAND),
            ("-", Modifiers::COMMAND | Modifiers::SHIFT),
            ("0", Modifiers::COMMAND | Modifiers::SHIFT),
            ("=", Modifiers::empty()),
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
    fn page_keys_navigate_only_when_nothing_handled_them() {
        for (key, expected) in [
            (Named::PageDown, Message::NextPage),
            (Named::PageUp, Message::PreviousPage),
            (Named::Home, Message::FirstPage),
            (Named::End, Message::LastPage),
            (Named::ArrowUp, Message::ScrollUp),
            (Named::ArrowDown, Message::ScrollDown),
        ] {
            let event = press(Key::Named(key), Modifiers::empty(), false);
            assert_eq!(shortcut(event.clone(), Ignored), Some(expected));
            assert_eq!(shortcut(event, Captured), None, "{key:?} in the editor");
            let shifted = press(Key::Named(key), Modifiers::SHIFT, false);
            assert_eq!(shortcut(shifted, Ignored), None);
        }
    }

    fn editing(event: Event, status: event::Status) -> Option<Message> {
        while_editing_zoom(event, status, window::Id::unique())
    }

    #[test]
    fn escape_cancels_zoom_typing_instead_of_leaving_fullscreen() {
        for status in [Ignored, Captured] {
            assert_eq!(
                editing(press(ESC, Modifiers::empty(), false), status),
                Some(Message::CancelZoomEdit)
            );
        }
        assert_eq!(editing(press(ESC, Modifiers::CTRL, false), Ignored), None);
    }

    #[test]
    fn tab_applies_the_typed_zoom_like_enter() {
        const TAB: Key = Key::Named(Named::Tab);
        for modifiers in [Modifiers::empty(), Modifiers::SHIFT] {
            for status in [Ignored, Captured] {
                assert_eq!(
                    editing(press(TAB, modifiers, false), status),
                    Some(Message::SubmitZoom),
                    "{modifiers:?} {status:?}"
                );
            }
        }
        for modifiers in [
            Modifiers::CTRL,
            Modifiers::ALT,
            Modifiers::LOGO,
            Modifiers::CTRL | Modifiers::SHIFT,
            Modifiers::ALT | Modifiers::SHIFT,
            Modifiers::LOGO | Modifiers::SHIFT,
            Modifiers::CTRL | Modifiers::ALT,
        ] {
            assert_eq!(
                editing(press(TAB, modifiers, false), Ignored),
                None,
                "{modifiers:?}"
            );
        }
        assert_eq!(editing(press(TAB, Modifiers::empty(), true), Ignored), None);
        // Once the field is gone, Tab is not a shortcut.
        for modifiers in [Modifiers::empty(), Modifiers::SHIFT] {
            assert_eq!(shortcut(press(TAB, modifiers, false), Ignored), None);
        }
    }

    #[test]
    fn page_keys_do_not_move_the_pdf_while_typing_a_zoom() {
        for key in [
            Named::PageDown,
            Named::PageUp,
            Named::Home,
            Named::End,
            Named::ArrowUp,
            Named::ArrowDown,
        ] {
            for status in [Ignored, Captured] {
                let event = press(Key::Named(key), Modifiers::empty(), false);
                assert_eq!(editing(event, status), None, "{key:?}");
            }
        }
    }

    #[test]
    fn pointer_presses_check_the_zoom_field_focus() {
        use iced::{Point, touch};
        for event in [
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)),
            Event::Touch(touch::Event::FingerPressed {
                id: touch::Finger(0),
                position: Point::ORIGIN,
            }),
        ] {
            for status in [Ignored, Captured] {
                assert_eq!(
                    editing(event.clone(), status),
                    Some(Message::CheckZoomFocus)
                );
            }
        }
        let released = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        assert_eq!(editing(released, Ignored), None);
    }

    #[test]
    fn other_shortcuts_work_while_typing_a_zoom() {
        for status in [Ignored, Captured] {
            assert_eq!(
                editing(press(letter("="), Modifiers::COMMAND, false), status),
                Some(Message::ZoomIn)
            );
            assert_eq!(
                editing(press(F11, Modifiers::empty(), false), status),
                Some(Message::ToggleFullscreen)
            );
            assert_eq!(
                editing(press(letter("1"), Modifiers::empty(), false), status),
                None
            );
            assert_eq!(
                editing(
                    press(Key::Named(Named::Enter), Modifiers::empty(), false),
                    status
                ),
                None
            );
        }
        assert_eq!(
            editing(Event::Window(window::Event::CloseRequested), Ignored),
            Some(Message::CloseRequested)
        );
    }

    #[test]
    fn scale_factor_changes_are_reported() {
        assert_eq!(
            shortcut(Event::Window(window::Event::Rescaled(2.0)), Ignored),
            Some(Message::ScaleFactorChanged(2.0))
        );
    }

    #[test]
    fn dropped_and_dragged_files_are_reported() {
        assert_eq!(
            shortcut(
                Event::Window(window::Event::FileDropped("/docs/a.md".into())),
                Ignored
            ),
            Some(Message::FileDropped("/docs/a.md".into()))
        );
        for event in [
            window::Event::FileHovered("/docs/a.md".into()),
            window::Event::FilesHoveredLeft,
        ] {
            assert_eq!(
                shortcut(Event::Window(event), Ignored),
                Some(Message::FilesDragged)
            );
        }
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
            ("o", Modifiers::COMMAND | Modifiers::SHIFT),
            ("b", Modifiers::COMMAND),
            ("n", Modifiers::COMMAND),
            ("w", Modifiers::COMMAND),
            ("e", Modifiers::COMMAND),
            ("=", Modifiers::COMMAND),
            ("-", Modifiers::COMMAND),
            ("0", Modifiers::COMMAND),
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
