//! Tests of the About page, through the real view: the empty screen links
//! to it, it says what the project is and how to report a bug, its links
//! open in the browser (a fake here: nothing is ever started), and Back,
//! Esc and Close return to the empty screen. For the session it is the
//! empty screen: nothing is kept for it, and documents open over it.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::keyboard::key::Named;
use iced::widget::text_editor::{Action, Edit};
use iced::{Rectangle, Theme};
use iced_test::selector;

use super::*;
use crate::test_support::{
    FakeEngine, FakePlatform, FakeWatcher, FakeWindow, Harness, Request, app_with, app_with_state,
    drive, send, settle, snapshot_dir,
};

/// The README, with every run of whitespace (line breaks too) as one space.
fn readme() -> String {
    include_str!("../../README.md")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// An app on the empty screen, driven through its view.
fn harness() -> (Harness, Arc<FakePlatform>) {
    let (app, platform) = app_with(&Options::default());
    (Harness::new(app), platform)
}

/// An app showing the About page, after a click on the empty screen's link.
fn about_page() -> (Harness, Arc<FakePlatform>) {
    let (mut ui, platform) = harness();
    let _ = ui.click(about::TITLE);
    assert!(matches!(ui.app.screen(), Screen::About));
    ui.sent.clear();
    (ui, platform)
}

/// A folder `notes` in a temp dir with a Markdown, a PDF and a text file.
fn notes() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    fs::create_dir_all(&root).unwrap();
    for (name, contents) in [("b.md", "# B\n"), ("A.pdf", "%PDF"), ("todo.txt", "todo")] {
        fs::write(root.join(name), contents).unwrap();
    }
    (dir, root)
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        let _ = send(app, Message::Edit(Action::Edit(Edit::Insert(c))));
    }
}

/// Ctrl+W (Cmd+W on macOS), as the keyboard sends it.
fn ctrl_w() -> iced::Event {
    use iced::keyboard::{self, Key, Location, Modifiers, key::Code, key::Physical};

    iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Character("w".into()),
        modified_key: Key::Character("w".into()),
        physical_key: Physical::Code(Code::KeyW),
        location: Location::Standard,
        modifiers: Modifiers::COMMAND,
        text: None,
        repeat: false,
    })
}

/// A state directory holding an unsaved new document with the text `draft`.
fn state_with_a_draft() -> tempfile::TempDir {
    let state = tempfile::tempdir().unwrap();
    let (mut app, _) = app_with_state(&Options::default(), state.path());
    let _ = send(&mut app, Message::New);
    type_text(&mut app, "draft");
    assert!(send(&mut app, Message::CloseRequested), "kept by hot exit");
    state
}

/// An app with hot exit on in `state` whose startup task has not run yet:
/// the session is not open.
fn starting(options: &Options, state: &Path) -> (App, Task<Message>) {
    let (mut app, task) = App::with_services(
        options,
        Arc::new(FakePlatform::default()),
        Arc::new(FakeEngine::default()),
        Some(state.to_owned()),
    );
    app.set_watcher(Arc::new(FakeWatcher::default()));
    (app, task)
}

#[test]
fn the_empty_screen_links_to_the_about_page() {
    let (mut ui, platform) = harness();
    assert!(ui.find(view::NO_DOCUMENT).is_some());
    assert!(ui.find(about::TITLE).is_some(), "the link");
    assert!(ui.find(about::BACK).is_none());

    let _ = ui.click(about::TITLE);

    assert_eq!(ui.sent, vec![Message::ShowAbout]);
    assert!(matches!(ui.app.screen(), Screen::About));
    assert!(!ui.app.screen().has_document());
    assert_eq!(ui.app.title(), "About Mahku Docs");
    assert!(ui.app.document_path().is_none());
    assert!(ui.find(selector::id(about::PAGE_ID)).is_some());
    assert!(ui.find(about::TITLE).is_some(), "the headline");
    assert!(ui.find(about::BACK).is_some());
    for absent in [view::NO_DOCUMENT, view::OPEN_HINT, view::KEYS_HINT] {
        assert!(ui.find(absent).is_none(), "unexpected {absent:?}");
    }
    assert_eq!(platform.requests(), vec![], "showing it opens nothing");
}

