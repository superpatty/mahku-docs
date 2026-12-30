//! Tests that the editor has the keyboard when it should, through the real
//! view and without a click in it: after a document is created or opened in
//! any of the ways there are, and across the changes of the view that used
//! to take its focus away (the view mode, the sidebar, a bar above the
//! document). And that it does not take the keyboard when it should not.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::{Point, Rectangle};
use iced_test::selector;

use super::*;
use crate::pdf_view::ZOOM_INPUT_ID;
use crate::session::SESSION_FILE;
use crate::test_support::{FakePlatform, Harness, send};

/// Ctrl, or Cmd on macOS.
const COMMAND: Modifiers = Modifiers::COMMAND;
const SHIFT: Modifiers = Modifiers::SHIFT;
const NONE: Modifiers = Modifiers::empty();

/// A Markdown and a plain text file name: both kinds open in the editor.
const KINDS: [&str; 2] = ["notes.md", "notes.txt"];

fn options(file: Option<&Path>) -> Options {
    Options {
        fullscreen: false,
        file: file.map(Path::to_owned),
    }
}

/// The app as it starts without arguments, shown.
fn started() -> (Harness, Arc<FakePlatform>) {
    Harness::start(&options(None), None)
}

/// `name` holding `contents` in a new temp dir.
fn file(name: &str, contents: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    fs::write(&path, contents).unwrap();
    (dir, path)
}

/// A folder `notes` in a temp dir: two documents, an image and a subfolder.
fn notes() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("notes");
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("b.md"), "old").unwrap();
    fs::write(root.join("todo.txt"), "old").unwrap();
    fs::write(root.join("image.png"), b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
    fs::write(root.join("sub/inner.md"), "inner").unwrap();
    (dir, root)
}

fn doc(ui: &Harness) -> &MarkdownDoc {
    ui.app.markdown().expect("a text document")
}

fn text(ui: &Harness) -> &str {
    doc(ui).text()
}

fn letter(c: &str) -> Key {
    Key::Character(c.into())
}

/// Where the editor is on screen, if it is.
fn editor(ui: &mut Harness) -> Option<Rectangle> {
    ui.find(selector::id(view::EDITOR_ID))
        .map(|target| target.bounds())
}

/// Whether the editor is on screen and has the keyboard.
fn editor_has_focus(ui: &mut Harness) -> bool {
    let focused = ui
        .find(selector::is_focused())
        .map(|target| target.bounds());
    focused.is_some() && focused == editor(ui)
}

/// Types `typed` without a click anywhere and asserts that it went into
/// the document, at the caret.
#[track_caller]
fn assert_typing_reaches_the_editor(ui: &mut Harness, typed: &str, expected: &str) {
    assert!(editor_has_focus(ui), "the editor has the keyboard");
    let _ = ui.typewrite(typed);
    assert_eq!(text(ui), expected);
}

/// Types a letter and asserts that it went nowhere.
#[track_caller]
fn assert_typing_is_ignored(ui: &mut Harness) {
    assert!(
        !editor_has_focus(ui),
        "the editor does not have the keyboard"
    );
    let before = ui.app.markdown().map(|doc| doc.text().to_owned());
    let _ = ui.typewrite("z");
    assert_eq!(ui.app.markdown().map(|doc| doc.text().to_owned()), before);
}

// A new or opened document has the keyboard (mahku-1kq).

#[test]
fn a_new_document_takes_typing_without_a_click() {
    // In split view (the pane grid is new on this frame) and with the
    // editor alone.
    for mode in [ViewMode::Split, ViewMode::Editor] {
        let (mut ui, _) = started();
        ui.send(Message::SetViewMode(mode));
        ui.send(Message::New);
        assert_eq!(ui.app.view_mode(), mode);
        assert_typing_reaches_the_editor(&mut ui, "hello", "hello");
        // It keeps the keyboard on the frames that follow.
        assert_typing_reaches_the_editor(&mut ui, " there", "hello there");
        assert!(ui.app.is_dirty());
    }
}

