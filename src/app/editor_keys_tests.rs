//! Tests of the keyboard in the document editor, through the real view:
//! every key press goes to the editor widget and to the shortcut
//! subscription, as the runtime sends it. One test per shortcut, each run
//! for a Markdown and for a plain text document, which share the editor.
//!
//! The clipboard is the harness's, in memory: nothing here reads or writes
//! the system clipboard.

use std::path::PathBuf;
use std::sync::Arc;

use iced::event::Status;
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};
use iced::widget::text_editor::Position;

use super::*;
use crate::test_support::{FakePlatform, Harness, Request, app_with, app_with_state, send};

/// Ctrl, or Cmd on macOS: copy, paste, undo and the application commands.
const COMMAND: Modifiers = Modifiers::COMMAND;

/// The key that widens a motion to a word or to the document: Ctrl, or
/// Option on macOS.
const JUMP: Modifiers = if cfg!(target_os = "macos") {
    Modifiers::ALT
} else {
    Modifiers::CTRL
};

const SHIFT: Modifiers = Modifiers::SHIFT;
const NONE: Modifiers = Modifiers::empty();

/// Three lines to move around in.
const TEXT: &str = "alpha beta gamma\nsecond line here\nthird\n";

/// The app with `text` loaded as `name`, the editor focused and the caret
/// at the start, as after opening a file.
fn editing_as(name: &str, text: &str) -> (Harness, Arc<FakePlatform>) {
    let (app, platform) = app_with(&Options {
        fullscreen: false,
        file: None,
    });
    let mut ui = Harness::new(app);
    ui.send(Message::Loaded(
        PathBuf::from("/notes").join(name),
        Ok(text.to_owned()),
    ));
    ui.focus(view::EDITOR_ID);
    assert_eq!(caret(&ui), (0, 0));
    (ui, platform)
}

/// Runs `test` on `text` as a Markdown document and as a plain text one.
fn each_kind(contents: &str, check: impl Fn(&mut Harness)) {
    for name in ["notes.md", "notes.txt"] {
        let (mut ui, _) = editing_as(name, contents);
        assert_eq!(doc(&ui).is_markdown(), name == "notes.md");
        check(&mut ui);
    }
}

fn doc(ui: &Harness) -> &MarkdownDoc {
    ui.app.markdown().expect("a text document")
}

fn text(ui: &Harness) -> &str {
    doc(ui).text()
}

/// The caret: line and byte column.
fn caret(ui: &Harness) -> (usize, usize) {
    doc(ui).cursor()
}

/// The selected text, if any is selected.
fn selected(ui: &Harness) -> Option<String> {
    doc(ui).content().selection()
}

/// Where the selection started, if there is one.
fn anchor(ui: &Harness) -> Option<(usize, usize)> {
    doc(ui)
        .content()
        .cursor()
        .selection
        .map(|Position { line, column }| (line, column))
}

fn named(key: Named) -> Key {
    Key::Named(key)
}

fn letter(c: &str) -> Key {
    Key::Character(c.into())
}

/// Presses `key` with `modifiers` in the focused editor, which must take
/// the key.
fn press(ui: &mut Harness, key: Named, modifiers: Modifiers) {
    let status = ui.press(named(key), modifiers);
    assert_eq!(status, Status::Captured, "{key:?} with {modifiers:?}");
}

/// Presses the letter `c` with `modifiers`.
fn chord(ui: &mut Harness, c: &str, modifiers: Modifiers) -> Status {
    ui.press(letter(c), modifiers)
}

/// Presses `key` `times` times.
fn repeat(ui: &mut Harness, key: Named, modifiers: Modifiers, times: usize) {
    for _ in 0..times {
        press(ui, key, modifiers);
    }
}

// Navigation.

#[test]
fn arrow_keys_move_the_caret() {
    each_kind(TEXT, |ui| {
        press(ui, Named::ArrowRight, NONE);
        assert_eq!(caret(ui), (0, 1));
        press(ui, Named::ArrowLeft, NONE);
        assert_eq!(caret(ui), (0, 0));
        press(ui, Named::ArrowDown, NONE);
        assert_eq!(caret(ui), (1, 0));
        press(ui, Named::ArrowDown, NONE);
        assert_eq!(caret(ui), (2, 0));
        press(ui, Named::ArrowUp, NONE);
        assert_eq!(caret(ui), (1, 0));
        // Left at the start of a line goes to the end of the one before,
        // Right at the end of a line to the start of the next.
        press(ui, Named::ArrowLeft, NONE);
        assert_eq!(caret(ui), (0, 16));
        press(ui, Named::ArrowRight, NONE);
        assert_eq!(caret(ui), (1, 0));
        // Up and Down keep the column where the lines are long enough.
        press(ui, Named::End, NONE);
        press(ui, Named::ArrowUp, NONE);
        assert_eq!(caret(ui), (0, 16));
        press(ui, Named::ArrowDown, NONE);
        assert_eq!(caret(ui), (1, 16));

        assert_eq!(selected(ui), None);
        assert_eq!(text(ui), TEXT);
        assert!(!ui.app.is_dirty());
    });
}