#[test]
fn the_page_says_what_the_project_is_and_how_to_report_a_bug() {
    let (mut ui, _) = about_page();
    let version = crate::cli::version();
    for expected in [
        about::TITLE,
        version.as_str(),
        about::DESCRIPTION,
        about::OPEN_SOURCE,
        about::LICENSE_TEXT,
        about::SOURCE_LABEL,
        about::REPOSITORY_URL,
        about::THIRD_PARTY,
        about::REPORT_A_BUG,
        about::BUG_TEXT,
        about::BUG_REPORT_URL,
        about::WEBSITE,
        about::WEBSITE_URL,
    ] {
        assert!(ui.find(expected).is_some(), "missing {expected:?}");
    }

    // What the page says, spelled out.
    assert_eq!(about::TITLE, "About Mahku Docs");
    assert!(about::DESCRIPTION.starts_with("Mahku Docs is a native desktop app"));
    assert_eq!(about::LICENSE, "MIT OR Apache-2.0");
    assert_eq!(
        about::LICENSE_TEXT,
        "Mahku Docs is open source, licensed under either the MIT license or the Apache \
         License, Version 2.0, at your option (MIT OR Apache-2.0)."
    );
    assert_eq!(
        about::REPOSITORY_URL,
        "https://github.com/superpatty/mahku-docs"
    );
    assert_eq!(about::BUG_REPORT_URL, "https://mahkudocs.com/report-a-bug");
    assert_eq!(about::WEBSITE_URL, "https://mahkudocs.com");
    assert_eq!(
        about::LINKS,
        [
            about::REPOSITORY_URL,
            about::BUG_REPORT_URL,
            about::WEBSITE_URL
        ]
    );
}

#[test]
fn the_page_says_what_the_readme_and_the_manifest_say() {
    let readme = readme();
    for url in about::LINKS {
        assert!(readme.contains(&format!("]({url})")), "{url} is linked");
    }
    for fact in [
        "A native desktop app for Markdown, PDF and plain text documents, written in Rust with [iced]",
        "Runs on Linux, macOS and Windows.",
        "The app makes no network requests of its own and collects nothing.",
        "Apache License, Version 2.0",
        "MIT license",
        "at your option.",
        "Binary builds contain third-party code and data under other permissive licenses, and \
         PDFium ships next to the binary under its own; see [THIRD-PARTY-NOTICES.md]",
    ] {
        assert!(readme.contains(fact), "the README says {fact:?}");
    }
    for license in ["LICENSE-MIT", "LICENSE-APACHE", "THIRD-PARTY-NOTICES.md"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(license);
        assert!(path.is_file(), "{license} is in the source");
    }

    assert_eq!(about::LICENSE, env!("CARGO_PKG_LICENSE"));
    assert_eq!(about::REPOSITORY_URL, env!("CARGO_PKG_REPOSITORY"));
    assert_eq!(about::WEBSITE_URL, env!("CARGO_PKG_HOMEPAGE"));
    // The bug report form is on the website.
    assert!(about::BUG_REPORT_URL.starts_with(&format!("{}/", about::WEBSITE_URL)));
}

#[test]
fn each_link_opens_in_the_system_browser() {
    for url in about::LINKS {
        let (mut ui, platform) = about_page();

        let _ = ui.click(url);

        assert_eq!(ui.sent[0], Message::LinkClicked(url.to_owned()), "{url}");
        assert_eq!(
            platform.requests(),
            vec![Request::Open(url.to_owned())],
            "the address goes to the desktop as it is"
        );
        assert!(ui.app.error().is_none(), "{url}");
        assert!(matches!(ui.app.screen(), Screen::About), "the page stays");
    }
}

#[test]
fn a_link_that_cannot_be_opened_shows_an_error() {
    let (mut ui, platform) = about_page();
    platform.fail_links("no browser found");

    let _ = ui.click(about::BUG_REPORT_URL);

    assert_eq!(platform.requests().len(), 1);
    let error = "Could not open https://mahkudocs.com/report-a-bug: no browser found";
    assert_eq!(ui.app.error(), Some(error));
    assert!(ui.find(error).is_some(), "in the error bar");

    // Going back does not hide it; dismissing does.
    let _ = ui.click(about::BACK);
    assert!(matches!(ui.app.screen(), Screen::Empty));
    assert!(ui.find(error).is_some());
    let _ = ui.click(view::DISMISS);
    assert!(ui.app.error().is_none());
}

