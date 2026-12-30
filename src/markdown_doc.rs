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

use std::path::{Path, PathBuf};

use iced::widget::{markdown, text_editor};

pub use crate::document::DocId;
use crate::document::{self, DocumentKind};
use crate::preview;

/// The name shown for a document that has never been saved.
pub const UNTITLED: &str = "Untitled";

/// The file name suggested when saving an untitled document.
pub const UNTITLED_FILE_NAME: &str = "Untitled.md";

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
            self.content.move_to(text_editor::Cursor {
                position: text_editor::Position { line, column },
                selection: None,
            });
        }
    }

    /// Applies an editor action. Edits update the text and, for Markdown,
    /// re-render the preview immediately.
    pub fn perform(&mut self, action: text_editor::Action) {
        let is_edit = action.is_edit();
        self.content.perform(action);

        if is_edit {
            self.text = self.content.text();
            self.preview = parse_preview(self.path(), &self.text);
        }
    }

    /// Records that `text` was written to `path`.
    ///
    /// The document stays dirty if it was edited after `text` was captured.
    /// Saving under a name of the other kind (`notes.md` as `notes.txt`)
    /// turns the preview off or on.
    pub fn mark_saved(&mut self, path: PathBuf, text: String) {
        let was_markdown = self.is_markdown();
        self.path = Some(path);
        self.saved = Some(text);
        if self.is_markdown() != was_markdown {
            self.preview = parse_preview(self.path(), &self.text);
        }
    }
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
}