#[test]
fn ctrl_arrows_move_by_word() {
    each_kind(TEXT, |ui| {
        press(ui, Named::ArrowRight, JUMP);
        assert_eq!(caret(ui), (0, 5), "the end of alpha");
        press(ui, Named::ArrowRight, JUMP);
        assert_eq!(caret(ui), (0, 10), "the end of beta");
        press(ui, Named::ArrowLeft, JUMP);
        assert_eq!(caret(ui), (0, 6), "the start of beta");
        press(ui, Named::ArrowLeft, JUMP);
        assert_eq!(caret(ui), (0, 0), "the start of alpha");

        // Across a line break.
        press(ui, Named::End, NONE);
        press(ui, Named::ArrowRight, JUMP);
        assert_eq!(caret(ui), (1, 0));
        press(ui, Named::ArrowRight, JUMP);
        assert_eq!(caret(ui), (1, 6), "the end of second");
        repeat(ui, Named::ArrowLeft, JUMP, 2);
        assert_eq!(caret(ui), (0, 16));

        assert_eq!(selected(ui), None);
        assert_eq!(text(ui), TEXT);
    });
}

#[test]
fn home_and_end_move_within_the_line() {
    each_kind(TEXT, |ui| {
        press(ui, Named::ArrowDown, NONE);
        press(ui, Named::End, NONE);
        assert_eq!(caret(ui), (1, 16));
        press(ui, Named::Home, NONE);
        assert_eq!(caret(ui), (1, 0));
        assert_eq!(selected(ui), None);
    });
}

#[test]
fn ctrl_home_and_end_move_to_the_ends_of_the_document() {
    each_kind(TEXT, |ui| {
        press(ui, Named::End, JUMP);
        assert_eq!(caret(ui), (3, 0), "after the final newline");
        press(ui, Named::Home, JUMP);
        assert_eq!(caret(ui), (0, 0));
        assert_eq!(selected(ui), None);
        assert_eq!(text(ui), TEXT);
    });
}

/// The first `count` numbered lines.
fn numbered_lines(count: usize) -> String {
    let mut lines = String::new();
    for line in 0..count {
        lines.push_str("line ");
        lines.push_str(&line.to_string());
        lines.push('\n');
    }
    lines
}

/// Three hundred numbered lines: more than a screen.
fn long_text() -> String {
    numbered_lines(300)
}

#[test]
fn page_keys_move_by_a_screen() {
    each_kind(&long_text(), |ui| {
        press(ui, Named::PageDown, NONE);
        let (line, _) = caret(ui);
        assert!((5..150).contains(&line), "a screen down, not {line} lines");
        press(ui, Named::PageDown, NONE);
        assert!(caret(ui).0 > line, "another screen");
        press(ui, Named::PageUp, NONE);
        assert_eq!(caret(ui).0, line);
        press(ui, Named::PageUp, NONE);
        assert_eq!(caret(ui).0, 0);
        assert_eq!(selected(ui), None);
    });
}

// Selection.

#[test]
fn shift_arrows_extend_the_selection() {
    each_kind(TEXT, |ui| {
        press(ui, Named::ArrowDown, SHIFT);
        assert_eq!(selected(ui).as_deref(), Some("alpha beta gamma\n"));
        assert_eq!((anchor(ui), caret(ui)), (Some((0, 0)), (1, 0)));
        press(ui, Named::ArrowDown, SHIFT);
        assert_eq!(
            selected(ui).as_deref(),
            Some("alpha beta gamma\nsecond line here\n")
        );
        repeat(ui, Named::ArrowUp, SHIFT, 2);
        assert_eq!(selected(ui), None);

        repeat(ui, Named::ArrowRight, SHIFT, 2);
        assert_eq!(selected(ui).as_deref(), Some("al"));
        assert_eq!((anchor(ui), caret(ui)), (Some((0, 0)), (0, 2)));

        // Back over the anchor: the selection shrinks, then is gone.
        press(ui, Named::ArrowLeft, SHIFT);
        assert_eq!(selected(ui).as_deref(), Some("a"));
        press(ui, Named::ArrowLeft, SHIFT);
        assert_eq!(selected(ui), None);

        // Leftwards from the middle of a line.
        repeat(ui, Named::ArrowRight, NONE, 3);
        repeat(ui, Named::ArrowLeft, SHIFT, 2);
        assert_eq!(selected(ui).as_deref(), Some("lp"));
        assert_eq!((anchor(ui), caret(ui)), (Some((0, 3)), (0, 1)));

        // An arrow without Shift lets go of the selection.
        press(ui, Named::ArrowRight, NONE);
        assert_eq!(selected(ui), None);
        assert_eq!(caret(ui), (0, 3));

        assert_eq!(text(ui), TEXT);
        assert!(!ui.app.is_dirty());
    });
}

#[test]
fn shift_home_and_end_select_to_the_ends_of_the_line() {
    each_kind(TEXT, |ui| {
        repeat(ui, Named::ArrowRight, NONE, 6);
        press(ui, Named::End, SHIFT);
        assert_eq!(selected(ui).as_deref(), Some("beta gamma"));
        press(ui, Named::Home, SHIFT);
        assert_eq!(selected(ui).as_deref(), Some("alpha "));
        assert_eq!((anchor(ui), caret(ui)), (Some((0, 6)), (0, 0)));
        assert_eq!(text(ui), TEXT);
    });
}