#[test]
fn back_esc_and_close_return_to_the_empty_screen() {
    type Leave = fn(&mut Harness);
    let ways: [(&str, Leave, Message); 4] = [
        (
            "Back",
            |ui| drop(ui.click(about::BACK)),
            Message::CloseAbout,
        ),
        (
            "Esc",
            |ui| {
                let _ = ui.tap_key(Named::Escape);
            },
            Message::ExitFullscreen,
        ),
        (
            "Ctrl+W",
            |ui| drop(ui.simulate([ctrl_w()])),
            Message::CloseDocument,
        ),
        (
            "the toolbar's Close",
            |ui| drop(ui.click(view::CLOSE)),
            Message::CloseDocument,
        ),
    ];
    for (how, leave, message) in ways {
        let (mut ui, platform) = about_page();

        leave(&mut ui);

        assert_eq!(ui.sent, vec![message], "{how}");
        assert!(matches!(ui.app.screen(), Screen::Empty), "{how}");
        assert_eq!(ui.app.title(), crate::APP_NAME, "{how}");
        assert!(ui.find(view::NO_DOCUMENT).is_some(), "{how}");
        assert!(ui.find(about::BACK).is_none(), "{how}");
        assert!(ui.app.pending().is_none(), "{how}: nothing to ask");
        assert_eq!(platform.requests(), vec![], "{how}");

        // And the link shows the page again.
        let _ = ui.click(about::TITLE);
        assert!(matches!(ui.app.screen(), Screen::About), "{how}");
    }
}

#[test]
fn esc_leaves_the_about_page_before_it_leaves_fullscreen() {
    let (mut app, _) = app_with(&Options {
        fullscreen: true,
        file: None,
    });
    let _ = send(&mut app, Message::ShowAbout);
    let window = FakeWindow::new(Mode::Fullscreen);

    let run = drive(app.update(Message::ExitFullscreen), Some(&window));
    assert_eq!(run.set_modes, vec![], "the window stays fullscreen");
    assert!(matches!(app.screen(), Screen::Empty));

    let run = drive(app.update(Message::ExitFullscreen), Some(&window));
    assert_eq!(run.set_modes, vec![(window.id, Mode::Windowed)]);
}

#[test]
fn the_version_line_copies_on_the_about_page_too() {
    let version = crate::cli::version();
    let (mut ui, _) = about_page();

    let _ = ui.click(version.as_str());

    assert_eq!(ui.sent, vec![Message::CopyVersion]);
    assert_eq!(ui.clipboard, std::slice::from_ref(&version));
    assert!(ui.find(view::VERSION_COPIED).is_some());
    assert!(ui.find(version.as_str()).is_none());
    ui.send(Message::VersionCopyExpired(1));
    assert!(ui.find(version.as_str()).is_some());
}

#[test]
fn the_about_page_never_takes_the_place_of_a_document() {
    let (_dir, root) = notes();

    // A document with unsaved changes stays, with its changes.
    let (mut app, _) = app_with(&Options::default());
    let _ = send(&mut app, Message::New);
    type_text(&mut app, "draft");
    for message in [Message::ShowAbout, Message::CloseAbout] {
        let _ = send(&mut app, message);
        assert_eq!(app.markdown().unwrap().text(), "draft");
        assert!(app.is_dirty());
        assert!(app.pending().is_none());
    }

    // So do a PDF and a file that cannot be opened.
    for name in ["A.pdf", "photo.png"] {
        let (mut app, _) = app_with(&Options {
            fullscreen: false,
            file: Some(root.join(name)),
        });
        for message in [Message::ShowAbout, Message::CloseAbout] {
            let _ = send(&mut app, message);
            assert_eq!(app.document_path(), Some(root.join(name).as_path()));
            assert!(app.screen().has_document());
        }
    }

    // Nothing to go back from on the empty screen.
    let (mut app, _) = app_with(&Options::default());
    let _ = send(&mut app, Message::CloseAbout);
    assert!(matches!(app.screen(), Screen::Empty));
}

