//! Tests of the files the application cannot open, through the real view:
//! the sidebar marks them, a double click asks whether to open one with the
//! system's default application, yes hands it to the desktop (a fake here:
//! nothing is ever started), and no changes nothing.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::keyboard::key::Named;
use iced::widget::Id;
use iced::widget::text_editor::{Action, Edit};
use iced::{Rectangle, Theme};
use iced_test::selector::{self, Candidate};

use super::*;
use crate::folder::{EntryKind, Row};
use crate::test_support::{FakePlatform, Harness, Request, app_with, send, snapshot_dir};

/// The first bytes of a PNG image.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

/// The first bytes of a ZIP archive.
const ZIP: &[u8] = b"PK\x03\x04\x14\0\0\0\x08\0";

/// A folder `notes` in a temp dir: three documents, an image, and an archive
/// in a subfolder.
fn notes() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    fs::create_dir_all(root.join("sub")).unwrap();
    let files: [(&str, &[u8]); 5] = [
        ("b.md", b"# B\n"),
        ("A.pdf", b"%PDF"),
        ("todo.txt", b"todo"),
        ("image.png", PNG),
        ("sub/archive.zip", ZIP),
    ];
    for (name, contents) in files {
        fs::write(root.join(name), contents).unwrap();
    }
    (dir, root)
}

/// The app with `root` in the sidebar, driven through its view.
fn harness(root: &Path) -> (Harness, Arc<FakePlatform>) {
    let (app, platform) = app_with(&Options {
        fullscreen: false,
        file: Some(root.to_owned()),
    });
    (Harness::new(app), platform)
}

/// Two clicks on the sidebar row of `name`, one right after the other and
/// in the same place, whatever the first one changed.
fn double_click(ui: &mut Harness, name: &str) {
    let row = ui
        .find(name)
        .unwrap_or_else(|| panic!("{name} is not shown"))
        .bounds()
        .center();
    let _ = ui.click_at(row);
    let _ = ui.click_at(row);
}

/// The app with `root` in the sidebar and the dialog asking about
/// `image.png`, after a double click on it.
fn asking(root: &Path) -> (Harness, Arc<FakePlatform>) {
    let (mut ui, platform) = harness(root);
    double_click(&mut ui, "image.png");
    assert_eq!(
        ui.app.asking_to_open(),
        Some(root.join("image.png").as_path())
    );
    (ui, platform)
}

/// Where the marks of unsupported files are in the view.
fn marks(ui: &mut Harness) -> Vec<Rectangle> {
    let id = Id::new(sidebar::UNSUPPORTED_MARK_ID);
    let mut found = Vec::new();
    // Never selects, so every widget is looked at.
    let _ = ui.find(|candidate: Candidate<'_>| -> Option<()> {
        if candidate.id() == Some(&id) {
            found.push(candidate.bounds());
        }
        None
    });
    found
}

/// Whether one of `marks` is left of the text `name`, on its row.
fn is_marked(ui: &mut Harness, marks: &[Rectangle], name: &str) -> bool {
    let row = ui
        .find(name)
        .unwrap_or_else(|| panic!("{name} is not shown"))
        .bounds();
    marks.iter().any(|mark| {
        let middle = mark.center().y;
        middle > row.y && middle < row.y + row.height && mark.x + mark.width <= row.x
    })
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        let _ = send(app, Message::Edit(Action::Edit(Edit::Insert(c))));
    }
}