#[test]
fn ctrl_shift_arrows_select_by_word() {
    each_kind(TEXT, |ui| {
        press(ui, Named::ArrowRight, JUMP | SHIFT);
        assert_eq!(selected(ui).as_deref(), Some("alpha"));
        press(ui, Named::ArrowRight, JUMP | SHIFT);
        assert_eq!(selected(ui).as_deref(), Some("alpha beta"));
        press(ui, Named::ArrowLeft, JUMP | SHIFT);
        assert_eq!(selected(ui).as_deref(), Some("alpha "));

        press(ui, Named::End, NONE);
        press(ui, Named::ArrowLeft, JUMP | SHIFT);
        assert_eq!(selected(ui).as_deref(), Some("gamma"));
        assert_eq!((anchor(ui), caret(ui)), (Some((0, 16)), (0, 11)));
        assert_eq!(text(ui), TEXT);
    });
}

#[test]
fn ctrl_shift_home_and_end_select_to_the_ends_of_the_document() {
    each_kind(TEXT, |ui| {
        press(ui, Named::ArrowDown, NONE);
        repeat(ui, Named::ArrowRight, NONE, 7);
        press(ui, Named::End, JUMP | SHIFT);
        assert_eq!(selected(ui).as_deref(), Some("line here\nthird\n"));
        press(ui, Named::Home, JUMP | SHIFT);
        assert_eq!(selected(ui).as_deref(), Some("alpha beta gamma\nsecond "));
        assert_eq!((anchor(ui), caret(ui)), (Some((1, 7)), (0, 0)));
        assert_eq!(text(ui), TEXT);
    });
}

#[test]
fn shift_page_keys_select_by_a_screen() {
    each_kind(&long_text(), |ui| {
        press(ui, Named::PageDown, SHIFT);
        let (line, _) = caret(ui);
        assert!((5..150).contains(&line), "a screen down, not {line} lines");
        assert_eq!(selected(ui), Some(numbered_lines(line)));
        assert_eq!(anchor(ui), Some((0, 0)));

        press(ui, Named::PageUp, SHIFT);
        assert_eq!(selected(ui), None);
        assert_eq!(caret(ui), (0, 0));
    });
}

#[test]
fn ctrl_a_selects_everything() {
    each_kind(TEXT, |ui| {
        press(ui, Named::ArrowDown, NONE);
        assert_eq!(chord(ui, "a", COMMAND), Status::Captured);
        assert_eq!(selected(ui).as_deref(), Some(TEXT));
        assert_eq!(text(ui), TEXT);
        assert!(!ui.app.is_dirty());

        // Typing replaces all of it.
        let _ = ui.typewrite("x");
        assert_eq!(text(ui), "x");
    });
}

// Clipboard.

#[test]
fn ctrl_c_copies_the_selection() {
    each_kind(TEXT, |ui| {
        // Nothing selected: nothing is copied, and what was copied stays.
        ui.clipboard_text = Some("before".to_owned());
        assert_eq!(chord(ui, "c", COMMAND), Status::Captured);
        assert_eq!(ui.clipboard, [""; 0]);
        assert_eq!(ui.clipboard_text.as_deref(), Some("before"));

        press(ui, Named::ArrowRight, JUMP | SHIFT);
        assert_eq!(chord(ui, "c", COMMAND), Status::Captured);
        assert_eq!(ui.clipboard, ["alpha"]);
        assert_eq!(ui.clipboard_text.as_deref(), Some("alpha"));

        // Copying changes nothing in the document.
        assert_eq!(selected(ui).as_deref(), Some("alpha"));
        assert_eq!(text(ui), TEXT);
        assert!(!ui.app.is_dirty());

        // Across lines, with the line break.
        press(ui, Named::Home, NONE);
        press(ui, Named::ArrowDown, SHIFT);
        let _ = chord(ui, "c", COMMAND);
        assert_eq!(ui.clipboard, ["alpha", "alpha beta gamma\n"]);
    });
}

#[test]
fn ctrl_x_cuts_the_selection() {
    each_kind(TEXT, |ui| {
        // Nothing selected: nothing is cut.
        assert_eq!(chord(ui, "x", COMMAND), Status::Captured);
        assert_eq!(ui.clipboard, [""; 0]);
        assert_eq!(text(ui), TEXT);

        press(ui, Named::ArrowRight, JUMP | SHIFT);
        press(ui, Named::ArrowRight, SHIFT);
        assert_eq!(chord(ui, "x", COMMAND), Status::Captured);
        assert_eq!(ui.clipboard, ["alpha "]);
        assert_eq!(text(ui), "beta gamma\nsecond line here\nthird\n");
        assert_eq!(caret(ui), (0, 0));
        assert_eq!(selected(ui), None);
        assert!(ui.app.is_dirty());
    });
}

