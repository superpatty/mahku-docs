//! Documents the application can open, classified by file type.
//!
//! Loading and rendering live in other modules; this module decides which
//! viewer a path belongs to and hands out document identities.
//!
//! # Classification
//!
//! Markdown and PDF are recognized by file extension alone. Any other file
//! is plain text when its content is text, so every text format opens (a
//! `.csv`, a source file, a `LICENSE` without an extension) and binary files
//! do not:
//!
//! 1. An extension in [`TEXT_EXTENSIONS`] is plain text without a look at
//!    the file.
//! 2. Otherwise the start of the file is sniffed ([`is_text_file`]): at most
//!    [`SNIFF_LEN`] bytes are read, however large the file is, and they must
//!    be valid UTF-8 without NUL bytes ([`looks_like_text`]).
//!
//! [`DocumentKind::from_extension`] is the part that needs no I/O;
//! [`DocumentKind::from_path`] adds the sniff and blocks, so the application
//! calls it from tasks (directory listings, opening a file), not from
//! `update` or `view`.

use std::ffi::OsStr;
use std::fmt;
use std::fs;
use std::io::{self, Read as _};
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

/// File extensions of well-known plain text formats (compared
/// case-insensitively). Files with one of these are plain text without a
/// sniff of their content; the list does not limit what opens as plain text
/// (see the module documentation). Extensions that are also used for binary
/// formats (`ts`: TypeScript or an MPEG transport stream) are left to the
/// sniff.
pub const TEXT_EXTENSIONS: &[&str] = &[
    // Text, logs and data.
    "txt",
    "text",
    "log",
    "csv",
    "tsv",
    "json",
    "jsonl",
    "yaml",
    "yml",
    "toml",
    "xml",
    "ini",
    "cfg",
    "conf",
    "properties",
    // Markup and documents.
    "rst",
    "adoc",
    "tex",
    "html",
    "htm",
    "css",
    "svg",
    // Source code and scripts.
    "rs",
    "py",
    "js",
    "mjs",
    "jsx",
    "tsx",
    "c",
    "h",
    "cpp",
    "hpp",
    "cc",
    "cs",
    "go",
    "java",
    "kt",
    "swift",
    "rb",
    "php",
    "pl",
    "lua",
    "sql",
    "sh",
    "bash",
    "zsh",
    "fish",
    "ps1",
    "bat",
    "diff",
    "patch",
];

/// How much of a file's start is read to tell text from binary, in bytes.
pub const SNIFF_LEN: usize = 8 * 1024;

/// The kind of document, which decides the viewer used to show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocumentKind {
    /// Markdown: split view with an editor and a live preview.
    Markdown,
    /// PDF: read-only viewer.
    Pdf,
    /// Any other text file: the editor, without a preview.
    PlainText,
    /// Anything else.
    Unsupported,
}

impl DocumentKind {
    /// Classifies a path by its file extension alone, without touching the
    /// file. `None` if the extension does not decide (there is none, or it
    /// is not a known one): then the content does, see
    /// [`DocumentKind::from_path`].
    #[must_use]
    pub fn from_extension(path: &Path) -> Option<Self> {
        let extension = path.extension().and_then(OsStr::to_str)?;
        let matches = |known: &[&str]| known.iter().any(|k| extension.eq_ignore_ascii_case(k));

        if matches(MARKDOWN_EXTENSIONS) {
            Some(Self::Markdown)
        } else if matches(PDF_EXTENSIONS) {
            Some(Self::Pdf)
        } else if matches(TEXT_EXTENSIONS) {
            Some(Self::PlainText)
        } else {
            None
        }
    }

    /// Classifies a path: by its file extension if that decides, otherwise
    /// by sniffing the start of the file ([`is_text_file`]). Blocking, but
    /// bounded: at most [`SNIFF_LEN`] bytes are read.
    ///
    /// A file that cannot be read (missing, a folder, no permission) and has
    /// no known extension is [`DocumentKind::Unsupported`].
    #[must_use]
    pub fn from_path(path: &Path) -> Self {
        Self::from_extension(path).unwrap_or_else(|| {
            if is_text_file(path) {
                Self::PlainText
            } else {
                Self::Unsupported
            }
        })
    }

    /// Whether documents of this kind open in the text editor.
    #[must_use]
    pub fn is_text(self) -> bool {
        matches!(self, Self::Markdown | Self::PlainText)
    }

    /// A short human-readable name for the kind.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Markdown => "Markdown",
            Self::Pdf => "PDF",
            Self::PlainText => "Plain text",
            Self::Unsupported => "Unsupported file type",
        }
    }
}

impl fmt::Display for DocumentKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Whether `bytes`, the start of a file, look like text: valid UTF-8 with no
/// NUL byte. `truncated` says the file goes on after `bytes`; then a
/// multi-byte character cut off at the end is fine.
///
/// Text in other encodings (UTF-16, Latin-1) does not count: the editor
/// reads and writes UTF-8 only ([`file_io`](crate::file_io)).
#[must_use]
pub fn looks_like_text(bytes: &[u8], truncated: bool) -> bool {
    if bytes.contains(&0) {
        return false;
    }
    match std::str::from_utf8(bytes) {
        Ok(_) => true,
        // No error length: the input ended in the middle of a character.
        Err(error) => truncated && error.error_len().is_none(),
    }
}