#[test]
fn unsupported_files_are_listed_with_a_mark_and_documents_without() {
    let (_dir, root) = notes();
    let (mut ui, _) = harness(&root);
    ui.send(Message::ToggleDir(root.join("sub")));

    let kinds: Vec<(String, EntryKind)> = ui
        .app
        .folder()
        .unwrap()
        .rows()
        .iter()
        .filter_map(|row| match row {
            Row::Entry { entry, .. } => Some((entry.name.clone(), entry.kind)),
            _ => None,
        })
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("sub".to_owned(), EntryKind::Folder),
            ("archive.zip".to_owned(), EntryKind::Unsupported),
            ("A.pdf".to_owned(), EntryKind::Pdf),
            ("b.md".to_owned(), EntryKind::Markdown),
            ("image.png".to_owned(), EntryKind::Unsupported),
            ("todo.txt".to_owned(), EntryKind::Text),
        ]
    );

    let marks = marks(&mut ui);
    assert_eq!(marks.len(), 2, "one per unsupported file: {marks:?}");
    for mark in &marks {
        // The image, not an empty space where it would be.
        assert!((mark.width - sidebar::UNSUPPORTED_MARK_SIZE).abs() < f32::EPSILON);
        assert!((mark.height - sidebar::UNSUPPORTED_MARK_SIZE).abs() < f32::EPSILON);
    }
    for (name, marked) in [
        ("archive.zip", true),
        ("image.png", true),
        ("A.pdf", false),
        ("b.md", false),
        ("todo.txt", false),
        ("sub", false),
    ] {
        assert_eq!(is_marked(&mut ui, &marks, name), marked, "{name}");
    }
    // Documents keep their tags.
    for tag in [sidebar::MARKDOWN_TAG, sidebar::PDF_TAG, sidebar::TEXT_TAG] {
        assert!(ui.find(tag).is_some(), "missing {tag:?}");
    }

    // Nothing is marked in a folder of documents.
    fs::remove_file(root.join("image.png")).unwrap();
    ui.send(Message::ToggleDir(root.join("sub")));
    ui.send(Message::RefreshFolder);
    assert!(ui.find("image.png").is_none());
    assert_eq!(self::marks(&mut ui), vec![]);
}

#[test]
fn a_single_click_on_an_unsupported_file_does_nothing() {
    let (_dir, root) = notes();
    let (mut ui, platform) = harness(&root);
    ui.send(Message::OpenEntry(root.join("b.md")));
    type_text(&mut ui.app, "draft ");
    ui.sent.clear();

    let _ = ui.click("image.png");
    assert_eq!(ui.sent, vec![], "no message at all");
    assert!(ui.app.asking_to_open().is_none());
    assert!(ui.app.pending().is_none(), "nothing asks to replace it");
    assert_eq!(ui.app.document_path(), Some(root.join("b.md").as_path()));
    assert_eq!(ui.app.markdown().unwrap().text(), "draft # B\n");
    assert_eq!(platform.requests(), vec![]);
}

#[test]
fn a_double_click_on_an_unsupported_file_asks_to_open_it_externally() {
    let (_dir, root) = notes();
    let (mut ui, platform) = harness(&root);
    let image = root.join("image.png");
    assert!(ui.find(view::OPEN_EXTERNALLY).is_none(), "not asking yet");

    double_click(&mut ui, "image.png");
    assert_eq!(ui.sent, vec![Message::AskOpenExternally(image.clone())]);
    assert_eq!(ui.app.asking_to_open(), Some(image.as_path()));
    // The dialog names the file and offers both answers.
    assert_eq!(
        view::open_externally_text(&image),
        "Open image.png with the default application?"
    );
    for expected in [
        "Open image.png with the default application?",
        view::OPEN_EXTERNALLY_HINT,
        view::OPEN_EXTERNALLY,
        view::CANCEL,
    ] {
        assert!(ui.find(expected).is_some(), "missing {expected:?}");
    }
    assert!(
        ui.find(selector::id(view::OPEN_EXTERNALLY_DIALOG_ID))
            .is_some()
    );
    // Asking opens nothing, here or elsewhere.
    assert_eq!(platform.requests(), vec![]);
    assert!(matches!(ui.app.screen(), Screen::Empty));
    assert!(ui.app.error().is_none());
}