#[test]
fn ctrl_v_pastes_the_clipboard() {
    each_kind(TEXT, |ui| {
        // An empty clipboard pastes nothing.
        assert_eq!(chord(ui, "v", COMMAND), Status::Captured);
        assert_eq!(text(ui), TEXT);
        assert!(!ui.app.is_dirty());

        ui.clipboard_text = Some("one\ntwo ".to_owned());
        assert_eq!(chord(ui, "v", COMMAND), Status::Captured);
        assert_eq!(
            text(ui),
            "one\ntwo alpha beta gamma\nsecond line here\nthird\n"
        );
        assert_eq!(caret(ui), (1, 4), "after what was pasted");
        assert!(ui.app.is_dirty());

        // Pasting over a selection replaces it.
        press(ui, Named::ArrowRight, JUMP | SHIFT);
        ui.clipboard_text = Some("ALPHA".to_owned());
        let _ = chord(ui, "v", COMMAND);
        assert_eq!(
            text(ui),
            "one\ntwo ALPHA beta gamma\nsecond line here\nthird\n"
        );
        // Pasting writes nothing to the clipboard.
        assert_eq!(ui.clipboard, [""; 0]);
    });
}

#[test]
fn cut_and_paste_move_text() {
    each_kind(TEXT, |ui| {
        press(ui, Named::ArrowDown, SHIFT);
        let _ = chord(ui, "x", COMMAND);
        assert_eq!(text(ui), "second line here\nthird\n");
        press(ui, Named::End, JUMP);
        let _ = chord(ui, "v", COMMAND);
        assert_eq!(text(ui), "second line here\nthird\nalpha beta gamma\n");
        // And again: the clipboard still holds it.
        let _ = chord(ui, "v", COMMAND);
        assert_eq!(
            text(ui),
            "second line here\nthird\nalpha beta gamma\nalpha beta gamma\n"
        );
    });
}

#[test]
#[cfg(not(target_os = "macos"))]
fn ctrl_insert_shift_insert_and_shift_delete_copy_paste_and_cut() {
    each_kind(TEXT, |ui| {
        press(ui, Named::ArrowRight, JUMP | SHIFT);
        press(ui, Named::Insert, COMMAND);
        assert_eq!(ui.clipboard, ["alpha"]);
        assert_eq!(text(ui), TEXT);

        press(ui, Named::ArrowRight, NONE);
        press(ui, Named::Insert, SHIFT);
        assert_eq!(text(ui), "alphaalpha beta gamma\nsecond line here\nthird\n");

        press(ui, Named::ArrowRight, JUMP | SHIFT);
        press(ui, Named::Delete, SHIFT);
        assert_eq!(ui.clipboard, ["alpha", " beta"]);
        assert_eq!(text(ui), "alphaalpha gamma\nsecond line here\nthird\n");

        // Shift+Delete with nothing selected cuts nothing and deletes
        // nothing.
        press(ui, Named::Delete, SHIFT);
        assert_eq!(ui.clipboard.len(), 2);
        assert_eq!(text(ui), "alphaalpha gamma\nsecond line here\nthird\n");
    });
}

// Editing.

#[test]
fn typing_enter_backspace_and_delete_edit_the_text() {
    each_kind("abc", |ui| {
        press(ui, Named::ArrowRight, NONE);
        let _ = ui.typewrite("xy");
        assert_eq!(text(ui), "axybc");
        press(ui, Named::Backspace, NONE);
        assert_eq!(text(ui), "axbc");
        press(ui, Named::Delete, NONE);
        assert_eq!(text(ui), "axc");
        press(ui, Named::Enter, NONE);
        assert_eq!(text(ui), "ax\nc");
        assert_eq!(caret(ui), (1, 0));

        // Backspace at the start of a line joins it to the one before;
        // Delete at the end of a line joins the next one to it.
        press(ui, Named::Backspace, NONE);
        assert_eq!(text(ui), "axc");
        press(ui, Named::Enter, NONE);
        press(ui, Named::ArrowLeft, NONE);
        press(ui, Named::Delete, NONE);
        assert_eq!(text(ui), "axc");
        assert_eq!(caret(ui), (0, 2));

        // With a selection, both delete the selection.
        press(ui, Named::ArrowLeft, SHIFT);
        press(ui, Named::Backspace, NONE);
        assert_eq!(text(ui), "ac");
        press(ui, Named::ArrowRight, SHIFT);
        press(ui, Named::Delete, NONE);
        assert_eq!(text(ui), "a");

        // At the ends of the document there is nothing to delete.
        press(ui, Named::Delete, NONE);
        press(ui, Named::Home, NONE);
        press(ui, Named::Backspace, NONE);
        assert_eq!(text(ui), "a");
    });
}

#[test]
fn tab_inserts_a_tab() {
    each_kind("ab", |ui| {
        press(ui, Named::ArrowRight, NONE);
        press(ui, Named::Tab, NONE);
        assert_eq!(text(ui), "a\tb");
        assert_eq!(caret(ui), (0, 2));

        // Over a selection within a line, like any other character.
        press(ui, Named::ArrowRight, SHIFT);
        press(ui, Named::Tab, NONE);
        assert_eq!(text(ui), "a\t\t");

        // Tab with Ctrl or Alt is not the editor's.
        for modifiers in [Modifiers::CTRL, Modifiers::ALT, Modifiers::LOGO] {
            let _ = ui.press(named(Named::Tab), modifiers);
            assert_eq!(text(ui), "a\t\t", "{modifiers:?}");
        }
    });
}