#[test]
fn the_new_button_and_ctrl_n_leave_the_keyboard_in_the_editor() {
    let (mut ui, _) = started();
    let _ = ui.click(view::NEW);
    assert_typing_reaches_the_editor(&mut ui, "a", "a");

    // Ctrl+N from another screen.
    ui.send(Message::DiscardAndContinue);
    ui.send(Message::CloseDocument);
    ui.send(Message::DiscardAndContinue);
    assert!(matches!(ui.app.screen(), Screen::Empty));
    let _ = ui.press(letter("n"), COMMAND);
    assert_typing_reaches_the_editor(&mut ui, "b", "b");
}

#[test]
fn a_loaded_document_takes_typing_without_a_click() {
    for name in KINDS {
        for mode in [ViewMode::Split, ViewMode::Editor] {
            let (mut ui, _) = started();
            ui.send(Message::SetViewMode(mode));
            ui.send(Message::Loaded(
                PathBuf::from("/notes").join(name),
                Ok("old".to_owned()),
            ));
            assert_typing_reaches_the_editor(&mut ui, "new ", "new old");
        }
    }
}

#[test]
fn a_document_from_the_open_dialog_takes_typing() {
    for name in KINDS {
        let (_dir, path) = file(name, "old");
        let (mut ui, platform) = started();
        platform.answer_open(Some(&path));
        let _ = ui.press(letter("o"), COMMAND);
        assert_eq!(ui.app.document_path(), Some(path.as_path()));
        assert_typing_reaches_the_editor(&mut ui, "new ", "new old");
    }
}

#[test]
fn a_document_clicked_in_the_sidebar_takes_typing() {
    for name in ["b.md", "todo.txt"] {
        let (_dir, root) = notes();
        let (mut ui, _) = Harness::start(&options(Some(&root)), None);
        let _ = ui.click(name);
        assert_eq!(ui.app.document_path(), Some(root.join(name).as_path()));
        assert_typing_reaches_the_editor(&mut ui, "new ", "new old");
    }
}

#[test]
fn a_document_from_the_command_line_takes_typing() {
    for name in KINDS {
        let (_dir, path) = file(name, "old");
        // Without hot exit the file opens right away; with it, after the
        // session was looked at.
        let state = tempfile::tempdir().unwrap();
        for state in [None, Some(state.path())] {
            let (mut ui, _) = Harness::start(&options(Some(&path)), state);
            assert_eq!(ui.app.document_path(), Some(path.as_path()));
            assert_typing_reaches_the_editor(&mut ui, "new ", "new old");
        }
    }
}

#[test]
fn a_dropped_file_takes_typing() {
    for name in KINDS {
        let (_dir, path) = file(name, "old");
        let (mut ui, _) = started();
        ui.send(Message::FilesDragged);
        ui.send(Message::FileDropped(path.clone()));
        assert_eq!(ui.app.document_path(), Some(path.as_path()));
        assert_typing_reaches_the_editor(&mut ui, "new ", "new old");
    }
}

#[test]
fn a_document_restored_from_the_last_session_takes_typing() {
    for name in KINDS {
        let (_dir, path) = file(name, "old");
        let state = tempfile::tempdir().unwrap();
        let (mut ui, _) = Harness::start(&options(Some(&path)), Some(state.path()));
        assert_typing_reaches_the_editor(&mut ui, "kept ", "kept old");
        assert!(send(&mut ui.app, Message::CloseRequested), "closed");
        drop(ui);

        // The next start shows the unsaved text with the caret where it
        // was, and typing goes on from there.
        let (mut ui, _) = Harness::start(&options(None), Some(state.path()));
        assert_eq!(text(&ui), "kept old");
        assert!(ui.app.is_dirty());
        assert_typing_reaches_the_editor(&mut ui, "and ", "kept and old");
    }
}