#[test]
fn a_file_in_a_subfolder_is_asked_about_by_its_full_path() {
    let (_dir, root) = notes();
    let (mut ui, platform) = harness(&root);
    ui.send(Message::ToggleDir(root.join("sub")));
    double_click(&mut ui, "archive.zip");
    assert!(
        ui.find("Open archive.zip with the default application?")
            .is_some()
    );
    let _ = ui.click(view::OPEN_EXTERNALLY);
    assert_eq!(
        platform.requests(),
        vec![Request::OpenPath(root.join("sub/archive.zip"))]
    );
}

#[test]
fn confirming_opens_the_file_with_the_default_application() {
    let (_dir, root) = notes();
    let (mut ui, platform) = asking(&root);

    let _ = ui.click(view::OPEN_EXTERNALLY);
    assert_eq!(
        platform.requests(),
        vec![Request::OpenPath(root.join("image.png"))],
        "handed to the desktop, once"
    );
    assert!(ui.app.asking_to_open().is_none(), "the dialog closed");
    assert!(ui.find(view::OPEN_EXTERNALLY).is_none());
    assert!(ui.app.error().is_none());
    // The app itself shows what it showed before.
    assert!(matches!(ui.app.screen(), Screen::Empty));
    assert!(ui.app.folder().is_some());
}

/// Something the user does to answer the dialog.
type Answer = fn(&mut Harness);

#[test]
fn declining_closes_the_dialog_and_changes_nothing_else() {
    let (_dir, root) = notes();
    let decline: [(&str, Answer); 3] = [
        ("the Cancel button", |ui| {
            let _ = ui.click(view::CANCEL);
        }),
        ("Esc", |ui| {
            let _ = ui.tap_key(Named::Escape);
        }),
        // The toolbar's New button is under the backdrop.
        ("a click outside the dialog", |ui| {
            let _ = ui.click(view::NEW);
        }),
    ];
    for (how, decline) in decline {
        let (mut ui, platform) = harness(&root);
        ui.send(Message::OpenEntry(root.join("b.md")));
        type_text(&mut ui.app, "draft ");
        double_click(&mut ui, "image.png");
        assert!(ui.app.asking_to_open().is_some(), "{how}");
        ui.sent.clear();

        decline(&mut ui);
        assert_eq!(ui.sent, vec![Message::CancelOpenExternally], "{how}");
        assert!(ui.app.asking_to_open().is_none(), "{how}");
        assert!(ui.find(view::OPEN_EXTERNALLY).is_none(), "{how}");
        assert!(platform.requests().is_empty(), "{how}: nothing opened");
        // The document under the dialog is as it was.
        assert_eq!(ui.app.document_path(), Some(root.join("b.md").as_path()));
        assert_eq!(ui.app.markdown().unwrap().text(), "draft # B\n", "{how}");
        assert!(ui.app.is_dirty(), "{how}");
        assert!(ui.app.pending().is_none(), "{how}");
        assert!(ui.app.error().is_none(), "{how}");
        assert!(!ui.app.sidebar_collapsed(), "{how}");
    }
}

#[test]
fn nothing_under_the_dialog_reacts_while_it_asks() {
    use iced::keyboard::{self, Key, Location, Modifiers, key::Code, key::Physical};

    let (_dir, root) = notes();
    let (mut ui, platform) = harness(&root);
    ui.send(Message::OpenEntry(root.join("b.md")));
    // The editor has focus and takes what is typed...
    let _ = ui.click(selector::id(view::EDITOR_ID));
    let _ = ui.typewrite("a");
    let text = ui.app.markdown().unwrap().text().to_owned();
    assert!(text.contains('a') && text.len() == 5, "{text:?}");

    // ...until the dialog shows.
    double_click(&mut ui, "image.png");
    ui.sent.clear();
    let _ = ui.typewrite("zzz");
    let ctrl_n = iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Character("n".into()),
        modified_key: Key::Character("n".into()),
        physical_key: Physical::Code(Code::KeyN),
        location: Location::Standard,
        modifiers: Modifiers::COMMAND,
        text: None,
        repeat: false,
    });
    let _ = ui.simulate([ctrl_n]);
    let _ = ui.tap_key(Named::F5);
    assert_eq!(ui.sent, vec![], "no key reaches the app");
    assert_eq!(ui.app.markdown().unwrap().text(), text);
    assert!(ui.app.pending().is_none(), "Ctrl+N did not ask to save");
    assert!(ui.app.asking_to_open().is_some(), "still asking");
    assert_eq!(platform.requests(), vec![]);

    // Answering brings the shortcuts back.
    let _ = ui.tap_key(Named::Escape);
    let _ = ui.tap_key(Named::F5);
    assert_eq!(
        ui.sent[..2],
        [Message::CancelOpenExternally, Message::RefreshFolder]
    );
}

