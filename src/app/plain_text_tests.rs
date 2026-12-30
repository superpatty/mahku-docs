//! Tests of plain text documents in [`App`]: which files open as plain
//! text, that they open in the editor without a preview, and that editing,
//! saving, the unsaved-changes prompt and hot exit work as for Markdown.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::widget::text_editor::{Action, Edit};

use super::*;
use crate::document::SNIFF_LEN;
use crate::folder::{EntryKind, Row};
use crate::session::SESSION_FILE;
use crate::test_support::{
    FakeEngine, FakePlatform, Request, app_with, app_with_state, drive, send,
};

/// The first bytes of a PNG image.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

/// The first bytes of a ZIP archive.
const ZIP: &[u8] = b"PK\x03\x04\x14\0\0\0\x08\0";

fn options_for(path: &Path) -> Options {
    Options {
        fullscreen: false,
        file: Some(path.to_owned()),
    }
}

fn write_file(dir: &Path, name: &str, contents: impl AsRef<[u8]>) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, contents).unwrap();
    path
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() {
        let _ = send(app, Message::Edit(Action::Edit(Edit::Insert(c))));
    }
}

/// An app with `contents` loaded from `name` in a fresh temp dir.
fn opened(name: &str, contents: &str) -> (App, Arc<FakePlatform>, tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = write_file(dir.path(), name, contents);
    let (app, platform) = app_with(&options_for(&path));
    (app, platform, dir, path)
}

/// Asserts that `app` shows `path` as a clean plain text document holding
/// `text`, with no preview.
fn assert_plain_text(app: &App, path: &Path, text: &str) {
    let doc = app
        .markdown()
        .unwrap_or_else(|| panic!("{} is not in the editor", path.display()));
    assert!(!doc.is_markdown(), "{}", path.display());
    assert!(doc.preview().is_empty(), "{}", path.display());
    assert_eq!(doc.path(), Some(path));
    assert_eq!(doc.text(), text);
    assert!(!app.is_dirty());
    assert!(app.error().is_none());
    assert!(app.pdf().is_none());
}

#[test]
fn txt_and_log_files_open_as_plain_text_in_any_letter_case() {
    for name in [
        "notes.txt",
        "NOTES.TXT",
        "Notes.Txt",
        "server.log",
        "SERVER.LOG",
        "Server.Log",
    ] {
        let text = "# not a heading\r\n**plain**\n";
        let (app, _, _dir, path) = opened(name, text);
        assert_plain_text(&app, &path, text);
        assert_eq!(app.title(), format!("{name} - Mahku Docs"));
    }
}

#[test]
fn other_text_formats_and_extensionless_text_files_open_as_plain_text() {
    for (name, text) in [
        ("data.csv", "a,b\n1,2\n"),
        ("config.json", "{\"key\": [1, 2]}\n"),
        ("settings.yaml", "key: value\n"),
        ("Cargo.toml", "[package]\nname = \"x\"\n"),
        ("feed.xml", "<?xml version=\"1.0\"?>\n<a/>\n"),
        ("setup.ini", "[section]\nkey=value\n"),
        ("nginx.conf", "server { listen 80; }\n"),
        ("main.rs", "fn main() {}\n"),
        ("script.py", "print('hi')\n"),
        // No well-known extension, or none at all: the content decides.
        ("module.ts", "export const x = 1;\n"),
        ("notes.weird", "any text ünïcödé\n"),
        ("LICENSE", "MIT License\n"),
        ("Makefile", "all:\n\tcargo build\n"),
        ("README", ""),
    ] {
        let (app, _, _dir, path) = opened(name, text);
        assert_plain_text(&app, &path, text);
    }
}

