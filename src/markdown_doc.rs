//! An open Markdown document: editor buffer, saved baseline and preview.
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

use std::path::{Path, PathBuf};

use iced::widget::{markdown, text_editor};

pub use crate::document::DocId;
use crate::preview;

/// The name shown for a document that has never been saved.
pub const UNTITLED: &str = "Untitled";

/// The file name suggested when saving an untitled document.
pub const UNTITLED_FILE_NAME: &str = "Untitled.md";

/// An open Markdown document.
#[derive(Debug)]
pub struct MarkdownDoc {
    id: DocId,
    path: Option<PathBuf>,
    content: text_editor::Content,
    text: String,
    saved: Option<String>,
    preview: markdown::Content,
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
            path,
            content: text_editor::Content::with_text(&text),
            preview: preview::parse(&text),
            saved: Some(text.clone()),
            text,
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
        self.path().map_or_else(
            || UNTITLED.to_owned(),
            |path| crate::document::Document::new(path).display_name(),
        )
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

    /// The parsed preview of the current text.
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
            self.content.move_to(text_editor::Cursor {
                position: text_editor::Position { line, column },
                selection: None,
            });
        }
    }

    /// Applies an editor action. Edits update the text and re-render the
    /// preview immediately.
    pub fn perform(&mut self, action: text_editor::Action) {
        let is_edit = action.is_edit();
        self.content.perform(action);

        if is_edit {
            self.text = self.content.text();
            self.preview = preview::parse(&self.text);
        }
    }

    /// Records that `text` was written to `path`.
    ///
    /// The document stays dirty if it was edited after `text` was captured.
    pub fn mark_saved(&mut self, path: PathBuf, text: String) {
        self.path = Some(path);
        self.saved = Some(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::plain_text;
    use text_editor::{Action, Edit, Motion};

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
}
