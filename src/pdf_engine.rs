//! The seam between the PDF viewer and the library that reads PDFs.
//!
//! [`PdfDoc`](crate::pdf_doc::PdfDoc) and [`App`](crate::app::App) only talk
//! to a [`PdfEngine`]: open a document, render one page to RGBA pixels, close
//! the document. Both slow operations return futures, which the app turns
//! into iced tasks, so parsing and rasterizing never run on the UI thread.
//!
//! The real engine, [`PdfiumEngine`](crate::pdfium_engine::PdfiumEngine),
//! uses PDFium. Tests use a fake, so the viewer's state, navigation and zoom
//! logic run without the native library.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::document::DocId;
use crate::platform::BoxFuture;

/// The size of a page in PDF points (1/72 inch), as displayed: page rotation
/// is already applied, so a portrait page with `/Rotate 90` is wider than tall.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSize {
    /// Width in points.
    pub width: f32,
    /// Height in points.
    pub height: f32,
}

impl PageSize {
    /// A page size in points.
    #[must_use]
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }
}

/// A request to rasterize one page at an exact pixel size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderRequest {
    /// The open document.
    pub doc: DocId,
    /// Zero-based page index.
    pub page: usize,
    /// Bitmap width in physical pixels.
    pub width: u32,
    /// Bitmap height in physical pixels.
    pub height: u32,
}

/// A rendered page: tightly packed RGBA pixels, row by row.
#[derive(Clone, PartialEq, Eq)]
pub struct RgbaPage {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub pixels: Vec<u8>,
}

impl fmt::Debug for RgbaPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "RgbaPage({}x{}, {} bytes)",
            self.width,
            self.height,
            self.pixels.len()
        )
    }
}

/// Lets queued render work be skipped once nobody wants its result.
///
/// Every ticket of a document shares one counter. Changing the zoom (or
/// closing the document) advances it, which makes every older ticket stale;
/// an engine checks [`RenderTicket::is_current`] before starting a render, so
/// a burst of zoom changes does not leave a queue of useless renders behind.
#[derive(Debug, Clone)]
pub struct RenderTicket {
    counter: Arc<AtomicU64>,
    generation: u64,
}

impl RenderTicket {
    /// A ticket for `generation` of `counter`.
    #[must_use]
    pub fn new(counter: Arc<AtomicU64>, generation: u64) -> Self {
        Self {
            counter,
            generation,
        }
    }

    /// The generation the ticket was issued for.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether the result is still wanted.
    #[must_use]
    pub fn is_current(&self) -> bool {
        self.counter.load(Ordering::Acquire) == self.generation
    }
}

/// Why a PDF could not be opened or a page could not be rendered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfError {
    /// The PDFium library could not be loaded; the text says where it was
    /// looked for and why each location failed.
    LibraryUnavailable(String),
    /// The file (or a directory on its path) does not exist.
    NotFound,
    /// The operating system refused access.
    PermissionDenied,
    /// Any other I/O error, with the operating system's description.
    Io(String),
    /// The document needs a password, which the viewer does not support yet.
    PasswordProtected,
    /// The document uses a security handler PDFium does not support.
    UnsupportedSecurity,
    /// The file is not a PDF, or is damaged.
    Invalid,
    /// A page could not be rendered.
    Render(String),
    /// The render was skipped because its result is no longer wanted.
    Cancelled,
    /// The engine stopped working (its worker thread is gone).
    EngineStopped,
}

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LibraryUnavailable(details) => {
                write!(f, "the PDFium library could not be loaded: {details}")
            }
            Self::NotFound => f.write_str("file not found"),
            Self::PermissionDenied => f.write_str("permission denied"),
            Self::Io(message) => f.write_str(message),
            Self::PasswordProtected => f.write_str("password-protected PDFs are not supported yet"),
            Self::UnsupportedSecurity => {
                f.write_str("the PDF uses an unsupported security handler")
            }
            Self::Invalid => f.write_str("the file is not a valid PDF or is damaged"),
            Self::Render(message) => write!(f, "rendering failed: {message}"),
            Self::Cancelled => f.write_str("rendering was cancelled"),
            Self::EngineStopped => f.write_str("the PDF engine stopped unexpectedly"),
        }
    }
}

impl std::error::Error for PdfError {}

/// Reads PDFs: the viewer's only dependency on a PDF library.
///
/// Documents are identified by the [`DocId`] the caller chose when opening
/// them. Requests for one engine are handled in the order they were made, so
/// a `close` after an `open` of the same document always finds it open.
pub trait PdfEngine: Send + Sync {
    /// Opens the PDF at `path` as `doc` and returns the size of every page.
    fn open(&self, doc: DocId, path: PathBuf) -> BoxFuture<Result<Vec<PageSize>, PdfError>>;

    /// Renders one page of an open document. Engines may answer
    /// [`PdfError::Cancelled`] without rendering when `ticket` is stale.
    fn render(
        &self,
        request: RenderRequest,
        ticket: RenderTicket,
    ) -> BoxFuture<Result<RgbaPage, PdfError>>;

    /// Forgets `doc` and frees its resources. Does nothing if it is not open.
    ///
    /// This only queues the request (it never blocks), so `update` may call
    /// it directly.
    fn close(&self, doc: DocId);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tickets_go_stale_when_the_counter_moves() {
        let counter = Arc::new(AtomicU64::new(3));
        let ticket = RenderTicket::new(counter.clone(), 3);
        assert_eq!(ticket.generation(), 3);
        assert!(ticket.is_current());
        counter.store(4, Ordering::Release);
        assert!(!ticket.is_current());
        assert!(!ticket.clone().is_current());
    }

    #[test]
    fn error_messages_are_readable() {
        let cases = [
            (
                PdfError::LibraryUnavailable("not in /x".into()),
                "the PDFium library could not be loaded: not in /x",
            ),
            (PdfError::NotFound, "file not found"),
            (PdfError::PermissionDenied, "permission denied"),
            (PdfError::Io("disk on fire".into()), "disk on fire"),
            (
                PdfError::PasswordProtected,
                "password-protected PDFs are not supported yet",
            ),
            (
                PdfError::UnsupportedSecurity,
                "the PDF uses an unsupported security handler",
            ),
            (
                PdfError::Invalid,
                "the file is not a valid PDF or is damaged",
            ),
            (
                PdfError::Render("out of memory".into()),
                "rendering failed: out of memory",
            ),
            (PdfError::Cancelled, "rendering was cancelled"),
            (
                PdfError::EngineStopped,
                "the PDF engine stopped unexpectedly",
            ),
        ];
        for (error, message) in cases {
            assert_eq!(error.to_string(), message);
        }
    }

    #[test]
    fn rgba_debug_is_short() {
        let page = RgbaPage {
            width: 2,
            height: 1,
            pixels: vec![0; 8],
        };
        assert_eq!(format!("{page:?}"), "RgbaPage(2x1, 8 bytes)");
        assert_eq!(PageSize::new(1.0, 2.0).height, 2.0);
    }
}
