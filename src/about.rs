//! The About page: what the project is, that it is open source and under
//! which license, where its source is, how to report a bug, the website and
//! the version of this build.
//!
//! The empty screen links to it. It is a screen of its own
//! ([`Screen::About`](crate::app::Screen::About)), under the same toolbar and
//! bars as every other screen and right of the sidebar, not a dialog. Its
//! Back button returns to the empty screen.
//!
//! The license, the source repository and the website come from
//! `Cargo.toml` (`license`, `repository`, `homepage`), so the page cannot
//! drift from the manifest; the rest says what the README says. The links
//! show the address they open, and a click sends
//! [`Message::LinkClicked`], like a link in the Markdown preview: the
//! browser is started through [`Platform::open`](crate::platform::Platform::open)
//! and a failure shows in the error bar. The page scrolls, so it also fits
//! the smallest window.

use iced::widget::{Column, button, column, container, scrollable, text};
use iced::{Element, Fill};

use crate::app::Message;
use crate::view;

/// Label of the link on the empty screen that shows the page, the page's
/// headline, and the window title while it shows.
pub const TITLE: &str = "About Mahku Docs";

/// Label of the button that returns to the empty screen.
pub const BACK: &str = "Back";

/// What the project is.
pub const DESCRIPTION: &str = "Mahku Docs is a native desktop app for Markdown, PDF and plain \
     text documents, written in Rust with iced. It runs on Linux, macOS and Windows. The app \
     makes no network requests of its own and collects nothing.";

/// Heading of the part about the license and the source.
pub const OPEN_SOURCE: &str = "Open source";

/// The license, as the SPDX expression in `Cargo.toml`.
pub const LICENSE: &str = env!("CARGO_PKG_LICENSE");

/// The license in words, with [`LICENSE`].
pub const LICENSE_TEXT: &str = concat!(
    "Mahku Docs is open source, licensed under either the MIT license or the Apache \
     License, Version 2.0, at your option (",
    env!("CARGO_PKG_LICENSE"),
    ")."
);

/// Shown above the link to the [`REPOSITORY_URL`].
pub const SOURCE_LABEL: &str = "Source code:";

/// The source repository, from `Cargo.toml`.
pub const REPOSITORY_URL: &str = env!("CARGO_PKG_REPOSITORY");

/// Where the licenses of what a build contains are listed.
pub const THIRD_PARTY: &str = "Builds contain third-party code and data under other permissive \
     licenses, and PDFium ships next to the binary under its own: see \
     THIRD-PARTY-NOTICES.md in the source code.";

/// Heading of the part about bug reports.
pub const REPORT_A_BUG: &str = "Report a bug";

/// How to report a bug.
pub const BUG_TEXT: &str = "Found a bug? Report it with the form on the website. Include the \
     version shown at the top of this page: a click on it copies it.";

/// The bug report form, as the README links it.
pub const BUG_REPORT_URL: &str = "https://mahkudocs.com/report-a-bug";

/// Heading of the part with the website.
pub const WEBSITE: &str = "Website";

/// The project's website, from `Cargo.toml`.
pub const WEBSITE_URL: &str = env!("CARGO_PKG_HOMEPAGE");

/// Every address the page links, in the order shown.
pub const LINKS: [&str; 3] = [REPOSITORY_URL, BUG_REPORT_URL, WEBSITE_URL];

/// The widget id of the page (a scrollable).
pub const PAGE_ID: &str = "about-page";

/// The widest the text gets, in logical pixels, so lines stay readable in a
/// wide window.
pub const MAX_WIDTH: f32 = 640.0;

/// The page. `version_copied` is whether the version line, the same as on
/// the empty screen, is confirming a copy.
#[must_use]
pub fn page<'a>(version_copied: bool) -> Element<'a, Message> {
    let content = column![
        button(BACK)
            .style(button::secondary)
            .on_press(Message::CloseAbout),
        column![text(TITLE).size(28), view::version_line(version_copied)].spacing(2),
        text(DESCRIPTION),
        section(OPEN_SOURCE)
            .push(text(LICENSE_TEXT))
            .push(column![text(SOURCE_LABEL), link(REPOSITORY_URL)].spacing(2))
            .push(text(THIRD_PARTY).style(text::secondary)),
        section(REPORT_A_BUG)
            .push(text(BUG_TEXT))
            .push(link(BUG_REPORT_URL)),
        section(WEBSITE).push(link(WEBSITE_URL)),
    ]
    .spacing(20)
    .max_width(MAX_WIDTH);

    scrollable(container(content).padding(24).center_x(Fill))
        .id(PAGE_ID)
        .width(Fill)
        .height(Fill)
        .into()
}

/// A part of the page, under `heading`.
fn section(heading: &str) -> Column<'_, Message> {
    column![text(heading).size(20)].spacing(8)
}

/// A link to `url`. It shows the address itself: it is plain where the
/// browser will go.
fn link<'a>(url: &'static str) -> Element<'a, Message> {
    button(text(url))
        .padding(0)
        .style(view::link_style)
        .on_press(Message::LinkClicked(url.to_owned()))
        .into()
}
