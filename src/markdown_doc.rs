//! An open text document, Markdown or plain text: editor buffer, saved
//! baseline and, for Markdown, the preview.
//!
//! Whether the document is Markdown follows its file name
//! ([`MarkdownDoc::is_markdown`]): a document that was never saved is
//! Markdown, a saved one is Markdown if its extension says so and plain text
//! otherwise. Plain text has no preview, and its text is never parsed as
//! Markdown. Everything else (editing, dirty tracking, saving, hot exit) is
//! the same for both.
//!
//! The document is dirty when the editor text differs from the text last
//! loaded or saved, so undoing every change makes it clean again. A document
//! restored from the hot-exit session whose file is missing or unreadable
//! has no saved text at all and stays dirty until it is saved.
//!
//! The editor keeps each line's original ending (`\n`, `\r\n` or `\r`) and
//! the presence or absence of a final newline, so text that was loaded and
//! not edited is saved byte for byte. New line breaks typed with Enter are
//! always `\n`, even in a file that otherwise uses `\r\n`.
//!
//! # Undo and redo
//!
//! The document records every edit in a [`History`] and takes edits back
//! and makes them again with [`EditCommand::Undo`] and
//! [`EditCommand::Redo`]. What counts as one step, when what was undone can
//! no longer be redone, and how much is kept are described in
//! [`history`](crate::history). Here:
//!
//! - Undo and redo are edits like any other: they change the text, the
//!   preview and the dirty state. The dirty state stays a comparison with
//!   the saved text, so undoing back to the text last loaded or saved makes
//!   the document clean, and undoing past a save makes it dirty again (the
//!   file then holds the newer text). Saving keeps the history.
//! - Undo puts the caret, and the selection if there was one, back where
//!   they were before the step; redo where they were after it.
//! - The history belongs to this document in this run of the application.
//!   A file that is opened or loaded again from disk is a new document with
//!   an empty history, and so is a document restored from the hot-exit
//!   session: its text is kept between runs, its history is not.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::widget::text_editor::{Action, Cursor, Edit, Motion, Position};
use iced::widget::{markdown, text_editor};

pub use crate::document::DocId;
use crate::document::{self, DocumentKind};
use crate::history::{Change, History, Kind};
use crate::preview;

/// The name shown for a document that has never been saved.
pub const UNTITLED: &str = "Untitled";

/// The file name suggested when saving an untitled document.
pub const UNTITLED_FILE_NAME: &str = "Untitled.md";

/// How many spaces Shift+Tab takes from a line that is indented with
/// spaces.
pub const OUTDENT_SPACES: usize = 4;

/// An editing command that is more than one action of the editor widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditCommand {
    /// Take the last step back (Ctrl+Z).
    Undo,
    /// Make the last undone step again (Ctrl+Y, Ctrl+Shift+Z).
    Redo,
    /// Delete from the caret back to the start of the word
    /// (Ctrl+Backspace), or the selection if there is one.
    DeleteWordLeft,
    /// Delete from the caret on to the end of the word (Ctrl+Delete), or
    /// the selection if there is one.
    DeleteWordRight,
    /// Tab: insert a tab character, or, with a selection that spans lines,
    /// put a tab in front of each of them.
    Indent,
    /// Shift+Tab: take one level of indentation (a tab, or up to
    /// [`OUTDENT_SPACES`] spaces) from the start of the line of the caret,
    /// or of every line of the selection.
    Outdent,
}

/// An open text document: Markdown, or plain text (see the module
/// documentation).
#[derive(Debug)]
pub struct MarkdownDoc {
    id: DocId,
    path: Option<PathBuf>,
    content: text_editor::Content,
    text: String,
    saved: Option<String>,
    preview: markdown::Content,
    history: History<Cursor>,
}

impl MarkdownDoc {
    /// A new, empty, never-saved document.
    #[must_use]
    pub fn untitled() -> Self {
        Self::with_text(None, String::new())
    }

    /// A document loaded from `path` with the file's `text`.
    #[must_use]
    pub fn from_file(path: PathBuf, text: String) -> Self {
        Self::with_text(Some(path), text)
    }

    /// A document restored from the hot-exit session: `text` in the editor,
    /// `saved` the text its file counts as having (`None` if nothing on disk
    /// matches, which keeps the document dirty).
    #[must_use]
    pub fn restored(path: Option<PathBuf>, text: String, saved: Option<String>) -> Self {
        let mut doc = Self::with_text(path, text);
        doc.saved = saved;
        doc
    }

    fn with_text(path: Option<PathBuf>, text: String) -> Self {
        Self {
            id: DocId::next(),
            content: text_editor::Content::with_text(&text),
            preview: parse_preview(path.as_deref(), &text),
            path,
            saved: Some(text.clone()),
            text,
            history: History::default(),
        }
    }

    /// This document's identity.
    #[must_use]
    pub fn id(&self) -> DocId {
        self.id
    }

    /// Where the document is saved, if it has been.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The directory of the document's file, if it has one.
    #[must_use]
    pub fn directory(&self) -> Option<&Path> {
        self.path().and_then(Path::parent)
    }

    /// The file name for display, or [`UNTITLED`].
    #[must_use]
    pub fn display_name(&self) -> String {
        self.path()
            .map_or_else(|| UNTITLED.to_owned(), document::display_name)
    }

    /// Whether this is a Markdown document, shown with a preview, rather
    /// than plain text. A document without a path is Markdown; one with a
    /// path is what its file extension says, so saving under another name
    /// can change it.
    #[must_use]
    pub fn is_markdown(&self) -> bool {
        is_markdown(self.path())
    }

    /// The file name to suggest in a Save As dialog.
    #[must_use]
    pub fn suggested_file_name(&self) -> String {
        if self.path.is_some() {
            self.display_name()
        } else {
            UNTITLED_FILE_NAME.to_owned()
        }
    }

    /// The editor buffer.
    #[must_use]
    pub fn content(&self) -> &text_editor::Content {
        &self.content
    }

    /// The current text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The parsed preview of the current text. Empty for plain text.
    #[must_use]
    pub fn preview(&self) -> &[markdown::Item] {
        self.preview.items()
    }