#[test]
fn the_toolbar_opens_and_starts_documents_from_the_about_page() {
    let (_dir, root) = notes();

    let (mut ui, platform) = about_page();
    platform.answer_open(Some(&root.join("b.md")));
    let _ = ui.click(view::OPEN);
    assert_eq!(platform.requests(), vec![Request::PickOpen]);
    assert_eq!(ui.app.markdown().unwrap().text(), "# B\n");
    assert_eq!(ui.app.document_path(), Some(root.join("b.md").as_path()));
    assert!(ui.find(about::BACK).is_none());

    // Cancelling the dialog leaves the page.
    let (mut ui, platform) = about_page();
    platform.answer_open(None);
    let _ = ui.click(view::OPEN);
    assert!(matches!(ui.app.screen(), Screen::About));

    let (mut ui, _) = about_page();
    let _ = ui.click(view::NEW);
    assert_eq!(ui.sent, vec![Message::New]);
    assert_eq!(ui.app.markdown().unwrap().text(), "");
    assert_eq!(ui.app.title(), "Untitled - Mahku Docs");
}

#[test]
fn the_sidebar_opens_documents_from_the_about_page() {
    let (_dir, root) = notes();
    let (app, platform) = app_with(&Options {
        fullscreen: false,
        file: Some(root.clone()),
    });
    let mut ui = Harness::new(app);
    let _ = ui.click(about::TITLE);
    assert!(matches!(ui.app.screen(), Screen::About));
    // The page is right of the sidebar, which still lists the folder.
    let page = ui.find(selector::id(about::PAGE_ID)).unwrap();
    let entry = ui.find("todo.txt").unwrap().bounds();
    assert!(entry.x + entry.width <= page.bounds().x);

    let _ = ui.click("todo.txt");
    assert_eq!(ui.app.markdown().unwrap().text(), "todo");
    assert_eq!(
        ui.app.document_path(),
        Some(root.join("todo.txt").as_path())
    );

    // A PDF, from the page again.
    ui.send(Message::CloseDocument);
    let _ = ui.click(about::TITLE);
    let _ = ui.click("A.pdf");
    assert_eq!(ui.app.pdf().unwrap().path(), root.join("A.pdf"));
    assert_eq!(platform.requests(), vec![]);
}

#[test]
fn a_dropped_file_opens_from_the_about_page() {
    let (_dir, root) = notes();
    let (mut app, _) = app_with(&Options::default());
    let _ = send(&mut app, Message::ShowAbout);

    let _ = send(&mut app, Message::FilesDragged);
    let _ = send(&mut app, Message::FileDropped(root.join("b.md")));

    assert_eq!(app.markdown().unwrap().text(), "# B\n");
    assert!(app.pending().is_none());
}

#[test]
fn a_file_that_cannot_be_read_leaves_the_about_page() {
    let (_dir, root) = notes();
    let (mut app, _) = app_with(&Options::default());
    let _ = send(&mut app, Message::ShowAbout);

    let missing = root.join("missing.md");
    let _ = send(&mut app, Message::FileDropped(missing.clone()));

    assert!(matches!(app.screen(), Screen::About));
    let error = app.error().expect("an error");
    assert!(error.starts_with(&format!("Could not open {}", missing.display())));
}

#[test]
fn the_file_on_the_command_line_opens_over_the_about_page() {
    let (_dir, root) = notes();
    let state = tempfile::tempdir().unwrap();
    let (mut app, startup) = starting(
        &Options {
            fullscreen: false,
            file: Some(root.join("b.md")),
        },
        state.path(),
    );
    // The link was clicked before the session was open.
    assert!(matches!(app.screen(), Screen::Empty));
    let _ = send(&mut app, Message::ShowAbout);
    assert!(matches!(app.screen(), Screen::About));

    let _ = settle(&mut app, startup);

    assert_eq!(app.markdown().unwrap().text(), "# B\n");
    assert_eq!(app.document_path(), Some(root.join("b.md").as_path()));
}