#[test]
fn a_double_click_on_a_document_opens_it_like_a_click() {
    let (_dir, root) = notes();
    let (mut ui, platform) = harness(&root);

    double_click(&mut ui, "b.md");
    let clicks: Vec<&Message> = ui
        .sent
        .iter()
        .filter(|message| !matches!(message, Message::Loaded(..)))
        .collect();
    let open = Message::OpenEntry(root.join("b.md"));
    assert_eq!(clicks, vec![&open, &open], "two clicks, nothing else");
    assert_eq!(ui.app.markdown().unwrap().text(), "# B\n");
    assert_eq!(ui.app.document_path(), Some(root.join("b.md").as_path()));
    assert!(ui.app.asking_to_open().is_none(), "no dialog");
    assert!(ui.find(view::OPEN_EXTERNALLY).is_none());
    assert!(platform.requests().is_empty(), "nothing opened elsewhere");

    // The same for the other kinds of documents.
    double_click(&mut ui, "todo.txt");
    assert_eq!(
        ui.app.document_path(),
        Some(root.join("todo.txt").as_path())
    );
    double_click(&mut ui, "A.pdf");
    assert_eq!(ui.app.pdf().unwrap().path(), root.join("A.pdf"));
    assert!(ui.app.asking_to_open().is_none());
    assert!(
        !ui.sent
            .iter()
            .any(|message| matches!(message, Message::AskOpenExternally(_)))
    );
    assert_eq!(platform.requests(), vec![]);
}

#[test]
fn a_failed_launch_shows_an_error() {
    let (_dir, root) = notes();
    let (mut ui, platform) = asking(&root);
    platform.fail_links("no application is registered");

    let _ = ui.click(view::OPEN_EXTERNALLY);
    assert_eq!(platform.requests().len(), 1);
    assert!(ui.app.asking_to_open().is_none(), "the dialog closed");
    let error = format!(
        "Could not open {}: no application is registered",
        root.join("image.png").display()
    );
    assert_eq!(ui.app.error(), Some(error.as_str()));
    assert!(ui.find(error.as_str()).is_some(), "in the error bar");
    let _ = ui.click(view::DISMISS);
    assert!(ui.app.error().is_none());
}

#[test]
fn closing_the_window_closes_the_dialog_first() {
    let (_dir, root) = notes();
    let (mut ui, platform) = harness(&root);
    ui.send(Message::New);
    type_text(&mut ui.app, "draft");
    double_click(&mut ui, "image.png");
    assert!(ui.app.asking_to_open().is_some());

    // The unsaved-changes prompt is what the user has to see now.
    ui.send(Message::CloseRequested);
    assert!(ui.app.asking_to_open().is_none());
    assert_eq!(ui.app.pending(), Some(&PendingAction::Quit));
    assert!(ui.find(view::OPEN_EXTERNALLY).is_none());
    assert!(ui.find(view::SAVE_CHANGES).is_some());
    assert_eq!(platform.requests(), vec![]);
}