#[test]
fn tab_indents_the_selected_lines_and_shift_tab_outdents_them() {
    each_kind("one\ntwo\n\nthree\n", |ui| {
        // From inside "one" to inside "three".
        press(ui, Named::ArrowRight, NONE);
        repeat(ui, Named::ArrowRight, SHIFT, "ne\ntwo\n\nt".len());
        press(ui, Named::Tab, NONE);
        assert_eq!(
            text(ui),
            "\tone\n\ttwo\n\n\tthree\n",
            "empty lines stay empty"
        );
        assert_eq!(
            selected(ui).as_deref(),
            Some("ne\n\ttwo\n\n\tt"),
            "the same text is selected"
        );

        press(ui, Named::Tab, SHIFT);
        assert_eq!(text(ui), "one\ntwo\n\nthree\n");
        assert_eq!(selected(ui).as_deref(), Some("ne\ntwo\n\nt"));
        assert!(!ui.app.is_dirty(), "back to the text of the file");

        // Nothing left to outdent.
        press(ui, Named::Tab, SHIFT);
        assert_eq!(text(ui), "one\ntwo\n\nthree\n");
    });
}

#[test]
fn shift_tab_outdents_the_line_of_the_caret() {
    each_kind("\t\tone\n      two\n  three\n", |ui| {
        repeat(ui, Named::ArrowRight, NONE, 4);
        press(ui, Named::Tab, SHIFT);
        assert_eq!(text(ui), "\tone\n      two\n  three\n", "one tab");
        assert_eq!(caret(ui), (0, 3), "the caret stays on its letter");

        press(ui, Named::ArrowDown, NONE);
        press(ui, Named::Home, NONE);
        press(ui, Named::Tab, SHIFT);
        assert_eq!(text(ui), "\tone\n  two\n  three\n", "four spaces");
        assert_eq!(caret(ui), (1, 0));
        press(ui, Named::Tab, SHIFT);
        assert_eq!(text(ui), "\tone\ntwo\n  three\n", "the two that are left");
        assert_eq!(selected(ui), None);
    });
}

#[test]
fn ctrl_backspace_deletes_the_word_before_the_caret() {
    each_kind(TEXT, |ui| {
        press(ui, Named::End, NONE);
        press(ui, Named::Backspace, JUMP);
        assert_eq!(text(ui), "alpha beta \nsecond line here\nthird\n");
        press(ui, Named::Backspace, JUMP);
        assert_eq!(text(ui), "alpha \nsecond line here\nthird\n");
        assert_eq!(caret(ui), (0, 6));
        assert_eq!(selected(ui), None);

        // From inside a word: up to its start.
        repeat(ui, Named::ArrowLeft, NONE, 3);
        press(ui, Named::Backspace, JUMP);
        assert_eq!(text(ui), "ha \nsecond line here\nthird\n");

        // At the start of a line: the line break.
        press(ui, Named::ArrowDown, NONE);
        press(ui, Named::Backspace, JUMP);
        assert_eq!(text(ui), "ha second line here\nthird\n");

        // With a selection: the selection, no more.
        press(ui, Named::ArrowRight, SHIFT);
        press(ui, Named::Backspace, JUMP);
        assert_eq!(text(ui), "ha econd line here\nthird\n");

        // At the start of the document: nothing.
        press(ui, Named::Home, JUMP);
        press(ui, Named::Backspace, JUMP);
        assert_eq!(text(ui), "ha econd line here\nthird\n");
        assert_eq!(selected(ui), None);
    });
}

#[test]
fn ctrl_delete_deletes_the_word_after_the_caret() {
    each_kind(TEXT, |ui| {
        press(ui, Named::Delete, JUMP);
        assert_eq!(text(ui), " beta gamma\nsecond line here\nthird\n");
        press(ui, Named::Delete, JUMP);
        assert_eq!(text(ui), " gamma\nsecond line here\nthird\n");
        assert_eq!(caret(ui), (0, 0));
        assert_eq!(selected(ui), None);

        // From inside a word: up to its end.
        repeat(ui, Named::ArrowRight, NONE, 3);
        press(ui, Named::Delete, JUMP);
        assert_eq!(text(ui), " ga\nsecond line here\nthird\n");

        // At the end of a line: the line break.
        press(ui, Named::Delete, JUMP);
        assert_eq!(text(ui), " gasecond line here\nthird\n");

        // With a selection: the selection, no more.
        press(ui, Named::ArrowLeft, SHIFT);
        press(ui, Named::Delete, JUMP);
        assert_eq!(text(ui), " gsecond line here\nthird\n");

        // At the end of the document: nothing.
        press(ui, Named::End, JUMP);
        press(ui, Named::Delete, JUMP);
        assert_eq!(text(ui), " gsecond line here\nthird\n");
        assert_eq!(selected(ui), None);
    });
}

