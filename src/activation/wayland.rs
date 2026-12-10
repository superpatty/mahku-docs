//! Sends `xdg_activation_v1.activate` for a window on iced's own Wayland
//! connection.
//!
//! This is the crate's only `unsafe` code. winit owns the connection and the
//! window's `wl_surface`; iced lends them only as raw-window-handle pointers.
//! The module wraps that `wl_display` as a guest connection with its own
//! event queue (winit's queue is not touched), binds `xdg_activation_v1`,
//! sends one request for the window's surface, flushes, and drops everything
//! before returning. It needs the system libwayland, which winit's backend
//! uses here too (`wayland-backend` with `client_system`), so both sides share
//! one `wl_display` and one set of proxies.

#![allow(
    unsafe_code,
    reason = "wraps winit's wl_display and wl_surface pointers"
)]

use iced::window::Window;
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::{self, XdgActivationV1};

use super::{ActivationError, wayland_pointers};

/// Activates `window` with `token`: sends `xdg_activation_v1.activate(token,
/// surface)` and waits until the compositor has the request.
pub(super) fn activate(window: &dyn Window, token: &str) -> Result<(), ActivationError> {
    // Both handles borrow `window`, so the pointers in them stay valid until
    // this function returns; they are kept alive to the end of it.
    let display_handle = window.display_handle()?;
    let window_handle = window.window_handle()?;
    let pointers = wayland_pointers(display_handle.as_raw(), window_handle.as_raw())
        .ok_or(ActivationError::NotWayland)?;

    // SAFETY: `pointers.display` is the `wl_display` of winit's live
    // connection, borrowed through `display_handle` for this whole function.
    // The guest backend made from it, and every clone of it (the connection,
    // the queue, the proxies), is dropped before the function returns.
    let backend = unsafe { Backend::from_foreign_display(pointers.display.as_ptr().cast()) };
    let connection = Connection::from_backend(backend);
    let wayland = |error: &dyn std::fmt::Display| ActivationError::Wayland(error.to_string());

    let (globals, queue) = registry_queue_init::<State>(&connection).map_err(|e| wayland(&e))?;
    let activation: XdgActivationV1 = globals
        .bind(&queue.handle(), 1..=1, ())
        .map_err(|e| wayland(&e))?;

    // SAFETY: `pointers.surface` is the window's live `wl_surface` proxy on
    // the same `wl_display`, borrowed through `window_handle` for this whole
    // function; the id and the proxy made from it are dropped before return.
    let surface_id =
        unsafe { ObjectId::from_ptr(WlSurface::interface(), pointers.surface.as_ptr().cast()) }
            .map_err(|e| wayland(&e))?;
    let surface = WlSurface::from_id(&connection, surface_id).map_err(|e| wayland(&e))?;

    activation.activate(token.to_owned(), &surface);
    activation.destroy();
    connection.flush().map_err(|e| wayland(&e))?;
    Ok(())
}

/// The guest queue's state; its objects need no event handling.
struct State;

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgActivationV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &XdgActivationV1,
        _: xdg_activation_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