#[test]
fn a_document_opened_behind_the_preview_waits_for_the_editor() {
    let (mut ui, _) = started();
    ui.send(Message::SetViewMode(ViewMode::Preview));
    ui.send(Message::New);
    // No editor on screen: nothing has the keyboard and nothing is typed.
    assert_eq!(editor(&mut ui), None);
    assert!(ui.find(selector::is_focused()).is_none());
    let _ = ui.typewrite("z");
    assert_eq!(text(&ui), "");
    // A mode with the editor gives it the keyboard.
    let _ = ui.press(letter("e"), COMMAND);
    assert_eq!(ui.app.view_mode(), ViewMode::Split);
    assert_typing_reaches_the_editor(&mut ui, "a", "a");
}

#[test]
fn a_document_that_replaces_another_takes_typing() {
    let (_dir, root) = notes();
    let (mut ui, _) = Harness::start(&options(Some(&root)), None);
    // From a PDF, and from another text document.
    ui.send(Message::Classified(Document::new(PathBuf::from(
        "paper.pdf",
    ))));
    assert!(ui.app.pdf().is_some());
    let _ = ui.click("b.md");
    assert_typing_reaches_the_editor(&mut ui, "new ", "new old");
    ui.send(Message::Save);
    let _ = ui.click("todo.txt");
    assert_eq!(
        ui.app.document_path(),
        Some(root.join("todo.txt").as_path())
    );
    assert_typing_reaches_the_editor(&mut ui, "more ", "more old");
}

// Changing the view mode keeps the keyboard in the editor (mahku-8ps).

/// A Markdown document holding `contents`, as opened from a file: the
/// editor has the keyboard and the caret is at the start.
fn editing(contents: &str) -> Harness {
    let (mut ui, _) = started();
    ui.send(Message::Loaded(
        "/notes/notes.md".into(),
        Ok(contents.to_owned()),
    ));
    assert!(editor_has_focus(&mut ui));
    ui
}

#[test]
fn ctrl_e_keeps_the_keyboard_in_the_editor() {
    let mut ui = editing("");
    let _ = ui.typewrite("a");
    let _ = ui.press(letter("e"), COMMAND);
    assert_eq!(ui.app.view_mode(), ViewMode::Editor);
    assert_typing_reaches_the_editor(&mut ui, "b", "ab");

    // The preview alone has no editor; after it, split view has the
    // keyboard in the editor again.
    let _ = ui.press(letter("e"), COMMAND);
    assert_eq!(ui.app.view_mode(), ViewMode::Preview);
    assert_typing_is_ignored(&mut ui);
    let _ = ui.press(letter("e"), COMMAND);
    assert_eq!(ui.app.view_mode(), ViewMode::Split);
    assert_typing_reaches_the_editor(&mut ui, "c", "abc");
}

#[test]
fn the_view_mode_buttons_keep_the_keyboard_in_the_editor() {
    let mut ui = editing("");
    let _ = ui.typewrite("a");
    for (mode, expected) in [
        (ViewMode::Editor, "ab"),
        (ViewMode::Split, "abb"),
        // The button of the mode that already shows.
        (ViewMode::Split, "abbb"),
    ] {
        let _ = ui.click(mode.label());
        assert_eq!(ui.app.view_mode(), mode);
        assert_typing_reaches_the_editor(&mut ui, "b", expected);
    }

    let _ = ui.click(ViewMode::Preview.label());
    assert_typing_is_ignored(&mut ui);
    let _ = ui.click(ViewMode::Editor.label());
    assert_typing_reaches_the_editor(&mut ui, "c", "abbbc");
}