#[test]
fn ctrl_z_undoes_and_ctrl_y_redoes() {
    each_kind("", |ui| {
        let _ = ui.typewrite("hello brave world");
        assert_eq!(chord(ui, "z", COMMAND), Status::Captured);
        assert_eq!(text(ui), "hello brave ", "a word at a time");
        assert_eq!(caret(ui), (0, 12));
        let _ = chord(ui, "z", COMMAND);
        assert_eq!(text(ui), "hello ");
        let _ = chord(ui, "z", COMMAND);
        assert_eq!(text(ui), "");
        assert!(!ui.app.is_dirty(), "everything undone: as it was loaded");

        // Nothing more to undo.
        assert_eq!(chord(ui, "z", COMMAND), Status::Captured);
        assert_eq!(text(ui), "");

        assert_eq!(chord(ui, "y", COMMAND), Status::Captured);
        assert_eq!(text(ui), "hello ");
        assert_eq!(caret(ui), (0, 6));
        let _ = chord(ui, "y", COMMAND);
        let _ = chord(ui, "y", COMMAND);
        assert_eq!(text(ui), "hello brave world");
        assert!(ui.app.is_dirty());

        // Nothing more to redo.
        let _ = chord(ui, "y", COMMAND);
        assert_eq!(text(ui), "hello brave world");

        // Neither key types its letter.
        assert_eq!(selected(ui), None);
    });
}

#[test]
fn ctrl_shift_z_redoes() {
    each_kind(TEXT, |ui| {
        press(ui, Named::ArrowRight, JUMP | SHIFT);
        press(ui, Named::Delete, NONE);
        assert_eq!(text(ui), " beta gamma\nsecond line here\nthird\n");

        let _ = chord(ui, "z", COMMAND);
        assert_eq!(text(ui), TEXT);
        assert_eq!(selected(ui).as_deref(), Some("alpha"), "selected again");
        assert!(!ui.app.is_dirty());

        assert_eq!(chord(ui, "z", COMMAND | SHIFT), Status::Captured);
        assert_eq!(text(ui), " beta gamma\nsecond line here\nthird\n");
        assert_eq!(caret(ui), (0, 0));
        assert_eq!(selected(ui), None);
    });
}

#[test]
fn a_new_edit_after_undo_leaves_nothing_to_redo() {
    each_kind("", |ui| {
        let _ = ui.typewrite("one two");
        let _ = chord(ui, "z", COMMAND);
        assert_eq!(text(ui), "one ");
        let _ = ui.typewrite("2");
        let _ = chord(ui, "y", COMMAND);
        assert_eq!(text(ui), "one 2");
        let _ = chord(ui, "z", COMMAND);
        assert_eq!(text(ui), "one ");
    });
}

/// An edit to make with the keyboard, and what to call it.
type Step<'a> = (&'a str, &'a dyn Fn(&mut Harness));

#[test]
fn undo_takes_back_cut_paste_word_delete_and_tab_one_at_a_time() {
    each_kind(TEXT, |ui| {
        let steps: [Step<'_>; 6] = [
            ("cut", &|ui| {
                press(ui, Named::ArrowRight, JUMP | SHIFT);
                let _ = chord(ui, "x", COMMAND);
            }),
            ("paste", &|ui| {
                ui.clipboard_text = Some("pasted\ntext".to_owned());
                let _ = chord(ui, "v", COMMAND);
            }),
            ("word delete", &|ui| press(ui, Named::Delete, JUMP)),
            ("word backspace", &|ui| {
                press(ui, Named::End, NONE);
                press(ui, Named::Backspace, JUMP);
            }),
            ("tab", &|ui| press(ui, Named::Tab, NONE)),
            ("indent", &|ui| {
                press(ui, Named::Home, JUMP);
                press(ui, Named::ArrowDown, SHIFT);
                press(ui, Named::ArrowDown, SHIFT);
                press(ui, Named::Tab, NONE);
            }),
        ];

        let mut texts = vec![text(ui).to_owned()];
        for (name, step) in steps {
            step(ui);
            let after = text(ui).to_owned();
            assert_ne!(Some(&after), texts.last(), "{name} changed the text");
            texts.push(after);
        }

        // Each undo takes back exactly one of them, each redo brings one
        // back.
        for expected in texts.iter().rev().skip(1) {
            let _ = chord(ui, "z", COMMAND);
            assert_eq!(text(ui), expected);
        }
        assert!(!ui.app.is_dirty());
        for expected in texts.iter().skip(1) {
            let _ = chord(ui, "y", COMMAND);
            assert_eq!(text(ui), expected);
        }
    });
}

#[test]
fn moving_the_caret_starts_a_new_undo_step() {
    each_kind("", |ui| {
        let _ = ui.typewrite("ab");
        press(ui, Named::ArrowLeft, NONE);
        press(ui, Named::ArrowRight, NONE);
        let _ = ui.typewrite("cd");
        let _ = chord(ui, "z", COMMAND);
        assert_eq!(text(ui), "ab");
        let _ = chord(ui, "z", COMMAND);
        assert_eq!(text(ui), "");
    });
}