#[test]
fn the_kept_document_is_restored_over_the_about_page() {
    let state = state_with_a_draft();
    let (mut app, startup) = starting(&Options::default(), state.path());
    let _ = send(&mut app, Message::ShowAbout);
    assert!(matches!(app.screen(), Screen::About));

    let _ = settle(&mut app, startup);

    assert_eq!(app.markdown().unwrap().text(), "draft");
    assert!(app.is_dirty());
    assert!(app.parked().is_none(), "restored, not parked");
}

#[test]
fn a_parked_document_is_restored_from_the_about_page() {
    let state = state_with_a_draft();
    let (app, _) = app_with_state(
        &Options {
            fullscreen: false,
            file: Some("photo.png".into()),
        },
        state.path(),
    );
    let mut ui = Harness::new(app);
    ui.send(Message::CloseDocument);
    let _ = ui.click(about::TITLE);
    assert!(matches!(ui.app.screen(), Screen::About));
    assert!(ui.app.parked().is_some());

    // Its bar shows above the page, as above the empty screen.
    let _ = ui.click(view::RESTORE_PARKED);

    assert_eq!(ui.app.markdown().unwrap().text(), "draft");
    assert!(ui.app.parked().is_none());
}

#[test]
fn the_about_page_is_not_kept_for_the_next_start() {
    let state = tempfile::tempdir().unwrap();
    let session = state.path().join("session.json");
    let (app, _) = app_with_state(&Options::default(), state.path());
    let mut ui = Harness::new(app);

    // Showing and leaving the page writes nothing.
    let _ = ui.click(about::TITLE);
    let _ = ui.click(about::BACK);
    let _ = ui.click(about::TITLE);
    assert_eq!(
        ui.sent,
        vec![Message::ShowAbout, Message::CloseAbout, Message::ShowAbout]
    );
    assert!(!session.exists());

    // Closing the window on the page exits without asking.
    assert!(ui.app.keeps_unsaved_work());
    let mut app = ui.app;
    assert!(send(&mut app, Message::CloseRequested));
    assert!(app.pending().is_none());
    assert!(!session.exists());
    drop(app);

    let (app, _) = app_with_state(&Options::default(), state.path());
    assert!(matches!(app.screen(), Screen::Empty));
}

#[test]
fn closing_the_window_on_the_about_page_exits_without_hot_exit_too() {
    let (mut app, _) = app_with(&Options::default());
    let _ = send(&mut app, Message::ShowAbout);
    assert!(!app.keeps_unsaved_work());
    assert!(send(&mut app, Message::CloseRequested));
}

/// The app in a window of the smallest size, showing the About page.
fn smallest(options: &Options) -> App {
    let (mut app, _) = app_with(options);
    let _ = send(&mut app, Message::WindowResized(crate::MIN_WINDOW_SIZE));
    let _ = send(&mut app, Message::ShowAbout);
    assert!(matches!(app.screen(), Screen::About));
    app
}

#[test]
fn the_about_page_fits_the_smallest_window() {
    use iced::mouse::{self, ScrollDelta};

    let (_dir, root) = notes();
    let size = crate::MIN_WINDOW_SIZE;
    let window = Rectangle::with_size(size);
    // Alone, and beside the sidebar, which leaves it half the width.
    for file in [None, Some(root)] {
        let app = smallest(&Options {
            fullscreen: false,
            file: file.clone(),
        });
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            (size.width, size.height),
            app.view(),
        );
        let page = ui.find(selector::id(about::PAGE_ID)).unwrap().bounds();
        assert!(page.is_within(&window), "{file:?}: {page:?}");

        // Nothing is wider than the page: long lines and addresses wrap.
        for label in [
            about::TITLE,
            about::DESCRIPTION,
            about::LICENSE_TEXT,
            about::REPOSITORY_URL,
            about::THIRD_PARTY,
            about::BUG_TEXT,
            about::BUG_REPORT_URL,
            about::WEBSITE_URL,
        ] {
            let bounds = ui.find(label).unwrap().bounds();
            assert!(
                bounds.x >= page.x && bounds.x + bounds.width <= page.x + page.width,
                "{file:?}: {label:?} is cut off: {bounds:?} in {page:?}"
            );
        }

        // The end of the page is below the window, and scrolling reaches it.
        let last = ui.find(about::WEBSITE_URL).unwrap();
        assert!(last.visible_bounds().is_none(), "{file:?}: it all fits?");
        ui.point_at(page.center());
        let _ = ui.simulate([iced::Event::Mouse(mouse::Event::WheelScrolled {
            delta: ScrollDelta::Pixels { x: 0.0, y: -5000.0 },
        })]);
        let last = ui.click(about::WEBSITE_URL).expect("visible now");
        assert!(last.visible_bounds().unwrap().is_within(&window));
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            vec![Message::LinkClicked(about::WEBSITE_URL.to_owned())],
            "{file:?}"
        );
    }
}