#[test]
fn binary_files_stay_unsupported() {
    for (name, contents) in [
        ("photo.png", PNG),
        ("archive.zip", ZIP),
        ("blob", ZIP),
        ("latin1.dat", b"caf\xe9".as_slice()),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = write_file(dir.path(), name, contents);
        let (app, _) = app_with(&options_for(&path));
        let Screen::Other(document) = app.screen() else {
            panic!("{name}: placeholder expected");
        };
        assert_eq!(document.kind(), DocumentKind::Unsupported, "{name}");
        assert_eq!(document.path(), path);
        assert_eq!(app.document_path(), Some(path.as_path()));
        assert!(app.markdown().is_none(), "{name}");
        assert!(app.error().is_none(), "{name}");
        assert_eq!(app.title(), format!("{name} - Mahku Docs"));
    }
}

#[test]
fn markdown_and_pdf_open_as_before() {
    let (app, _, _dir, path) = opened("notes.md", "# Title\n");
    let doc = app.markdown().expect("markdown document");
    assert!(doc.is_markdown());
    assert_eq!(doc.path(), Some(path.as_path()));
    assert_eq!(preview::plain_text(doc.preview()), "Title");

    // By extension alone: the file is not looked at, here it does not exist.
    let (app, _) = app_with(&options_for(Path::new("paper.pdf")));
    assert!(app.pdf().is_some());

    // A new document is Markdown.
    let (mut app, _) = app_with(&Options::default());
    let _ = send(&mut app, Message::New);
    assert!(app.markdown().unwrap().is_markdown());
}

#[test]
fn a_known_extension_opens_without_a_look_at_the_content() {
    let (app, task) = App::with_services(
        &options_for(Path::new("missing.txt")),
        Arc::new(FakePlatform::default()),
        Arc::new(FakeEngine::default()),
        None,
    );
    // Straight to loading, which reports the missing file.
    let run = drive(task, None);
    assert_eq!(
        run.messages,
        vec![Message::Loaded(
            "missing.txt".into(),
            Err(FileError::NotFound)
        )]
    );
    assert!(matches!(app.screen(), Screen::Empty));
}

#[test]
fn an_unknown_extension_is_classified_in_a_task_then_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let license = write_file(dir.path(), "LICENSE", "MIT License\n");
    let (mut app, platform) = app_with(&Options::default());

    // Picked in the Open dialog: update does no I/O, a task classifies.
    platform.answer_open(Some(&license));
    let run = drive(app.update(Message::Open), None);
    assert_eq!(
        run.messages,
        vec![Message::OpenPathPicked(Some(license.clone()))]
    );
    let run = drive(
        app.update(Message::OpenPathPicked(Some(license.clone()))),
        None,
    );
    assert_eq!(
        run.messages,
        vec![Message::Classified(Document::with_kind(
            &license,
            DocumentKind::PlainText
        ))]
    );
    assert!(matches!(app.screen(), Screen::Empty), "nothing shown yet");

    let run = drive(app.update(run.messages[0].clone()), None);
    assert_eq!(
        run.messages,
        vec![Message::Loaded(
            license.clone(),
            Ok("MIT License\n".to_owned())
        )]
    );
    let _ = send(&mut app, run.messages[0].clone());
    assert_plain_text(&app, &license, "MIT License\n");
    assert_eq!(platform.requests(), vec![Request::PickOpen]);
}

#[test]
fn classifying_reads_only_the_start_of_the_file() {
    // Text for the whole sniffed part, then bytes that are not text: the
    // file is taken for text, so what follows was not read to classify it.
    let mut contents = vec![b'a'; SNIFF_LEN];
    contents.extend_from_slice(&[0xff, 0xfe, 0]);
    let dir = tempfile::tempdir().unwrap();
    let path = write_file(dir.path(), "long.out", &contents);
    let (mut app, _) = app_with(&Options::default());

    let run = drive(
        app.update(Message::OpenPathPicked(Some(path.clone()))),
        None,
    );
    assert_eq!(
        run.messages,
        vec![Message::Classified(Document::with_kind(
            &path,
            DocumentKind::PlainText
        ))]
    );

    // Loading reads all of it and refuses: nothing is shown lossily.
    let _ = send(&mut app, run.messages[0].clone());
    assert!(matches!(app.screen(), Screen::Empty));
    assert!(app.error().unwrap().contains("not valid UTF-8"));
}