// The application's own shortcuts, and the keys of the other screens.

#[test]
fn application_shortcuts_still_work_while_the_editor_has_focus() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.md");
    std::fs::write(&path, "old").unwrap();

    let (app, platform) = app_with(&Options {
        fullscreen: false,
        file: None,
    });
    let mut ui = Harness::new(app);
    ui.send(Message::Loaded(path.clone(), Ok("old".to_owned())));
    ui.focus(view::EDITOR_ID);
    let _ = ui.typewrite("new ");
    assert!(ui.app.is_dirty());

    // Save: nothing is typed, the file is written.
    let _ = chord(&mut ui, "s", COMMAND);
    assert_eq!(text(&ui), "new old");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "new old");
    assert!(!ui.app.is_dirty());

    // The sidebar and fullscreen.
    let collapsed = ui.app.sidebar_collapsed();
    let _ = chord(&mut ui, "b", COMMAND);
    assert_ne!(ui.app.sidebar_collapsed(), collapsed);
    ui.sent.clear();
    assert_eq!(ui.press(named(Named::F11), NONE), Status::Ignored);
    assert!(ui.sent.contains(&Message::ToggleFullscreen));
    assert_eq!(ui.press(named(Named::F5), NONE), Status::Ignored);
    assert!(ui.sent.contains(&Message::RefreshFolder));

    // Open and Save As ask the desktop.
    let _ = chord(&mut ui, "o", COMMAND);
    let _ = chord(&mut ui, "s", COMMAND | SHIFT);
    let _ = chord(&mut ui, "o", COMMAND | SHIFT);
    assert_eq!(
        platform.requests(),
        [
            Request::PickOpen,
            Request::PickSave {
                file_name: "notes.md".to_owned(),
                directory: Some(dir.path().to_owned()),
            },
            Request::PickFolder,
        ]
    );
    assert_eq!(text(&ui), "new old", "none of them typed anything");

    // Undo still works after saving, and makes the document differ from
    // the file again.
    let _ = chord(&mut ui, "z", COMMAND);
    assert_eq!(text(&ui), "old");
    assert!(ui.app.is_dirty());

    // Esc lets go of the editor: its keys no longer reach it.
    let _ = ui.press(named(Named::Escape), NONE);
    assert_eq!(chord(&mut ui, "y", COMMAND), Status::Ignored);
    assert_eq!(ui.press(named(Named::Tab), NONE), Status::Ignored);
    let _ = ui.typewrite("x");
    assert_eq!(text(&ui), "old");

    // The view mode, with or without the focus.
    assert_eq!(ui.app.view_mode(), ViewMode::Split);
    let _ = chord(&mut ui, "e", COMMAND);
    assert_eq!(ui.app.view_mode(), ViewMode::Editor);
    ui.focus(view::EDITOR_ID);
    let _ = chord(&mut ui, "e", COMMAND);
    assert_eq!(ui.app.view_mode(), ViewMode::Preview);
    assert_eq!(text(&ui), "old");

    // New asks about the unsaved change; close asks too.
    let _ = chord(&mut ui, "n", COMMAND);
    assert_eq!(ui.app.pending(), Some(&PendingAction::New));
    ui.send(Message::CancelPending);
    let _ = chord(&mut ui, "w", COMMAND);
    assert_eq!(ui.app.pending(), Some(&PendingAction::Close));
    ui.send(Message::DiscardAndContinue);
    assert!(matches!(ui.app.screen(), Screen::Empty));
}

#[test]
fn the_editing_keys_do_nothing_outside_the_editor() {
    // On the empty screen, and with a PDF open.
    for file in [None, Some(PathBuf::from("guide.pdf"))] {
        let (app, _) = app_with(&Options {
            fullscreen: false,
            file,
        });
        let mut ui = Harness::new(app);
        ui.sent.clear();
        for (key, modifiers) in [
            (letter("z"), COMMAND),
            (letter("z"), COMMAND | SHIFT),
            (letter("y"), COMMAND),
            (letter("c"), COMMAND),
            (letter("x"), COMMAND),
            (letter("v"), COMMAND),
            (letter("a"), COMMAND),
            (named(Named::Backspace), JUMP),
            (named(Named::Delete), JUMP),
            (named(Named::Tab), NONE),
            (named(Named::Tab), SHIFT),
            (named(Named::Insert), SHIFT),
        ] {
            let status = ui.press(key.clone(), modifiers);
            assert_eq!(status, Status::Ignored, "{key:?}");
        }
        assert_eq!(ui.sent, [], "no message from any of them");
        assert_eq!(ui.clipboard, [""; 0]);
    }
}

#[test]
fn edit_commands_without_a_text_document_are_ignored() {
    let (mut app, _) = app_with(&Options {
        fullscreen: false,
        file: None,
    });
    for command in [EditCommand::Undo, EditCommand::Redo, EditCommand::Indent] {
        let _ = send(&mut app, Message::EditCommand(command));
    }
    assert!(matches!(app.screen(), Screen::Empty));
}