#[test]
fn the_caret_and_the_selection_survive_a_view_mode_change() {
    let mut ui = editing("alpha beta gamma\nsecond line\n");
    // "beta" selected, the caret after it.
    for _ in 0..6 {
        let _ = ui.press(Key::Named(Named::ArrowRight), NONE);
    }
    for _ in 0..4 {
        let _ = ui.press(Key::Named(Named::ArrowRight), SHIFT);
    }
    let before = doc(&ui).content().cursor();
    assert_eq!(doc(&ui).content().selection().as_deref(), Some("beta"));

    for mode in [
        ViewMode::Editor,
        ViewMode::Preview,
        ViewMode::Split,
        ViewMode::Editor,
    ] {
        ui.send(Message::SetViewMode(mode));
        assert_eq!(doc(&ui).content().cursor(), before, "{mode:?}");
        assert_eq!(doc(&ui).content().selection().as_deref(), Some("beta"));
    }
    // Typing replaces the selection, as it would have before.
    let _ = ui.typewrite("B");
    assert_eq!(text(&ui), "alpha B gamma\nsecond line\n");
}

/// The line at the top of the editor: where a click on its first row puts
/// the caret.
fn first_visible_line(ui: &mut Harness) -> usize {
    let bounds = editor(ui).expect("the editor is shown");
    let _ = ui.click_at(Point::new(bounds.x + 40.0, bounds.y + 20.0));
    doc(ui).cursor().0
}

#[test]
fn the_scroll_position_survives_a_view_mode_change() {
    let lines = (0..200)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let scrolled = |switch: &[ViewMode]| {
        let mut ui = editing(&lines);
        let bounds = editor(&mut ui).unwrap();
        let _ = ui.scroll_at(bounds.center(), 50.0);
        assert_eq!(doc(&ui).cursor(), (0, 0), "scrolling leaves the caret");
        for mode in switch {
            ui.send(Message::SetViewMode(*mode));
        }
        first_visible_line(&mut ui)
    };

    let unchanged = scrolled(&[]);
    assert!(unchanged >= 40, "scrolled to line {unchanged}");
    assert_eq!(scrolled(&[ViewMode::Editor]), unchanged);
    assert_eq!(scrolled(&[ViewMode::Editor, ViewMode::Split]), unchanged);
    assert_eq!(scrolled(&[ViewMode::Preview, ViewMode::Split]), unchanged);
}

#[test]
fn a_view_mode_change_leaves_the_history_and_a_clean_document_alone() {
    let state = tempfile::tempdir().unwrap();
    let (_dir, path) = file("notes.md", "old");
    let (mut ui, _) = Harness::start(&options(Some(&path)), Some(state.path()));

    // A clean document stays clean, and nothing is stored for it.
    for _ in 0..3 {
        let _ = ui.press(letter("e"), COMMAND);
    }
    assert_eq!(ui.app.view_mode(), ViewMode::Split);
    assert!(!ui.app.is_dirty());
    assert!(!state.path().join(SESSION_FILE).exists());

    // What was typed before the change is undone after it, and redone.
    let _ = ui.typewrite("new ");
    let _ = ui.press(letter("e"), COMMAND);
    let _ = ui.press(letter("z"), COMMAND);
    assert_eq!(text(&ui), "old");
    assert!(!ui.app.is_dirty(), "back to the text of the file");
    let _ = ui.press(letter("y"), COMMAND);
    assert_eq!(text(&ui), "new old");
    assert!(ui.app.is_dirty());

    // Hot exit keeps the text and the view mode, as before.
    assert!(send(&mut ui.app, Message::CloseRequested), "closed");
    drop(ui);
    let (mut ui, _) = Harness::start(&options(None), Some(state.path()));
    assert_eq!(ui.app.view_mode(), ViewMode::Editor);
    assert_eq!(text(&ui), "new old");
    assert!(editor_has_focus(&mut ui));
}

// The editor keeps its place in the view, and its state with it.