#[test]
fn a_missing_file_with_an_unknown_extension_shows_the_placeholder() {
    let (app, task) = App::with_services(
        &options_for(Path::new("photo.png")),
        Arc::new(FakePlatform::default()),
        Arc::new(FakeEngine::default()),
        None,
    );
    assert!(matches!(app.screen(), Screen::Empty), "classified first");
    let run = drive(task, None);
    assert_eq!(
        run.messages,
        vec![Message::Classified(Document::with_kind(
            "photo.png",
            DocumentKind::Unsupported
        ))]
    );
}

#[test]
fn plain_text_is_edited_and_saved_like_markdown() {
    let (mut app, platform, _dir, path) = opened("notes.txt", "one\r\ntwo\n");
    type_text(&mut app, "# ");
    assert!(app.is_dirty());
    assert_eq!(app.title(), "*notes.txt - Mahku Docs");
    assert_eq!(app.markdown().unwrap().text(), "# one\r\ntwo\n");
    assert!(app.markdown().unwrap().preview().is_empty());
    assert_eq!(fs::read_to_string(&path).unwrap(), "one\r\ntwo\n");

    let _ = send(&mut app, Message::Save);
    assert_eq!(fs::read_to_string(&path).unwrap(), "# one\r\ntwo\n");
    assert!(!app.is_dirty());
    assert_eq!(app.title(), "notes.txt - Mahku Docs");
    assert!(platform.requests().is_empty(), "no dialog: it has a path");

    // Undoing an edit makes it clean again, as for Markdown.
    type_text(&mut app, "x");
    assert!(app.is_dirty());
    let _ = send(&mut app, Message::Edit(Action::Edit(Edit::Backspace)));
    assert!(!app.is_dirty());
}

#[test]
fn an_extensionless_text_file_is_saved_back_in_place() {
    let (mut app, platform, _dir, path) = opened("LICENSE", "MIT License\n");
    type_text(&mut app, "The ");
    let _ = send(&mut app, Message::Save);
    assert_eq!(fs::read_to_string(&path).unwrap(), "The MIT License\n");
    assert_plain_text(&app, &path, "The MIT License\n");
    assert!(platform.requests().is_empty(), "no dialog");
}

#[test]
fn save_as_suggests_the_plain_text_name_and_follows_the_new_name() {
    let (mut app, platform, dir, path) = opened("notes.txt", "text");
    let copy = dir.path().join("copy.log");
    platform.answer_save(Some(&copy));
    let _ = send(&mut app, Message::SaveAs);
    assert_eq!(
        platform.requests(),
        vec![Request::PickSave {
            file_name: "notes.txt".into(),
            directory: Some(dir.path().to_owned()),
        }]
    );
    assert_eq!(fs::read_to_string(&copy).unwrap(), "text");
    assert_plain_text(&app, &copy, "text");
    assert_eq!(fs::read_to_string(&path).unwrap(), "text");

    // Saved under a Markdown name it becomes Markdown, with a preview...
    let markdown = dir.path().join("copy.md");
    platform.answer_save(Some(&markdown));
    let _ = send(&mut app, Message::SaveAs);
    let doc = app.markdown().unwrap();
    assert!(doc.is_markdown());
    assert_eq!(preview::plain_text(doc.preview()), "text");

    // ...and a new Markdown document saved as .txt becomes plain text.
    let (mut app, platform) = app_with(&Options::default());
    let _ = send(&mut app, Message::New);
    type_text(&mut app, "# Draft");
    let draft = dir.path().join("draft.txt");
    platform.answer_save(Some(&draft));
    let _ = send(&mut app, Message::Save);
    assert_eq!(fs::read_to_string(&draft).unwrap(), "# Draft");
    assert_plain_text(&app, &draft, "# Draft");
}

