//! The real PDF engine: PDFium, loaded at runtime through `pdfium-render`.
//!
//! # Finding the library
//!
//! PDFium is not linked at build time. The first time a PDF is opened, the
//! engine looks for the shared library (`libpdfium.so`, `libpdfium.dylib` or
//! `pdfium.dll`) in this order and uses the first one that loads:
//!
//! 1. the path in the `MAHKU_PDFIUM_LIB` environment variable (a library file
//!    or a directory containing it);
//! 2. the directory of the running executable;
//! 3. `lib/mahku-docs/` under the executable's prefix: for
//!    `~/.local/bin/mahku`, that is `~/.local/lib/mahku-docs/`, where
//!    `scripts/install-linux.sh` puts it;
//! 4. in debug builds, `vendor/pdfium/` in the source tree, where
//!    `scripts/fetch-pdfium.sh` puts it;
//! 5. the system library search path.
//!
//! If none loads, opening fails with [`PdfError::LibraryUnavailable`], which
//! lists every location tried and why it failed. The library stays loaded for
//! the rest of the process once found.
//!
//! # Threading
//!
//! All PDFium work happens on one background thread shared by the process.
//! [`PdfiumEngine`] sends it jobs over a channel and returns futures that
//! resolve with the replies, so the UI thread never parses or rasterizes.
//! Jobs run in the order they were sent. A render job whose
//! [`RenderTicket`] went stale while it waited in the queue is answered with
//! [`PdfError::Cancelled`] without rendering.

use std::collections::HashMap;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, mpsc};
use std::{env, fmt, thread};

use iced::futures::channel::oneshot;
use pdfium_render::prelude::{
    PdfDocument, PdfPageIndex, PdfRenderConfig, Pdfium, PdfiumError, PdfiumInternalError, Pixels,
};

use crate::document::DocId;
use crate::pdf_engine::{PageSize, PdfEngine, PdfError, RenderRequest, RenderTicket, RgbaPage};
use crate::platform::BoxFuture;

/// Environment variable that points at the PDFium library to use.
pub const LIBRARY_ENV: &str = "MAHKU_PDFIUM_LIB";

/// How to get PDFium, shown when it cannot be loaded.
pub const FETCH_HINT: &str = "Mahku Docs needs the PDFium library to show PDFs. In a source checkout, run scripts/fetch-pdfium.sh; otherwise put the library next to the mahku executable or in lib/mahku-docs/ beside its bin/ directory, or set MAHKU_PDFIUM_LIB to its path. See \"PDF support\" in README.md.";

/// The platform's file name for the PDFium library, such as `libpdfium.so`.
#[must_use]
pub fn library_file_name() -> OsString {
    Pdfium::pdfium_platform_library_name()
}

/// One place to look for the PDFium library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryLocation {
    /// A library file, or a directory that contains [`library_file_name`].
    Path(PathBuf),
    /// The system's library search path.
    System,
}

impl fmt::Display for LibraryLocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(path) => write!(f, "{}", path.display()),
            Self::System => write!(
                f,
                "system library path ({})",
                library_file_name().to_string_lossy()
            ),
        }
    }
}

/// Where to look for the PDFium library, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrarySearch {
    locations: Vec<LibraryLocation>,
}