#[test]
fn answers_without_a_question_do_nothing() {
    let (mut app, platform) = app_with(&Options::default());
    for message in [Message::OpenExternally, Message::CancelOpenExternally] {
        let _ = send(&mut app, message);
        assert!(app.asking_to_open().is_none());
    }
    assert_eq!(platform.requests(), vec![]);
    assert!(app.error().is_none());

    // Each question is answered once.
    let path = PathBuf::from("/docs/photo.png");
    let _ = send(&mut app, Message::AskOpenExternally(path.clone()));
    assert!(format!("{app:?}").contains("asking_to_open: Some(\"/docs/photo.png\")"));
    let _ = send(&mut app, Message::OpenExternally);
    let _ = send(&mut app, Message::OpenExternally);
    assert_eq!(platform.requests(), vec![Request::OpenPath(path)]);
}

#[cfg(unix)]
#[test]
fn a_name_that_is_not_unicode_reaches_the_desktop_unchanged() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let path = Path::new("/docs").join(OsStr::from_bytes(b"caf\xe9.bin"));
    let (mut app, platform) = app_with(&Options::default());
    let _ = send(&mut app, Message::AskOpenExternally(path.clone()));
    assert_eq!(
        view::open_externally_text(&path),
        "Open caf\u{fffd}.bin with the default application?"
    );
    let _ = send(&mut app, Message::OpenExternally);
    assert_eq!(platform.requests(), vec![Request::OpenPath(path)]);
}

#[test]
fn the_dialog_fits_the_smallest_window() {
    let (_dir, root) = notes();
    let (mut app, _) = app_with(&Options {
        fullscreen: false,
        file: Some(root.clone()),
    });
    let size = crate::MIN_WINDOW_SIZE;
    let _ = send(&mut app, Message::WindowResized(size));
    let _ = send(&mut app, Message::AskOpenExternally(root.join("image.png")));
    let window = Rectangle::with_size(size);
    for (label, message) in [
        (view::CANCEL, Message::CancelOpenExternally),
        (view::OPEN_EXTERNALLY, Message::OpenExternally),
    ] {
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            (size.width, size.height),
            app.view(),
        );
        let button = ui.click(label).unwrap_or_else(|_| panic!("no {label:?}"));
        assert!(
            button.bounds().is_within(&window),
            "{label:?} is cut off: {:?}",
            button.bounds()
        );
        assert_eq!(ui.into_messages().collect::<Vec<_>>(), vec![message]);
    }
}

/// `MAHKU_SNAPSHOT_DIR=dir cargo test snapshot_of_the_open_externally_dialog`
/// writes `dir/open-externally-tiny-skia.png`: the dialog over a folder with
/// a document open, for a visual check.
#[test]
fn snapshot_of_the_open_externally_dialog() {
    let (_dir, root) = notes();
    let (mut app, _) = app_with(&Options {
        fullscreen: false,
        file: Some(root.clone()),
    });
    let _ = send(&mut app, Message::OpenEntry(root.join("b.md")));
    let (snapshots, _temp) = snapshot_dir();
    for name in ["open-externally-before", "open-externally"] {
        let _ = fs::remove_file(snapshots.join(format!("{name}-tiny-skia.png")));
    }

    let before = {
        let mut ui = iced_test::simulator(app.view());
        ui.snapshot(&Theme::Light).unwrap()
    };
    assert!(
        before
            .matches_image(snapshots.join("open-externally-before.png"))
            .unwrap()
    );

    let _ = send(&mut app, Message::AskOpenExternally(root.join("image.png")));
    let mut ui = iced_test::simulator(app.view());
    let asking = ui.snapshot(&Theme::Light).unwrap();
    assert!(
        asking
            .matches_image(snapshots.join("open-externally.png"))
            .unwrap()
    );
    assert!(snapshots.join("open-externally-tiny-skia.png").exists());
    assert!(
        !asking
            .matches_image(snapshots.join("open-externally-before.png"))
            .unwrap(),
        "the dialog and its backdrop are drawn"
    );
}