#[test]
fn unsaved_plain_text_is_guarded_like_markdown() {
    let (mut app, _, dir, path) = opened("notes.txt", "text");
    let other = write_file(dir.path(), "other.log", "other");
    type_text(&mut app, "!");

    let _ = send(&mut app, Message::FileDropped(other.clone()));
    assert_eq!(app.pending(), Some(&PendingAction::OpenFile(other.clone())));
    assert_eq!(
        view::prompt_text(&app, app.pending().unwrap()),
        "Save changes to notes.txt before opening another file?"
    );

    // Saving from the prompt writes the file, then opens the other one.
    let _ = send(&mut app, Message::SaveAndContinue);
    assert_eq!(fs::read_to_string(&path).unwrap(), "!text");
    assert_plain_text(&app, &other, "other");

    // Closing a dirty plain text document asks too; discarding closes it.
    type_text(&mut app, "?");
    let _ = send(&mut app, Message::CloseDocument);
    assert_eq!(app.pending(), Some(&PendingAction::Close));
    let _ = send(&mut app, Message::DiscardAndContinue);
    assert!(matches!(app.screen(), Screen::Empty));
    assert_eq!(fs::read_to_string(&other).unwrap(), "other");

    // Without hot exit, closing the window asks as well.
    let (mut app, _, _dir, _) = opened("notes.txt", "text");
    type_text(&mut app, "!");
    assert!(!send(&mut app, Message::CloseRequested));
    assert_eq!(app.pending(), Some(&PendingAction::Quit));
}

#[test]
fn the_view_mode_does_not_apply_to_plain_text() {
    let (mut app, _, _dir, path) = opened("notes.txt", "text");
    // Cycling changes the mode Markdown documents use; the plain text
    // document itself has no preview to show in any of them.
    for _ in 0..ViewMode::ALL.len() {
        let _ = send(&mut app, Message::CycleViewMode);
        assert_plain_text(&app, &path, "text");
    }
    let _ = send(&mut app, Message::LinkClicked("https://example.org".into()));
    assert!(app.error().is_none());
}

#[test]
fn the_sidebar_lists_and_opens_plain_text_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    fs::create_dir(&root).unwrap();
    let _ = write_file(&root, "b.md", "# B\n");
    let _ = write_file(&root, "todo.txt", "todo");
    let _ = write_file(&root, "run.LOG", "log");
    let _ = write_file(&root, "LICENSE", "MIT");
    let _ = write_file(&root, "photo.png", PNG);
    let _ = write_file(&root, "archive.zip", ZIP);

    let (mut app, platform) = app_with(&options_for(&root));
    let entries: Vec<(String, EntryKind)> = app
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
        entries,
        vec![
            ("archive.zip".to_owned(), EntryKind::Unsupported),
            ("b.md".to_owned(), EntryKind::Markdown),
            ("LICENSE".to_owned(), EntryKind::Text),
            ("photo.png".to_owned(), EntryKind::Unsupported),
            ("run.LOG".to_owned(), EntryKind::Text),
            ("todo.txt".to_owned(), EntryKind::Text),
        ]
    );

    for (name, text) in [("todo.txt", "todo"), ("LICENSE", "MIT"), ("run.LOG", "log")] {
        let _ = send(&mut app, Message::OpenEntry(root.join(name)));
        assert_plain_text(&app, &root.join(name), text);
    }
    assert!(platform.requests().is_empty(), "no dialog");
}

mod hot_exit {
    use super::*;

    fn start(state: &Path) -> App {
        app_with_state(&Options::default(), state).0
    }

    fn start_with(state: &Path, file: &Path) -> App {
        app_with_state(&options_for(file), state).0
    }

    /// Asserts that `app` shows `path` as plain text with the unsaved
    /// `text`.
    fn assert_restored(app: &App, path: &Path, text: &str) {
        let doc = app.markdown().expect("restored");
        assert!(!doc.is_markdown());
        assert!(doc.preview().is_empty());
        assert_eq!(doc.path(), Some(path));
        assert_eq!(doc.text(), text);
        assert!(app.is_dirty());
        assert!(app.disk_conflict().is_none());
        assert!(app.parked().is_none());
    }