impl LibrarySearch {
    /// The standard search order described in the [module docs](self), for
    /// this process.
    #[must_use]
    pub fn standard() -> Self {
        let dev_dir = cfg!(debug_assertions)
            .then(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor/pdfium"));
        let executable = env::current_exe().ok();
        Self::from_parts(env::var_os(LIBRARY_ENV), executable.as_deref(), dev_dir)
    }

    /// The standard search order for the given environment override,
    /// executable path and development `vendor/pdfium` directory.
    #[must_use]
    pub fn from_parts(
        env_override: Option<OsString>,
        executable: Option<&Path>,
        dev_dir: Option<PathBuf>,
    ) -> Self {
        let name = library_file_name();
        let mut locations = Vec::new();
        if let Some(path) = env_override.filter(|value| !value.is_empty()) {
            locations.push(LibraryLocation::Path(path.into()));
        }
        if let Some(dir) = executable.and_then(Path::parent) {
            locations.push(LibraryLocation::Path(dir.join(&name)));
            // An installed layout: <prefix>/bin/mahku, <prefix>/lib/mahku-docs/.
            if let Some(prefix) = dir.parent() {
                let lib_dir = prefix.join("lib").join(crate::APP_ID);
                locations.push(LibraryLocation::Path(lib_dir.join(&name)));
            }
        }
        if let Some(dir) = dev_dir {
            // The release archives keep the DLL in bin/ and shared objects in lib/.
            let sub_dir = if cfg!(windows) { "bin" } else { "lib" };
            locations.push(LibraryLocation::Path(dir.join(sub_dir).join(&name)));
        }
        locations.push(LibraryLocation::System);
        Self { locations }
    }

    /// Exactly these locations, in this order.
    #[must_use]
    pub fn only(locations: Vec<LibraryLocation>) -> Self {
        Self { locations }
    }

    /// The locations, in search order.
    #[must_use]
    pub fn locations(&self) -> &[LibraryLocation] {
        &self.locations
    }
}

/// [`PdfEngine`] backed by PDFium.
#[derive(Debug, Clone)]
pub struct PdfiumEngine {
    search: Arc<LibrarySearch>,
}

impl Default for PdfiumEngine {
    fn default() -> Self {
        Self::new(LibrarySearch::standard())
    }
}

impl PdfiumEngine {
    /// An engine that looks for PDFium in the given locations. The search
    /// only matters until the library has been loaded once in this process.
    #[must_use]
    pub fn new(search: LibrarySearch) -> Self {
        Self {
            search: Arc::new(search),
        }
    }

    /// Where this engine looks for PDFium.
    #[must_use]
    pub fn search(&self) -> &LibrarySearch {
        &self.search
    }
}

impl PdfEngine for PdfiumEngine {
    fn open(&self, doc: DocId, path: PathBuf) -> BoxFuture<Result<Vec<PageSize>, PdfError>> {
        let search = self.search.clone();
        submit(move |reply| Job::Open {
            doc,
            path,
            search,
            reply,
        })
    }

    fn render(
        &self,
        request: RenderRequest,
        ticket: RenderTicket,
    ) -> BoxFuture<Result<RgbaPage, PdfError>> {
        submit(move |reply| Job::Render {
            request,
            ticket,
            reply,
        })
    }

    fn close(&self, doc: DocId) {
        if let Some(worker) = worker() {
            let _ = worker.send(Job::Close(doc));
        }
    }
}

type Reply<T> = oneshot::Sender<Result<T, PdfError>>;

enum Job {
    Open {
        doc: DocId,
        path: PathBuf,
        search: Arc<LibrarySearch>,
        reply: Reply<Vec<PageSize>>,
    },
    Render {
        request: RenderRequest,
        ticket: RenderTicket,
        reply: Reply<RgbaPage>,
    },
    Close(DocId),
}

/// The process-wide PDFium thread, started on first use; `None` if the
/// thread could not be started.
fn worker() -> Option<&'static mpsc::Sender<Job>> {
    static WORKER: OnceLock<Option<mpsc::Sender<Job>>> = OnceLock::new();
    WORKER
        .get_or_init(|| {
            let (sender, jobs) = mpsc::channel();
            thread::Builder::new()
                .name("mahku-pdfium".into())
                .spawn(move || run(&jobs))
                .ok()
                .map(|_| sender)
        })
        .as_ref()
}

/// Queues a job now and returns a future for its reply.
fn submit<T: Send + 'static>(job: impl FnOnce(Reply<T>) -> Job) -> BoxFuture<Result<T, PdfError>> {
    let (reply, answer) = oneshot::channel();
    let sent = worker().is_some_and(|worker| worker.send(job(reply)).is_ok());
    Box::pin(async move {
        if sent {
            answer.await.unwrap_or(Err(PdfError::EngineStopped))
        } else {
            Err(PdfError::EngineStopped)
        }
    })
}

/// The worker loop: owns the library binding and every open document.
fn run(jobs: &mpsc::Receiver<Job>) {
    let mut pdfium: Option<&'static Pdfium> = None;
    let mut documents: HashMap<DocId, PdfDocument<'static>> = HashMap::new();

    for job in jobs {
        match job {
            Job::Open {
                doc,
                path,
                search,
                reply,
            } => {
                let result = library(&mut pdfium, &search)
                    .and_then(|pdfium| open(pdfium, &path))
                    .map(|(document, sizes)| {
                        documents.insert(doc, document);
                        sizes
                    });
                let _ = reply.send(result);
            }
            Job::Render {
                request,
                ticket,
                reply,
            } => {
                let result = if ticket.is_current() {
                    documents
                        .get(&request.doc)
                        .ok_or_else(|| PdfError::Render("the document is not open".into()))
                        .and_then(|document| render(document, request))
                } else {
                    Err(PdfError::Cancelled)
                };
                let _ = reply.send(result);
            }
            Job::Close(doc) => {
                documents.remove(&doc);
            }
        }
    }
}