    /// Whether the text differs from what was last loaded or saved.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.saved.as_deref() != Some(self.text.as_str())
    }

    /// The text last loaded or saved, if any.
    #[must_use]
    pub fn saved_text(&self) -> Option<&str> {
        self.saved.as_deref()
    }

    /// The cursor: line and byte column within the line.
    #[must_use]
    pub fn cursor(&self) -> (usize, usize) {
        let position = self.content.cursor().position;
        (position.line, position.column)
    }

    /// Moves the cursor to `line` and byte `column`. Positions outside the
    /// text or inside a character are ignored.
    pub fn set_cursor(&mut self, (line, column): (usize, usize)) {
        let fits = self
            .content
            .line(line)
            .is_some_and(|text| column <= text.text.len() && text.text.is_char_boundary(column));
        if fits {
            self.content.move_to(Cursor {
                position: Position { line, column },
                selection: None,
            });
        }
    }

    /// Whether there is an edit to undo.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Whether there is an undone edit to redo.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Applies an editor action. Edits update the text and, for Markdown,
    /// re-render the preview immediately, and are recorded for undo. Moving
    /// the caret or the selection closes the undo step (see
    /// [`history`](crate::history)); scrolling does not.
    pub fn perform(&mut self, action: Action) {
        match &action {
            Action::Edit(edit) => {
                let before = self.content.cursor();
                let kind = edit_kind(edit, before.selection.is_some());
                self.content.perform(action);
                self.edited(kind, before);
            }
            Action::Scroll { .. } => self.content.perform(action),
            _ => {
                self.history.seal();
                self.content.perform(action);
            }
        }
    }

    /// Runs an editing command (see [`EditCommand`]).
    pub fn command(&mut self, command: EditCommand) {
        match command {
            EditCommand::Undo => self.undo(),
            EditCommand::Redo => self.redo(),
            EditCommand::DeleteWordLeft => self.delete_word(Motion::WordLeft, Edit::Backspace),
            EditCommand::DeleteWordRight => self.delete_word(Motion::WordRight, Edit::Delete),
            EditCommand::Indent => self.indent(),
            EditCommand::Outdent => self.shift_lines(false),
        }
    }

    /// The editor was edited: brings the text and the preview in line and
    /// records the change, made by an edit of `kind` with the caret at
    /// `before`, for undo.
    fn edited(&mut self, kind: Kind, before: Cursor) {
        let text = self.content.text();
        if let Some(change) = Change::between(&self.text, &text) {
            self.history
                .record(change, kind, before, self.content.cursor());
            self.text = text;
            self.preview = parse_preview(self.path(), &self.text);
        }
    }

    fn undo(&mut self) {
        if let Some(step) = self.history.undo() {
            let Change {
                offset,
                removed,
                inserted,
            } = &step.change;
            replace(
                &mut self.content,
                &mut self.text,
                *offset,
                inserted.len(),
                removed,
            );
            place(&mut self.content, step.before);
            self.preview = parse_preview(self.path.as_deref(), &self.text);
        }
    }

    fn redo(&mut self) {
        if let Some(step) = self.history.redo() {
            let Change {
                offset,
                removed,
                inserted,
            } = &step.change;
            replace(
                &mut self.content,
                &mut self.text,
                *offset,
                removed.len(),
                inserted,
            );
            place(&mut self.content, step.after);
            self.preview = parse_preview(self.path.as_deref(), &self.text);
        }
    }

    /// Deletes the selection, or from the caret to where `motion` takes it,
    /// with `edit` (the deleting key of that direction), as one undo step.
    fn delete_word(&mut self, motion: Motion, edit: Edit) {
        self.history.seal();
        let before = self.content.cursor();
        if before.selection.is_none() {
            self.content.perform(Action::Select(motion));
        }
        self.content.perform(Action::Edit(edit));
        self.edited(Kind::Other, before);
    }

    /// Tab: indents the lines of a selection that spans lines; otherwise
    /// types a tab, over the selection if there is one.
    fn indent(&mut self) {
        let cursor = self.content.cursor();
        if cursor
            .selection
            .is_some_and(|anchor| anchor.line != cursor.position.line)
        {
            self.shift_lines(true);
        } else {
            self.perform(Action::Edit(Edit::Insert('\t')));
        }
    }

    /// Indents (`indent`) or outdents the line of the caret or every line
    /// of the selection, as one undo step. Empty lines are not indented. A
    /// selection that ends at the start of a line does not include that
    /// line. The caret and the selection stay on the characters they were
    /// on.
    fn shift_lines(&mut self, indent: bool) {
        self.history.seal();
        let before = self.content.cursor();
        let mut position = before.position;
        let mut anchor = before.selection.unwrap_or(position);

        let (first, last) = if (position.line, position.column) < (anchor.line, anchor.column) {
            (position, anchor)
        } else {
            (anchor, position)
        };
        let last_line = if last.line > first.line && last.column == 0 {
            last.line - 1
        } else {
            last.line
        };

        for line in first.line..=last_line {
            let start = Position { line, column: 0 };
            let text = self
                .content
                .line(line)
                .map_or_else(String::new, |line| line.text.into_owned());
            if indent {
                if text.is_empty() {
                    continue;
                }
                place(
                    &mut self.content,
                    Cursor {
                        position: start,
                        selection: None,
                    },
                );
                self.content.perform(Action::Edit(Edit::Insert('\t')));
                for end in [&mut position, &mut anchor] {
                    // The start of the line stays the start of the line.
                    if end.line == line && end.column > 0 {
                        end.column += 1;
                    }
                }
            } else {
                let width = outdent_width(&text);
                if width == 0 {
                    continue;
                }
                place(
                    &mut self.content,
                    Cursor {
                        position: Position {
                            line,
                            column: width,
                        },
                        selection: Some(start),
                    },
                );
                self.content.perform(Action::Edit(Edit::Delete));
                for end in [&mut position, &mut anchor] {
                    if end.line == line {
                        end.column = end.column.saturating_sub(width);
                    }
                }
            }
        }

        place(
            &mut self.content,
            Cursor {
                position,
                selection: before.selection.map(|_| anchor),
            },
        );
        self.edited(Kind::Other, before);
    }

    /// Records that `text` was written to `path`.
    ///
    /// The document stays dirty if it was edited after `text` was captured.
    /// Saving under a name of the other kind (`notes.md` as `notes.txt`)
    /// turns the preview off or on. The undo history is kept.
    pub fn mark_saved(&mut self, path: PathBuf, text: String) {
        // Undo can stop exactly at the saved text.
        self.history.seal();
        let was_markdown = self.is_markdown();
        self.path = Some(path);
        self.saved = Some(text);
        if self.is_markdown() != was_markdown {
            self.preview = parse_preview(self.path(), &self.text);
        }
    }
}