#[test]
fn the_link_is_in_reach_in_the_smallest_window() {
    let (_dir, root) = notes();
    let size = crate::MIN_WINDOW_SIZE;
    // The end of the empty screen is cut off there; the link is not, with
    // or without the sidebar.
    for file in [None, Some(root)] {
        let (mut app, _) = app_with(&Options {
            fullscreen: false,
            file: file.clone(),
        });
        let _ = send(&mut app, Message::WindowResized(size));
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            (size.width, size.height),
            app.view(),
        );
        let link = ui.click(about::TITLE).expect("the link shows");
        assert!(
            link.bounds().is_within(&Rectangle::with_size(size)) && link.bounds().height > 0.0,
            "{file:?}: {:?}",
            link.bounds()
        );
        assert_eq!(
            ui.into_messages().collect::<Vec<_>>(),
            vec![Message::ShowAbout],
            "{file:?}"
        );
    }
}

#[test]
fn back_is_in_reach_in_the_smallest_window() {
    let size = crate::MIN_WINDOW_SIZE;
    let app = smallest(&Options::default());
    let mut ui = iced_test::Simulator::with_size(
        iced::Settings::default(),
        (size.width, size.height),
        app.view(),
    );
    let back = ui.click(about::BACK).expect("Back shows without scrolling");
    assert!(back.bounds().is_within(&Rectangle::with_size(size)));
    assert_eq!(
        ui.into_messages().collect::<Vec<_>>(),
        vec![Message::CloseAbout]
    );
}

/// `MAHKU_SNAPSHOT_DIR=dir cargo test snapshot_of_the_about_page` writes
/// `dir/about-tiny-skia.png`, the About page, and
/// `dir/about-smallest-tiny-skia.png`, the page in the smallest window, for
/// a visual check.
#[test]
fn snapshot_of_the_about_page() {
    let (snapshots, _temp) = snapshot_dir();
    for name in ["about", "about-smallest", "about-empty"] {
        let _ = fs::remove_file(snapshots.join(format!("{name}-tiny-skia.png")));
    }

    let (mut app, _) = app_with(&Options::default());
    let empty = {
        let mut ui = iced_test::simulator(app.view());
        ui.snapshot(&Theme::Light).unwrap()
    };
    assert!(
        empty
            .matches_image(snapshots.join("about-empty.png"))
            .unwrap()
    );

    let _ = send(&mut app, Message::ShowAbout);
    let mut ui = iced_test::simulator(app.view());
    let page = ui.snapshot(&Theme::Light).unwrap();
    assert!(page.matches_image(snapshots.join("about.png")).unwrap());
    assert!(snapshots.join("about-tiny-skia.png").exists());
    assert!(
        !page
            .matches_image(snapshots.join("about-empty.png"))
            .unwrap(),
        "the page is not the empty screen"
    );

    let size = crate::MIN_WINDOW_SIZE;
    let app = smallest(&Options::default());
    let mut ui = iced_test::Simulator::with_size(
        iced::Settings::default(),
        (size.width, size.height),
        app.view(),
    );
    let small = ui.snapshot(&Theme::Light).unwrap();
    assert!(
        small
            .matches_image(snapshots.join("about-smallest.png"))
            .unwrap()
    );
    assert!(snapshots.join("about-smallest-tiny-skia.png").exists());
}