#[test]
fn undo_reaches_the_hot_exit_session() {
    let state = tempfile::tempdir().unwrap();
    let options = Options {
        fullscreen: false,
        file: None,
    };
    let (app, _) = app_with_state(&options, state.path());
    let mut ui = Harness::new(app);
    ui.send(Message::New);
    ui.focus(view::EDITOR_ID);
    let _ = ui.typewrite("kept draft");
    let _ = chord(&mut ui, "z", COMMAND);
    assert_eq!(text(&ui), "kept ");
    assert!(send(&mut ui.app, Message::CloseRequested), "closed");
    drop(ui);

    // The next start has the text as undo left it, and nothing to undo:
    // the history is not kept.
    let (app, _) = app_with_state(&options, state.path());
    let mut ui = Harness::new(app);
    assert_eq!(text(&ui), "kept ");
    assert!(ui.app.is_dirty());
    ui.send(Message::EditCommand(EditCommand::Undo));
    ui.send(Message::EditCommand(EditCommand::Redo));
    assert_eq!(text(&ui), "kept ");
}

/// Types `text` into the open document without a view.
fn type_text(app: &mut App, text: &str) {
    use iced::widget::text_editor::{Action, Edit};
    for c in text.chars() {
        let _ = send(app, Message::Edit(Action::Edit(Edit::Insert(c))));
    }
}

fn undo(app: &mut App) {
    let _ = send(app, Message::EditCommand(EditCommand::Undo));
}

fn redo(app: &mut App) {
    let _ = send(app, Message::EditCommand(EditCommand::Redo));
}

#[test]
fn a_file_loaded_again_has_nothing_to_undo() {
    let (mut app, _) = app_with(&Options::default());
    let path = PathBuf::from("/notes/a.txt");
    let _ = send(
        &mut app,
        Message::Loaded(path.clone(), Ok("one".to_owned())),
    );
    type_text(&mut app, "two ");
    assert_eq!(app.markdown().unwrap().text(), "two one");

    // The same file, read again: a new document.
    let _ = send(&mut app, Message::Loaded(path, Ok("one".to_owned())));
    assert!(!app.markdown().unwrap().can_undo());
    undo(&mut app);
    redo(&mut app);
    assert_eq!(app.markdown().unwrap().text(), "one");
    assert!(!app.is_dirty());

    // And so is a new document after one that was edited.
    type_text(&mut app, "x");
    let _ = send(&mut app, Message::New);
    let _ = send(&mut app, Message::DiscardAndContinue);
    undo(&mut app);
    assert_eq!(app.markdown().unwrap().text(), "");
    assert!(app.markdown().unwrap().path().is_none());
}

#[test]
fn undo_stops_at_the_restored_text_while_the_file_changed_on_disk() {
    let (state, docs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let path = docs.path().join("doc.md");
    std::fs::write(&path, "base").unwrap();
    let with_file = Options {
        fullscreen: false,
        file: Some(path.clone()),
    };
    let (mut app, _) = app_with_state(&with_file, state.path());
    type_text(&mut app, "mine ");
    assert!(send(&mut app, Message::CloseRequested));
    drop(app);
    std::fs::write(&path, "theirs").unwrap();

    // Restored with the bar that asks which version to keep.
    let (mut app, _) = app_with_state(&Options::default(), state.path());
    assert_eq!(app.disk_conflict(), Some(&Conflict::Changed));
    assert_eq!(app.markdown().unwrap().text(), "mine base");

    // Editing and undoing leave the question open, and undo goes no
    // further back than what was restored.
    type_text(&mut app, "x");
    undo(&mut app);
    undo(&mut app);
    assert_eq!(app.markdown().unwrap().text(), "mine base");
    assert!(app.is_dirty());
    assert_eq!(app.disk_conflict(), Some(&Conflict::Changed));
    redo(&mut app);
    assert_eq!(app.markdown().unwrap().text(), "mine xbase");

    // The version on disk is a new document: clean, with nothing to undo.
    let _ = send(&mut app, Message::LoadDiskVersion);
    assert_eq!(app.markdown().unwrap().text(), "theirs");
    assert!(app.disk_conflict().is_none());
    undo(&mut app);
    redo(&mut app);
    assert_eq!(app.markdown().unwrap().text(), "theirs");
    assert!(!app.is_dirty());
}

#[test]
fn undoing_every_edit_removes_the_stored_buffer() {
    let (state, docs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let path = docs.path().join("doc.md");
    std::fs::write(&path, "base").unwrap();
    let with_file = Options {
        fullscreen: false,
        file: Some(path),
    };
    let session = state.path().join(session::SESSION_FILE);
    // Lets the write debounce run out.
    let pause = |app: &mut App| {
        for _ in 0..session::IDLE_TICKS {
            let _ = send(app, Message::SessionTick);
        }
    };

    let (mut app, _) = app_with_state(&with_file, state.path());
    type_text(&mut app, "mine ");
    pause(&mut app);
    assert!(session.exists(), "the edit is kept");

    undo(&mut app);
    assert!(!app.is_dirty());
    pause(&mut app);
    assert!(!session.exists(), "nothing left to keep");

    redo(&mut app);
    assert!(app.is_dirty());
    pause(&mut app);
    assert!(session.exists(), "kept again");
}