/// How an edit joins the undo steps: by key, for a key pressed with nothing
/// selected; deleting or replacing a selection is its own kind of edit,
/// except that typing over one starts a typing step.
fn edit_kind(edit: &Edit, has_selection: bool) -> Kind {
    match edit {
        Edit::Insert(_) | Edit::Enter => Kind::Typing,
        Edit::Backspace if !has_selection => Kind::Backspace,
        Edit::Delete if !has_selection => Kind::Delete,
        _ => Kind::Other,
    }
}

/// How many bytes one level of indentation takes at the start of `line`: a
/// tab, or up to [`OUTDENT_SPACES`] spaces.
fn outdent_width(line: &str) -> usize {
    if line.starts_with('\t') {
        1
    } else {
        line.bytes()
            .take(OUTDENT_SPACES)
            .take_while(|byte| *byte == b' ')
            .count()
    }
}

/// How many bytes the ending of `line` takes in the text of the editor.
fn ending_len(line: &text_editor::Line<'_>) -> usize {
    match line.ending {
        // `Content::text` writes the default ending between two lines.
        text_editor::LineEnding::None => text_editor::LineEnding::default().as_str().len(),
        ending => ending.as_str().len(),
    }
}

/// The line and column of byte `offset` of the text in `content`. `None` if
/// the offset is past the end, inside a line ending (between `\r` and
/// `\n`) or inside a character.
fn position_at(content: &text_editor::Content, mut offset: usize) -> Option<Position> {
    for (index, line) in content.lines().enumerate() {
        if offset <= line.text.len() {
            return line.text.is_char_boundary(offset).then_some(Position {
                line: index,
                column: offset,
            });
        }
        // Past the text of the line: past its ending too, or nowhere.
        offset = offset.checked_sub(line.text.len() + ending_len(&line))?;
    }
    None
}

/// Whether `position` is a place in `content` where a caret can be.
fn fits(content: &text_editor::Content, position: Position) -> bool {
    content.line(position.line).is_some_and(|line| {
        position.column <= line.text.len() && line.text.is_char_boundary(position.column)
    })
}

/// Puts the caret and the selection of `content` at `cursor`, replacing the
/// selection there was. A place outside the text is ignored, and so is a
/// selection of nothing.
fn place(content: &mut text_editor::Content, cursor: Cursor) {
    if !fits(content, cursor.position) {
        return;
    }
    // `Content::move_to` keeps the old selection when it is given none, and
    // a caret motion lets go of it.
    if content.cursor().selection.is_some() {
        content.perform(Action::Move(Motion::Left));
    }
    content.move_to(Cursor {
        position: cursor.position,
        selection: cursor
            .selection
            .filter(|anchor| *anchor != cursor.position && fits(content, *anchor)),
    });
}

/// Replaces the `len` bytes at `offset` of `text`, the text in `content`,
/// with `with`, in both.
///
/// The edit is made in the editor in place, which keeps what the widget
/// knows about the rest of the text (its line endings, how far it is
/// scrolled). If that cannot be done, or does not give exactly the expected
/// text, the editor's content is built again from the text.
fn replace(
    content: &mut text_editor::Content,
    text: &mut String,
    offset: usize,
    len: usize,
    with: &str,
) {
    text.replace_range(offset..offset + len, with);
    if !replace_in_place(content, offset, len, with) || content.text() != *text {
        *content = text_editor::Content::with_text(text);
    }
}

/// Replaces the `len` bytes at `offset` of the text in `content` with
/// `with`, by selecting them and deleting or pasting over them. Returns
/// `false`, with nothing changed, if the range does not start and end at
/// places a caret can be.
fn replace_in_place(
    content: &mut text_editor::Content,
    offset: usize,
    len: usize,
    with: &str,
) -> bool {
    let (Some(start), Some(end)) = (
        position_at(content, offset),
        position_at(content, offset + len),
    ) else {
        return false;
    };
    place(
        content,
        Cursor {
            position: end,
            selection: Some(start),
        },
    );
    let edit = if with.is_empty() {
        Edit::Delete
    } else {
        Edit::Paste(Arc::new(with.to_owned()))
    };
    content.perform(Action::Edit(edit));
    true
}

/// Whether a document saved at `path` (`None`: never saved) is Markdown.
fn is_markdown(path: Option<&Path>) -> bool {
    path.is_none_or(|path| DocumentKind::from_extension(path) == Some(DocumentKind::Markdown))
}