/// The bound library, binding it first if needed. The binding lives for the
/// rest of the process (PDFium can only be bound once), hence the leak.
fn library(
    slot: &mut Option<&'static Pdfium>,
    search: &LibrarySearch,
) -> Result<&'static Pdfium, PdfError> {
    if let Some(pdfium) = *slot {
        return Ok(pdfium);
    }
    let pdfium: &'static Pdfium = Box::leak(Box::new(bind(search)?));
    *slot = Some(pdfium);
    Ok(pdfium)
}

/// Loads PDFium from the first location that works.
fn bind(search: &LibrarySearch) -> Result<Pdfium, PdfError> {
    let mut failures = Vec::new();
    for location in search.locations() {
        let bound = match location {
            LibraryLocation::Path(path) => {
                let path = if path.is_dir() {
                    path.join(library_file_name())
                } else {
                    path.clone()
                };
                Pdfium::bind_to_library(&path)
            }
            LibraryLocation::System => Pdfium::bind_to_system_library(),
        };
        match bound {
            Ok(bindings) => return Ok(Pdfium::new(bindings)),
            Err(error) => {
                // The loader's message usually names the path already.
                let reason = describe(&error);
                let place = location.to_string();
                failures.push(if reason.contains(&place) {
                    reason
                } else {
                    format!("{place}: {reason}")
                });
            }
        }
    }
    if failures.is_empty() {
        failures.push("no locations to search".to_owned());
    }
    Err(PdfError::LibraryUnavailable(format!(
        "tried {}",
        failures.join("; ")
    )))
}

/// A one-line description of a PDFium error.
fn describe(error: &PdfiumError) -> String {
    match error {
        PdfiumError::LoadLibraryError(error) => error.to_string(),
        other => format!("{other:?}"),
    }
}

fn open(
    pdfium: &'static Pdfium,
    path: &Path,
) -> Result<(PdfDocument<'static>, Vec<PageSize>), PdfError> {
    let document = pdfium.load_pdf_from_file(path, None).map_err(load_error)?;
    let sizes = document
        .pages()
        .page_sizes()
        .map_err(load_error)?
        .iter()
        .map(|rect| PageSize::new(rect.width().value, rect.height().value))
        .collect();
    Ok((document, sizes))
}

/// Maps an error from opening a document to what the user is told.
fn load_error(error: PdfiumError) -> PdfError {
    match error {
        PdfiumError::IoError(error) => match error.kind() {
            io::ErrorKind::NotFound => PdfError::NotFound,
            io::ErrorKind::PermissionDenied => PdfError::PermissionDenied,
            _ => PdfError::Io(error.to_string()),
        },
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
            PdfError::PasswordProtected
        }
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::SecurityError) => {
            PdfError::UnsupportedSecurity
        }
        _ => PdfError::Invalid,
    }
}