#[test]
fn the_sidebar_coming_and_going_keeps_the_keyboard_in_the_editor() {
    let (_dir, root) = notes();
    let (mut ui, platform) = started();
    ui.send(Message::New);
    let _ = ui.typewrite("a");

    // A folder opens: the sidebar shows left of the editor.
    platform.answer_folder(Some(&root));
    let _ = ui.press(letter("o"), COMMAND | SHIFT);
    assert!(ui.app.folder().is_some());
    assert!(ui.find("b.md").is_some());
    assert_typing_reaches_the_editor(&mut ui, "b", "ab");

    // Collapsed and shown again.
    let _ = ui.press(letter("b"), COMMAND);
    assert!(ui.app.sidebar_collapsed());
    assert!(ui.find("b.md").is_none());
    assert_typing_reaches_the_editor(&mut ui, "c", "abc");
    let _ = ui.press(letter("b"), COMMAND);
    assert!(ui.find("b.md").is_some());
    assert_typing_reaches_the_editor(&mut ui, "d", "abcd");
}

#[test]
fn a_bar_coming_and_going_keeps_the_keyboard_in_the_editor() {
    let mut ui = editing("");
    let _ = ui.typewrite("a");
    let top = editor(&mut ui).unwrap().y;

    // An error shows above the document while it is being typed in.
    ui.send(Message::LinkOpened("x".into(), Err("no browser".into())));
    assert!(ui.app.error().is_some());
    assert!(editor(&mut ui).unwrap().y > top, "the bar is above");
    assert_typing_reaches_the_editor(&mut ui, "b", "ab");
    ui.send(Message::DismissError);
    assert!((editor(&mut ui).unwrap().y - top).abs() < f32::EPSILON);
    assert_typing_reaches_the_editor(&mut ui, "c", "abc");

    // The unsaved-changes prompt, asked and cancelled from the keyboard.
    let _ = ui.press(letter("w"), COMMAND);
    assert_eq!(ui.app.pending(), Some(&PendingAction::Close));
    ui.send(Message::CancelPending);
    assert_typing_reaches_the_editor(&mut ui, "d", "abcd");
}

#[test]
fn saving_markdown_as_plain_text_keeps_the_keyboard_in_the_editor() {
    let dir = tempfile::tempdir().unwrap();
    let (mut ui, platform) = started();
    ui.send(Message::New);
    let _ = ui.typewrite("a");
    assert!(doc(&ui).is_markdown());

    // The preview goes away; the editor is the same one.
    platform.answer_save(Some(&dir.path().join("notes.txt")));
    let _ = ui.press(letter("s"), COMMAND | SHIFT);
    assert!(!doc(&ui).is_markdown());
    assert!(!ui.app.is_dirty());
    assert_typing_reaches_the_editor(&mut ui, "b", "ab");

    // And back to Markdown, with its preview.
    platform.answer_save(Some(&dir.path().join("notes.md")));
    let _ = ui.press(letter("s"), COMMAND | SHIFT);
    assert!(doc(&ui).is_markdown());
    assert_typing_reaches_the_editor(&mut ui, "c", "abc");
}

#[test]
fn a_pdf_stays_where_it_was_scrolled_when_a_bar_or_the_sidebar_comes_or_goes() {
    let (_dir, root) = notes();
    let (mut ui, platform) = Harness::start(&options(Some(Path::new("paper.pdf"))), None);
    // Right of where the sidebar will be.
    let pages = Point::new(Harness::SIZE.width * 0.75, Harness::SIZE.height / 2.0);
    let _ = ui.scroll_at(pages, 5.0);
    let mut scrolled = ui.app.pdf().expect("a PDF").scroll_y();
    assert!(scrolled > 0.0);

    // The pages' scroll position is widget state too: after each change one
    // more turn of the wheel goes on from where they were, not from the top.
    platform.answer_folder(Some(&root));
    let changes: [(&str, Message); 5] = [
        (
            "an error shows",
            Message::LinkOpened("x".into(), Err("no browser".into())),
        ),
        ("the error is dismissed", Message::DismissError),
        ("a folder opens", Message::OpenFolder),
        ("the sidebar collapses", Message::ToggleSidebar),
        ("the sidebar shows again", Message::ToggleSidebar),
    ];
    for (change, message) in changes {
        ui.send(message);
        let _ = ui.scroll_at(pages, 1.0);
        let further = ui.app.pdf().expect("a PDF").scroll_y();
        assert!(further > scrolled, "{change}: {further} after {scrolled}");
        scrolled = further;
    }
    assert!(ui.app.folder().is_some() && !ui.app.sidebar_collapsed());
}