    #[test]
    fn unsaved_plain_text_edits_survive_closing_and_restarting() {
        for name in ["notes.txt", "LICENSE"] {
            let state = tempfile::tempdir().unwrap();
            let docs = tempfile::tempdir().unwrap();
            let path = write_file(docs.path(), name, "text\r\n");

            let mut app = start_with(state.path(), &path);
            assert_plain_text(&app, &path, "text\r\n");
            assert!(app.keeps_unsaved_work());
            type_text(&mut app, "# ");
            // Closing does not ask; it keeps the buffer, then exits.
            assert!(send(&mut app, Message::CloseRequested), "{name}: exits");
            assert!(app.pending().is_none());
            assert!(state.path().join(SESSION_FILE).exists());
            drop(app);
            assert_eq!(fs::read_to_string(&path).unwrap(), "text\r\n");

            // No arguments: the file comes back as plain text, edits and all.
            let mut app = start(state.path());
            assert_restored(&app, &path, "# text\r\n");
            assert_eq!(app.title(), format!("*{name} - Mahku Docs"));

            // The same file on the command line restores the edits too.
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            let mut app = start_with(state.path(), &path);
            assert_restored(&app, &path, "# text\r\n");

            // Saving writes the file and empties the session.
            let _ = send(&mut app, Message::Save);
            assert_eq!(fs::read_to_string(&path).unwrap(), "# text\r\n");
            assert!(!state.path().join(SESSION_FILE).exists());
            assert_plain_text(&app, &path, "# text\r\n");
        }
    }

    #[test]
    fn a_plain_text_file_changed_on_disk_asks_which_version_to_keep() {
        let state = tempfile::tempdir().unwrap();
        let docs = tempfile::tempdir().unwrap();
        let path = write_file(docs.path(), "notes.txt", "base");
        let mut app = start_with(state.path(), &path);
        type_text(&mut app, "!");
        assert!(send(&mut app, Message::CloseRequested));
        drop(app);
        fs::write(&path, "changed elsewhere").unwrap();

        let mut app = start(state.path());
        assert_eq!(app.disk_conflict(), Some(&Conflict::Changed));
        assert_eq!(app.markdown().unwrap().text(), "!base");
        assert!(!app.markdown().unwrap().is_markdown());

        let _ = send(&mut app, Message::LoadDiskVersion);
        assert!(app.disk_conflict().is_none());
        assert_plain_text(&app, &path, "changed elsewhere");
    }

    #[test]
    fn a_binary_file_on_the_command_line_parks_the_stored_document() {
        let state = tempfile::tempdir().unwrap();
        let docs = tempfile::tempdir().unwrap();
        let notes = write_file(docs.path(), "notes.txt", "text");
        let mut app = start_with(state.path(), &notes);
        type_text(&mut app, "!");
        assert!(send(&mut app, Message::CloseRequested));
        drop(app);

        let photo = write_file(docs.path(), "photo.png", PNG);
        let app = start_with(state.path(), &photo);
        assert!(matches!(app.screen(), Screen::Other(_)));
        assert_eq!(app.parked().unwrap().text, "!text");
        assert_eq!(app.parked().unwrap().path.as_deref(), Some(notes.as_path()));
    }

    #[test]
    fn another_text_file_on_the_command_line_parks_the_stored_document() {
        let state = tempfile::tempdir().unwrap();
        let docs = tempfile::tempdir().unwrap();
        let notes = write_file(docs.path(), "notes.txt", "text");
        let mut app = start_with(state.path(), &notes);
        type_text(&mut app, "!");
        assert!(send(&mut app, Message::CloseRequested));
        drop(app);

        let other = write_file(docs.path(), "Makefile", "all:\n");
        let mut app = start_with(state.path(), &other);
        assert_plain_text(&app, &other, "all:\n");
        assert_eq!(app.parked().unwrap().text, "!text");

        // Restoring the parked document brings it back as plain text.
        let _ = send(&mut app, Message::RestoreParked);
        let doc = app.markdown().unwrap();
        assert_eq!(doc.text(), "!text");
        assert_eq!(doc.path(), Some(notes.as_path()));
        assert!(!doc.is_markdown());
        assert!(app.parked().is_none());
    }
}