/// The preview of `text` for a document at `path`: parsed Markdown, or
/// nothing for plain text.
fn parse_preview(path: Option<&Path>, text: &str) -> markdown::Content {
    if is_markdown(path) {
        preview::parse(text)
    } else {
        markdown::Content::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::plain_text;

    fn type_text(doc: &mut MarkdownDoc, text: &str) {
        for c in text.chars() {
            let edit = if c == '\n' {
                Edit::Enter
            } else {
                Edit::Insert(c)
            };
            doc.perform(Action::Edit(edit));
        }
    }

    #[test]
    fn untitled_is_empty_and_clean() {
        let doc = MarkdownDoc::untitled();
        assert_eq!(doc.text(), "");
        assert!(!doc.is_dirty());
        assert!(doc.path().is_none());
        assert!(doc.directory().is_none());
        assert_eq!(doc.display_name(), UNTITLED);
        assert_eq!(doc.suggested_file_name(), UNTITLED_FILE_NAME);
        assert!(doc.preview().is_empty());
        assert!(doc.content().is_empty());
    }

    #[test]
    fn loaded_document_is_clean_and_previewed() {
        let doc = MarkdownDoc::from_file("/notes/todo.md".into(), "# Todo\n".into());
        assert!(!doc.is_dirty());
        assert_eq!(doc.display_name(), "todo.md");
        assert_eq!(doc.suggested_file_name(), "todo.md");
        assert_eq!(doc.directory(), Some(Path::new("/notes")));
        assert_eq!(plain_text(doc.preview()), "Todo");
    }

    #[test]
    fn untitled_and_markdown_files_are_markdown() {
        assert!(MarkdownDoc::untitled().is_markdown());
        for name in ["a.md", "A.MARKDOWN", "dir.txt/notes.mkd"] {
            assert!(
                MarkdownDoc::from_file(name.into(), String::new()).is_markdown(),
                "{name}"
            );
        }
        assert!(MarkdownDoc::restored(None, "x".into(), None).is_markdown());
    }

    #[test]
    fn other_files_are_plain_text_without_a_preview() {
        for name in [
            "notes.txt",
            "server.LOG",
            "data.csv",
            "LICENSE",
            "x.unknown",
        ] {
            let mut doc = MarkdownDoc::from_file(name.into(), "# Not a heading\n".into());
            assert!(!doc.is_markdown(), "{name}");
            assert!(doc.preview().is_empty(), "{name}");
            assert_eq!(doc.text(), "# Not a heading\n");
            assert!(!doc.is_dirty());
            assert_eq!(doc.suggested_file_name(), name);

            // Edits change the text and the dirty state, never the preview.
            type_text(&mut doc, "- item\n");
            assert_eq!(doc.text(), "- item\n# Not a heading\n");
            assert!(doc.is_dirty());
            assert!(doc.preview().is_empty(), "{name}");
        }

        let restored = MarkdownDoc::restored(Some("a.txt".into()), "# x".into(), None);
        assert!(!restored.is_markdown());
        assert!(restored.preview().is_empty());
    }

    #[test]
    fn saving_under_another_kind_of_name_switches_the_preview() {
        let mut doc = MarkdownDoc::untitled();
        type_text(&mut doc, "# Title");
        assert_eq!(plain_text(doc.preview()), "Title");

        doc.mark_saved("/tmp/notes.txt".into(), "# Title".into());
        assert!(!doc.is_markdown());
        assert!(doc.preview().is_empty());
        assert!(!doc.is_dirty());

        // The same kind of name: nothing to redo.
        doc.mark_saved("/tmp/notes.log".into(), "# Title".into());
        assert!(doc.preview().is_empty());

        doc.mark_saved("/tmp/notes.md".into(), "# Title".into());
        assert!(doc.is_markdown());
        assert_eq!(plain_text(doc.preview()), "Title");
    }

    #[test]
    fn each_document_has_its_own_id() {
        assert_ne!(MarkdownDoc::untitled().id(), MarkdownDoc::untitled().id());
    }

    #[test]
    fn typing_updates_text_preview_and_dirty_state() {
        let mut doc = MarkdownDoc::untitled();
        type_text(&mut doc, "# Hello\n\n- item");
        assert_eq!(doc.text(), "# Hello\n\n- item");
        assert!(doc.is_dirty());
        assert_eq!(plain_text(doc.preview()), "Hello\nitem");
    }

    #[test]
    fn non_edit_actions_change_nothing() {
        let mut doc = MarkdownDoc::from_file("a.md".into(), "abc".into());
        doc.perform(Action::Move(Motion::DocumentEnd));
        doc.perform(Action::SelectAll);
        assert!(!doc.is_dirty());
        assert_eq!(doc.text(), "abc");
    }

    #[test]
    fn undoing_an_edit_makes_the_document_clean_again() {
        let mut doc = MarkdownDoc::from_file("a.md".into(), "abc".into());
        doc.perform(Action::Move(Motion::DocumentEnd));
        type_text(&mut doc, "d");
        assert!(doc.is_dirty());
        doc.perform(Action::Edit(Edit::Backspace));
        assert!(!doc.is_dirty());
    }

    #[test]
    fn line_endings_survive_editing_elsewhere() {
        let original = "one\r\ntwo\rthree\n\n";
        let mut doc = MarkdownDoc::from_file("a.md".into(), original.into());
        assert_eq!(doc.content().text(), original);

        // Typing at the start keeps every existing line ending.
        type_text(&mut doc, "x");
        assert_eq!(doc.text(), "xone\r\ntwo\rthree\n\n");
        doc.perform(Action::Edit(Edit::Backspace));
        assert_eq!(doc.text(), original);
        assert!(!doc.is_dirty());
    }

    #[test]
    fn restored_documents_keep_text_and_saved_baseline() {
        let doc = MarkdownDoc::restored(None, "draft".into(), Some(String::new()));
        assert!(doc.is_dirty());
        assert_eq!(doc.saved_text(), Some(""));
        assert_eq!(doc.text(), "draft");
        assert_eq!(plain_text(doc.preview()), "draft");

        let clean = MarkdownDoc::restored(Some("a.md".into()), "x".into(), Some("x".into()));
        assert!(!clean.is_dirty());

        // Nothing on disk matches: dirty even when empty.
        let mut gone = MarkdownDoc::restored(Some("a.md".into()), String::new(), None);
        assert!(gone.is_dirty());
        assert_eq!(gone.saved_text(), None);
        gone.mark_saved("a.md".into(), String::new());
        assert!(!gone.is_dirty());
    }

    #[test]
    fn cursor_can_be_read_and_restored() {
        let mut doc = MarkdownDoc::from_file("a.md".into(), "one\ntwö\n".into());
        assert_eq!(doc.cursor(), (0, 0));
        doc.set_cursor((1, 2));
        assert_eq!(doc.cursor(), (1, 2));
        // Out of range or inside a character: ignored.
        for bad in [(1, 3), (1, 9), (7, 0)] {
            doc.set_cursor(bad);
            assert_eq!(doc.cursor(), (1, 2), "{bad:?}");
        }
        doc.set_cursor((1, 4));
        assert_eq!(doc.cursor(), (1, 4));
    }

    #[test]
    fn mark_saved_sets_path_and_baseline() {
        let mut doc = MarkdownDoc::untitled();
        type_text(&mut doc, "draft");
        let snapshot = doc.text().to_owned();
        type_text(&mut doc, "!");

        doc.mark_saved("/tmp/draft.md".into(), snapshot);
        assert_eq!(doc.path(), Some(Path::new("/tmp/draft.md")));
        assert!(doc.is_dirty(), "edits after the snapshot are still unsaved");

        let current = doc.text().to_owned();
        doc.mark_saved("/tmp/draft.md".into(), current);
        assert!(!doc.is_dirty());
    }

    // Undo and redo.

    /// A plain text document with `text`, the caret at the start.
    fn plain(text: &str) -> MarkdownDoc {
        MarkdownDoc::from_file("a.txt".into(), text.into())
    }

    /// Moves the caret to `caret`, selecting from `anchor`, like a click
    /// and a drag.
    fn select(doc: &mut MarkdownDoc, anchor: (usize, usize), caret: (usize, usize)) {
        doc.perform(Action::Move(Motion::DocumentStart));
        place(
            &mut doc.content,
            Cursor {
                position: Position {
                    line: caret.0,
                    column: caret.1,
                },
                selection: Some(Position {
                    line: anchor.0,
                    column: anchor.1,
                }),
            },
        );
    }

    /// Moves the caret to `caret`, like a click.
    fn click(doc: &mut MarkdownDoc, caret: (usize, usize)) {
        select(doc, caret, caret);
    }

    fn selection(doc: &MarkdownDoc) -> Option<String> {
        doc.content.selection()
    }

    fn anchor(doc: &MarkdownDoc) -> Option<(usize, usize)> {
        let anchor = doc.content.cursor().selection?;
        Some((anchor.line, anchor.column))
    }

    fn paste(doc: &mut MarkdownDoc, text: &str) {
        doc.perform(Action::Edit(Edit::Paste(Arc::new(text.to_owned()))));
    }

    fn undo(doc: &mut MarkdownDoc) {
        doc.command(EditCommand::Undo);
        assert_eq!(doc.content.text(), doc.text(), "editor and text agree");
    }

    fn redo(doc: &mut MarkdownDoc) {
        doc.command(EditCommand::Redo);
        assert_eq!(doc.content.text(), doc.text(), "editor and text agree");
    }

    #[test]
    fn a_new_document_has_nothing_to_undo() {
        for mut doc in [
            MarkdownDoc::untitled(),
            MarkdownDoc::from_file("a.md".into(), "text".into()),
            MarkdownDoc::restored(Some("a.md".into()), "edited".into(), Some("text".into())),
        ] {
            let text = doc.text().to_owned();
            let dirty = doc.is_dirty();
            assert!(!doc.can_undo());
            assert!(!doc.can_redo());
            undo(&mut doc);
            redo(&mut doc);
            assert_eq!(doc.text(), text);
            assert_eq!(doc.is_dirty(), dirty);
        }
    }

    #[test]
    fn undo_and_redo_change_text_preview_and_dirty_state() {
        let mut doc = MarkdownDoc::from_file("a.md".into(), "# One\n".into());
        doc.perform(Action::Move(Motion::DocumentEnd));
        type_text(&mut doc, "- two");
        assert_eq!(plain_text(doc.preview()), "One\ntwo");
        assert!(doc.is_dirty());
        assert!(doc.can_undo());
        assert!(!doc.can_redo());

        undo(&mut doc);
        assert_eq!(doc.text(), "# One\n- ");
        undo(&mut doc);
        assert_eq!(doc.text(), "# One\n");
        assert_eq!(plain_text(doc.preview()), "One");
        assert!(!doc.is_dirty(), "the text of the file again");
        assert!(!doc.can_undo());
        assert!(doc.can_redo());
        assert_eq!(doc.cursor(), (1, 0), "where the typing started");

        redo(&mut doc);
        redo(&mut doc);
        assert_eq!(doc.text(), "# One\n- two");
        assert_eq!(plain_text(doc.preview()), "One\ntwo");
        assert!(doc.is_dirty());
        assert_eq!(doc.cursor(), (1, 5), "where the typing ended");
        assert!(!doc.can_redo());
    }

    #[test]
    fn typing_is_undone_a_word_at_a_time() {
        let mut doc = MarkdownDoc::untitled();
        type_text(&mut doc, "one two\nthree\tfour");
        for expected in ["one two\nthree\t", "one two\n", "one ", ""] {
            undo(&mut doc);
            assert_eq!(doc.text(), expected);
        }
        assert!(!doc.is_dirty());
    }

    #[test]
    fn runs_of_backspace_and_of_delete_are_each_one_step() {
        let mut doc = plain("abcdef");
        doc.perform(Action::Move(Motion::DocumentEnd));
        for _ in 0..2 {
            doc.perform(Action::Edit(Edit::Backspace));
        }
        doc.perform(Action::Move(Motion::DocumentStart));
        for _ in 0..3 {
            doc.perform(Action::Edit(Edit::Delete));
        }
        assert_eq!(doc.text(), "d");

        undo(&mut doc);
        assert_eq!(doc.text(), "abcd");
        assert_eq!(doc.cursor(), (0, 0));
        undo(&mut doc);
        assert_eq!(doc.text(), "abcdef");
        assert_eq!(doc.cursor(), (0, 6));
        assert!(!doc.is_dirty());

        redo(&mut doc);
        assert_eq!(doc.text(), "abcd");
        assert_eq!(doc.cursor(), (0, 4));
    }

    #[test]
    fn moving_the_caret_closes_the_step_and_scrolling_does_not() {
        let mut doc = MarkdownDoc::untitled();
        type_text(&mut doc, "ab");
        doc.perform(Action::Scroll { lines: 1 });
        type_text(&mut doc, "cd");
        doc.perform(Action::Move(Motion::Left));
        doc.perform(Action::Move(Motion::Right));
        type_text(&mut doc, "ef");
        doc.perform(Action::Select(Motion::Left));
        doc.perform(Action::Select(Motion::Right));
        type_text(&mut doc, "gh");

        for expected in ["abcdef", "abcd", ""] {
            undo(&mut doc);
            assert_eq!(doc.text(), expected);
        }
    }

    #[test]
    fn undo_puts_the_caret_and_the_selection_back() {
        let mut doc = plain("one two three");
        select(&mut doc, (0, 4), (0, 7));
        assert_eq!(selection(&doc).as_deref(), Some("two"));
        type_text(&mut doc, "2");
        assert_eq!(doc.text(), "one 2 three");

        undo(&mut doc);
        assert_eq!(doc.text(), "one two three");
        assert_eq!(selection(&doc).as_deref(), Some("two"));
        assert_eq!((anchor(&doc), doc.cursor()), (Some((0, 4)), (0, 7)));

        redo(&mut doc);
        assert_eq!(doc.text(), "one 2 three");
        assert_eq!(selection(&doc), None);
        assert_eq!(doc.cursor(), (0, 5));

        // Undo from somewhere else, with something else selected: the
        // selection of the moment is not what gets replaced.
        select(&mut doc, (0, 11), (0, 0));
        undo(&mut doc);
        assert_eq!(doc.text(), "one two three");
        assert_eq!(selection(&doc).as_deref(), Some("two"));

        // A selection made backwards comes back backwards.
        select(&mut doc, (0, 13), (0, 8));
        doc.perform(Action::Edit(Edit::Delete));
        assert_eq!(doc.text(), "one two ");
        click(&mut doc, (0, 0));
        undo(&mut doc);
        assert_eq!(selection(&doc).as_deref(), Some("three"));
        assert_eq!((anchor(&doc), doc.cursor()), (Some((0, 13)), (0, 8)));
    }

    #[test]
    fn cut_and_paste_are_undone_whole() {
        let mut doc = plain("one\ntwo\nthree\n");
        // Cut the second line.
        select(&mut doc, (1, 0), (2, 0));
        doc.perform(Action::Edit(Edit::Delete));
        assert_eq!(doc.text(), "one\nthree\n");
        // Paste it at the end, and something over the first word.
        click(&mut doc, (2, 0));
        paste(&mut doc, "two\n");
        select(&mut doc, (0, 0), (0, 3));
        paste(&mut doc, "1\n1½\n");
        assert_eq!(doc.text(), "1\n1½\n\nthree\ntwo\n");

        for expected in ["one\nthree\ntwo\n", "one\nthree\n", "one\ntwo\nthree\n"] {
            undo(&mut doc);
            assert_eq!(doc.text(), expected);
        }
        assert!(!doc.is_dirty());
        assert_eq!(selection(&doc).as_deref(), Some("two\n"));

        for expected in ["one\nthree\n", "one\nthree\ntwo\n", "1\n1½\n\nthree\ntwo\n"] {
            redo(&mut doc);
            assert_eq!(doc.text(), expected);
        }
        assert_eq!(doc.cursor(), (2, 0), "after what was pasted");
    }

    #[test]
    fn a_new_edit_leaves_nothing_to_redo() {
        let mut doc = MarkdownDoc::untitled();
        type_text(&mut doc, "one two");
        undo(&mut doc);
        assert!(doc.can_redo());
        type_text(&mut doc, "2");
        assert!(!doc.can_redo());
        redo(&mut doc);
        assert_eq!(doc.text(), "one 2");
    }

    #[test]
    fn saving_keeps_the_history_and_is_a_place_undo_stops_at() {
        let mut doc = MarkdownDoc::untitled();
        type_text(&mut doc, "ab");
        doc.mark_saved("/tmp/a.md".into(), "ab".into());
        assert!(!doc.is_dirty());
        // Typed right after: its own step, although it continues the word.
        type_text(&mut doc, "cd");

        undo(&mut doc);
        assert_eq!(doc.text(), "ab");
        assert!(!doc.is_dirty(), "the saved text");
        undo(&mut doc);
        assert_eq!(doc.text(), "");
        assert!(doc.is_dirty(), "the file holds the newer text");
        redo(&mut doc);
        assert!(!doc.is_dirty());
        redo(&mut doc);
        assert_eq!(doc.text(), "abcd");
        assert!(doc.is_dirty());
    }

    #[test]
    fn undo_restores_line_endings_byte_for_byte() {
        let original = "one\r\ntwo\rthree\n\nfour";
        let mut doc = plain(original);

        // Join every line, from the last line break to the first.
        for line in (0..4).rev() {
            let end = doc.content.line(line).unwrap().text.len();
            click(&mut doc, (line, end));
            doc.perform(Action::Edit(Edit::Delete));
        }
        assert_eq!(doc.text(), "onetwothreefour");
        // Replace everything.
        doc.perform(Action::SelectAll);
        paste(&mut doc, "x\r\ny\n");
        assert_eq!(doc.text(), "x\r\ny\n");

        for _ in 0..5 {
            undo(&mut doc);
        }
        assert_eq!(doc.text(), original);
        assert!(!doc.is_dirty());
        assert!(!doc.can_undo());

        for _ in 0..5 {
            redo(&mut doc);
        }
        assert_eq!(doc.text(), "x\r\ny\n");
        undo(&mut doc);
        assert_eq!(doc.text(), "onetwothreefour");
    }

    #[test]
    fn undo_works_on_text_with_wide_characters() {
        let mut doc = plain("né €");
        select(&mut doc, (0, 1), (0, 3));
        type_text(&mut doc, "è");
        click(&mut doc, (0, 4));
        doc.perform(Action::Edit(Edit::Delete));
        assert_eq!(doc.text(), "nè ");
        undo(&mut doc);
        assert_eq!(doc.text(), "nè €");
        undo(&mut doc);
        assert_eq!(doc.text(), "né €");
        assert_eq!(selection(&doc).as_deref(), Some("é"));
        redo(&mut doc);
        redo(&mut doc);
        assert_eq!(doc.text(), "nè ");
    }

    #[test]
    fn the_history_is_bounded() {
        let mut doc = plain("");
        for _ in 0..crate::history::MAX_STEPS + 3 {
            paste(&mut doc, "x");
        }
        for _ in 0..crate::history::MAX_STEPS {
            assert!(doc.can_undo());
            undo(&mut doc);
        }
        assert!(!doc.can_undo());
        assert_eq!(doc.text(), "xxx", "the oldest edits stay");
    }

    // Word deletion.

    #[test]
    fn deleting_a_word_is_one_step() {
        let mut doc = plain("one two three\nfour");
        click(&mut doc, (0, 7));
        doc.command(EditCommand::DeleteWordLeft);
        assert_eq!(doc.text(), "one  three\nfour");
        assert_eq!(doc.cursor(), (0, 4));
        doc.command(EditCommand::DeleteWordRight);
        assert_eq!(doc.text(), "one \nfour");
        assert_eq!(selection(&doc), None);
        // Over the line break, both ways.
        doc.command(EditCommand::DeleteWordRight);
        assert_eq!(doc.text(), "one four");
        click(&mut doc, (0, 0));
        doc.command(EditCommand::DeleteWordLeft);
        doc.command(EditCommand::DeleteWordRight);
        assert_eq!(doc.text(), " four");

        for expected in ["one four", "one \nfour", "one  three\nfour"] {
            undo(&mut doc);
            assert_eq!(doc.text(), expected);
        }
        assert_eq!(doc.cursor(), (0, 4));
        undo(&mut doc);
        assert_eq!(doc.text(), "one two three\nfour");
        assert_eq!(doc.cursor(), (0, 7), "where the caret was");
        assert_eq!(selection(&doc), None, "not the word that was deleted");
        assert!(!doc.is_dirty());
    }

    #[test]
    fn deleting_a_word_with_a_selection_deletes_the_selection() {
        for command in [EditCommand::DeleteWordLeft, EditCommand::DeleteWordRight] {
            let mut doc = plain("one two three");
            select(&mut doc, (0, 5), (0, 9));
            doc.command(command);
            assert_eq!(doc.text(), "one three", "{command:?}");
            undo(&mut doc);
            assert_eq!(selection(&doc).as_deref(), Some("wo t"));
        }
    }

    #[test]
    fn deleting_a_word_at_the_ends_of_the_document_does_nothing() {
        let mut doc = plain("one");
        doc.command(EditCommand::DeleteWordLeft);
        doc.perform(Action::Move(Motion::DocumentEnd));
        doc.command(EditCommand::DeleteWordRight);
        assert_eq!(doc.text(), "one");
        assert!(!doc.can_undo());
        assert_eq!(selection(&doc), None);
    }

    #[test]
    fn deleting_a_word_does_not_join_the_typing_before_it() {
        let mut doc = MarkdownDoc::untitled();
        type_text(&mut doc, "one two");
        doc.command(EditCommand::DeleteWordLeft);
        type_text(&mut doc, "2");
        assert_eq!(doc.text(), "one 2");
        for expected in ["one ", "one two", "one "] {
            undo(&mut doc);
            assert_eq!(doc.text(), expected);
        }
    }

    // Tab and Shift+Tab.

    #[test]
    fn tab_types_a_tab_unless_the_selection_spans_lines() {
        let mut doc = plain("one two\nthree");
        click(&mut doc, (0, 3));
        doc.command(EditCommand::Indent);
        assert_eq!(doc.text(), "one\t two\nthree");
        assert_eq!(doc.cursor(), (0, 4));
        select(&mut doc, (0, 5), (0, 8));
        doc.command(EditCommand::Indent);
        assert_eq!(doc.text(), "one\t \t\nthree");

        // Typed like any white space: with the word before it.
        let mut doc = MarkdownDoc::untitled();
        type_text(&mut doc, "a");
        doc.command(EditCommand::Indent);
        type_text(&mut doc, "b");
        undo(&mut doc);
        assert_eq!(doc.text(), "a\t");
        undo(&mut doc);
        assert_eq!(doc.text(), "");
    }

    #[test]
    fn tab_indents_every_line_of_the_selection_in_one_step() {
        let text = "one\n\n  two\nthree\nfour\n";
        let mut doc = plain(text);
        // Backwards, from inside "three" to the start of the document.
        select(&mut doc, (3, 2), (0, 0));
        doc.command(EditCommand::Indent);
        assert_eq!(doc.text(), "\tone\n\n\t  two\n\tthree\nfour\n");
        assert_eq!((anchor(&doc), doc.cursor()), (Some((3, 3)), (0, 0)));
        assert_eq!(selection(&doc).as_deref(), Some("\tone\n\n\t  two\n\tth"));

        doc.command(EditCommand::Indent);
        assert_eq!(doc.text(), "\t\tone\n\n\t\t  two\n\t\tthree\nfour\n");

        undo(&mut doc);
        undo(&mut doc);
        assert_eq!(doc.text(), text);
        assert!(!doc.is_dirty());
        assert_eq!((anchor(&doc), doc.cursor()), (Some((3, 2)), (0, 0)));
        redo(&mut doc);
        assert_eq!(doc.text(), "\tone\n\n\t  two\n\tthree\nfour\n");
        assert_eq!((anchor(&doc), doc.cursor()), (Some((3, 3)), (0, 0)));
    }

    #[test]
    fn a_selection_that_ends_at_the_start_of_a_line_leaves_that_line() {
        let mut doc = plain("one\ntwo\nthree\n");
        select(&mut doc, (0, 0), (2, 0));
        doc.command(EditCommand::Indent);
        assert_eq!(doc.text(), "\tone\n\ttwo\nthree\n");
        assert_eq!(selection(&doc).as_deref(), Some("\tone\n\ttwo\n"));
        doc.command(EditCommand::Outdent);
        assert_eq!(doc.text(), "one\ntwo\nthree\n");
        assert_eq!(selection(&doc).as_deref(), Some("one\ntwo\n"));

        // Backwards too.
        select(&mut doc, (2, 0), (1, 0));
        doc.command(EditCommand::Indent);
        assert_eq!(doc.text(), "one\n\ttwo\nthree\n");
    }

    #[test]
    fn shift_tab_takes_one_level_of_indentation() {
        let text = "\t\tone\n      two\n  three\nfour\n\n \tfive";
        let mut doc = plain(text);
        doc.perform(Action::SelectAll);
        doc.command(EditCommand::Outdent);
        assert_eq!(doc.text(), "\tone\n  two\nthree\nfour\n\n\tfive");
        doc.command(EditCommand::Outdent);
        assert_eq!(doc.text(), "one\ntwo\nthree\nfour\n\nfive");
        // Nothing left to take: nothing to undo either.
        doc.command(EditCommand::Outdent);
        assert_eq!(doc.text(), "one\ntwo\nthree\nfour\n\nfive");

        undo(&mut doc);
        assert_eq!(doc.text(), "\tone\n  two\nthree\nfour\n\n\tfive");
        undo(&mut doc);
        assert_eq!(doc.text(), text);
        assert!(!doc.can_undo());
        assert_eq!(selection(&doc).as_deref(), Some(text));
    }

    #[test]
    fn shift_tab_keeps_the_caret_on_its_character() {
        let mut doc = plain("    one\n\ttwo");
        // Inside the indentation that goes away: the start of the line.
        click(&mut doc, (0, 2));
        doc.command(EditCommand::Outdent);
        assert_eq!((doc.text(), doc.cursor()), ("one\n\ttwo", (0, 0)));
        assert_eq!(selection(&doc), None);

        select(&mut doc, (1, 4), (1, 2));
        doc.command(EditCommand::Outdent);
        assert_eq!(doc.text(), "one\ntwo");
        assert_eq!(selection(&doc).as_deref(), Some("wo"));
        assert_eq!((anchor(&doc), doc.cursor()), (Some((1, 3)), (1, 1)));

        // A selection of the indentation alone is gone with it.
        let mut doc = plain("  one");
        select(&mut doc, (0, 0), (0, 2));
        doc.command(EditCommand::Outdent);
        assert_eq!((doc.text(), doc.cursor()), ("one", (0, 0)));
        assert_eq!(anchor(&doc), None);
    }

    #[test]
    fn indentation_levels() {
        for (line, width) in [
            ("", 0),
            ("one", 0),
            ("\tone", 1),
            ("\t\tone", 1),
            (" one", 1),
            ("   one", 3),
            ("    one", 4),
            ("      one", 4),
            ("  \tone", 2),
            ("    ", 4),
        ] {
            assert_eq!(outdent_width(line), width, "{line:?}");
        }
    }

    // The pieces undo is made of.

    #[test]
    fn offsets_map_to_lines_and_columns() {
        let text = "ab\r\ncd\ré\n\nx";
        let content = text_editor::Content::with_text(text);
        assert_eq!(content.text(), text);
        let at = |offset| position_at(&content, offset).map(|p| (p.line, p.column));

        assert_eq!(at(0), Some((0, 0)));
        assert_eq!(at(2), Some((0, 2)), "the end of the first line");
        assert_eq!(at(3), None, "between \\r and \\n");
        assert_eq!(at(4), Some((1, 0)));
        assert_eq!(at(6), Some((1, 2)));
        assert_eq!(at(7), Some((2, 0)));
        assert_eq!(at(8), None, "inside é");
        assert_eq!(at(9), Some((2, 2)));
        assert_eq!(at(10), Some((3, 0)), "the empty line");
        assert_eq!(at(11), Some((4, 0)));
        assert_eq!(at(12), Some((4, 1)), "the end of the text");
        assert_eq!(at(13), None, "past the end");
        assert_eq!(at(99), None);

        let empty = text_editor::Content::new();
        assert_eq!(
            position_at(&empty, 0).map(|p| (p.line, p.column)),
            Some((0, 0))
        );
        assert_eq!(position_at(&empty, 1), None);
    }

    #[test]
    fn replacing_in_place_keeps_every_other_byte() {
        let cases = [
            // Put a deleted line break back, of each kind.
            ("onetwo\r\n", 3, 0, "\r\n", "one\r\ntwo\r\n"),
            ("onetwo\n", 3, 0, "\r", "one\rtwo\n"),
            ("onetwo", 3, 0, "\n", "one\ntwo"),
            // Take one out.
            ("one\r\ntwo\rthree", 3, 2, "", "onetwo\rthree"),
            ("one\r\ntwo\rthree", 8, 1, "", "one\r\ntwothree"),
            // Replace across lines, with lines.
            ("one\r\ntwo\rthree", 1, 9, "N\nT\r\n", "oN\nT\r\nhree"),
            ("a\n\nb", 1, 2, "\r\n\r\n", "a\r\n\r\nb"),
            // At the ends.
            ("abc", 0, 0, "x\n", "x\nabc"),
            ("abc", 3, 0, "\nx", "abc\nx"),
            ("abc\n", 4, 0, "x", "abc\nx"),
            ("abc", 0, 3, "", ""),
            ("né", 1, 2, "€", "n€"),
        ];
        for (before, offset, len, with, after) in cases {
            let mut content = text_editor::Content::with_text(before);
            // Something else is selected: it is not what gets replaced.
            content.perform(Action::SelectAll);
            assert!(replace_in_place(&mut content, offset, len, with));
            assert_eq!(content.text(), after, "{before:?}");

            let mut content = text_editor::Content::with_text(before);
            let mut text = before.to_owned();
            replace(&mut content, &mut text, offset, len, with);
            assert_eq!((content.text().as_str(), text.as_str()), (after, after));
        }
    }

    #[test]
    fn what_cannot_be_replaced_in_place_rebuilds_the_editor() {
        // The range starts between \r and \n, where no caret can be.
        let mut content = text_editor::Content::with_text("a\r\nb");
        assert!(!replace_in_place(&mut content, 2, 1, "X"));
        assert_eq!(content.text(), "a\r\nb", "untouched");

        let mut text = "a\r\nb".to_owned();
        replace(&mut content, &mut text, 2, 1, "X");
        assert_eq!(text, "a\rXb");
        assert_eq!(content.text(), "a\rXb");
        assert_eq!(content.line_count(), 2);
    }

    #[test]
    fn carets_outside_the_text_are_not_placed() {
        let mut content = text_editor::Content::with_text("one\ntwö");
        let at = |line, column| Position { line, column };
        let cursor = |content: &text_editor::Content| {
            let cursor = content.cursor();
            (
                (cursor.position.line, cursor.position.column),
                cursor.selection.map(|anchor| (anchor.line, anchor.column)),
            )
        };

        place(
            &mut content,
            Cursor {
                position: at(1, 2),
                selection: Some(at(0, 1)),
            },
        );
        assert_eq!(cursor(&content), ((1, 2), Some((0, 1))));

        // Outside the text or inside a character: nothing moves.
        for bad in [at(2, 0), at(0, 4), at(1, 3)] {
            place(
                &mut content,
                Cursor {
                    position: bad,
                    selection: None,
                },
            );
            assert_eq!(cursor(&content), ((1, 2), Some((0, 1))), "{bad:?}");
        }

        // An anchor that is nowhere, or where the caret is: no selection.
        for anchor in [at(5, 0), at(0, 9), at(0, 3)] {
            place(
                &mut content,
                Cursor {
                    position: at(0, 3),
                    selection: Some(anchor),
                },
            );
            assert_eq!(cursor(&content), ((0, 3), None), "{anchor:?}");
        }
    }

    #[test]
    fn edits_are_sorted_into_kinds() {
        let paste = Edit::Paste(Arc::new("x".to_owned()));
        for (edit, kind, with_selection) in [
            (Edit::Insert('a'), Kind::Typing, Kind::Typing),
            (Edit::Enter, Kind::Typing, Kind::Typing),
            (Edit::Backspace, Kind::Backspace, Kind::Other),
            (Edit::Delete, Kind::Delete, Kind::Other),
            (paste, Kind::Other, Kind::Other),
            (Edit::Indent, Kind::Other, Kind::Other),
            (Edit::Unindent, Kind::Other, Kind::Other),
        ] {
            assert_eq!(edit_kind(&edit, false), kind, "{edit:?}");
            assert_eq!(edit_kind(&edit, true), with_selection, "{edit:?}");
        }
    }
}
