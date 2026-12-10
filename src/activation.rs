//! Completes the launcher's startup notification on Wayland.
//!
//! A launcher that honors `StartupNotify=true` in the desktop entry (GNOME
//! Shell, for one) starts a startup sequence and passes its token to the app
//! in `XDG_ACTIVATION_TOKEN` (and `DESKTOP_STARTUP_ID`). The sequence ends when
//! the app activates its window with that token
//! (`xdg_activation_v1.activate`); until then, or until a 15 s timeout, GNOME
//! shows the busy cursor, over the app's own window too.
//!
//! winit sends that request only for a token given in the window attributes,
//! which iced 0.14 builds itself without one. So [`startup_task`] reads the
//! token once at startup and, once the main window exists, sends the request
//! on iced's Wayland connection ([`wayland`], the crate's only `unsafe` code).
//! On X11, or without a token, it does nothing. Remove this once iced passes
//! the token to the window itself (iced-rs/iced#3317 tracks the problem).

use std::ffi::c_void;
use std::fmt;
use std::ptr::NonNull;

use iced::Task;
use iced::window::raw_window_handle::{HandleError, RawDisplayHandle, RawWindowHandle};
use iced::window::{self, Window};

#[cfg(target_os = "linux")]
mod wayland;

/// The environment variables a launcher passes the token in, in the order
/// they are read: the Wayland one, then the X11 one, which `GLib` sets to the
/// same value and older launchers set alone.
pub const TOKEN_VARS: [&str; 2] = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];

/// The launcher's activation token, looked up with `lookup` (the process
/// environment in [`token_from_env`]); `None` if no variable holds a
/// non-empty value.
pub fn token_from(lookup: impl Fn(&str) -> Option<String>) -> Option<String> {
    TOKEN_VARS
        .iter()
        .filter_map(|name| lookup(name))
        .find(|token| !token.is_empty())
}

/// The launcher's activation token from the process environment.
///
/// The variables are left set: removing them is `unsafe` in Rust 2024, and a
/// program started later (a browser for a link) that inherits a token the
/// app already used gets nothing from the compositor, which ignores
/// finished startup sequences.
#[must_use]
pub fn token_from_env() -> Option<String> {
    token_from(|name| std::env::var(name).ok())
}

/// The task that activates the main window with `token`, run once at
/// startup. Without a token it does nothing.
pub fn startup_task<Message: Send + 'static>(token: Option<String>) -> Task<Message> {
    let Some(token) = token else {
        return Task::none();
    };
    window::latest()
        .and_then(move |id| {
            let token = token.clone();
            window::run(id, move |window| report(activate(window, &token)))
        })
        .discard()
}

/// The native pointers of a Wayland window: its `wl_display` and its
/// `wl_surface`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaylandPointers {
    /// The connection's `wl_display`.
    pub display: NonNull<c_void>,
    /// The window's `wl_surface`.
    pub surface: NonNull<c_void>,
}

/// The Wayland pointers of a window with these raw handles, or `None` if the
/// window is not a Wayland window (X11, or another platform).
#[must_use]
pub fn wayland_pointers(
    display: RawDisplayHandle,
    window: RawWindowHandle,
) -> Option<WaylandPointers> {
    match (display, window) {
        (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(window)) => {
            Some(WaylandPointers {
                display: display.display,
                surface: window.surface,
            })
        }
        _ => None,
    }
}

/// Why a window was not activated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivationError {
    /// The window is not a Wayland window; the token is not used.
    NotWayland,
    /// The window's handles are not available.
    Handle(String),
    /// The Wayland request could not be sent.
    Wayland(String),
}

impl fmt::Display for ActivationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotWayland => write!(f, "not a Wayland window"),
            Self::Handle(error) => write!(f, "window handle unavailable: {error}"),
            Self::Wayland(error) => write!(f, "{error}"),
        }
    }
}

impl From<HandleError> for ActivationError {
    fn from(error: HandleError) -> Self {
        Self::Handle(error.to_string())
    }
}

/// Activates `window` with `token`.
#[cfg(target_os = "linux")]
fn activate(window: &dyn Window, token: &str) -> Result<(), ActivationError> {
    wayland::activate(window, token)
}

/// Activates `window` with `token`: not supported off Linux.
#[cfg(not(target_os = "linux"))]
fn activate(_window: &dyn Window, _token: &str) -> Result<(), ActivationError> {
    Err(ActivationError::NotWayland)
}