/// Whether the file at `path` is text, judged by its first [`SNIFF_LEN`]
/// bytes ([`looks_like_text`]). Blocking; never reads more than that, so it
/// is cheap for files of any size. An empty file is text.
///
/// Only regular files (and symlinks to them) are read: folders, pipes and
/// devices are not text, and neither is a file that cannot be read.
#[must_use]
pub fn is_text_file(path: &Path) -> bool {
    read_start(path, SNIFF_LEN).is_ok_and(|start| looks_like_text(&start, start.len() == SNIFF_LEN))
}

/// The first `limit` bytes of the regular file at `path` (all of it if it is
/// shorter).
fn read_start(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    // Checked before opening: opening a pipe would wait for its writer.
    if !fs::metadata(path)?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut start = Vec::with_capacity(limit);
    fs::File::open(path)?
        .take(limit as u64)
        .read_to_end(&mut start)?;
    Ok(start)
}

/// The file name of `path` for display, falling back to the full path.
#[must_use]
pub fn display_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// A document requested by the user: its path and its kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    path: PathBuf,
    kind: DocumentKind,
}

impl Document {
    /// Creates a document for `path`, classifying it with
    /// [`DocumentKind::from_path`] (blocking: the file may be sniffed).
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let kind = DocumentKind::from_path(&path);
        Self { path, kind }
    }

    /// A document for `path` that is known to be of `kind`.
    #[must_use]
    pub fn with_kind(path: impl Into<PathBuf>, kind: DocumentKind) -> Self {
        Self {
            path: path.into(),
            kind,
        }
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
        display_name(&self.path)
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
    fn well_known_text_extensions_are_plain_text_without_a_file() {
        // None of these exist: the extension alone decides.
        for path in [
            "a.txt",
            "A.TXT",
            "server.log",
            "Server.Log",
            "data.csv",
            "package.json",
            "config.yaml",
            "Cargo.toml",
            "feed.xml",
            "setup.ini",
            "nginx.conf",
            "src/main.rs",
            "script.py",
        ] {
            assert_eq!(kind(path), DocumentKind::PlainText, "{path}");
            assert_eq!(
                DocumentKind::from_extension(Path::new(path)),
                Some(DocumentKind::PlainText),
                "{path}"
            );
        }
    }

    #[test]
    fn the_extension_lists_do_not_overlap() {
        for extension in TEXT_EXTENSIONS {
            assert!(!MARKDOWN_EXTENSIONS.contains(extension), "{extension}");
            assert!(!PDF_EXTENSIONS.contains(extension), "{extension}");
            assert_eq!(*extension, extension.to_ascii_lowercase());
        }
    }

    #[test]
    fn markdown_and_pdf_are_decided_by_extension_whatever_the_content() {
        let dir = tempfile::tempdir().unwrap();
        let markdown = dir.path().join("binary.md");
        let pdf = dir.path().join("text.pdf");
        fs::write(&markdown, b"\x00\xff").unwrap();
        fs::write(&pdf, "just text").unwrap();
        assert_eq!(DocumentKind::from_path(&markdown), DocumentKind::Markdown);
        assert_eq!(DocumentKind::from_path(&pdf), DocumentKind::Pdf);
    }

    #[test]
    fn unknown_extensions_do_not_decide() {
        for path in ["photo.png", "LICENSE", "archive.md.zip", ".md", "dir/", ""] {
            assert_eq!(
                DocumentKind::from_extension(Path::new(path)),
                None,
                "{path:?}"
            );
        }
    }

    #[test]
    fn missing_files_without_a_known_extension_are_unsupported() {
        for path in ["photo.png", "README", "archive.md.zip", ".md", "dir/", ""] {
            assert_eq!(kind(path), DocumentKind::Unsupported, "{path:?}");
        }
    }

    #[test]
    fn other_files_are_plain_text_when_their_content_is_text() {
        let dir = tempfile::tempdir().unwrap();
        for (name, contents) in [
            ("LICENSE", "MIT License\n"),
            ("Makefile", "all:\n\tcargo build\n"),
            ("notes.unknownext", "héllo wörld 日本\r\n"),
            ("module.ts", "export const x = 1;\n"),
            ("bom.dat", "\u{feff}with a byte-order mark"),
            ("empty", ""),
        ] {
            let path = dir.path().join(name);
            fs::write(&path, contents).unwrap();
            assert_eq!(
                DocumentKind::from_path(&path),
                DocumentKind::PlainText,
                "{name}"
            );
            assert!(is_text_file(&path), "{name}");
        }
    }

    #[test]
    fn binary_files_are_unsupported() {
        let dir = tempfile::tempdir().unwrap();
        let files: [(&str, &[u8]); 5] = [
            ("photo.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"),
            ("archive.zip", b"PK\x03\x04\x14\0\0\0\x08\0"),
            ("latin1", b"caf\xe9\n"),
            ("utf16.dat", b"\xff\xfeh\0i\0"),
            ("nul", b"text with a \0 in it"),
        ];
        for (name, contents) in files {
            let path = dir.path().join(name);
            fs::write(&path, contents).unwrap();
            assert_eq!(
                DocumentKind::from_path(&path),
                DocumentKind::Unsupported,
                "{name}"
            );
            assert!(!is_text_file(&path), "{name}");
        }
    }

    #[test]
    fn folders_are_not_text() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_text_file(dir.path()));
        assert_eq!(
            DocumentKind::from_path(dir.path()),
            DocumentKind::Unsupported
        );
    }

    #[cfg(unix)]
    #[test]
    fn pipes_are_not_opened() {
        // Opening a pipe for reading would wait for a writer forever.
        let dir = tempfile::tempdir().unwrap();
        let pipe = dir.path().join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        if made.is_ok_and(|status| status.success()) {
            assert!(!is_text_file(&pipe));
        }
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_files_are_unsupported() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret");
        fs::write(&path, "x").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();

        // Root ignores file permissions; only check where they apply.
        if fs::read(&path).is_err() {
            assert_eq!(DocumentKind::from_path(&path), DocumentKind::Unsupported);
        }
    }

    #[test]
    fn text_is_valid_utf8_without_nul_bytes() {
        assert!(looks_like_text(b"", false));
        assert!(looks_like_text(b"plain ascii\n", false));
        assert!(looks_like_text("ünïcödé 🙂".as_bytes(), false));
        assert!(!looks_like_text(b"a\0b", false));
        assert!(!looks_like_text(b"a\0b", true));
        assert!(!looks_like_text(b"caf\xe9 au lait", false));
        assert!(!looks_like_text(b"caf\xe9 au lait", true));
    }

    #[test]
    fn a_character_cut_at_the_sniff_boundary_is_still_text() {
        let euro = "€".as_bytes();
        assert_eq!(euro.len(), 3);
        for cut in 1..euro.len() {
            let mut bytes = b"price: ".to_vec();
            bytes.extend_from_slice(&euro[..cut]);
            assert!(looks_like_text(&bytes, true), "cut after {cut}");
            // At the real end of a file it is damaged text.
            assert!(!looks_like_text(&bytes, false), "cut after {cut}");
        }
    }

    #[test]
    fn the_sniff_reads_only_the_start_of_a_file() {
        let dir = tempfile::tempdir().unwrap();

        // Text first, binary after the sniffed part: not looked at.
        let mut contents = vec![b'a'; SNIFF_LEN];
        contents.extend_from_slice(&[0, 0xff, 0]);
        let late = dir.path().join("late-binary");
        fs::write(&late, &contents).unwrap();
        assert!(is_text_file(&late));
        assert_eq!(read_start(&late, SNIFF_LEN).unwrap().len(), SNIFF_LEN);

        // A NUL inside the sniffed part is seen.
        contents[SNIFF_LEN - 1] = 0;
        let early = dir.path().join("early-binary");
        fs::write(&early, &contents).unwrap();
        assert!(!is_text_file(&early));

        // A three-byte character straddling the boundary.
        let mut contents = vec![b'a'; SNIFF_LEN - 1];
        contents.extend_from_slice("€ and more".as_bytes());
        let straddling = dir.path().join("straddling");
        fs::write(&straddling, &contents).unwrap();
        assert!(is_text_file(&straddling));

        // A short file is read whole.
        let short = dir.path().join("short");
        fs::write(&short, "abc").unwrap();
        assert_eq!(read_start(&short, SNIFF_LEN).unwrap(), b"abc");
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_extension_is_decided_by_content() {
        use std::os::unix::ffi::OsStrExt;

        let path = Path::new(OsStr::from_bytes(b"a.m\xffd"));
        assert_eq!(DocumentKind::from_extension(path), None);
        assert_eq!(DocumentKind::from_path(path), DocumentKind::Unsupported);
    }

    #[test]
    fn kinds_that_open_in_the_editor() {
        assert!(DocumentKind::Markdown.is_text());
        assert!(DocumentKind::PlainText.is_text());
        assert!(!DocumentKind::Pdf.is_text());
        assert!(!DocumentKind::Unsupported.is_text());
    }

    #[test]
    fn labels() {
        assert_eq!(DocumentKind::Markdown.to_string(), "Markdown");
        assert_eq!(DocumentKind::Pdf.to_string(), "PDF");
        assert_eq!(DocumentKind::PlainText.to_string(), "Plain text");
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

        let document = Document::with_kind("docs/LICENSE", DocumentKind::PlainText);
        assert_eq!(document.path(), Path::new("docs/LICENSE"));
        assert_eq!(document.kind(), DocumentKind::PlainText);
        assert_eq!(display_name(document.path()), "LICENSE");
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