fn render(document: &PdfDocument<'static>, request: RenderRequest) -> Result<RgbaPage, PdfError> {
    let out_of_range = || PdfError::Render("page or size out of range".into());
    let index = PdfPageIndex::try_from(request.page).map_err(|_| out_of_range())?;
    let width = Pixels::try_from(request.width).map_err(|_| out_of_range())?;
    let height = Pixels::try_from(request.height).map_err(|_| out_of_range())?;

    let page = document
        .pages()
        .get(index)
        .map_err(|error| PdfError::Render(describe(&error)))?;
    let config = PdfRenderConfig::new()
        .set_target_size(width, height)
        .render_form_data(true)
        .render_annotations(true);
    let bitmap = page
        .render_with_config(&config)
        .map_err(|error| PdfError::Render(describe(&error)))?;

    let width = u32::try_from(bitmap.width()).map_err(|_| out_of_range())?;
    let height = u32::try_from(bitmap.height()).map_err(|_| out_of_range())?;
    let pixels = bitmap.as_rgba_bytes();
    if pixels.len() != width as usize * height as usize * 4 {
        return Err(PdfError::Render("unexpected bitmap layout".into()));
    }
    Ok(RgbaPage {
        width,
        height,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{fixture, real_engine};
    use iced_test::futures::futures::executor::block_on;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn engine() -> Arc<PdfiumEngine> {
        real_engine()
    }

    fn ticket() -> RenderTicket {
        RenderTicket::new(Arc::new(AtomicU64::new(0)), 0)
    }

    fn pixel(page: &RgbaPage, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * page.width + x) * 4) as usize;
        page.pixels[at..at + 4].try_into().unwrap()
    }

    #[test]
    fn standard_search_order() {
        let search = LibrarySearch::from_parts(
            Some("/opt/pdfium/libpdfium.so".into()),
            Some(Path::new("/usr/local/bin/mahku")),
            Some("/src/mahku/vendor/pdfium".into()),
        );
        let name = library_file_name();
        let sub_dir = if cfg!(windows) { "bin" } else { "lib" };
        assert_eq!(
            search.locations(),
            [
                LibraryLocation::Path("/opt/pdfium/libpdfium.so".into()),
                LibraryLocation::Path(Path::new("/usr/local/bin").join(&name)),
                LibraryLocation::Path(Path::new("/usr/local/lib/mahku-docs").join(&name)),
                LibraryLocation::Path(
                    Path::new("/src/mahku/vendor/pdfium")
                        .join(sub_dir)
                        .join(&name)
                ),
                LibraryLocation::System,
            ]
        );
    }

    #[test]
    fn empty_or_missing_parts_are_skipped() {
        let search = LibrarySearch::from_parts(Some(OsString::new()), None, None);
        assert_eq!(search.locations(), [LibraryLocation::System]);
        let search = LibrarySearch::from_parts(None, Some(Path::new("/")), None);
        assert_eq!(search.locations(), [LibraryLocation::System]);
        // An executable in the root directory has no prefix to look under.
        let search = LibrarySearch::from_parts(None, Some(Path::new("/mahku")), None);
        assert_eq!(
            search.locations(),
            [
                LibraryLocation::Path(Path::new("/").join(library_file_name())),
                LibraryLocation::System
            ]
        );
    }

    #[test]
    fn standard_search_includes_the_executable_directory() {
        let search = LibrarySearch::standard();
        let exe_dir = env::current_exe().unwrap().parent().unwrap().to_owned();
        assert!(
            search
                .locations()
                .contains(&LibraryLocation::Path(exe_dir.join(library_file_name())))
        );
        assert_eq!(search.locations().last(), Some(&LibraryLocation::System));
        assert_eq!(PdfiumEngine::default().search(), &search);
    }

    #[test]
    fn locations_display() {
        assert_eq!(
            LibraryLocation::Path("/x/libpdfium.so".into()).to_string(),
            "/x/libpdfium.so"
        );
        assert!(
            LibraryLocation::System
                .to_string()
                .starts_with("system library path (")
        );
    }

    #[test]
    fn load_errors_map_to_user_errors() {
        let io = |kind| PdfiumError::IoError(io::Error::new(kind, "boom"));
        let internal = PdfiumError::PdfiumLibraryInternalError;
        assert_eq!(load_error(io(io::ErrorKind::NotFound)), PdfError::NotFound);
        assert_eq!(
            load_error(io(io::ErrorKind::PermissionDenied)),
            PdfError::PermissionDenied
        );
        assert_eq!(
            load_error(io(io::ErrorKind::Other)),
            PdfError::Io("boom".into())
        );
        assert_eq!(
            load_error(internal(PdfiumInternalError::PasswordError)),
            PdfError::PasswordProtected
        );
        assert_eq!(
            load_error(internal(PdfiumInternalError::SecurityError)),
            PdfError::UnsupportedSecurity
        );
        assert_eq!(
            load_error(internal(PdfiumInternalError::FormatError)),
            PdfError::Invalid
        );
        assert_eq!(
            describe(&PdfiumError::PageIndexOutOfBounds),
            "PageIndexOutOfBounds"
        );
    }

    #[test]
    fn opens_and_renders_the_fixture() {
        let engine = engine();
        let doc = DocId::next();
        let sizes = block_on(engine.open(doc, fixture("three-pages.pdf"))).unwrap();
        assert_eq!(
            sizes,
            [
                PageSize::new(612.0, 792.0),
                PageSize::new(612.0, 792.0),
                // Rotated 90 degrees: displayed as landscape.
                PageSize::new(792.0, 612.0),
            ]
        );

        let expected = [[255, 0, 0, 255], [0, 153, 0, 255], [0, 0, 255, 255]];
        for (page, color) in expected.into_iter().enumerate() {
            let size = sizes[page];
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "fixture sizes are small and positive"
            )]
            let (width, height) = ((size.width / 2.0) as u32, (size.height / 2.0) as u32);
            let request = RenderRequest {
                doc,
                page,
                width,
                height,
            };
            let rendered = block_on(engine.render(request, ticket())).unwrap();
            assert_eq!((rendered.width, rendered.height), (width, height));
            assert_eq!(rendered.pixels.len(), (width * height * 4) as usize);
            // The square in the middle has the page's colour; corners are white paper.
            assert_eq!(
                pixel(&rendered, width / 2, height / 2),
                color,
                "page {page}"
            );
            assert_eq!(pixel(&rendered, 1, height - 2), [255, 255, 255, 255]);
        }

        engine.close(doc);
        let request = RenderRequest {
            doc,
            page: 0,
            width: 10,
            height: 10,
        };
        assert_eq!(
            block_on(engine.render(request, ticket())),
            Err(PdfError::Render("the document is not open".into()))
        );
    }

    #[test]
    fn bad_render_requests_fail_cleanly() {
        let engine = engine();
        let doc = DocId::next();
        block_on(engine.open(doc, fixture("three-pages.pdf"))).unwrap();

        let request = |page, width| RenderRequest {
            doc,
            page,
            width,
            height: 10,
        };
        let result = block_on(engine.render(request(3, 10), ticket()));
        assert!(matches!(result, Err(PdfError::Render(_))), "{result:?}");
        let result = block_on(engine.render(request(usize::MAX, 10), ticket()));
        assert!(matches!(result, Err(PdfError::Render(_))), "{result:?}");
        let result = block_on(engine.render(request(0, u32::MAX), ticket()));
        assert!(matches!(result, Err(PdfError::Render(_))), "{result:?}");
        engine.close(doc);
    }

    #[test]
    fn stale_tickets_are_not_rendered() {
        let engine = engine();
        let doc = DocId::next();
        block_on(engine.open(doc, fixture("three-pages.pdf"))).unwrap();

        let counter = Arc::new(AtomicU64::new(1));
        let stale = RenderTicket::new(counter.clone(), 1);
        counter.store(2, Ordering::Release);
        let request = RenderRequest {
            doc,
            page: 0,
            width: 10,
            height: 10,
        };
        assert_eq!(
            block_on(engine.render(request, stale)),
            Err(PdfError::Cancelled)
        );
        engine.close(doc);
    }

    #[test]
    fn broken_files_are_reported() {
        let engine = engine();
        let dir = tempfile::tempdir().unwrap();
        let open = |path: PathBuf| block_on(engine.open(DocId::next(), path));

        assert_eq!(
            open(dir.path().join("missing.pdf")),
            Err(PdfError::NotFound)
        );

        let garbage = dir.path().join("garbage.pdf");
        std::fs::write(&garbage, "this is not a PDF").unwrap();
        assert_eq!(open(garbage), Err(PdfError::Invalid));

        let truncated = dir.path().join("truncated.pdf");
        let bytes = std::fs::read(fixture("three-pages.pdf")).unwrap();
        std::fs::write(&truncated, &bytes[..bytes.len() / 3]).unwrap();
        let result = open(truncated);
        // PDFium repairs some damage; a truncated file either fails cleanly
        // or opens with whatever pages survived.
        assert!(
            matches!(result, Err(PdfError::Invalid) | Ok(_)),
            "{result:?}"
        );

        assert_eq!(
            open(fixture("encrypted.pdf")),
            Err(PdfError::PasswordProtected)
        );
    }

    #[test]
    fn an_empty_search_reports_that_nothing_was_searched() {
        // Binding is global, so this only checks the error text of `bind`
        // with no locations; it never loads or unloads anything.
        assert_eq!(
            bind(&LibrarySearch::only(Vec::new())).err(),
            Some(PdfError::LibraryUnavailable(
                "tried no locations to search".into()
            ))
        );
    }
}
