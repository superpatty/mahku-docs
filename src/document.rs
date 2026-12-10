//! Documents the application can open, classified by file type.
//!
//! Loading and rendering live in other modules; this module decides which
//! viewer a path belongs to and hands out document identities.

use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Identifies one open document for the lifetime of the process, so results
/// of background work (a save, a dialog, a PDF page render) are applied only
/// to the document that started it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DocId(u64);

impl DocId {
    /// A new identity, different from every other one in this process.
    #[must_use]
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// File extensions treated as Markdown (compared case-insensitively).
pub const MARKDOWN_EXTENSIONS: &[&str] = &["md", "markdown", "mdown", "mkd", "mkdn"];

/// File extensions treated as PDF (compared case-insensitively).
pub const PDF_EXTENSIONS: &[&str] = &["pdf"];

/// The kind of document, which decides the viewer used to show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocumentKind {
    /// Markdown: split view with an editor and a live preview.
    Markdown,
    /// PDF: read-only viewer.
    Pdf,
    /// Anything else.
    Unsupported,
}

impl DocumentKind {
    /// Classifies a path by its file extension.
    #[must_use]
    pub fn from_path(path: &Path) -> Self {
        let Some(extension) = path.extension().and_then(OsStr::to_str) else {
            return Self::Unsupported;
        };
        let matches = |known: &[&str]| known.iter().any(|k| extension.eq_ignore_ascii_case(k));

        if matches(MARKDOWN_EXTENSIONS) {
            Self::Markdown
        } else if matches(PDF_EXTENSIONS) {
            Self::Pdf
        } else {
            Self::Unsupported
        }
    }

    /// A short human-readable name for the kind.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Markdown => "Markdown",
            Self::Pdf => "PDF",
            Self::Unsupported => "Unsupported file type",
        }
    }
}

impl fmt::Display for DocumentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// A document requested by the user: its path and its kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    path: PathBuf,
    kind: DocumentKind,
}

impl Document {
    /// Creates a document for `path`, classifying it by extension.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let kind = DocumentKind::from_path(&path);
        Self { path, kind }
    }

    /// The path as given by the user.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The kind of document.
    #[must_use]
    pub fn kind(&self) -> DocumentKind {
        self.kind
    }

    /// The file name for display, falling back to the full path.
    #[must_use]
    pub fn display_name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(path: &str) -> DocumentKind {
        DocumentKind::from_path(Path::new(path))
    }

    #[test]
    fn markdown_extensions() {
        for path in [
            "a.md",
            "a.MD",
            "dir/notes.markdown",
            "x.mdown",
            "x.mkd",
            "x.Mkdn",
        ] {
            assert_eq!(kind(path), DocumentKind::Markdown, "{path}");
        }
    }

    #[test]
    fn pdf_extensions() {
        assert_eq!(kind("paper.pdf"), DocumentKind::Pdf);
        assert_eq!(kind("/tmp/PAPER.PDF"), DocumentKind::Pdf);
    }

    #[test]
    fn everything_else_is_unsupported() {
        for path in ["a.txt", "README", "archive.md.zip", ".md", "dir/", ""] {
            assert_eq!(kind(path), DocumentKind::Unsupported, "{path:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_extension_is_unsupported() {
        use std::os::unix::ffi::OsStrExt;

        let path = Path::new(OsStr::from_bytes(b"a.m\xffd"));
        assert_eq!(DocumentKind::from_path(path), DocumentKind::Unsupported);
    }

    #[test]
    fn labels() {
        assert_eq!(DocumentKind::Markdown.to_string(), "Markdown");
        assert_eq!(DocumentKind::Pdf.to_string(), "PDF");
        assert_eq!(
            DocumentKind::Unsupported.to_string(),
            "Unsupported file type"
        );
    }

    #[test]
    fn document_accessors() {
        let document = Document::new("docs/guide.md");
        assert_eq!(document.path(), Path::new("docs/guide.md"));
        assert_eq!(document.kind(), DocumentKind::Markdown);
        assert_eq!(document.display_name(), "guide.md");
    }

    #[test]
    fn doc_ids_are_unique() {
        let a = DocId::next();
        let b = DocId::next();
        assert_ne!(a, b);
        assert_eq!(a, a);
    }

    #[test]
    fn display_name_falls_back_to_path() {
        assert_eq!(Document::new("..").display_name(), "..");
        assert_eq!(Document::new("/").display_name(), "/");
    }
}