// The keyboard is not taken from where the user put it.

#[test]
fn the_zoom_field_keeps_the_keyboard() {
    let (mut ui, _) = Harness::start(&options(Some(Path::new("paper.pdf"))), None);
    let label = ui.app.pdf().expect("a PDF").zoom_label();
    let _ = ui.click(label.as_str());
    assert!(ui.app.editing_zoom());
    let field = ui
        .find(selector::id(ZOOM_INPUT_ID))
        .expect("the zoom field")
        .bounds();

    // The view mode is the text documents'; changing it here focuses
    // nothing.
    let _ = ui.press(letter("e"), COMMAND);
    ui.send(Message::SetViewMode(ViewMode::Editor));
    let focused = ui.find(selector::is_focused()).expect("a focused widget");
    assert_eq!(focused.bounds(), field);
    let _ = ui.typewrite("150");
    assert_eq!(ui.app.pdf().unwrap().zoom_draft(), Some("150"));
}

#[test]
fn the_dialog_keeps_the_keyboard_from_the_editor() {
    let (_dir, root) = notes();
    let (mut ui, _) = Harness::start(&options(Some(&root)), None);
    ui.send(Message::AskOpenExternally(root.join("image.png")));
    assert!(ui.app.asking_to_open().is_some());

    // A document that finishes loading while the dialog asks shows under
    // it, without the keyboard. Nor does a view mode change give it one.
    ui.send(Message::Loaded(root.join("b.md"), Ok("old".to_owned())));
    assert!(editor(&mut ui).is_some());
    assert_typing_is_ignored(&mut ui);
    ui.send(Message::SetViewMode(ViewMode::Editor));
    assert_typing_is_ignored(&mut ui);

    // Answered: the editor takes a click as ever.
    ui.send(Message::CancelOpenExternally);
    assert_typing_is_ignored(&mut ui);
    let _ = ui.click(selector::id(view::EDITOR_ID));
    assert!(editor_has_focus(&mut ui));
}

#[test]
fn a_click_outside_the_editor_takes_the_keyboard_and_keeps_it() {
    let (_dir, root) = notes();
    let (mut ui, _) = Harness::start(&options(Some(&root)), None);
    let _ = ui.click("b.md");
    assert_typing_reaches_the_editor(&mut ui, "new ", "new old");

    // In the preview.
    let bounds = editor(&mut ui).unwrap();
    let preview = Point::new(
        (bounds.x + bounds.width + Harness::SIZE.width) / 2.0,
        bounds.center().y,
    );
    let _ = ui.click_at(preview);
    assert_typing_is_ignored(&mut ui);
    let _ = ui.click(selector::id(view::EDITOR_ID));
    assert!(editor_has_focus(&mut ui));

    // On a folder in the sidebar: it opens, the document stays.
    let _ = ui.click("sub");
    assert!(ui.find("inner.md").is_some());
    assert_eq!(ui.app.document_path(), Some(root.join("b.md").as_path()));
    assert_typing_is_ignored(&mut ui);

    // Esc lets go of the editor too, and nothing gives it back unasked.
    let _ = ui.click(selector::id(view::EDITOR_ID));
    let _ = ui.press(Key::Named(Named::Escape), NONE);
    ui.send(Message::RefreshFolder);
    assert_typing_is_ignored(&mut ui);
}