/// Reports a failed activation on stderr; success and non-Wayland windows
/// are silent. Returns the message it printed, if any.
fn report(result: Result<(), ActivationError>) -> Option<String> {
    match result {
        Ok(()) | Err(ActivationError::NotWayland) => None,
        Err(error) => {
            let message = format!(
                "{}: could not complete the startup notification: {error}",
                crate::cli::BIN_NAME
            );
            eprintln!("{message}");
            Some(message)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use iced::window::Mode;
    use iced::window::raw_window_handle::{
        WaylandDisplayHandle, WaylandWindowHandle, XlibDisplayHandle, XlibWindowHandle,
    };

    use super::*;
    use crate::app::Message;
    use crate::test_support::{FakeWindow, TaskRun, drive};

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn wayland_token_comes_first() {
        let lookup = env(&[
            ("XDG_ACTIVATION_TOKEN", "wayland-token"),
            ("DESKTOP_STARTUP_ID", "x11-id"),
        ]);
        assert_eq!(token_from(lookup).as_deref(), Some("wayland-token"));
    }

    #[test]
    fn startup_id_is_the_fallback() {
        let lookup = env(&[(
            "DESKTOP_STARTUP_ID",
            "gnome-shell/Mahku Docs/1-2-host_TIME3",
        )]);
        assert_eq!(
            token_from(lookup).as_deref(),
            Some("gnome-shell/Mahku Docs/1-2-host_TIME3")
        );
    }

    #[test]
    fn empty_or_missing_tokens_are_ignored() {
        assert_eq!(token_from(env(&[])), None);
        assert_eq!(token_from(env(&[("XDG_ACTIVATION_TOKEN", "")])), None);
        let lookup = env(&[("XDG_ACTIVATION_TOKEN", ""), ("DESKTOP_STARTUP_ID", "id")]);
        assert_eq!(token_from(lookup).as_deref(), Some("id"));
    }

    #[test]
    fn token_from_env_reads_the_process_environment() {
        // The tests do not set the variables; whatever the environment holds
        // must agree with a lookup through `std::env`.
        assert_eq!(
            token_from_env(),
            token_from(|name| std::env::var(name).ok())
        );
    }

    #[test]
    fn wayland_handles_give_the_display_and_surface() {
        let display = NonNull::<u8>::dangling().cast::<c_void>();
        let surface = NonNull::<u16>::dangling().cast::<c_void>();
        let pointers = wayland_pointers(
            WaylandDisplayHandle::new(display).into(),
            WaylandWindowHandle::new(surface).into(),
        );
        assert_eq!(pointers, Some(WaylandPointers { display, surface }));
    }

    #[test]
    fn x11_and_mixed_handles_are_not_wayland() {
        let pointer = NonNull::<u8>::dangling().cast::<c_void>();
        let xlib_display: RawDisplayHandle = XlibDisplayHandle::new(None, 0).into();
        let xlib_window: RawWindowHandle = XlibWindowHandle::new(1).into();
        assert_eq!(wayland_pointers(xlib_display, xlib_window), None);
        assert_eq!(
            wayland_pointers(WaylandDisplayHandle::new(pointer).into(), xlib_window),
            None
        );
        assert_eq!(
            wayland_pointers(xlib_display, WaylandWindowHandle::new(pointer).into()),
            None
        );
    }

    #[test]
    fn reports_only_real_failures() {
        assert_eq!(report(Ok(())), None);
        assert_eq!(report(Err(ActivationError::NotWayland)), None);
        let message = report(Err(ActivationError::Wayland("no xdg_activation_v1".into())))
            .expect("a failure is reported");
        assert!(message.starts_with("mahku: could not complete the startup notification"));
        assert!(message.ends_with("no xdg_activation_v1"));
    }

    #[test]
    fn errors_describe_themselves() {
        assert_eq!(
            ActivationError::NotWayland.to_string(),
            "not a Wayland window"
        );
        assert_eq!(
            ActivationError::from(HandleError::Unavailable).to_string(),
            format!("window handle unavailable: {}", HandleError::Unavailable)
        );
        assert_eq!(ActivationError::Wayland("x".into()).to_string(), "x");
    }

    #[test]
    fn no_token_means_no_task() {
        let run = drive(
            startup_task::<Message>(None),
            Some(&FakeWindow::new(Mode::Windowed)),
        );
        assert_eq!(run, TaskRun::default());
    }

    #[test]
    fn a_token_runs_activation_on_the_latest_window() {
        let fake = FakeWindow::new(Mode::Windowed);
        let run = drive(startup_task::<Message>(Some("token".into())), Some(&fake));
        assert_eq!(run.windows_run, vec![fake.id]);
        assert_eq!(run.messages, []);
    }

    #[test]
    fn a_token_without_a_window_does_nothing() {
        let run = drive(startup_task::<Message>(Some("token".into())), None);
        assert_eq!(run.windows_run, []);
    }

    /// The fake window has no native handles, so activation stops before
    /// any Wayland call and says why.
    #[test]
    fn a_window_without_handles_is_not_activated() {
        let fake = FakeWindow::new(Mode::Windowed);
        assert_eq!(
            activate(&fake, "token"),
            if cfg!(target_os = "linux") {
                Err(ActivationError::Handle(
                    HandleError::Unavailable.to_string(),
                ))
            } else {
                Err(ActivationError::NotWayland)
            }
        );
    }
}
