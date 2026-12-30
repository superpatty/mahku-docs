//! The application: state, messages, update, view and subscription.
//!
//! This follows iced's Elm-style architecture. [`App::update`] does not
//! perform side effects itself: anything that touches the outside world (the
//! window, the file system, dialogs, the browser) is returned as an iced
//! [`Task`] for the runtime to execute. File I/O goes through
//! [`file_io`](crate::file_io); dialogs and links go through the
//! [`Platform`] trait and PDF parsing and rendering through the [`PdfEngine`]
//! trait, both of which tests replace with fakes.
//!
//! # Unsaved changes
//!
//! New, Open, Close, restoring a parked document and (when hot exit is off)
//! closing the window are [`PendingAction`]s. When the open Markdown document is
//! dirty, the action is held and the view shows a prompt with three choices:
//! save first, discard the changes, or cancel. Saving continues with the held
//! action only once the save succeeded.
//!
//! # Hot exit
//!
//! When this instance owns the session store ([`session`]), closing the
//! window keeps the unsaved Markdown document instead of asking: the buffer
//! is written and the app exits once that write has finished. The next start
//! restores it. Edits are written about a second after typing pauses (see
//! [`session::Writer`]); saves, discards and document switches right away.
//! Writes run as tasks, one at a time, so `update` stays free of I/O and an
//! older write never lands after a newer one.
//!
//! New, Open and Close still ask before replacing or closing a dirty
//! document (this is a single-document app); discarding removes the stored
//! buffer.
//!
//! Closing the document (Ctrl+W, the Close button) is not closing the
//! window: it returns to the empty screen and the session is written right
//! away with no document in it, so the next start shows the empty screen
//! too. Writes snapshot the state when they start and run one at a time, so
//! a write that was in flight when the document closed is followed by one
//! that removes it again. A parked document is not the open one: closing
//! leaves it on disk, and its bar stays on the empty screen.
//!
//! Startup: with no file on the command line, the stored document is
//! restored. With a Markdown file whose stored edits exist, they are
//! restored. If the stored document is another one, it is *parked*: kept on
//! disk untouched, with a bar offering to restore or discard it. While a
//! document is parked, the open document is not written to the session and
//! closing asks to save, so neither is lost. A restored file that changed on
//! disk shows a bar: keep the edits, or load the version on disk.
//!
//! A second instance (the store is locked), an unusable state directory, or
//! a failed final write turn hot exit off for this window: closing asks to
//! save as before, and a note says so.
//!
//! # Plain text
//!
//! A plain text file (see [`document`](crate::document) for what counts)
//! opens in the same editor as Markdown, as a [`Screen::Markdown`] whose
//! document is not Markdown: no preview and no view modes, everything else
//! as described here for Markdown (saving, the unsaved-changes prompt, hot
//! exit). A file whose extension does not say what it is has its first bytes
//! read to find out; that happens in a task, and [`Message::Classified`]
//! brings the answer back.
//!
//! # Editing
//!
//! The editor widget turns the keys it knows into [`Message::Edit`] with
//! one editor action each, and reads and writes the clipboard itself. The
//! keys it does not know (undo, redo, deleting a word, Tab and Shift+Tab)
//! are bound in [`shortcuts::editor_binding`] to [`Message::EditCommand`].
//! Both go to the open [`MarkdownDoc`], which owns the text and its undo
//! history; neither does anything on another screen. An undo or redo is an
//! edit to everything else here: the session is written after it like after
//! typing, and the document is clean again when its text is the saved text.
//!
//! # Files the application cannot open
//!
//! The sidebar lists them too, marked. A double click on one
//! ([`Message::AskOpenExternally`]) shows a dialog over the window asking
//! whether to open the file with the system's default application. While it
//! shows, nothing under it reacts and the keyboard shortcuts are off
//! ([`shortcuts::while_asking`]). Yes hands the file to the desktop through
//! [`Platform::open_path`]; a failure shows in the error bar like a link
//! that could not be opened. No (the Cancel button, Esc, a click outside the
//! dialog) closes the dialog and changes nothing else.
//!
//! # The About page
//!
//! The empty screen links to it ([`Message::ShowAbout`]): [`Screen::About`]
//! says what the project is, under which license, where its source is and
//! how to report a bug ([`about`](crate::about)). Its links open in the
//! browser like the links of the preview, with [`Message::LinkClicked`]. It
//! is the empty screen with another body: no document is open, so the
//! session holds nothing for it and the next start shows the empty screen,
//! and New, Open, a click in the sidebar, a dropped file or restoring a
//! parked document replace it as they replace the empty screen. Back, Esc
//! and Close (Ctrl+W) return to the empty screen ([`Message::CloseAbout`]).
//!
//! # PDFs
//!
//! Opening a PDF shows its screen right away in a loading state while the
//! engine opens the file. After that, every change to the view (scrolling,
//! resizing, navigation, zoom, a finished render) asks the [`PdfDoc`] which
//! pages it still needs and starts one render task per page. Results carry
//! the document's [`DocId`] and render generation; anything for another
//! document or an older zoom is dropped. Replacing or closing a PDF closes
//! it in the engine.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use iced::futures::{Stream, StreamExt};
use iced::widget::{markdown, operation, pane_grid, scrollable, text_editor};
use iced::window::{self, Mode};
use iced::{Element, Size, Subscription, Task, event};

use crate::cli::Options;
use crate::document::{DocId, Document, DocumentKind};
use crate::file_io::{self, FileError};
use crate::folder::{self, Folder, FolderId, Listing};
use crate::markdown_doc::{EditCommand, MarkdownDoc};
use crate::pdf_doc::{PageImage, PdfDoc};
use crate::pdf_engine::{PageSize, PdfEngine, PdfError};
use crate::pdf_view::{PDF_SCROLL_ID, ZOOM_INPUT_ID};
use crate::pdfium_engine::PdfiumEngine;
use crate::platform::{Platform, System};
use crate::session::{self, Baseline, Conflict, Restorable, Startup, Store, StoredDoc, Writer};
use crate::watcher::{self, Backend, NotifyBackend, WatchBackend, WatchEvent, WatchSpec};
use crate::workspace::{self, SidebarLoad, SidebarState};
use crate::{about, preview, shortcuts, sidebar, view, window_mode};

/// Everything that can happen in the application.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// Switch between windowed and fullscreen (F11).
    ToggleFullscreen,
    /// Leave fullscreen if the window is fullscreen (Esc); while the
    /// unsaved-changes prompt is showing, cancel it instead, and on the
    /// About page go back to the empty screen instead.
    ExitFullscreen,
    /// The window mode was changed to the given mode.
    WindowModeChanged(Mode),

    /// Start a new, untitled Markdown document (Ctrl+N).
    New,
    /// Pick a file to open (Ctrl+O).
    Open,
    /// Save the Markdown or plain text document; asks for a path if it has
    /// none (Ctrl+S).
    Save,
    /// Save the Markdown or plain text document under a new path
    /// (Ctrl+Shift+S).
    SaveAs,
    /// Close the open document, or the About page, and show the empty
    /// screen (Ctrl+W). Not the same as closing the window.
    CloseDocument,
    /// The user closed the window.
    CloseRequested,
    /// Files are being dragged over the window, or the drag left it: the
    /// next dropped file belongs to a new drop.
    FilesDragged,
    /// A file was dropped on the window. Only the first file of a drop is
    /// opened (this is a single-document app); the rest are ignored.
    FileDropped(PathBuf),

    /// The open dialog finished; `None` if cancelled.
    OpenPathPicked(Option<PathBuf>),
    /// A file to open was classified by its content (its extension did not
    /// say what it is).
    Classified(Document),
    /// A Markdown or plain text file finished loading.
    Loaded(PathBuf, Result<String, FileError>),
    /// The save dialog for a document finished; `None` if cancelled.
    SavePathPicked(DocId, Option<PathBuf>),
    /// A document finished saving `text` to `path`.
    Saved {
        /// The document that was saved.
        doc: DocId,
        /// Where it was saved.
        path: PathBuf,
        /// The exact text that was written.
        text: String,
        /// Whether writing succeeded.
        result: Result<(), FileError>,
    },

    /// The user edited (or moved around in) the editor.
    Edit(text_editor::Action),
    /// An editing key that is more than one editor action was pressed in
    /// the editor: undo, redo, deleting a word, Tab or Shift+Tab.
    EditCommand(EditCommand),
    /// The user dragged the divider between editor and preview.
    PaneResized(pane_grid::Split, f32),
    /// Show the given panes.
    SetViewMode(ViewMode),
    /// Switch to the next view mode (Ctrl+E).
    CycleViewMode,

    /// The user clicked a link in the preview or on the About page.
    LinkClicked(markdown::Uri),
    /// The system finished opening a link target, or a file handed to its
    /// default application.
    LinkOpened(String, Result<(), String>),
    /// Hide the error message.
    DismissError,

    /// Unsaved-changes prompt: save, then continue.
    SaveAndContinue,
    /// Unsaved-changes prompt: throw the changes away and continue.
    DiscardAndContinue,
    /// Unsaved-changes prompt: do nothing.
    CancelPending,

    /// A PDF finished opening: its page sizes, or why it failed.
    PdfOpened(DocId, Result<Vec<PageSize>, PdfError>),
    /// A PDF page finished rendering.
    PdfPageRendered {
        /// The document the page belongs to.
        doc: DocId,
        /// Zero-based page index.
        page: usize,
        /// The render generation it was requested for.
        generation: u64,
        /// The page image, or why rendering failed.
        result: Result<PageImage, PdfError>,
    },
    /// The PDF page view scrolled to this vertical offset.
    PdfScrolled(f32),
    /// The PDF page view changed size.
    PdfViewportResized(Size),
    /// Show the next PDF page (PageDown).
    NextPage,
    /// Show the previous PDF page (PageUp).
    PreviousPage,
    /// Show the first PDF page (Home).
    FirstPage,
    /// Show the last PDF page (End).
    LastPage,
    /// Scroll the PDF up a little (Up arrow).
    ScrollUp,
    /// Scroll the PDF down a little (Down arrow).
    ScrollDown,
    /// Zoom in one step (Ctrl+=).
    ZoomIn,
    /// Zoom out one step (Ctrl+-).
    ZoomOut,
    /// Fit the page width to the window (Ctrl+0).
    ZoomFitWidth,
    /// The zoom percentage was clicked: edit it in a text field.
    EditZoom,
    /// The text in the zoom field changed.
    ZoomInput(String),
    /// Enter, Tab or Shift+Tab in the zoom field: apply the typed percentage
    /// (if it is one) and stop editing.
    SubmitZoom,
    /// Esc while editing the zoom: stop editing without changing the zoom.
    CancelZoomEdit,
    /// The pointer was pressed while the zoom was being edited: find out
    /// whether the zoom field still has focus.
    CheckZoomFocus,
    /// Whether the zoom field has focus; editing stops if it lost it.
    ZoomFocused(bool),
    /// The window's scale factor is now this.
    ScaleFactorChanged(f32),

    /// The hot-exit session was opened at startup.
    SessionStarted(Box<Startup>),
    /// Time passed while stored changes are pending (the write debounce).
    SessionTick,
    /// A write of the hot-exit session finished.
    SessionWritten {
        /// The write's sequence number.
        seq: u64,
        /// Whether it succeeded, or the error message.
        result: Result<(), String>,
    },
    /// Conflict bar: keep the restored unsaved edits.
    KeepMyEdits,
    /// Conflict bar: load the file from disk instead of the restored edits.
    LoadDiskVersion,
    /// Parked-document bar: restore the document from the last session.
    RestoreParked,
    /// The parked document was checked against its file.
    ParkedChecked(Box<Restorable>),
    /// Parked-document bar: throw the document from the last session away.
    DiscardParked,
    /// Hide the notice.
    DismissNotice,
    /// The version line (on the empty screen and the About page) was
    /// clicked: copy it to the clipboard and confirm on screen.
    CopyVersion,
    /// The confirmation of this copy (they are numbered) has been showing
    /// for [`COPIED_FOR`].
    VersionCopyExpired(u64),
    /// The link on the empty screen was clicked: show the About page.
    ShowAbout,
    /// Leave the About page for the empty screen (its Back button).
    CloseAbout,

    /// Pick a folder to show in the sidebar (Ctrl+Shift+O).
    OpenFolder,
    /// The folder dialog finished; `None` if cancelled.
    FolderPicked(Option<PathBuf>),
    /// Close the folder and hide the sidebar.
    CloseFolder,
    /// Collapse or restore the sidebar (Ctrl+B).
    ToggleSidebar,
    /// Read the folder's visible directories again (F5); restarts watching
    /// if it failed.
    RefreshFolder,
    /// Expand or collapse a subfolder in the sidebar.
    ToggleDir(PathBuf),
    /// Open a document clicked in the sidebar (guarded like Open).
    OpenEntry(PathBuf),
    /// A file the application cannot open was double-clicked in the
    /// sidebar: ask whether to open it with the system's default
    /// application.
    AskOpenExternally(PathBuf),
    /// The answer is yes: open the file asked about with the system's
    /// default application.
    OpenExternally,
    /// The answer is no (the Cancel button, Esc, a click outside the
    /// dialog): stop asking and do nothing.
    CancelOpenExternally,
    /// A directory of the folder was read.
    DirRead {
        /// The folder the read was started for.
        folder: FolderId,
        /// The directory.
        dir: PathBuf,
        /// The read's sequence number.
        seq: u64,
        /// What it lists, or why it could not be read.
        result: Listing,
    },
    /// The folder watcher reported something.
    FolderWatch(FolderId, WatchEvent),
    /// The user pressed the sidebar's resize handle.
    SidebarDragStarted,
    /// The pointer moved to this x position while resizing the sidebar.
    SidebarDragged(f32),
    /// The user let go of the sidebar's resize handle.
    SidebarDragEnded,
    /// The window has this size.
    WindowResized(Size),
    /// A write of the remembered sidebar finished.
    FolderWritten {
        /// The write's sequence number.
        seq: u64,
        /// Whether it succeeded, or the error message.
        result: Result<(), String>,
    },
}

impl Message {
    /// Whether this is a message for the PDF viewer (`App::update_pdf`).
    fn is_pdf(&self) -> bool {
        matches!(
            self,
            Self::PdfOpened(..)
                | Self::PdfPageRendered { .. }
                | Self::PdfScrolled(_)
                | Self::PdfViewportResized(_)
                | Self::NextPage
                | Self::PreviousPage
                | Self::FirstPage
                | Self::LastPage
                | Self::ScrollUp
                | Self::ScrollDown
                | Self::ZoomIn
                | Self::ZoomOut
                | Self::ZoomFitWidth
                | Self::EditZoom
                | Self::ZoomInput(_)
                | Self::SubmitZoom
                | Self::CancelZoomEdit
                | Self::CheckZoomFocus
                | Self::ZoomFocused(_)
                | Self::ScaleFactorChanged(_)
        )
    }
}

/// Which panes of a Markdown document are visible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// Editor and preview side by side.
    #[default]
    Split,
    /// Only the editor.
    Editor,
    /// Only the preview.
    Preview,
}

impl ViewMode {
    /// Every mode, in cycling order.
    pub const ALL: [Self; 3] = [Self::Split, Self::Editor, Self::Preview];

    /// The mode after this one when cycling.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Split => Self::Editor,
            Self::Editor => Self::Preview,
            Self::Preview => Self::Split,
        }
    }

    /// A short label for buttons.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Split => "Split",
            Self::Editor => "Editor",
            Self::Preview => "Preview",
        }
    }
}

/// A pane of the split view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pane {
    /// The text editor (left).
    Editor,
    /// The rendered preview (right).
    Preview,
}

/// An action that would replace or close the open document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingAction {
    /// Start a new document.
    New,
    /// Pick another file to open.
    Open,
    /// Open this file (dropped on the window).
    OpenFile(PathBuf),
    /// Close the open document and show the empty screen.
    Close,
    /// Quit the application.
    Quit,
    /// Restore the parked document from the last session.
    Restore,
}

impl PendingAction {
    /// What the action does, for the prompt ("before ...").
    #[must_use]
    pub fn description(&self) -> &'static str {
        match self {
            Self::New => "starting a new document",
            Self::Open | Self::OpenFile(_) => "opening another file",
            Self::Close => "closing it",
            Self::Quit => "closing",
            Self::Restore => "restoring the document from your last session",
        }
    }
}

/// What the window shows.
#[derive(Debug, Default)]
pub enum Screen {
    /// No document: says so and offers New and Open.
    #[default]
    Empty,
    /// A Markdown or plain text document in the editor
    /// ([`MarkdownDoc::is_markdown`] tells which).
    Markdown(Box<MarkdownDoc>),
    /// A PDF in the read-only viewer.
    Pdf(Box<PdfDoc>),
    /// A file of an unsupported type (a placeholder names it).
    Other(Document),
    /// The About page: no document either, but what the project is, its
    /// license, where its source is and how to report a bug.
    About,
}

impl Screen {
    /// Whether a document is open: neither the empty screen nor the About
    /// page.
    #[must_use]
    pub fn has_document(&self) -> bool {
        !matches!(self, Self::Empty | Self::About)
    }
}

/// A restored document whose file changed on disk since its unsaved edits
/// were stored.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DiskConflict {
    doc: DocId,
    kind: Conflict,
    /// The stored baseline, kept until the user decides so the conflict is
    /// still reported after another restart.
    baseline: Baseline,
}

/// Hot-exit state.
#[derive(Debug, Default)]
struct HotExit {
    /// The session store, once this instance owns it.
    store: Option<Store>,
    writer: Writer,
    /// A document from the last session that is not the open one.
    parked: Option<StoredDoc>,
    conflict: Option<DiskConflict>,
    /// The Markdown or plain text file from the command line, opened once
    /// the session is known (its stored edits may need restoring).
    deferred: Option<PathBuf>,
    /// The window was closed; exit once the session is written.
    quitting: bool,
    /// The final write failed: closing asks to save until a write succeeds.
    fallback: bool,
}

impl HotExit {
    /// Whether the open document is written to the session.
    fn writable(&self) -> bool {
        self.store.is_some() && self.parked.is_none()
    }

    /// Whether closing keeps the open document instead of asking.
    fn keeps_on_close(&self) -> bool {
        self.writable() && !self.fallback
    }
}

/// The folder sidebar.
#[derive(Debug)]
struct Sidebar {
    folder: Option<Folder>,
    collapsed: bool,
    /// The width the user chose; shown clamped to the window.
    width: f32,
    window_width: f32,
    dragging: bool,
    /// Why the folder is not watched, until watching works again.
    watch_error: Option<String>,
    /// Bumped to restart the watch.
    watch_epoch: u64,
    watcher: Backend,
    /// Writes of the remembered sidebar.
    writer: Writer,
    /// The remembered sidebar was loaded and may be written.
    persist: bool,
}

impl Sidebar {
    fn new(watcher: Arc<dyn WatchBackend>) -> Self {
        Self {
            folder: None,
            collapsed: false,
            width: sidebar::DEFAULT_WIDTH,
            window_width: crate::DEFAULT_WINDOW_SIZE.width,
            dragging: false,
            watch_error: None,
            watch_epoch: 0,
            watcher: Backend(watcher),
            writer: Writer::default(),
            persist: false,
        }
    }

    /// What to remember.
    fn state(&self) -> SidebarState {
        SidebarState {
            folder: self.folder.as_ref().map(|folder| folder.root().to_owned()),
            expanded: self
                .folder
                .iter()
                .flat_map(|folder| folder.expanded().map(Path::to_owned))
                .collect(),
            collapsed: self.collapsed,
            width: self.width,
        }
    }
}

/// The application state.
pub struct App {
    screen: Screen,
    fullscreen: bool,
    view_mode: ViewMode,
    panes: pane_grid::State<Pane>,
    pending: Option<PendingAction>,
    after_save: Option<PendingAction>,
    error: Option<String>,
    scale_factor: f32,
    platform: Arc<dyn Platform>,
    engine: Arc<dyn PdfEngine>,
    hot_exit: HotExit,
    notice: Option<String>,
    /// The number of the version copy being confirmed in the version line.
    version_copied: Option<u64>,
    /// How many times the version was copied; numbers the confirmations.
    version_copies: u64,
    /// A file of the current drop was already taken; the drop's other files
    /// are ignored until the next drag starts.
    drop_taken: bool,
    sidebar: Sidebar,
    /// The file the dialog asks about: open it with the default application?
    asking_to_open: Option<PathBuf>,
}

impl fmt::Debug for App {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("App")
            .field("screen", &self.screen)
            .field("fullscreen", &self.fullscreen)
            .field("view_mode", &self.view_mode)
            .field("pending", &self.pending)
            .field("after_save", &self.after_save)
            .field("error", &self.error)
            .field("hot_exit", &self.hot_exit)
            .field("notice", &self.notice)
            .field("sidebar", &self.sidebar)
            .field("asking_to_open", &self.asking_to_open)
            .finish_non_exhaustive()
    }
}

/// How long the version line confirms that the version was copied.
pub const COPIED_FOR: Duration = Duration::from_secs(2);

/// Yields `copy` once, [`COPIED_FOR`] from now. A subscription keyed by the
/// copy's number, so copying again restarts the wait.
#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "the signature Subscription::run_with asks for"
)]
fn version_copy_expiry(copy: &u64) -> impl Stream<Item = u64> + use<> {
    expiry(*copy, COPIED_FOR)
}

/// Yields `value` once, after `delay`.
fn expiry(value: u64, delay: Duration) -> impl Stream<Item = u64> {
    session::ticks_every(delay).take(1).map(move |()| value)
}

/// A function that maps runtime events to messages, as
/// [`event::listen_with`] takes it.
pub type EventHandler = fn(iced::Event, event::Status, window::Id) -> Option<Message>;

/// The initial share of the width given to the editor.
pub const INITIAL_SPLIT_RATIO: f32 = 0.5;

/// How far the arrow keys scroll the PDF, in logical pixels.
pub const SCROLL_STEP: f32 = 48.0;

impl App {
    /// Creates the initial state from the command-line options, using the
    /// real desktop, PDFium and the per-user state directory
    /// ([`session::default_dir`]), and the task that opens the session and
    /// the requested file.
    pub fn new(options: &Options) -> (Self, Task<Message>) {
        let state_dir = session::default_dir();
        let missing = state_dir.is_none();
        let (mut app, task) = Self::with_services(
            options,
            Arc::new(System),
            Arc::new(PdfiumEngine::default()),
            state_dir,
        );
        if missing {
            app.notice = Some(view::NO_STATE_DIR.to_owned());
        }
        (app, task)
    }

    /// Like [`App::new`], with the given desktop services, PDF engine and
    /// hot-exit state directory. With `state_dir` `None`, hot exit is off:
    /// nothing is read or written and closing asks to save.
    pub fn with_services(
        options: &Options,
        platform: Arc<dyn Platform>,
        engine: Arc<dyn PdfEngine>,
        state_dir: Option<PathBuf>,
    ) -> (Self, Task<Message>) {
        let mut app = Self {
            screen: Screen::Empty,
            fullscreen: options.fullscreen,
            view_mode: ViewMode::default(),
            panes: pane_grid::State::with_configuration(pane_grid::Configuration::Split {
                axis: pane_grid::Axis::Vertical,
                ratio: INITIAL_SPLIT_RATIO,
                a: Box::new(pane_grid::Configuration::Pane(Pane::Editor)),
                b: Box::new(pane_grid::Configuration::Pane(Pane::Preview)),
            }),
            pending: None,
            after_save: None,
            error: None,
            scale_factor: 1.0,
            platform,
            engine,
            hot_exit: HotExit::default(),
            notice: None,
            version_copied: None,
            version_copies: 0,
            drop_taken: false,
            sidebar: Sidebar::new(Arc::new(NotifyBackend)),
            asking_to_open: None,
        };
        // A folder on the command line opens in the sidebar; the document
        // area stays as it would be without arguments.
        let (file, folder) = match options.file.clone() {
            Some(path) if path.is_dir() => (None, Some(path)),
            file => (file, None),
        };
        let folder = match folder {
            Some(path) => app.open_folder(&path, Vec::new()),
            None => Task::none(),
        };
        let Some(dir) = state_dir else {
            let task = match file {
                Some(path) => app.open_path(path),
                None => Task::none(),
            };
            return (app, Task::batch([folder, task]));
        };

        // A Markdown or plain text file waits for the session: its stored
        // edits may need restoring. Anything else opens right away. Telling
        // which it is may take a look at the start of the file; this runs
        // once, before the window shows.
        let open = match file.map(Document::new) {
            Some(document) if document.kind().is_text() => {
                app.hot_exit.deferred = Some(document.path().to_owned());
                Task::none()
            }
            Some(document) => app.open_document(document),
            None => Task::none(),
        };
        let file = app.hot_exit.deferred.clone();
        let start = Task::perform(
            async move { session::startup(&dir, file.as_deref()) },
            |startup| Message::SessionStarted(Box::new(startup)),
        );
        (app, Task::batch([folder, open, start]))
    }

    /// Uses `backend` to watch the open folder instead of the real file
    /// system notifications (tests use a fake).
    pub fn set_watcher(&mut self, backend: Arc<dyn WatchBackend>) {
        self.sidebar.watcher = Backend(backend);
    }

    /// The folder shown in the sidebar, if any.
    #[must_use]
    pub fn folder(&self) -> Option<&Folder> {
        self.sidebar.folder.as_ref()
    }

    /// Whether the sidebar is collapsed.
    #[must_use]
    pub fn sidebar_collapsed(&self) -> bool {
        self.sidebar.collapsed
    }

    /// The sidebar's width on screen: the chosen width, clamped to the
    /// window.
    #[must_use]
    pub fn sidebar_width(&self) -> f32 {
        sidebar::clamp_width(self.sidebar.width, self.sidebar.window_width)
    }

    /// The window's width as last reported, in logical pixels.
    #[must_use]
    pub fn window_width(&self) -> f32 {
        self.sidebar.window_width
    }

    /// Whether the sidebar's resize handle is being dragged.
    #[must_use]
    pub fn sidebar_dragging(&self) -> bool {
        self.sidebar.dragging
    }

    /// Why the folder is not watched for changes, if it is not.
    #[must_use]
    pub fn watch_error(&self) -> Option<&str> {
        self.sidebar.watch_error.as_deref()
    }

    /// The path of the open document, if it has one.
    #[must_use]
    pub fn document_path(&self) -> Option<&Path> {
        match &self.screen {
            Screen::Empty | Screen::About => None,
            Screen::Markdown(doc) => doc.path(),
            Screen::Pdf(doc) => Some(doc.path()),
            Screen::Other(document) => Some(document.path()),
        }
    }

    /// What the window shows.
    #[must_use]
    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// The document open in the editor, if any: Markdown or plain text.
    #[must_use]
    pub fn markdown(&self) -> Option<&MarkdownDoc> {
        match &self.screen {
            Screen::Markdown(doc) => Some(doc),
            _ => None,
        }
    }

    /// The open PDF, if any.
    #[must_use]
    pub fn pdf(&self) -> Option<&PdfDoc> {
        match &self.screen {
            Screen::Pdf(doc) => Some(doc),
            _ => None,
        }
    }

    /// Whether the open document has unsaved changes.
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.markdown().is_some_and(MarkdownDoc::is_dirty)
    }

    /// Whether the window is (as far as the app knows) fullscreen.
    #[must_use]
    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen
    }

    /// Which panes are visible.
    #[must_use]
    pub fn view_mode(&self) -> ViewMode {
        self.view_mode
    }

    /// The split view's pane layout.
    #[must_use]
    pub fn panes(&self) -> &pane_grid::State<Pane> {
        &self.panes
    }

    /// The editor's share of the width in split view.
    #[must_use]
    pub fn split_ratio(&self) -> f32 {
        match self.panes.layout() {
            pane_grid::Node::Split { ratio, .. } => *ratio,
            pane_grid::Node::Pane(_) => 1.0,
        }
    }

    /// The action waiting on the unsaved-changes prompt, if any.
    #[must_use]
    pub fn pending(&self) -> Option<&PendingAction> {
        self.pending.as_ref()
    }

    /// The file the dialog asks about (open it with the system's default
    /// application?), while the dialog shows.
    #[must_use]
    pub fn asking_to_open(&self) -> Option<&Path> {
        self.asking_to_open.as_deref()
    }

    /// The error message being shown, if any.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The informational notice being shown, if any.
    #[must_use]
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// Whether the version line is confirming that the version was copied.
    #[must_use]
    pub fn version_copied(&self) -> bool {
        self.version_copied.is_some()
    }

    /// How the open document's file changed on disk since its restored edits
    /// were stored, until the user decides.
    #[must_use]
    pub fn disk_conflict(&self) -> Option<&Conflict> {
        self.hot_exit
            .conflict
            .as_ref()
            .map(|conflict| &conflict.kind)
    }

    /// The document from the last session that is kept but not open.
    #[must_use]
    pub fn parked(&self) -> Option<&StoredDoc> {
        self.hot_exit.parked.as_ref()
    }

    /// Whether closing the window keeps the unsaved document (hot exit)
    /// instead of asking to save it.
    #[must_use]
    pub fn keeps_unsaved_work(&self) -> bool {
        self.hot_exit.keeps_on_close()
    }

    /// The window title: the document name, `*` marking unsaved changes.
    #[must_use]
    pub fn title(&self) -> String {
        match &self.screen {
            Screen::Empty => crate::APP_NAME.to_owned(),
            Screen::About => about::TITLE.to_owned(),
            Screen::Markdown(doc) => {
                let marker = if doc.is_dirty() { "*" } else { "" };
                format!("{marker}{} - {}", doc.display_name(), crate::APP_NAME)
            }
            Screen::Pdf(doc) => format!("{} - {}", doc.display_name(), crate::APP_NAME),
            Screen::Other(document) => {
                format!("{} - {}", document.display_name(), crate::APP_NAME)
            }
        }
    }

    /// Applies a message to the state and returns any follow-up work,
    /// including a write of the hot-exit session when one is due.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        let task = self.handle(message);
        self.sync_panes();
        let writes: Vec<Task<Message>> = [self.session_write(), self.folder_write()]
            .into_iter()
            .flatten()
            .collect();
        if writes.is_empty() {
            task
        } else {
            Task::batch(std::iter::once(task).chain(writes))
        }
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleFullscreen => window_mode::toggle(),
            Message::ExitFullscreen => {
                if self.pending.take().is_some() {
                    Task::none()
                } else if matches!(self.screen, Screen::About) {
                    self.close_about()
                } else {
                    window_mode::exit_fullscreen()
                }
            }
            Message::WindowModeChanged(mode) => {
                self.fullscreen = mode == Mode::Fullscreen;
                Task::none()
            }

            Message::New => self.guard(PendingAction::New),
            Message::Open => self.guard(PendingAction::Open),
            Message::CloseDocument => self.close_document(),
            Message::CloseRequested => self.close_requested(),
            message @ (Message::FilesDragged | Message::FileDropped(_)) => self.file_drop(message),
            Message::Save => self.save(false),
            Message::SaveAs => self.save(true),

            Message::OpenPathPicked(Some(path)) => self.open_path(path),
            Message::Classified(document) => self.open_document(document),
            Message::Loaded(path, result) => self.loaded(path, result),
            Message::SavePathPicked(doc, Some(path)) => self.write(doc, path),
            Message::SavePathPicked(_, None) => {
                self.after_save = None;
                Task::none()
            }
            Message::Saved {
                doc,
                path,
                text,
                result,
            } => self.saved(doc, path, text, result),

            Message::Edit(action) => {
                if let Screen::Markdown(doc) = &mut self.screen {
                    let is_edit = action.is_edit();
                    doc.perform(action);
                    // Cursor moves only matter while there is something to store.
                    if is_edit || doc.is_dirty() {
                        self.session_changed(false);
                    }
                }
                Task::none()
            }
            Message::EditCommand(command) => {
                if let Screen::Markdown(doc) = &mut self.screen {
                    doc.command(command);
                    // An edit like any other: undoing back to the saved
                    // text leaves nothing to store.
                    self.session_changed(false);
                }
                Task::none()
            }
            Message::PaneResized(split, ratio) => {
                self.panes.resize(split, ratio);
                Task::none()
            }
            Message::SetViewMode(mode) => self.set_view_mode(mode),
            Message::CycleViewMode => self.set_view_mode(self.view_mode.next()),

            Message::LinkClicked(link) => self.open_link(&link),
            Message::OpenPathPicked(None) | Message::LinkOpened(_, Ok(())) => Task::none(),
            Message::LinkOpened(target, Err(error)) => {
                self.error = Some(format!("Could not open {target}: {error}"));
                Task::none()
            }
            Message::DismissError => {
                self.error = None;
                Task::none()
            }

            Message::SaveAndContinue => match self.pending.take() {
                Some(action) => {
                    self.after_save = Some(action);
                    self.save(false)
                }
                None => Task::none(),
            },
            Message::DiscardAndContinue => match self.pending.take() {
                Some(action) => self.run(action),
                None => Task::none(),
            },
            Message::CancelPending => {
                self.pending = None;
                Task::none()
            }

            message @ (Message::CopyVersion
            | Message::VersionCopyExpired(_)
            | Message::ShowAbout
            | Message::CloseAbout) => self.update_about(&message),

            message if message.is_pdf() => self.update_pdf(message),

            message @ (Message::SessionStarted(_)
            | Message::SessionTick
            | Message::SessionWritten { .. }
            | Message::KeepMyEdits
            | Message::LoadDiskVersion
            | Message::RestoreParked
            | Message::ParkedChecked(_)
            | Message::DiscardParked
            | Message::DismissNotice) => self.update_session(message),

            message => self.update_sidebar(message),
        }
    }

    /// The part of [`App::update`] for the About page and the version line
    /// it shares with the empty screen.
    fn update_about(&mut self, message: &Message) -> Task<Message> {
        match *message {
            Message::CopyVersion => {
                self.version_copies += 1;
                self.version_copied = Some(self.version_copies);
                iced::clipboard::write(crate::cli::version())
            }
            Message::VersionCopyExpired(copy) => {
                // A later copy has its own confirmation and its own timer.
                if self.version_copied == Some(copy) {
                    self.version_copied = None;
                }
                Task::none()
            }
            Message::ShowAbout => {
                // Only from the empty screen, where its link is: the page
                // never takes the place of a document.
                if matches!(self.screen, Screen::Empty) {
                    self.screen = Screen::About;
                }
                Task::none()
            }
            _ => self.close_about(),
        }
    }

    /// The part of [`App::update`] for the dialog that asks whether to open
    /// a file with the system's default application. Yes closes the dialog
    /// and hands the file to the desktop; the result comes back as
    /// [`Message::LinkOpened`], which reports a failure.
    fn update_dialog(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::AskOpenExternally(path) => {
                self.asking_to_open = Some(path);
                Task::none()
            }
            Message::OpenExternally => match self.asking_to_open.take() {
                Some(path) => {
                    let target = path.display().to_string();
                    Task::perform(self.platform.open_path(&path), move |result| {
                        Message::LinkOpened(target.clone(), result)
                    })
                }
                None => Task::none(),
            },
            Message::CancelOpenExternally => {
                self.asking_to_open = None;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// The sidebar's part of [`App::update`].
    fn update_sidebar(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::OpenFolder => {
                Task::perform(self.platform.pick_folder(), Message::FolderPicked)
            }
            Message::FolderPicked(Some(path)) => {
                self.sidebar.collapsed = false;
                // Picking the open folder again keeps its expanded folders.
                let path = std::path::absolute(&path).unwrap_or(path);
                let expanded = match &self.sidebar.folder {
                    Some(folder) if folder.root() == path => {
                        folder.expanded().map(Path::to_owned).collect()
                    }
                    _ => Vec::new(),
                };
                self.open_folder(&path, expanded)
            }
            Message::CloseFolder => {
                if self.sidebar.folder.take().is_some() {
                    self.sidebar.watch_error = None;
                    self.sidebar.dragging = false;
                    self.sidebar.writer.changed_now();
                }
                Task::none()
            }
            Message::ToggleSidebar => {
                self.sidebar.collapsed = !self.sidebar.collapsed;
                self.sidebar.dragging = false;
                self.sidebar.writer.changed_now();
                Task::none()
            }
            Message::RefreshFolder => match &mut self.sidebar.folder {
                Some(folder) => {
                    folder.mark_all_changed();
                    self.sidebar.watch_error = None;
                    self.sidebar.watch_epoch += 1;
                    self.folder_reads()
                }
                None => Task::none(),
            },
            Message::ToggleDir(dir) => match &mut self.sidebar.folder {
                Some(folder) => {
                    folder.toggle(&dir);
                    self.sidebar.writer.changed_now();
                    self.folder_reads()
                }
                None => Task::none(),
            },
            Message::OpenEntry(path) => {
                // Clicking the open document keeps it as it is.
                let open = self
                    .document_path()
                    .is_some_and(|current| std::path::absolute(current).ok() == Some(path.clone()));
                if open {
                    Task::none()
                } else {
                    self.guard(PendingAction::OpenFile(path))
                }
            }
            Message::DirRead {
                folder,
                dir,
                seq,
                result,
            } => self.dir_read(folder, &dir, seq, result),
            Message::FolderWatch(id, event) => self.folder_watch(id, event),
            Message::SidebarDragStarted => {
                self.sidebar.dragging = true;
                Task::none()
            }
            Message::SidebarDragged(x) if self.sidebar.dragging => {
                let width = x - sidebar::HANDLE_WIDTH / 2.0;
                self.sidebar.width = sidebar::clamp_width(width, self.sidebar.window_width);
                Task::none()
            }
            Message::SidebarDragEnded if self.sidebar.dragging => {
                self.sidebar.dragging = false;
                self.sidebar.writer.changed_now();
                Task::none()
            }
            Message::WindowResized(size) => {
                self.sidebar.window_width = size.width;
                Task::none()
            }
            Message::FolderWritten { seq, result } => {
                if self.sidebar.writer.finish(seq, result.is_ok()) {
                    if let Err(error) = result {
                        self.error = Some(format!("{}: {error}", view::REMEMBER_FAILED));
                    }
                    self.exit_if_kept()
                } else {
                    Task::none()
                }
            }
            message => self.update_dialog(message),
        }
    }

    /// Shows `root` in the sidebar with `expanded` subfolders open, and
    /// starts reading it.
    fn open_folder(&mut self, root: &Path, expanded: Vec<PathBuf>) -> Task<Message> {
        self.sidebar.folder = Some(Folder::new(root, expanded));
        self.sidebar.watch_error = None;
        self.sidebar.writer.changed_now();
        self.folder_reads()
    }

    /// One task per directory the sidebar still needs read.
    fn folder_reads(&mut self) -> Task<Message> {
        let Some(folder) = &mut self.sidebar.folder else {
            return Task::none();
        };
        Task::batch(folder.start_reads().into_iter().map(|request| {
            Task::perform(
                async move {
                    let result = folder::read_dir(&request.dir, &request.root);
                    (request, result)
                },
                |(request, result)| Message::DirRead {
                    folder: request.folder,
                    dir: request.dir,
                    seq: request.seq,
                    result,
                },
            )
        }))
    }

    fn dir_read(&mut self, id: FolderId, dir: &Path, seq: u64, result: Listing) -> Task<Message> {
        match &mut self.sidebar.folder {
            Some(folder) if folder.id() == id => {
                let before = folder.expanded().count();
                if folder.finish_read(dir, seq, result) {
                    if folder.expanded().count() != before {
                        self.sidebar.writer.changed_now();
                    }
                    self.folder_reads()
                } else {
                    Task::none()
                }
            }
            _ => Task::none(),
        }
    }

    fn folder_watch(&mut self, id: FolderId, event: WatchEvent) -> Task<Message> {
        match &mut self.sidebar.folder {
            Some(folder) if folder.id() == id => match event {
                WatchEvent::Started => {
                    self.sidebar.watch_error = None;
                    Task::none()
                }
                WatchEvent::Changed(changes) => {
                    if changes.everything {
                        folder.mark_all_changed();
                    } else {
                        folder.mark_changed(changes.dirs.iter().map(PathBuf::as_path));
                    }
                    self.folder_reads()
                }
                WatchEvent::Failed(error) => {
                    self.sidebar.watch_error = Some(error);
                    Task::none()
                }
            },
            _ => Task::none(),
        }
    }

    /// Applies the remembered sidebar at startup. A folder that is already
    /// open (from the command line) wins; it gets the remembered expanded
    /// subfolders if it is the same folder.
    fn restore_sidebar(&mut self, load: SidebarLoad) -> Task<Message> {
        if let Some(notice) = load.notice {
            self.add_notice(notice);
        }
        self.sidebar.persist = load.writable;
        let Some(state) = load.state else {
            return Task::none();
        };
        self.sidebar.width = state.width;
        if let Some(folder) = &mut self.sidebar.folder {
            if state.folder.as_deref() == Some(folder.root()) {
                folder.expand_all(state.expanded);
            }
            return self.folder_reads();
        }
        self.sidebar.collapsed = state.collapsed;
        match state.folder {
            Some(root) => self.open_folder(&root, state.expanded),
            None => Task::none(),
        }
    }

    /// Shows `notice`, after any notice already showing.
    fn add_notice(&mut self, notice: String) {
        self.notice = Some(match self.notice.take() {
            Some(earlier) => format!("{earlier} {notice}"),
            None => notice,
        });
    }

    /// Starts a write of the remembered sidebar if one is due.
    fn folder_write(&mut self) -> Option<Task<Message>> {
        if !self.sidebar.persist || !self.sidebar.writer.is_due() {
            return None;
        }
        let store = self.hot_exit.store.clone()?;
        let state = self.sidebar.state();
        let seq = self.sidebar.writer.start();
        Some(Task::perform(
            async move { workspace::write(&store, &state) },
            move |result| Message::FolderWritten { seq, result },
        ))
    }

    /// Shows the panes of `mode`. The editor gets the keyboard if the mode
    /// shows it: a click on a view-mode button took its focus, and coming
    /// back from the preview alone it had none to keep.
    fn set_view_mode(&mut self, mode: ViewMode) -> Task<Message> {
        self.view_mode = mode;
        if self.is_dirty() {
            self.session_changed(false);
        }
        self.focus_editor()
    }

    /// The pane that has the document area to itself, if one does: the
    /// editor or the preview in the view modes that show one of them, and
    /// the editor of a plain text document, which has no preview.
    fn lone_pane(&self) -> Option<Pane> {
        let plain_text = self.markdown().is_some_and(|doc| !doc.is_markdown());
        match self.view_mode {
            _ if plain_text => Some(Pane::Editor),
            ViewMode::Split => None,
            ViewMode::Editor => Some(Pane::Editor),
            ViewMode::Preview => Some(Pane::Preview),
        }
    }

    /// Brings the pane grid in line with the document and the view mode:
    /// a pane that is shown alone is the grid's maximized pane. The view
    /// always shows a text document in the grid, so the editor stays where
    /// it is in the widget tree, and keeps its state (the keyboard focus),
    /// when the view mode changes.
    fn sync_panes(&mut self) {
        let lone = self.lone_pane();
        let pane = self
            .panes
            .iter()
            .find_map(|(pane, kind)| (Some(*kind) == lone).then_some(*pane));
        if self.panes.maximized() != pane {
            match pane {
                Some(pane) => self.panes.maximize(pane),
                None => self.panes.restore(),
            }
        }
    }

    /// Whether the editor is on screen: a text document is open, and not
    /// behind its preview.
    fn editor_shown(&self) -> bool {
        self.markdown().is_some() && self.lone_pane() != Some(Pane::Preview)
    }

    /// A task that gives the editor the keyboard, so a document that was
    /// just opened or created can be typed into right away. Nothing while
    /// the editor is not on screen, or while the dialog asks about a file:
    /// the dialog has the window to itself.
    fn focus_editor(&self) -> Task<Message> {
        if self.editor_shown() && self.asking_to_open.is_none() {
            operation::focus(view::EDITOR_ID)
        } else {
            Task::none()
        }
    }

    /// The hot-exit part of [`App::update`].
    fn update_session(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SessionStarted(startup) => self.session_started(*startup),
            Message::SessionTick => {
                self.hot_exit.writer.tick();
                Task::none()
            }
            Message::SessionWritten { seq, result } => self.session_written(seq, result),
            Message::KeepMyEdits => {
                if self.hot_exit.conflict.take().is_some() {
                    self.session_changed(true);
                }
                Task::none()
            }
            Message::LoadDiskVersion => {
                match (
                    &self.hot_exit.conflict,
                    self.markdown().and_then(MarkdownDoc::path),
                ) {
                    (Some(_), Some(path)) => file_io::load(path.to_owned(), Message::Loaded),
                    _ => Task::none(),
                }
            }
            Message::RestoreParked if self.hot_exit.parked.is_some() => {
                self.guard(PendingAction::Restore)
            }
            Message::ParkedChecked(stored) if self.hot_exit.parked.take().is_some() => {
                self.restore(*stored)
            }
            Message::DiscardParked => {
                if self.hot_exit.parked.take().is_some() {
                    // The open document takes over the session slot.
                    self.session_changed(true);
                }
                Task::none()
            }
            Message::DismissNotice => {
                self.notice = None;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// The session is open (or not): restore, park or just open the file.
    fn session_started(&mut self, startup: Startup) -> Task<Message> {
        let deferred = self.hot_exit.deferred.take();
        let mut restore_sidebar = Task::none();
        let (stored, for_file) = match startup {
            Startup::Locked => {
                self.notice = Some(view::SECOND_INSTANCE.to_owned());
                (None, false)
            }
            Startup::Unavailable(message) => {
                self.notice = Some(message);
                (None, false)
            }
            Startup::Ready {
                store,
                notice,
                stored,
                for_file,
                sidebar,
            } => {
                self.hot_exit.store = Some(store);
                if notice.is_some() {
                    self.notice = notice;
                }
                restore_sidebar = self.restore_sidebar(*sidebar);
                (stored, for_file)
            }
        };

        // Typed into a new document before the session loaded: replace nothing.
        let busy = self.is_dirty();
        let restore_now =
            !busy && (for_file || (deferred.is_none() && !self.screen.has_document()));
        let document = match stored {
            Some(stored) if restore_now => self.restore(stored),
            parked => {
                self.hot_exit.parked = parked.map(|stored| stored.doc);
                match deferred {
                    Some(path) if !busy => self.open_path(path),
                    _ => Task::none(),
                }
            }
        };
        Task::batch([restore_sidebar, document])
    }

    /// Shows a stored document with its unsaved edits.
    fn restore(&mut self, stored: Restorable) -> Task<Message> {
        let conflict = stored.conflict();
        let saved = stored.saved();
        let stored = stored.doc;
        let mut doc = MarkdownDoc::restored(stored.path, stored.text, saved);
        doc.set_cursor(stored.cursor);
        let id = doc.id();
        self.view_mode = stored.view_mode;
        self.set_screen(Screen::Markdown(Box::new(doc)));
        self.hot_exit.conflict = conflict.map(|kind| DiskConflict {
            doc: id,
            kind,
            baseline: stored.baseline,
        });
        self.focus_editor()
    }

    fn session_written(&mut self, seq: u64, result: Result<(), String>) -> Task<Message> {
        if !self.hot_exit.writer.finish(seq, result.is_ok()) {
            return Task::none();
        }
        match result {
            Ok(()) => {
                self.hot_exit.fallback = false;
                self.exit_if_kept()
            }
            Err(error) => {
                self.error = Some(format!("{}: {error}", view::KEEP_FAILED));
                if self.hot_exit.quitting && !self.hot_exit.fallback {
                    // Nothing may be lost silently: ask instead.
                    self.hot_exit.quitting = false;
                    self.hot_exit.fallback = true;
                    self.guard(PendingAction::Quit)
                } else {
                    Task::none()
                }
            }
        }
    }

    /// The document or what is stored about it changed. Edits wait for the
    /// debounce; `urgent` changes (and anything while closing) do not.
    fn session_changed(&mut self, urgent: bool) {
        if urgent || self.hot_exit.quitting {
            self.hot_exit.writer.changed_now();
        } else {
            self.hot_exit.writer.changed();
        }
    }

    /// What the session should hold: the open Markdown document if it has
    /// unsaved changes.
    fn stored_doc(&self) -> Option<StoredDoc> {
        let doc = self.markdown().filter(|doc| doc.is_dirty())?;
        let baseline = match &self.hot_exit.conflict {
            Some(conflict) if conflict.doc == doc.id() => conflict.baseline,
            _ if doc.path().is_none() => Baseline::Absent,
            _ => Baseline::of(doc.saved_text()),
        };
        Some(StoredDoc {
            path: doc.path().map(Path::to_owned),
            text: doc.text().to_owned(),
            baseline,
            view_mode: self.view_mode,
            cursor: doc.cursor(),
        })
    }

    /// Starts a write of the session if one is due.
    fn session_write(&mut self) -> Option<Task<Message>> {
        if !self.hot_exit.writable() || !self.hot_exit.writer.is_due() {
            return None;
        }
        let store = self.hot_exit.store.clone()?;
        let doc = self.stored_doc();
        let seq = self.hot_exit.writer.start();
        Some(Task::perform(
            async move { store.write(doc.as_ref()) },
            move |result| Message::SessionWritten { seq, result },
        ))
    }

    /// Drag and drop: a dropped file opens through the same guard as Open,
    /// unless another file of the same drop was taken already.
    fn file_drop(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::FileDropped(path) if !std::mem::replace(&mut self.drop_taken, true) => {
                self.guard(PendingAction::OpenFile(path))
            }
            Message::FilesDragged => {
                self.drop_taken = false;
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Ctrl+W or the Close button: close the open document, asking first if
    /// it has unsaved changes, or leave the About page. Nothing to close on
    /// the empty screen.
    fn close_document(&mut self) -> Task<Message> {
        match self.screen {
            Screen::Empty => Task::none(),
            Screen::About => self.close_about(),
            _ => self.guard(PendingAction::Close),
        }
    }

    /// Back to the empty screen from the About page. Neither screen has a
    /// document, so the session stays as it is and nothing is written; an
    /// error (a link that could not be opened) stays until it is dismissed.
    fn close_about(&mut self) -> Task<Message> {
        if matches!(self.screen, Screen::About) {
            self.screen = Screen::Empty;
        }
        Task::none()
    }

    /// The user closed the window: keep the document (hot exit) or ask. A
    /// dialog over the window goes away, so the question can be seen.
    fn close_requested(&mut self) -> Task<Message> {
        self.asking_to_open = None;
        if self.hot_exit.keeps_on_close() {
            self.pending = None;
            self.quit()
        } else {
            self.guard(PendingAction::Quit)
        }
    }

    /// Exits, after writing the session when hot exit is on, and after a
    /// write of the remembered sidebar that is under way.
    fn quit(&mut self) -> Task<Message> {
        if self.hot_exit.keeps_on_close() {
            self.hot_exit.writer.flush();
        }
        self.hot_exit.quitting = true;
        self.exit_if_kept()
    }

    /// Exits if closing and everything is written.
    fn exit_if_kept(&self) -> Task<Message> {
        let session_done = !self.hot_exit.keeps_on_close() || self.hot_exit.writer.is_settled();
        if self.hot_exit.quitting && session_done && !self.sidebar.writer.is_writing() {
            iced::exit()
        } else {
            Task::none()
        }
    }

    /// A Markdown or plain text file finished loading: show it, or keep the
    /// current document and report the error.
    fn loaded(&mut self, path: PathBuf, result: Result<String, FileError>) -> Task<Message> {
        match result {
            Ok(text) => {
                self.set_screen(Screen::Markdown(Box::new(MarkdownDoc::from_file(
                    path, text,
                ))));
                self.error = None;
                self.focus_editor()
            }
            Err(error) => {
                self.error = Some(format!("Could not open {}: {error}", path.display()));
                Task::none()
            }
        }
    }

    /// Opens a link clicked in the preview or on the About page with the
    /// system's default program.
    fn open_link(&self, link: &markdown::Uri) -> Task<Message> {
        let base = self.markdown().and_then(MarkdownDoc::directory);
        match preview::link_target(link, base) {
            Some(target) => Task::perform(self.platform.open(&target), move |result| {
                Message::LinkOpened(target.clone(), result)
            }),
            None => Task::none(),
        }
    }

    /// The PDF viewer's part of [`App::update`].
    fn update_pdf(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::PdfOpened(id, result) => self.pdf_opened(id, result),
            Message::PdfPageRendered {
                doc,
                page,
                generation,
                result,
            } => self.with_pdf(doc, |pdf| {
                let _ = pdf.rendered(page, generation, result);
                None
            }),
            Message::PdfScrolled(offset) => self.with_current_pdf(|pdf| {
                pdf.scrolled(offset);
                None
            }),
            Message::PdfViewportResized(size) => {
                self.with_current_pdf(|pdf| pdf.set_viewport(size))
            }
            Message::NextPage => self.with_current_pdf(PdfDoc::next_page),
            Message::PreviousPage => self.with_current_pdf(PdfDoc::previous_page),
            Message::FirstPage => self.with_current_pdf(PdfDoc::first_page),
            Message::LastPage => self.with_current_pdf(PdfDoc::last_page),
            Message::ScrollUp => self.with_current_pdf(|pdf| pdf.scroll_by(-SCROLL_STEP)),
            Message::ScrollDown => self.with_current_pdf(|pdf| pdf.scroll_by(SCROLL_STEP)),
            Message::ZoomIn => self.with_current_pdf(PdfDoc::zoom_in),
            Message::ZoomOut => self.with_current_pdf(PdfDoc::zoom_out),
            Message::ZoomFitWidth => self.with_current_pdf(PdfDoc::fit_width),
            message @ (Message::EditZoom
            | Message::ZoomInput(_)
            | Message::CancelZoomEdit
            | Message::CheckZoomFocus
            | Message::ZoomFocused(_)) => self.edit_zoom(message),
            Message::SubmitZoom => self.with_current_pdf(PdfDoc::submit_zoom),
            Message::ScaleFactorChanged(scale_factor) => {
                self.scale_factor = scale_factor;
                self.with_current_pdf(|pdf| {
                    pdf.set_scale_factor(scale_factor);
                    None
                })
            }
            _ => Task::none(),
        }
    }

    /// Editing the zoom percentage in the PDF toolbar (applying it is
    /// [`PdfDoc::submit_zoom`]).
    ///
    /// The field has no "focus lost" event in iced 0.14, so while the zoom
    /// is being edited every pointer press asks whether the field still has
    /// focus, and editing stops if it does not (a click elsewhere).
    fn edit_zoom(&mut self, message: Message) -> Task<Message> {
        let Screen::Pdf(pdf) = &mut self.screen else {
            return Task::none();
        };
        match message {
            // Focusing puts the cursor at the end; then select the value so
            // typing replaces it.
            Message::EditZoom if pdf.edit_zoom() => {
                operation::focus(ZOOM_INPUT_ID).chain(operation::select_all(ZOOM_INPUT_ID))
            }
            Message::ZoomInput(text) => {
                pdf.set_zoom_draft(text);
                Task::none()
            }
            Message::CancelZoomEdit | Message::ZoomFocused(false) => {
                pdf.cancel_zoom_edit();
                Task::none()
            }
            Message::CheckZoomFocus if pdf.zoom_draft().is_some() => {
                operation::is_focused(ZOOM_INPUT_ID).map(Message::ZoomFocused)
            }
            _ => Task::none(),
        }
    }

    /// Whether the zoom percentage is being edited.
    #[must_use]
    pub fn editing_zoom(&self) -> bool {
        self.pdf().is_some_and(|pdf| pdf.zoom_draft().is_some())
    }

    /// How the shortcut subscription maps runtime events to messages:
    /// [`shortcuts::while_asking`] while the dialog asks whether to open a
    /// file with the default application (Esc answers no and the other
    /// shortcuts are off), [`shortcuts::while_editing_zoom`] while the zoom
    /// is being typed (Esc and the page keys belong to the zoom field, and
    /// pointer presses may have taken its focus away),
    /// [`shortcuts::from_event`] otherwise.
    #[must_use]
    pub fn event_handler(&self) -> EventHandler {
        if self.asking_to_open.is_some() {
            shortcuts::while_asking
        } else if self.editing_zoom() {
            shortcuts::while_editing_zoom
        } else {
            shortcuts::from_event
        }
    }

    /// Shows `screen`, closing the PDF it replaces in the engine. The
    /// session is brought in line right away.
    fn set_screen(&mut self, screen: Screen) {
        if let Screen::Pdf(old) = std::mem::replace(&mut self.screen, screen) {
            self.engine.close(old.id());
        }
        self.hot_exit.conflict = None;
        self.session_changed(true);
    }

    fn pdf_opened(&mut self, id: DocId, result: Result<Vec<PageSize>, PdfError>) -> Task<Message> {
        match &mut self.screen {
            Screen::Pdf(pdf) if pdf.id() == id => match result {
                Ok(pages) => {
                    pdf.opened(pages);
                    pdf.set_scale_factor(self.scale_factor);
                    // The page view may keep the previous document's offset.
                    let top = operation::scroll_to(
                        PDF_SCROLL_ID,
                        scrollable::AbsoluteOffset { x: 0.0, y: 0.0 },
                    );
                    top.chain(self.render_tasks())
                }
                Err(error) => {
                    pdf.failed(error);
                    Task::none()
                }
            },
            // Opened after the user moved on: close it again.
            _ => {
                if result.is_ok() {
                    self.engine.close(id);
                }
                Task::none()
            }
        }
    }

    /// Applies `change` to the open PDF if it is document `id`, then scrolls
    /// where `change` says and starts the renders the PDF now needs.
    fn with_pdf(
        &mut self,
        id: DocId,
        change: impl FnOnce(&mut PdfDoc) -> Option<f32>,
    ) -> Task<Message> {
        match &mut self.screen {
            Screen::Pdf(pdf) if pdf.id() == id => {
                let scroll = change(pdf).map_or_else(Task::none, |y| {
                    operation::scroll_to(
                        PDF_SCROLL_ID,
                        scrollable::AbsoluteOffset {
                            x: None,
                            y: Some(y),
                        },
                    )
                });
                scroll.chain(self.render_tasks())
            }
            _ => Task::none(),
        }
    }

    /// Like [`App::with_pdf`], for whichever PDF is open.
    fn with_current_pdf(
        &mut self,
        change: impl FnOnce(&mut PdfDoc) -> Option<f32>,
    ) -> Task<Message> {
        match self.pdf().map(PdfDoc::id) {
            Some(id) => self.with_pdf(id, change),
            None => Task::none(),
        }
    }

    /// One task per page the open PDF still needs rendered.
    fn render_tasks(&mut self) -> Task<Message> {
        let Screen::Pdf(pdf) = &mut self.screen else {
            return Task::none();
        };
        let requests = pdf.wanted_renders();
        Task::batch(requests.into_iter().map(|request| {
            let ticket = pdf.ticket();
            let generation = ticket.generation();
            Task::perform(self.engine.render(request, ticket), move |result| {
                Message::PdfPageRendered {
                    doc: request.doc,
                    page: request.page,
                    generation,
                    result: result.map(PageImage::from_rgba),
                }
            })
        }))
    }

    /// Runs `action` now if nothing would be lost, otherwise holds it for the
    /// unsaved-changes prompt.
    fn guard(&mut self, action: PendingAction) -> Task<Message> {
        if self.is_dirty() {
            self.pending = Some(action);
            Task::none()
        } else {
            self.pending = None;
            self.run(action)
        }
    }

    fn run(&mut self, action: PendingAction) -> Task<Message> {
        match action {
            PendingAction::New => {
                self.set_screen(Screen::Markdown(Box::new(MarkdownDoc::untitled())));
                self.error = None;
                self.focus_editor()
            }
            PendingAction::Open => {
                Task::perform(self.platform.pick_file_to_open(), Message::OpenPathPicked)
            }
            PendingAction::OpenFile(path) => self.open_path(path),
            PendingAction::Close => {
                // Closes a PDF in the engine and writes the session without
                // the document (unless another document is parked).
                self.set_screen(Screen::Empty);
                self.error = None;
                Task::none()
            }
            PendingAction::Quit => self.quit(),
            PendingAction::Restore => match self.hot_exit.parked.clone() {
                Some(doc) => Task::perform(async move { Restorable::check(doc) }, |stored| {
                    Message::ParkedChecked(Box::new(stored))
                }),
                None => Task::none(),
            },
        }
    }

    /// Opens `path` as what its extension says it is. If the extension does
    /// not say, the file's content decides: a task looks at its first bytes
    /// and the document opens when [`Message::Classified`] arrives.
    fn open_path(&mut self, path: PathBuf) -> Task<Message> {
        match DocumentKind::from_extension(&path) {
            Some(kind) => self.open_document(Document::with_kind(path, kind)),
            None => Task::perform(async move { Document::new(path) }, Message::Classified),
        }
    }

    /// Opens `document`: Markdown and plain text are loaded into the editor
    /// (the current document stays if that fails); a PDF replaces the screen
    /// right away and opens in the background; other files show a
    /// placeholder.
    fn open_document(&mut self, document: Document) -> Task<Message> {
        match document.kind() {
            DocumentKind::Markdown | DocumentKind::PlainText => {
                file_io::load(document.path().to_owned(), Message::Loaded)
            }
            DocumentKind::Pdf => {
                let pdf = PdfDoc::loading(document.path().to_owned());
                let id = pdf.id();
                let open = Task::perform(
                    self.engine.open(id, document.path().to_owned()),
                    move |result| Message::PdfOpened(id, result),
                );
                self.set_screen(Screen::Pdf(Box::new(pdf)));
                self.error = None;
                let scale_factor = window::latest()
                    .and_then(window::scale_factor)
                    .map(Message::ScaleFactorChanged);
                Task::batch([scale_factor, open])
            }
            DocumentKind::Unsupported => {
                self.set_screen(Screen::Other(document));
                self.error = None;
                Task::none()
            }
        }
    }

    /// Saves the document in the editor, asking for a path when it has none
    /// or when `choose_path` is set.
    fn save(&mut self, choose_path: bool) -> Task<Message> {
        let Screen::Markdown(doc) = &self.screen else {
            self.after_save = None;
            return Task::none();
        };

        let id = doc.id();
        match doc.path().map(Path::to_owned) {
            Some(path) if !choose_path => self.write(id, path),
            _ => Task::perform(
                self.platform
                    .pick_save_path(&doc.suggested_file_name(), doc.directory()),
                move |path| Message::SavePathPicked(id, path),
            ),
        }
    }

    /// Writes the current text of document `id` to `path`.
    fn write(&mut self, id: DocId, path: PathBuf) -> Task<Message> {
        match &self.screen {
            Screen::Markdown(doc) if doc.id() == id => {
                file_io::save(path, doc.text().to_owned(), move |path, text, result| {
                    Message::Saved {
                        doc: id,
                        path,
                        text,
                        result,
                    }
                })
            }
            _ => {
                self.after_save = None;
                Task::none()
            }
        }
    }

    fn saved(
        &mut self,
        id: DocId,
        path: PathBuf,
        text: String,
        result: Result<(), FileError>,
    ) -> Task<Message> {
        if let Err(error) = result {
            self.error = Some(format!("Could not save {}: {error}", path.display()));
            self.after_save = None;
            return Task::none();
        }

        if let Screen::Markdown(doc) = &mut self.screen
            && doc.id() == id
        {
            doc.mark_saved(path, text);
            self.error = None;
            self.session_changed(true);
        }

        match self.after_save.take() {
            Some(action) => self.guard(action),
            None => Task::none(),
        }
    }

    /// Renders the state.
    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        view::view(self)
    }

    /// Listens for events from outside the widget tree (keyboard shortcuts
    /// and close requests), for time passing while session changes wait
    /// to be written, for the end of the "copied" confirmation in the
    /// version line, for changes in the open folder, and for the pointer
    /// while the sidebar is being resized.
    pub fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions = vec![event::listen_with(self.event_handler())];
        if self.hot_exit.writable() && self.hot_exit.writer.wants_ticks() {
            subscriptions.push(Subscription::run(session::ticks).map(|()| Message::SessionTick));
        }
        if let Some(copy) = self.version_copied {
            subscriptions.push(
                Subscription::run_with(copy, version_copy_expiry).map(Message::VersionCopyExpired),
            );
        }
        if let Some(folder) = &self.sidebar.folder {
            let spec = WatchSpec {
                backend: self.sidebar.watcher.clone(),
                folder: folder.id(),
                epoch: self.sidebar.watch_epoch,
                dirs: folder.watched_dirs(),
            };
            subscriptions.push(
                Subscription::run_with(spec, watcher::watch_stream)
                    .map(|(id, event)| Message::FolderWatch(id, event)),
            );
        }
        if self.sidebar.dragging {
            subscriptions.push(event::listen_with(sidebar::drag_event));
        }
        Subscription::batch(subscriptions)
    }
}

#[cfg(test)]
mod sidebar_tests;

#[cfg(test)]
mod plain_text_tests;

#[cfg(test)]
mod unsupported_tests;

#[cfg(test)]
mod about_tests;

#[cfg(test)]
mod editor_keys_tests;

#[cfg(test)]
mod editor_focus_tests;

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test arithmetic on small positive sizes"
)]
mod tests {
    use super::*;
    use crate::pdf_doc::{PdfStatus, Zoom};
    use crate::pdf_engine::RgbaPage;
    use crate::preview::plain_text;
    use crate::test_support::{
        EngineCall, FakeEngine, FakeWindow, Request, TaskRun, app_with, app_with_engine, drive,
        send, settle,
    };
    use std::fs;
    use std::path::Path;
    use text_editor::{Action, Edit, Motion};

    fn options(fullscreen: bool, file: Option<&Path>) -> Options {
        Options {
            fullscreen,
            file: file.map(Path::to_owned),
        }
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            let edit = if c == '\n' {
                Edit::Enter
            } else {
                Edit::Insert(c)
            };
            let _ = send(app, Message::Edit(Action::Edit(edit)));
        }
    }

    fn write_file(dir: &Path, name: &str, contents: &str) -> PathBuf {
        let path = dir.join(name);
        fs::write(&path, contents).unwrap();
        path
    }

    /// An app with `contents` loaded from `name` in a fresh temp dir.
    fn opened(
        contents: &str,
    ) -> (
        App,
        Arc<crate::test_support::FakePlatform>,
        tempfile::TempDir,
        PathBuf,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = write_file(dir.path(), "doc.md", contents);
        let (app, platform) = app_with(&options(false, Some(&path)));
        (app, platform, dir, path)
    }

    #[test]
    fn copying_the_version_writes_it_to_the_clipboard() {
        let mut app = app_with(&Options::default()).0;
        assert!(!app.version_copied());

        let run = drive(app.update(Message::CopyVersion), None);

        assert_eq!(run.clipboard_writes, [crate::cli::version()]);
        assert_eq!(run.messages, []);
        assert!(app.version_copied());
    }

    #[test]
    fn the_copied_confirmation_goes_away_when_it_expires() {
        let mut app = app_with(&Options::default()).0;
        let _ = send(&mut app, Message::CopyVersion);
        let _ = send(&mut app, Message::VersionCopyExpired(1));
        assert!(!app.version_copied());
    }

    #[test]
    fn copying_again_outlives_the_first_confirmation() {
        let mut app = app_with(&Options::default()).0;
        let _ = send(&mut app, Message::CopyVersion);
        let _ = send(&mut app, Message::CopyVersion);
        // The first copy's timer fires while the second is still showing.
        let _ = send(&mut app, Message::VersionCopyExpired(1));
        assert!(app.version_copied());
        let _ = send(&mut app, Message::VersionCopyExpired(2));
        assert!(!app.version_copied());
    }

    #[test]
    fn the_expiry_subscription_runs_only_while_the_copy_is_confirmed() {
        use iced::futures::stream;
        use iced_test::futures::subscription::into_recipes;

        let mut app = app_with(&Options::default()).0;
        let idle = into_recipes(app.subscription()).len();

        let _ = send(&mut app, Message::CopyVersion);
        let mut recipes = into_recipes(app.subscription());
        assert_eq!(recipes.len(), idle + 1);
        // The stream waits COPIED_FOR before it yields; it is not awaited here.
        drop(recipes.pop().unwrap().stream(stream::empty().boxed()));

        let _ = send(&mut app, Message::VersionCopyExpired(1));
        assert_eq!(into_recipes(app.subscription()).len(), idle);
    }

    #[test]
    fn an_expiry_yields_its_value_once() {
        use iced::futures::executor::block_on;

        let mut stream = expiry(7, Duration::from_millis(1));
        assert_eq!(block_on(stream.next()), Some(7));
        assert_eq!(block_on(stream.next()), None);
        assert!(COPIED_FOR >= Duration::from_secs(1));
    }

    #[test]
    fn starts_windowed_with_no_document_by_default() {
        // The task opens the hot-exit session in the real state directory; it
        // is not run here.
        let (app, _task) = App::new(&Options::default());
        assert!(!app.is_fullscreen());
        assert!(matches!(app.screen(), Screen::Empty));
        assert!(app.markdown().is_none());
        assert!(!app.is_dirty());
        assert_eq!(app.title(), "Mahku Docs");
        assert_eq!(app.view_mode(), ViewMode::Split);
        assert!((app.split_ratio() - INITIAL_SPLIT_RATIO).abs() < f32::EPSILON);
        assert_eq!(app.panes().len(), 2);
        assert!(app.pending().is_none());
        assert!(app.error().is_none());
        assert!(format!("{app:?}").starts_with("App {"));
    }

    #[test]
    fn fullscreen_option_starts_fullscreen() {
        assert!(App::new(&options(true, None)).0.is_fullscreen());
    }

    #[test]
    fn markdown_file_from_the_command_line_is_loaded_clean() {
        let (app, _, _dir, path) = opened("# Hello\r\n\r\nWorld\n");
        let doc = app.markdown().expect("markdown document");
        assert_eq!(doc.path(), Some(path.as_path()));
        assert_eq!(doc.text(), "# Hello\r\n\r\nWorld\n");
        assert!(!app.is_dirty());
        assert_eq!(plain_text(doc.preview()), "Hello\nWorld");
        assert_eq!(app.title(), "doc.md - Mahku Docs");
    }

    #[test]
    fn unsupported_files_show_the_placeholder() {
        let (app, _) = app_with(&options(false, Some(Path::new("photo.png"))));
        let Screen::Other(document) = app.screen() else {
            panic!("placeholder expected");
        };
        assert_eq!(document.kind(), DocumentKind::Unsupported);
        assert_eq!(app.title(), "photo.png - Mahku Docs");
        assert!(app.pdf().is_none());
    }

    /// An app with `paper.pdf` (three Letter pages) opened on a fake engine.
    fn pdf_app() -> (App, Arc<FakeEngine>) {
        let (app, _, engine) = app_with_engine(
            &options(false, Some(Path::new("paper.pdf"))),
            Arc::new(FakeEngine::default()),
        );
        (app, engine)
    }

    #[test]
    fn pdf_opens_in_the_viewer_and_renders_the_visible_pages() {
        let (app, engine) = pdf_app();
        let pdf = app.pdf().expect("PDF screen");
        assert_eq!(pdf.status(), &PdfStatus::Ready);
        assert_eq!(pdf.page_count(), 3);
        assert_eq!(app.title(), "paper.pdf - Mahku Docs");
        assert!(!app.is_dirty());

        let calls = engine.calls();
        assert_eq!(calls[0], EngineCall::Open(pdf.id(), "paper.pdf".into()));
        let rendered: Vec<usize> = engine.renders().iter().map(|r| r.page).collect();
        assert_eq!(rendered, pdf.nearby_pages().collect::<Vec<_>>());
        for page in pdf.nearby_pages() {
            let image = pdf.image(page).expect("rendered");
            assert_eq!((image.width, image.height), pdf.render_size(page));
        }
    }

    #[test]
    fn pdf_shows_the_loading_state_until_opened() {
        let (app, _task) = App::with_services(
            &options(false, Some(Path::new("paper.pdf"))),
            Arc::new(crate::test_support::FakePlatform::default()),
            Arc::new(FakeEngine::default()),
            None,
        );
        assert_eq!(app.pdf().unwrap().status(), &PdfStatus::Loading);
    }

    #[test]
    fn pdf_open_failures_show_in_the_viewer() {
        let engine = Arc::new(FakeEngine::default());
        engine.fail_open(Path::new("broken.pdf"), PdfError::Invalid);
        let (app, _, _) = app_with_engine(&options(false, Some(Path::new("broken.pdf"))), engine);
        assert_eq!(
            app.pdf().unwrap().status(),
            &PdfStatus::Failed(PdfError::Invalid)
        );
        assert!(app.error().is_none(), "shown in the viewer, not the banner");
    }

    #[test]
    fn replacing_a_pdf_closes_it_in_the_engine() {
        let (mut app, engine) = pdf_app();
        let first = app.pdf().unwrap().id();

        let _ = send(&mut app, Message::New);
        assert_eq!(engine.closed(), vec![first]);
        assert!(app.markdown().is_some());

        // PDF to PDF, and PDF to a loaded Markdown file.
        let dir = tempfile::tempdir().unwrap();
        let notes = write_file(dir.path(), "notes.md", "# Notes");
        let (mut app, platform, engine) = app_with_engine(
            &options(false, Some(Path::new("a.pdf"))),
            Arc::new(FakeEngine::default()),
        );
        let a = app.pdf().unwrap().id();
        platform.answer_open(Some(Path::new("b.pdf")));
        let _ = send(&mut app, Message::Open);
        let b = app.pdf().unwrap().id();
        assert_ne!(a, b);
        platform.answer_open(Some(&notes));
        let _ = send(&mut app, Message::Open);
        assert_eq!(engine.closed(), vec![a, b]);
    }

    #[test]
    fn stale_pdf_results_are_ignored() {
        let (mut app, engine) = pdf_app();
        let old = app.pdf().unwrap().id();
        let generation = app.pdf().unwrap().generation();
        let _ = send(&mut app, Message::New);

        // The old PDF finished opening after the user moved on: closed again.
        let pages = vec![PageSize::new(100.0, 100.0)];
        let run = drive(app.update(Message::PdfOpened(old, Ok(pages))), None);
        assert_eq!(run, TaskRun::default());
        assert_eq!(engine.closed(), vec![old, old]);
        // A failed open of the old PDF needs no closing.
        let _ = app.update(Message::PdfOpened(old, Err(PdfError::Invalid)));
        assert_eq!(engine.closed().len(), 2);

        // A page of the old PDF arrives: nothing changes.
        let image = PageImage::from_rgba(RgbaPage {
            width: 1,
            height: 1,
            pixels: vec![0; 4],
        });
        let message = Message::PdfPageRendered {
            doc: old,
            page: 0,
            generation,
            result: Ok(image),
        };
        assert_eq!(drive(app.update(message), None), TaskRun::default());
        assert!(app.markdown().is_some());
    }

    #[test]
    fn page_navigation_scrolls_the_view() {
        let (mut app, _) = pdf_app();
        let _ = send(
            &mut app,
            Message::PdfViewportResized(Size::new(800.0, 600.0)),
        );

        let run = drive(app.update(Message::NextPage), None);
        assert_eq!(run.widget_operations, 1, "scrolls to the page");
        assert_eq!(app.pdf().unwrap().current_page(), 1);
        for message in run.messages {
            let _ = send(&mut app, message);
        }

        let _ = send(&mut app, Message::LastPage);
        assert_eq!(app.pdf().unwrap().current_page(), 2);
        let _ = send(&mut app, Message::PreviousPage);
        assert_eq!(app.pdf().unwrap().current_page(), 1);
        let _ = send(&mut app, Message::FirstPage);
        assert_eq!(app.pdf().unwrap().current_page(), 0);

        // Scrolling by hand moves the page indicator.
        let top = app.pdf().unwrap().page_top(2);
        let _ = send(&mut app, Message::PdfScrolled(top));
        assert_eq!(app.pdf().unwrap().current_page(), 2);
        assert_eq!(app.pdf().unwrap().page_label(), "Page 3 of 3");
    }

    #[test]
    fn zooming_rerenders_at_the_new_size() {
        let (mut app, engine) = pdf_app();
        let _ = send(
            &mut app,
            Message::PdfViewportResized(Size::new(800.0, 600.0)),
        );
        let before = app.pdf().unwrap().render_size(0);
        let renders = engine.renders().len();

        let _ = send(&mut app, Message::ZoomIn);
        let pdf = app.pdf().unwrap();
        assert!(matches!(pdf.zoom(), Zoom::Scale(_)));
        let after = pdf.render_size(0);
        assert!(after.0 > before.0);
        assert_eq!(pdf.image(0).map(|i| (i.width, i.height)), Some(after));
        assert!(engine.renders().len() > renders);

        let _ = send(&mut app, Message::ZoomOut);
        let _ = send(&mut app, Message::ZoomOut);
        assert!(app.pdf().unwrap().render_size(0).0 < before.0);
        let _ = send(&mut app, Message::ZoomFitWidth);
        assert_eq!(app.pdf().unwrap().zoom(), Zoom::FitWidth);
        assert_eq!(app.pdf().unwrap().render_size(0), before);
    }

    #[test]
    fn resizing_the_view_refits_the_pages() {
        let (mut app, _) = pdf_app();
        let _ = send(
            &mut app,
            Message::PdfViewportResized(Size::new(800.0, 600.0)),
        );
        let narrow = app.pdf().unwrap().page_size(0).width;
        let run = drive(
            app.update(Message::PdfViewportResized(Size::new(1200.0, 600.0))),
            None,
        );
        assert_eq!(run.widget_operations, 1, "keeps the place by scrolling");
        assert!(app.pdf().unwrap().page_size(0).width > narrow);
    }

    #[test]
    fn arrow_keys_scroll_the_pdf() {
        let (mut app, _) = pdf_app();
        let _ = send(
            &mut app,
            Message::PdfViewportResized(Size::new(800.0, 600.0)),
        );
        let run = drive(app.update(Message::ScrollDown), None);
        assert_eq!(run.widget_operations, 1, "scrolls the view");
        assert!((app.pdf().unwrap().scroll_y() - SCROLL_STEP).abs() < f32::EPSILON);
        let _ = send(&mut app, Message::ScrollUp);
        assert!(app.pdf().unwrap().scroll_y().abs() < f32::EPSILON);
        // At the top already: nothing to scroll.
        let run = drive(app.update(Message::ScrollUp), None);
        assert_eq!(run.widget_operations, 0);
    }

    #[test]
    fn scale_factor_sharpens_pdf_pages() {
        // Queried from the window when a PDF opens.
        let (mut app, _, _) = app_with_engine(&Options::default(), Arc::new(FakeEngine::default()));
        let window = FakeWindow {
            scale_factor: 2.0,
            ..FakeWindow::new(Mode::Windowed)
        };
        let run = drive(
            app.update(Message::OpenPathPicked(Some("hi.pdf".into()))),
            Some(&window),
        );
        assert!(run.messages.contains(&Message::ScaleFactorChanged(2.0)));
        for message in run.messages {
            let _ = send(&mut app, message);
        }
        let pdf = app.pdf().unwrap();
        assert!((pdf.scale_factor() - 2.0).abs() < f32::EPSILON);
        let size = pdf.page_size(0);
        assert_eq!(
            pdf.image(0).unwrap().width,
            (size.width * 2.0).round() as u32
        );

        // Changes later apply right away, and carry over to the next PDF.
        let _ = send(&mut app, Message::ScaleFactorChanged(1.5));
        assert!((app.pdf().unwrap().scale_factor() - 1.5).abs() < f32::EPSILON);
        let _ = send(&mut app, Message::OpenPathPicked(Some("next.pdf".into())));
        assert!((app.pdf().unwrap().scale_factor() - 1.5).abs() < f32::EPSILON);
    }

    #[test]
    fn page_render_failures_are_kept_per_page() {
        let engine = Arc::new(FakeEngine::default());
        engine.fail_renders(Some(PdfError::Render("boom".into())));
        let (app, _, _) = app_with_engine(&options(false, Some(Path::new("x.pdf"))), engine);
        let pdf = app.pdf().unwrap();
        assert_eq!(pdf.page_error(0), Some(&PdfError::Render("boom".into())));
        assert!(pdf.image(0).is_none());
    }

    #[test]
    fn pdf_messages_without_a_pdf_do_nothing() {
        let (mut app, _) = app_with(&Options::default());
        for message in [
            Message::PdfScrolled(10.0),
            Message::PdfViewportResized(Size::new(10.0, 10.0)),
            Message::NextPage,
            Message::PreviousPage,
            Message::FirstPage,
            Message::LastPage,
            Message::ScrollUp,
            Message::ScrollDown,
            Message::ZoomIn,
            Message::ZoomOut,
            Message::ZoomFitWidth,
            Message::EditZoom,
            Message::ZoomInput("150".into()),
            Message::SubmitZoom,
            Message::CancelZoomEdit,
            Message::CheckZoomFocus,
            Message::ZoomFocused(false),
            Message::ScaleFactorChanged(2.0),
        ] {
            assert_eq!(drive(app.update(message), None), TaskRun::default());
        }
        assert!(matches!(app.screen(), Screen::Empty));
        assert!(!app.editing_zoom());
    }

    #[test]
    fn typing_a_zoom_focuses_selects_and_applies() {
        let (mut app, engine) = pdf_app();
        let _ = send(
            &mut app,
            Message::PdfViewportResized(Size::new(800.0, 600.0)),
        );
        let _ = app.subscription();
        assert_eq!(
            app.event_handler() as *const () as usize,
            shortcuts::from_event as *const () as usize
        );

        // Focus the field, then select its value.
        let run = drive(app.update(Message::EditZoom), None);
        assert_eq!(run.widget_operations, 2);
        assert!(app.editing_zoom());
        assert_eq!(
            app.event_handler() as *const () as usize,
            shortcuts::while_editing_zoom as *const () as usize
        );
        let _ = app.subscription();

        // Asking about focus is only needed while editing.
        assert_eq!(
            drive(app.update(Message::CheckZoomFocus), None).widget_operations,
            1
        );
        let _ = send(&mut app, Message::ZoomFocused(true));
        assert!(app.editing_zoom());

        let _ = send(&mut app, Message::ZoomInput("150".into()));
        let renders = engine.renders().len();
        let generation = app.pdf().unwrap().generation();
        let _ = send(&mut app, Message::SubmitZoom);
        let pdf = app.pdf().unwrap();
        assert_eq!(pdf.zoom(), Zoom::Scale(1.5));
        assert_eq!(pdf.generation(), generation + 1);
        assert!(engine.renders().len() > renders, "pages re-render");
        assert!(!app.editing_zoom());
        assert_eq!(
            app.event_handler() as *const () as usize,
            shortcuts::from_event as *const () as usize
        );
        assert_eq!(
            drive(app.update(Message::CheckZoomFocus), None),
            TaskRun::default()
        );

        // Losing focus or Esc ends editing without a change.
        for end in [Message::ZoomFocused(false), Message::CancelZoomEdit] {
            let _ = send(&mut app, Message::EditZoom);
            let _ = send(&mut app, Message::ZoomInput("300".into()));
            let _ = send(&mut app, end);
            assert!(!app.editing_zoom());
            assert_eq!(app.pdf().unwrap().zoom(), Zoom::Scale(1.5));
        }
    }

    #[test]
    fn the_zoom_draft_does_not_outlive_its_zoom_or_document() {
        let (mut app, _) = pdf_app();
        let _ = send(
            &mut app,
            Message::PdfViewportResized(Size::new(800.0, 600.0)),
        );
        let edit = |app: &mut App| {
            let _ = send(app, Message::EditZoom);
            let _ = send(app, Message::ZoomInput("3".into()));
            assert!(app.editing_zoom());
        };

        // Fit width follows the window, and the draft goes with the old zoom.
        edit(&mut app);
        let _ = send(
            &mut app,
            Message::PdfViewportResized(Size::new(1000.0, 600.0)),
        );
        assert!(!app.editing_zoom());
        assert_eq!(app.pdf().unwrap().zoom(), Zoom::FitWidth);

        for zoom in [Message::ZoomIn, Message::ZoomOut, Message::ZoomFitWidth] {
            edit(&mut app);
            let _ = send(&mut app, zoom.clone());
            assert!(!app.editing_zoom(), "{zoom:?}");
        }

        edit(&mut app);
        let _ = send(&mut app, Message::CloseDocument);
        assert!(app.pdf().is_none());
        let _ = send(&mut app, Message::FileDropped("paper.pdf".into()));
        assert!(app.pdf().is_some());
        assert!(!app.editing_zoom());

        edit(&mut app);
        let _ = send(&mut app, Message::FilesDragged);
        let _ = send(&mut app, Message::FileDropped("other.pdf".into()));
        assert_eq!(app.pdf().unwrap().path(), Path::new("other.pdf"));
        assert!(!app.editing_zoom());
        // A late keystroke for the old field changes nothing.
        let _ = send(&mut app, Message::ZoomInput("4".into()));
        assert!(!app.editing_zoom());
    }

    #[test]
    fn zoom_cannot_be_typed_while_the_pdf_is_loading() {
        let (mut app, _task) = App::with_services(
            &options(false, Some(Path::new("paper.pdf"))),
            Arc::new(crate::test_support::FakePlatform::default()),
            Arc::new(FakeEngine::default()),
            None,
        );
        assert_eq!(
            drive(app.update(Message::EditZoom), None),
            TaskRun::default()
        );
        assert!(!app.editing_zoom());
    }

    #[test]
    fn pdfs_cannot_be_saved() {
        let (mut app, _) = pdf_app();
        assert_eq!(drive(app.update(Message::Save), None), TaskRun::default());
        assert_eq!(drive(app.update(Message::SaveAs), None), TaskRun::default());
        // Leaving a PDF never asks about unsaved changes.
        assert!(send(&mut app, Message::CloseRequested));
    }

    #[test]
    fn missing_file_shows_an_error_and_no_document() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.md");
        let (app, _) = app_with(&options(false, Some(&missing)));
        assert!(matches!(app.screen(), Screen::Empty));
        let error = app.error().expect("error message");
        assert!(error.starts_with("Could not open "), "{error}");
        assert!(error.ends_with("missing.md: file not found"), "{error}");
    }

    #[test]
    fn invalid_utf8_shows_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.md");
        fs::write(&path, b"\xff\xfe").unwrap();
        let (app, _) = app_with(&options(false, Some(&path)));
        assert!(app.error().unwrap().ends_with("not valid UTF-8 text"));
        assert!(app.markdown().is_none());
    }

    #[test]
    fn typing_updates_the_preview_and_marks_dirty() {
        let (mut app, _, _dir, _) = opened("");
        type_text(&mut app, "# Live\n\n**bold** text");

        let doc = app.markdown().unwrap();
        assert_eq!(doc.text(), "# Live\n\n**bold** text");
        assert_eq!(plain_text(doc.preview()), "Live\nbold text");
        assert!(app.is_dirty());
        assert_eq!(app.title(), "*doc.md - Mahku Docs");
    }

    #[test]
    fn open_edit_save_round_trips_byte_exact() {
        let original = "\u{feff}Title\r\nline two\rthree\n\n";
        let (mut app, _, _dir, path) = opened(original);

        // Edit at the very start: everything after it is preserved verbatim.
        let _ = send(&mut app, Message::Edit(Action::Move(Motion::DocumentStart)));
        type_text(&mut app, "> ");
        assert!(app.is_dirty());

        let _ = send(&mut app, Message::Save);
        assert!(!app.is_dirty(), "clean after save");
        assert_eq!(app.title(), "doc.md - Mahku Docs");
        assert_eq!(fs::read_to_string(&path).unwrap(), format!("> {original}"));

        // Saving an unedited document writes the file back unchanged.
        let (mut app, _, _dir, path) = opened(original);
        let _ = send(&mut app, Message::Save);
        assert_eq!(fs::read(&path).unwrap(), original.as_bytes());
    }

    #[test]
    fn save_failure_shows_an_error_and_stays_dirty() {
        let (mut app, _, dir, _) = opened("x");
        type_text(&mut app, "y");
        drop(dir); // the directory is gone, so writing fails

        let _ = send(&mut app, Message::Save);
        assert!(app.is_dirty());
        let error = app.error().unwrap();
        assert!(error.starts_with("Could not save "), "{error}");

        let _ = send(&mut app, Message::DismissError);
        assert!(app.error().is_none());
    }

    #[test]
    fn new_document_save_asks_for_a_path() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("fresh.md");
        let (mut app, platform) = app_with(&Options::default());

        let _ = send(&mut app, Message::New);
        assert_eq!(app.title(), "Untitled - Mahku Docs");
        type_text(&mut app, "hello\n");

        // Cancelling the dialog saves nothing.
        let _ = send(&mut app, Message::Save);
        assert!(app.is_dirty());
        assert_eq!(
            platform.requests(),
            vec![Request::PickSave {
                file_name: "Untitled.md".into(),
                directory: None
            }]
        );

        platform.answer_save(Some(&target));
        let _ = send(&mut app, Message::Save);
        assert!(!app.is_dirty());
        assert_eq!(app.markdown().unwrap().path(), Some(target.as_path()));
        assert_eq!(fs::read_to_string(&target).unwrap(), "hello\n");
        assert_eq!(app.title(), "fresh.md - Mahku Docs");
    }

    #[test]
    fn save_as_always_asks_and_switches_path() {
        let (mut app, platform, dir, path) = opened("same");
        let copy = dir.path().join("copy.md");
        platform.answer_save(Some(&copy));

        let _ = send(&mut app, Message::SaveAs);
        assert_eq!(
            platform.requests(),
            vec![Request::PickSave {
                file_name: "doc.md".into(),
                directory: Some(dir.path().to_owned())
            }]
        );
        assert_eq!(fs::read_to_string(&copy).unwrap(), "same");
        assert_eq!(fs::read_to_string(&path).unwrap(), "same");
        assert_eq!(app.markdown().unwrap().path(), Some(copy.as_path()));
    }

    #[test]
    fn save_without_a_markdown_document_does_nothing() {
        let (mut app, platform) = app_with(&Options::default());
        assert_eq!(drive(app.update(Message::Save), None), TaskRun::default());
        assert_eq!(drive(app.update(Message::SaveAs), None), TaskRun::default());
        assert_eq!(platform.requests(), vec![]);
    }

    #[test]
    fn stale_save_results_are_ignored() {
        let (mut app, _, _dir, path) = opened("a");
        let old = app.markdown().unwrap().id();
        let _ = send(&mut app, Message::New);
        type_text(&mut app, "new text");

        // A save that finished for the previous document leaves this one alone.
        let _ = send(
            &mut app,
            Message::Saved {
                doc: old,
                path: path.clone(),
                text: "a".into(),
                result: Ok(()),
            },
        );
        assert!(app.is_dirty());
        assert!(app.markdown().unwrap().path().is_none());

        // So does a save dialog that was answered for it.
        let run = drive(app.update(Message::SavePathPicked(old, Some(path))), None);
        assert_eq!(run, TaskRun::default());
    }

    #[test]
    fn open_dialog_loads_the_picked_file() {
        let (mut app, platform, dir, _) = opened("first");
        let second = write_file(dir.path(), "second.md", "# Second");
        platform.answer_open(Some(&second));

        let _ = send(&mut app, Message::Open);
        assert_eq!(platform.requests(), vec![Request::PickOpen]);
        assert_eq!(app.markdown().unwrap().text(), "# Second");
        assert!(!app.is_dirty());
    }

    #[test]
    fn open_dialog_can_pick_pdfs_and_cancel() {
        let (mut app, platform, _dir, _) = opened("first");
        let _ = send(&mut app, Message::Open);
        assert_eq!(
            app.markdown().unwrap().text(),
            "first",
            "cancel keeps the document"
        );

        platform.answer_open(Some(Path::new("/docs/paper.pdf")));
        let _ = send(&mut app, Message::Open);
        assert_eq!(app.pdf().unwrap().path(), Path::new("/docs/paper.pdf"));
    }

    #[test]
    fn failed_open_keeps_the_current_document() {
        let (mut app, platform, dir, _) = opened("keep me");
        platform.answer_open(Some(&dir.path().join("gone.md")));
        let _ = send(&mut app, Message::Open);
        assert_eq!(app.markdown().unwrap().text(), "keep me");
        assert!(app.error().unwrap().contains("file not found"));

        // A later successful open clears the error.
        let good = write_file(dir.path(), "good.md", "ok");
        platform.answer_open(Some(&good));
        let _ = send(&mut app, Message::Open);
        assert!(app.error().is_none());
    }

    #[test]
    fn clean_documents_are_replaced_without_asking() {
        let (mut app, _, _dir, _) = opened("clean");
        let _ = send(&mut app, Message::New);
        assert!(app.pending().is_none());
        assert_eq!(app.markdown().unwrap().text(), "");

        assert!(send(&mut app, Message::CloseRequested), "clean close exits");
    }

    #[test]
    fn unsaved_changes_are_guarded_for_new_open_and_close() {
        for (message, action) in [
            (Message::New, PendingAction::New),
            (Message::Open, PendingAction::Open),
            (Message::CloseRequested, PendingAction::Quit),
            (Message::CloseDocument, PendingAction::Close),
        ] {
            let (mut app, platform, _dir, _) = opened("text");
            type_text(&mut app, "!");

            let exited = send(&mut app, message);
            assert!(!exited);
            assert_eq!(app.pending(), Some(&action));
            assert!(
                platform.requests().is_empty(),
                "no dialog before confirming"
            );
            assert_eq!(app.markdown().unwrap().text(), "!text");

            let _ = send(&mut app, Message::CancelPending);
            assert!(app.pending().is_none());
            assert_eq!(app.markdown().unwrap().text(), "!text");
        }
    }

    #[test]
    fn dropped_files_open_like_open() {
        let dir = tempfile::tempdir().unwrap();
        let notes = write_file(dir.path(), "notes.md", "# Notes");
        let (mut app, platform) = app_with(&Options::default());

        let _ = send(&mut app, Message::FilesDragged);
        let _ = send(&mut app, Message::FileDropped(notes.clone()));
        let doc = app.markdown().expect("dropped Markdown opens");
        assert_eq!(doc.path(), Some(notes.as_path()));
        assert_eq!(doc.text(), "# Notes");
        assert!(platform.requests().is_empty(), "no dialog");

        // A clean document is replaced without asking, by any kind of file.
        let _ = send(&mut app, Message::FilesDragged);
        let _ = send(&mut app, Message::FileDropped("/docs/paper.pdf".into()));
        assert_eq!(app.pdf().unwrap().path(), Path::new("/docs/paper.pdf"));
        assert!(app.pending().is_none());
        let _ = send(&mut app, Message::FilesDragged);
        let _ = send(&mut app, Message::FileDropped("/docs/photo.png".into()));
        assert!(matches!(app.screen(), Screen::Other(_)));

        // A file that cannot be read keeps the current screen, like Open.
        let _ = send(&mut app, Message::FilesDragged);
        let _ = send(&mut app, Message::FileDropped(dir.path().join("gone.md")));
        assert!(matches!(app.screen(), Screen::Other(_)));
        assert!(app.error().unwrap().contains("file not found"));
    }

    #[test]
    fn only_the_first_file_of_a_drop_opens() {
        let dir = tempfile::tempdir().unwrap();
        let a = write_file(dir.path(), "a.md", "a");
        let b = write_file(dir.path(), "b.md", "b");
        let (mut app, _) = app_with(&Options::default());

        // Two files dragged in and dropped together.
        for _ in 0..2 {
            let _ = send(&mut app, Message::FilesDragged);
        }
        let _ = send(&mut app, Message::FileDropped(a.clone()));
        let run = drive(app.update(Message::FileDropped(b.clone())), None);
        assert_eq!(run, TaskRun::default(), "the second file is ignored");
        assert_eq!(app.markdown().unwrap().path(), Some(a.as_path()));

        // The next drag starts a new drop.
        let _ = send(&mut app, Message::FilesDragged);
        let _ = send(&mut app, Message::FileDropped(b.clone()));
        assert_eq!(app.markdown().unwrap().path(), Some(b.as_path()));

        // A drag that left the window without dropping also resets.
        let _ = send(&mut app, Message::FilesDragged);
        let _ = send(&mut app, Message::FileDropped(a.clone()));
        let _ = send(&mut app, Message::FilesDragged);
        let _ = send(&mut app, Message::FileDropped(b.clone()));
        assert_eq!(app.markdown().unwrap().path(), Some(b.as_path()));
    }

    #[test]
    fn dropping_on_unsaved_changes_asks_first() {
        let (mut app, platform, dir, path) = opened("text");
        let next = write_file(dir.path(), "next.md", "next");
        let other = write_file(dir.path(), "other.md", "other");
        type_text(&mut app, "!");

        let _ = send(&mut app, Message::FilesDragged);
        let _ = send(&mut app, Message::FileDropped(next.clone()));
        let _ = send(&mut app, Message::FileDropped(other));
        assert_eq!(
            app.pending(),
            Some(&PendingAction::OpenFile(next.clone())),
            "held for the prompt; the drop's second file is ignored"
        );
        assert_eq!(app.markdown().unwrap().text(), "!text");
        assert!(platform.requests().is_empty(), "no dialog");
        assert_eq!(
            view::prompt_text(&app, app.pending().unwrap()),
            "Save changes to doc.md before opening another file?"
        );

        // Cancel keeps everything.
        let _ = send(&mut app, Message::CancelPending);
        assert_eq!(app.markdown().unwrap().text(), "!text");

        // Discard opens the dropped file without saving.
        let _ = send(&mut app, Message::FilesDragged);
        let _ = send(&mut app, Message::FileDropped(next.clone()));
        let _ = send(&mut app, Message::DiscardAndContinue);
        assert_eq!(app.markdown().unwrap().text(), "next");
        assert_eq!(fs::read_to_string(&path).unwrap(), "text", "nothing saved");

        // Save writes first, then opens the dropped file.
        let (mut app, _, _dir, path) = opened("text");
        type_text(&mut app, "!");
        let _ = send(&mut app, Message::FilesDragged);
        let _ = send(&mut app, Message::FileDropped(next.clone()));
        let _ = send(&mut app, Message::SaveAndContinue);
        assert_eq!(fs::read_to_string(&path).unwrap(), "!text");
        assert_eq!(app.markdown().unwrap().path(), Some(next.as_path()));
        assert!(app.pending().is_none());
    }

    #[test]
    fn closing_returns_each_document_screen_to_the_empty_screen() {
        // Markdown.
        let (mut app, platform, _dir, _) = opened("clean");
        assert!(
            !send(&mut app, Message::CloseDocument),
            "closing is not quitting"
        );
        assert!(matches!(app.screen(), Screen::Empty));
        assert!(app.pending().is_none(), "a clean document closes at once");
        assert_eq!(app.title(), "Mahku Docs");
        assert_eq!(platform.requests(), vec![]);

        // PDF: released in the engine.
        let (mut app, engine) = pdf_app();
        let id = app.pdf().unwrap().id();
        assert!(!send(&mut app, Message::CloseDocument));
        assert!(matches!(app.screen(), Screen::Empty));
        assert_eq!(engine.closed(), vec![id]);

        // Unsupported file.
        let (mut app, _) = app_with(&options(false, Some(Path::new("photo.png"))));
        assert!(!send(&mut app, Message::CloseDocument));
        assert!(matches!(app.screen(), Screen::Empty));

        // From the empty screen, New and Open work as before.
        let _ = send(&mut app, Message::New);
        assert_eq!(app.title(), "Untitled - Mahku Docs");
        let _ = send(&mut app, Message::CloseDocument);
        let _ = send(&mut app, Message::OpenPathPicked(Some("next.pdf".into())));
        assert!(app.pdf().is_some());
    }

    #[test]
    fn closing_on_the_empty_screen_does_nothing() {
        let (mut app, platform) = app_with(&Options::default());
        let run = drive(app.update(Message::CloseDocument), None);
        assert_eq!(run, TaskRun::default());
        assert!(matches!(app.screen(), Screen::Empty));
        assert!(app.pending().is_none());
        assert_eq!(platform.requests(), vec![]);
    }

    #[test]
    fn closing_clears_the_error() {
        let (mut app, platform, dir, _) = opened("keep me");
        platform.answer_open(Some(&dir.path().join("gone.md")));
        let _ = send(&mut app, Message::Open);
        assert!(app.error().is_some());
        let _ = send(&mut app, Message::CloseDocument);
        assert!(app.error().is_none());
        assert!(matches!(app.screen(), Screen::Empty));
    }

    #[test]
    fn closing_unsaved_changes_asks_first() {
        let (mut app, platform, _dir, path) = opened("text");
        type_text(&mut app, "!");

        // Cancel keeps the document and its edits.
        assert!(!send(&mut app, Message::CloseDocument));
        assert_eq!(app.pending(), Some(&PendingAction::Close));
        assert_eq!(
            view::prompt_text(&app, app.pending().unwrap()),
            "Save changes to doc.md before closing it?"
        );
        let _ = send(&mut app, Message::CancelPending);
        assert!(app.pending().is_none());
        assert_eq!(app.markdown().unwrap().text(), "!text");
        assert!(app.is_dirty());

        // Esc cancels too.
        let _ = send(&mut app, Message::CloseDocument);
        let _ = send(&mut app, Message::ExitFullscreen);
        assert!(app.pending().is_none());
        assert_eq!(app.markdown().unwrap().text(), "!text");

        // Discard closes without saving.
        let _ = send(&mut app, Message::CloseDocument);
        assert!(!send(&mut app, Message::DiscardAndContinue));
        assert!(matches!(app.screen(), Screen::Empty));
        assert_eq!(fs::read_to_string(&path).unwrap(), "text", "nothing saved");
        assert_eq!(platform.requests(), vec![]);

        // Save writes first, then closes.
        let (mut app, _, _dir, path) = opened("text");
        type_text(&mut app, "!");
        let _ = send(&mut app, Message::CloseDocument);
        assert!(!send(&mut app, Message::SaveAndContinue));
        assert_eq!(fs::read_to_string(&path).unwrap(), "!text");
        assert!(matches!(app.screen(), Screen::Empty));
        assert!(app.pending().is_none());
    }

    #[test]
    fn closing_an_untitled_draft_keeps_it_if_the_save_dialog_is_cancelled() {
        let (mut app, platform) = app_with(&Options::default());
        let _ = send(&mut app, Message::New);
        type_text(&mut app, "draft");
        let _ = send(&mut app, Message::CloseDocument);
        let _ = send(&mut app, Message::SaveAndContinue);
        assert_eq!(platform.requests().len(), 1, "asked for a path");
        assert_eq!(app.markdown().unwrap().text(), "draft");
        assert!(app.pending().is_none());

        // With a path, it saves and closes.
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("draft.md");
        platform.answer_save(Some(&target));
        let _ = send(&mut app, Message::CloseDocument);
        let _ = send(&mut app, Message::SaveAndContinue);
        assert_eq!(fs::read_to_string(&target).unwrap(), "draft");
        assert!(matches!(app.screen(), Screen::Empty));
    }

    #[test]
    fn stale_pdf_results_after_closing_are_ignored() {
        let (mut app, engine) = pdf_app();
        let old = app.pdf().unwrap().id();
        let generation = app.pdf().unwrap().generation();
        let _ = send(&mut app, Message::CloseDocument);
        assert_eq!(engine.closed(), vec![old]);

        // Opened after closing: released again, the screen stays empty.
        let pages = vec![PageSize::new(100.0, 100.0)];
        let run = drive(app.update(Message::PdfOpened(old, Ok(pages))), None);
        assert_eq!(run, TaskRun::default());
        assert_eq!(engine.closed(), vec![old, old]);
        let image = PageImage::from_rgba(RgbaPage {
            width: 1,
            height: 1,
            pixels: vec![0; 4],
        });
        let message = Message::PdfPageRendered {
            doc: old,
            page: 0,
            generation,
            result: Ok(image),
        };
        assert_eq!(drive(app.update(message), None), TaskRun::default());
        assert!(matches!(app.screen(), Screen::Empty));
    }

    #[test]
    fn escape_cancels_the_prompt_instead_of_leaving_fullscreen() {
        let (mut app, _, _dir, _) = opened("text");
        type_text(&mut app, "!");
        let _ = send(&mut app, Message::New);

        let run = drive(app.update(Message::ExitFullscreen), None);
        assert_eq!(run, TaskRun::default());
        assert!(app.pending().is_none());
    }

    #[test]
    fn discarding_runs_the_pending_action() {
        let (mut app, _, _dir, path) = opened("text");
        type_text(&mut app, "!");
        let _ = send(&mut app, Message::New);
        let _ = send(&mut app, Message::DiscardAndContinue);
        assert_eq!(app.markdown().unwrap().text(), "");
        assert_eq!(fs::read_to_string(&path).unwrap(), "text", "nothing saved");

        let (mut app, _, _dir, _) = opened("text");
        type_text(&mut app, "!");
        let _ = send(&mut app, Message::CloseRequested);
        assert!(
            send(&mut app, Message::DiscardAndContinue),
            "discard then quit"
        );
    }

    #[test]
    fn saving_from_the_prompt_saves_then_continues() {
        let (mut app, platform, dir, path) = opened("text");
        let next = write_file(dir.path(), "next.md", "next");
        platform.answer_open(Some(&next));
        type_text(&mut app, "!");

        let _ = send(&mut app, Message::Open);
        let _ = send(&mut app, Message::SaveAndContinue);
        assert_eq!(fs::read_to_string(&path).unwrap(), "!text");
        assert_eq!(app.markdown().unwrap().text(), "next");
        assert!(app.pending().is_none());

        let (mut app, _, _dir, path) = opened("text");
        type_text(&mut app, "!");
        let _ = send(&mut app, Message::CloseRequested);
        assert!(send(&mut app, Message::SaveAndContinue), "save then quit");
        assert_eq!(fs::read_to_string(&path).unwrap(), "!text");
    }

    #[test]
    fn cancelling_the_save_dialog_from_the_prompt_abandons_the_action() {
        let (mut app, platform) = app_with(&Options::default());
        let _ = send(&mut app, Message::New);
        type_text(&mut app, "draft");
        let _ = send(&mut app, Message::CloseRequested);

        // No path chosen: nothing saved, no exit, document still there.
        assert!(!send(&mut app, Message::SaveAndContinue));
        assert!(app.is_dirty());
        assert!(app.pending().is_none());
        assert_eq!(platform.requests().len(), 1);

        // A later plain save does not resume the abandoned close.
        let dir = tempfile::tempdir().unwrap();
        platform.answer_save(Some(&dir.path().join("draft.md")));
        assert!(!send(&mut app, Message::Save));
        assert!(!app.is_dirty());
    }

    #[test]
    fn failed_save_from_the_prompt_abandons_the_action() {
        let (mut app, _, dir, _) = opened("text");
        type_text(&mut app, "!");
        drop(dir);
        let _ = send(&mut app, Message::CloseRequested);
        assert!(!send(&mut app, Message::SaveAndContinue));
        assert!(app.error().is_some());
        assert!(app.is_dirty());
    }

    #[test]
    fn prompt_choices_without_a_pending_action_do_nothing() {
        let (mut app, _) = app_with(&Options::default());
        for message in [Message::SaveAndContinue, Message::DiscardAndContinue] {
            assert_eq!(drive(app.update(message), None), TaskRun::default());
        }
    }

    #[test]
    fn view_modes_cycle_and_can_be_set() {
        let (mut app, _) = app_with(&Options::default());
        let mut seen = vec![app.view_mode()];
        for _ in 0..3 {
            let _ = send(&mut app, Message::CycleViewMode);
            seen.push(app.view_mode());
        }
        assert_eq!(
            seen,
            vec![
                ViewMode::Split,
                ViewMode::Editor,
                ViewMode::Preview,
                ViewMode::Split
            ]
        );

        let _ = send(&mut app, Message::SetViewMode(ViewMode::Preview));
        assert_eq!(app.view_mode(), ViewMode::Preview);
        assert_eq!(
            ViewMode::ALL.map(ViewMode::label),
            ["Split", "Editor", "Preview"]
        );
    }

    #[test]
    fn dragging_the_divider_resizes_the_split() {
        let (mut app, _) = app_with(&Options::default());
        let pane_grid::Node::Split { id, .. } = *app.panes().layout() else {
            panic!("split layout expected");
        };
        let _ = send(&mut app, Message::PaneResized(id, 0.3));
        assert!((app.split_ratio() - 0.3).abs() < f32::EPSILON);
    }

    #[test]
    fn links_open_through_the_platform() {
        let (mut app, platform, dir, _) = opened("[x](https://iced.rs)");
        let _ = send(&mut app, Message::LinkClicked("https://iced.rs".into()));
        let _ = send(&mut app, Message::LinkClicked("other.md".into()));
        let _ = send(&mut app, Message::LinkClicked("#anchor".into()));
        let _ = send(&mut app, Message::LinkClicked("my%20notes.md#top".into()));
        assert_eq!(
            platform.requests(),
            vec![
                Request::Open("https://iced.rs".into()),
                Request::Open(dir.path().join("other.md").display().to_string()),
                Request::Open(dir.path().join("my notes.md").display().to_string()),
            ]
        );
        assert!(app.error().is_none());

        platform.fail_links("no browser");
        let _ = send(&mut app, Message::LinkClicked("https://iced.rs".into()));
        assert_eq!(
            app.error(),
            Some("Could not open https://iced.rs: no browser")
        );
    }

    #[test]
    fn edits_without_a_markdown_document_are_ignored() {
        let (mut app, _) = app_with(&Options::default());
        let _ = send(&mut app, Message::Edit(Action::Edit(Edit::Insert('x'))));
        assert!(matches!(app.screen(), Screen::Empty));
    }

    #[test]
    fn opening_or_creating_a_document_focuses_the_editor() {
        let (mut app, _) = app_with(&Options::default());
        assert_eq!(drive(app.update(Message::New), None).widget_operations, 1);
        let run = drive(
            app.update(Message::Loaded("a.md".into(), Ok("x".into()))),
            None,
        );
        assert_eq!(run.widget_operations, 1);
        let run = drive(
            app.update(Message::Loaded("b.md".into(), Err(FileError::NotFound))),
            None,
        );
        assert_eq!(run.widget_operations, 0);
    }

    #[test]
    fn pending_action_descriptions() {
        assert_eq!(PendingAction::New.description(), "starting a new document");
        assert_eq!(PendingAction::Open.description(), "opening another file");
        assert_eq!(PendingAction::Quit.description(), "closing");
        assert_eq!(PendingAction::Close.description(), "closing it");
        assert_eq!(
            PendingAction::Restore.description(),
            "restoring the document from your last session"
        );
    }

    #[test]
    fn toggle_fullscreen_returns_a_window_task_and_leaves_state_alone() {
        let (mut app, _) = app_with(&Options::default());
        let window = FakeWindow::new(Mode::Windowed);

        let run = drive(app.update(Message::ToggleFullscreen), Some(&window));

        assert!(
            !app.is_fullscreen(),
            "state changes only when the mode is applied"
        );
        assert_eq!(run.set_modes, vec![(window.id, Mode::Fullscreen)]);
        for message in run.messages {
            let _ = app.update(message);
        }
        assert!(app.is_fullscreen());
    }

    #[test]
    fn exit_fullscreen_round_trip() {
        let (mut app, _) = app_with(&options(true, None));
        let window = FakeWindow::new(Mode::Fullscreen);

        let run = drive(app.update(Message::ExitFullscreen), Some(&window));

        assert_eq!(run.set_modes, vec![(window.id, Mode::Windowed)]);
        for message in run.messages {
            let _ = app.update(message);
        }
        assert!(!app.is_fullscreen());
    }

    #[test]
    fn window_mode_changed_updates_state_without_further_work() {
        let (mut app, _) = app_with(&Options::default());

        let run = drive(
            app.update(Message::WindowModeChanged(Mode::Fullscreen)),
            None,
        );
        assert!(app.is_fullscreen());
        assert_eq!(run, TaskRun::default());

        let _ = app.update(Message::WindowModeChanged(Mode::Hidden));
        assert!(!app.is_fullscreen());
    }

    #[test]
    fn subscription_and_view_build() {
        let (mut app, _) = app_with(&Options::default());
        let _subscription = app.subscription();
        drop(app.view());
        assert!(!settle(&mut app, Task::none()));
    }

    /// Hot exit: the unsaved document survives closing and restarting.
    mod hot_exit {
        use super::*;
        use crate::session::{IDLE_TICKS, SESSION_FILE};
        use crate::test_support::app_with_state;

        fn session_file(dir: &Path) -> PathBuf {
            dir.join(SESSION_FILE)
        }

        /// Lets the write debounce run out.
        fn pause(app: &mut App) {
            for _ in 0..IDLE_TICKS {
                let _ = send(app, Message::SessionTick);
            }
        }

        /// Starts the app with no file, keeping its session in `state`.
        fn start(state: &Path) -> App {
            app_with_state(&Options::default(), state).0
        }

        fn start_with(state: &Path, file: &Path) -> (App, Arc<crate::test_support::FakePlatform>) {
            app_with_state(&options(false, Some(file)), state)
        }

        #[test]
        fn an_untitled_document_survives_closing_and_restarting() {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            assert!(matches!(app.screen(), Screen::Empty));
            assert!(app.keeps_unsaved_work());
            assert!(app.notice().is_none());

            let _ = send(&mut app, Message::New);
            type_text(&mut app, "draft\n# two");
            assert!(
                !session_file(state.path()).exists(),
                "debounced, not per key"
            );

            // Closing does not ask; it keeps the buffer, then exits.
            assert!(send(&mut app, Message::CloseRequested), "exits");
            assert!(app.pending().is_none());
            assert!(session_file(state.path()).exists());
            drop(app);

            let app = start(state.path());
            let doc = app.markdown().expect("restored");
            assert_eq!(doc.text(), "draft\n# two");
            assert!(doc.path().is_none(), "still untitled");
            assert!(app.is_dirty());
            assert_eq!(app.title(), "*Untitled - Mahku Docs");
            assert!(app.disk_conflict().is_none());
            assert!(app.parked().is_none());
        }

        #[test]
        fn unsaved_edits_to_a_file_survive_byte_exact() {
            let state = tempfile::tempdir().unwrap();
            let docs = tempfile::tempdir().unwrap();
            let original = "\u{feff}Title\r\nline two\rthree\n\n";
            let path = write_file(docs.path(), "doc.md", original);

            let (mut app, _) = start_with(state.path(), &path);
            assert_eq!(app.markdown().unwrap().text(), original);
            let _ = send(&mut app, Message::Edit(Action::Move(Motion::DocumentStart)));
            type_text(&mut app, "> ");
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                original,
                "file untouched"
            );

            // No arguments: the file reopens with the edits.
            let mut app = start(state.path());
            let doc = app.markdown().expect("restored");
            assert_eq!(doc.text(), format!("> {original}"));
            assert_eq!(doc.path(), Some(path.as_path()));
            assert!(app.is_dirty());
            assert_eq!(app.title(), "*doc.md - Mahku Docs");
            assert!(app.disk_conflict().is_none());

            // The same file on the command line restores the edits too.
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            let (app, _) = start_with(state.path(), &path);
            assert_eq!(app.markdown().unwrap().text(), format!("> {original}"));
            assert!(app.parked().is_none());
        }

        #[test]
        fn edits_are_written_after_a_pause_so_a_kill_keeps_them() {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            let _ = send(&mut app, Message::New);
            type_text(&mut app, "abc");
            for _ in 1..IDLE_TICKS {
                let _ = send(&mut app, Message::SessionTick);
            }
            assert!(!session_file(state.path()).exists());
            let _ = send(&mut app, Message::SessionTick);
            assert_eq!(stored_text(state.path()), "abc");

            // Killed: no close path at all.
            drop(app);
            let app = start(state.path());
            assert_eq!(app.markdown().unwrap().text(), "abc");
        }

        /// The stored text, read directly (the app holds the lock).
        fn stored_text(state: &Path) -> String {
            let bytes = fs::read(session_file(state)).unwrap();
            let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            json["document"]["text"].as_str().unwrap().to_owned()
        }

        #[cfg(unix)]
        #[test]
        fn the_session_is_private() {
            use std::os::unix::fs::PermissionsExt;
            let parent = tempfile::tempdir().unwrap();
            let state = parent.path().join("mahku-docs");
            let mut app = start(&state);
            let _ = send(&mut app, Message::New);
            type_text(&mut app, "secret");
            assert!(send(&mut app, Message::CloseRequested));
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&state), 0o700);
            assert_eq!(mode(&session_file(&state)), 0o600);
        }

        #[test]
        fn saving_removes_the_stored_buffer() {
            let state = tempfile::tempdir().unwrap();
            let docs = tempfile::tempdir().unwrap();
            let (mut app, platform) = app_with_state(&Options::default(), state.path());
            let _ = send(&mut app, Message::New);
            type_text(&mut app, "keep me");
            pause(&mut app);
            assert!(session_file(state.path()).exists());

            let target = docs.path().join("kept.md");
            platform.answer_save(Some(&target));
            let _ = send(&mut app, Message::Save);
            assert!(!app.is_dirty());
            assert!(!session_file(state.path()).exists(), "removed right away");

            // A clean document is not restored.
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            assert!(matches!(start(state.path()).screen(), Screen::Empty));
        }

        #[test]
        fn discarding_removes_the_stored_buffer() {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            let _ = send(&mut app, Message::New);
            type_text(&mut app, "throw away");
            pause(&mut app);
            assert!(session_file(state.path()).exists());

            // New still asks: this is a single-document app.
            let _ = send(&mut app, Message::New);
            assert_eq!(app.pending(), Some(&PendingAction::New));
            let _ = send(&mut app, Message::DiscardAndContinue);
            assert_eq!(app.markdown().unwrap().text(), "");
            assert!(!session_file(state.path()).exists());
        }

        #[test]
        fn dropping_a_file_follows_the_hot_exit_rules() {
            let (state, docs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let dropped = write_file(docs.path(), "dropped.md", "dropped");
            let mut app = start(state.path());
            let _ = send(&mut app, Message::New);
            type_text(&mut app, "draft");
            pause(&mut app);
            assert!(session_file(state.path()).exists());

            // Dropping still asks (single-document app), and the kept draft
            // stays until the user decides.
            let _ = send(&mut app, Message::FilesDragged);
            let _ = send(&mut app, Message::FileDropped(dropped.clone()));
            assert_eq!(
                app.pending(),
                Some(&PendingAction::OpenFile(dropped.clone()))
            );
            assert_eq!(stored_text(state.path()), "draft");

            // Discarding removes the kept draft; the clean file keeps nothing.
            let _ = send(&mut app, Message::DiscardAndContinue);
            assert_eq!(app.markdown().unwrap().path(), Some(dropped.as_path()));
            assert!(!session_file(state.path()).exists());

            // Edits to the dropped file are kept on close and restored with it.
            type_text(&mut app, "> ");
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            let app = start(state.path());
            let doc = app.markdown().unwrap();
            assert_eq!(doc.path(), Some(dropped.as_path()));
            assert_eq!(doc.text(), "> dropped");
        }

        #[test]
        fn undoing_every_edit_removes_the_stored_buffer() {
            let (state, docs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let path = write_file(docs.path(), "a.md", "abc");
            let (mut app, _) = start_with(state.path(), &path);
            type_text(&mut app, "x");
            pause(&mut app);
            assert!(session_file(state.path()).exists());

            let _ = send(&mut app, Message::Edit(Action::Edit(Edit::Backspace)));
            assert!(!app.is_dirty());
            pause(&mut app);
            assert!(!session_file(state.path()).exists());
        }

        #[test]
        fn an_empty_untitled_document_stores_nothing() {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            let _ = send(&mut app, Message::New);
            // Moving around and switching panes in a clean document stores nothing.
            let _ = send(&mut app, Message::Edit(Action::Move(Motion::DocumentEnd)));
            let _ = send(&mut app, Message::CycleViewMode);
            assert!(send(&mut app, Message::CloseRequested));
            assert!(!session_file(state.path()).exists());
            drop(app);
            assert!(matches!(start(state.path()).screen(), Screen::Empty));
        }

        #[test]
        fn view_mode_and_cursor_are_restored() {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            let _ = send(&mut app, Message::New);
            type_text(&mut app, "one\ntwo");
            let _ = send(&mut app, Message::Edit(Action::Move(Motion::Up)));
            let cursor = app.markdown().unwrap().cursor();
            assert_eq!(cursor.0, 0);
            let _ = send(&mut app, Message::SetViewMode(ViewMode::Editor));
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);

            let app = start(state.path());
            assert_eq!(app.view_mode(), ViewMode::Editor);
            assert_eq!(app.markdown().unwrap().cursor(), cursor);
        }

        #[test]
        fn closing_waits_for_the_write_in_flight() {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            let _ = send(&mut app, Message::New);
            type_text(&mut app, "first");

            // The debounce runs out: a write starts but has not finished.
            for _ in 1..IDLE_TICKS {
                let _ = send(&mut app, Message::SessionTick);
            }
            let first_write = app.update(Message::SessionTick);
            assert_eq!(first_write.units(), 1);

            // More typing while it runs does not start a second write...
            type_text(&mut app, "!");
            for _ in 0..IDLE_TICKS {
                let run = drive(app.update(Message::SessionTick), None);
                assert_eq!(run, TaskRun::default());
            }
            // ...nor does closing exit yet.
            let run = drive(app.update(Message::CloseRequested), None);
            assert!(!run.exited);

            // The first write finishes; the final write follows, then exit.
            let run = drive(first_write, None);
            let mut exited = false;
            for message in run.messages {
                exited |= send(&mut app, message);
            }
            assert!(exited);
            assert_eq!(stored_text(state.path()), "first!");
        }

        #[test]
        fn a_closed_document_is_not_restored() {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            let _ = send(&mut app, Message::New);
            type_text(&mut app, "draft");
            pause(&mut app);
            assert_eq!(stored_text(state.path()), "draft");

            // Cancel keeps the kept copy too.
            let _ = send(&mut app, Message::CloseDocument);
            let _ = send(&mut app, Message::CancelPending);
            assert_eq!(stored_text(state.path()), "draft");

            // Discard closes and removes the kept copy right away.
            let _ = send(&mut app, Message::CloseDocument);
            let _ = send(&mut app, Message::DiscardAndContinue);
            assert!(matches!(app.screen(), Screen::Empty));
            assert!(!session_file(state.path()).exists());
            assert!(app.keeps_unsaved_work());

            // Closing the window still exits; the next start is empty.
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            let app = start(state.path());
            assert!(matches!(app.screen(), Screen::Empty));
            assert!(app.parked().is_none());
        }

        #[test]
        fn a_restored_document_that_is_closed_stays_closed() {
            let (state, docs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let path = write_file(docs.path(), "doc.md", "base");
            let (mut app, _) = start_with(state.path(), &path);
            type_text(&mut app, "mine ");
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);

            // Restored with its edits; saved from the close prompt.
            let mut app = start(state.path());
            assert_eq!(app.markdown().unwrap().text(), "mine base");
            let _ = send(&mut app, Message::CloseDocument);
            let _ = send(&mut app, Message::SaveAndContinue);
            assert!(matches!(app.screen(), Screen::Empty));
            assert_eq!(fs::read_to_string(&path).unwrap(), "mine base");
            assert!(!session_file(state.path()).exists());
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            assert!(matches!(start(state.path()).screen(), Screen::Empty));

            // A clean file or a PDF that is closed is not reopened either.
            for file in [path.as_path(), Path::new("paper.pdf")] {
                let (mut app, _) = start_with(state.path(), file);
                assert!(!matches!(app.screen(), Screen::Empty));
                let _ = send(&mut app, Message::CloseDocument);
                assert!(send(&mut app, Message::CloseRequested));
                drop(app);
                assert!(matches!(start(state.path()).screen(), Screen::Empty));
            }
        }

        #[test]
        fn closing_during_the_write_debounce_writes_nothing_late() {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            let _ = send(&mut app, Message::New);
            type_text(&mut app, "draft");
            // Typed, the debounce has not run out: nothing written yet.
            let _ = send(&mut app, Message::CloseDocument);
            let _ = send(&mut app, Message::DiscardAndContinue);
            pause(&mut app);
            assert!(!session_file(state.path()).exists());
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            assert!(matches!(start(state.path()).screen(), Screen::Empty));
        }

        #[test]
        fn a_write_in_flight_when_closing_cannot_bring_the_document_back() {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            let _ = send(&mut app, Message::New);
            type_text(&mut app, "draft");

            // The debounce runs out: a write of "draft" starts but has not run.
            for _ in 1..IDLE_TICKS {
                let _ = send(&mut app, Message::SessionTick);
            }
            let late_write = app.update(Message::SessionTick);
            assert_eq!(late_write.units(), 1);

            // Close and discard while it is in flight: no second write yet,
            // and closing the window waits for both.
            let _ = send(&mut app, Message::CloseDocument);
            let run = drive(app.update(Message::DiscardAndContinue), None);
            assert_eq!(run, TaskRun::default());
            assert!(matches!(app.screen(), Screen::Empty));
            let run = drive(app.update(Message::CloseRequested), None);
            assert!(!run.exited);

            // The late write lands, then the empty session replaces it, then
            // the app exits.
            let run = drive(late_write, None);
            assert!(session_file(state.path()).exists(), "the late write landed");
            let mut exited = false;
            for message in run.messages {
                exited |= send(&mut app, message);
            }
            assert!(exited);
            assert!(!session_file(state.path()).exists());
            drop(app);
            assert!(matches!(start(state.path()).screen(), Screen::Empty));
        }

        #[test]
        fn closing_the_open_document_keeps_the_parked_one() {
            let state = state_with_untitled();
            let docs = tempfile::tempdir().unwrap();
            let other = write_file(docs.path(), "other.md", "other");
            let before = fs::read(session_file(state.path())).unwrap();

            // A dirty open document: discarded from the close prompt.
            let (mut app, _) = start_with(state.path(), &other);
            type_text(&mut app, "edit ");
            let _ = send(&mut app, Message::CloseDocument);
            assert_eq!(app.pending(), Some(&PendingAction::Close));
            let _ = send(&mut app, Message::DiscardAndContinue);
            assert!(matches!(app.screen(), Screen::Empty));
            assert_eq!(fs::read_to_string(&other).unwrap(), "other");

            // The parked document is untouched and its bar stays.
            assert_eq!(app.parked().unwrap().text, "parked text");
            pause(&mut app);
            assert_eq!(fs::read(session_file(state.path())).unwrap(), before);

            // Closing the window leaves it for the next start.
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            assert_eq!(fs::read(session_file(state.path())).unwrap(), before);
            let app = start(state.path());
            assert_eq!(app.markdown().unwrap().text(), "parked text");
            drop(app);

            // From the empty screen it can still be restored...
            let (mut app, _) = start_with(state.path(), &other);
            let _ = send(&mut app, Message::CloseDocument);
            let _ = send(&mut app, Message::RestoreParked);
            assert!(app.pending().is_none(), "nothing to save first");
            assert_eq!(app.markdown().unwrap().text(), "parked text");
            assert!(app.parked().is_none());
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);

            // ...or discarded, which leaves nothing to restore.
            let (mut app, _) = start_with(state.path(), &other);
            assert!(app.parked().is_some());
            let _ = send(&mut app, Message::CloseDocument);
            let _ = send(&mut app, Message::DiscardParked);
            assert!(!session_file(state.path()).exists());
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            assert!(matches!(start(state.path()).screen(), Screen::Empty));
        }

        #[test]
        fn results_of_unknown_writes_are_ignored() {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            let unknown = Message::SessionWritten {
                seq: 99,
                result: Err("old".into()),
            };
            assert_eq!(drive(app.update(unknown), None), TaskRun::default());
            assert!(app.error().is_none());
        }

        #[test]
        fn a_file_changed_on_disk_asks_which_version_to_keep() {
            let (state, docs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let path = write_file(docs.path(), "doc.md", "base");
            let (mut app, _) = start_with(state.path(), &path);
            type_text(&mut app, "mine ");
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            fs::write(&path, "theirs").unwrap();

            // Unresolved, the conflict comes back after another restart.
            for _ in 0..2 {
                let mut app = start(state.path());
                assert_eq!(app.disk_conflict(), Some(&Conflict::Changed));
                assert_eq!(app.markdown().unwrap().text(), "mine base");
                assert!(app.is_dirty());
                assert!(send(&mut app, Message::CloseRequested));
            }

            // Load the version on disk: clean, buffer gone.
            let mut app = start(state.path());
            let _ = send(&mut app, Message::LoadDiskVersion);
            assert_eq!(app.markdown().unwrap().text(), "theirs");
            assert!(!app.is_dirty());
            assert!(app.disk_conflict().is_none());
            assert!(!session_file(state.path()).exists());
        }

        #[test]
        fn keeping_my_edits_settles_the_conflict() {
            let (state, docs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let path = write_file(docs.path(), "doc.md", "base");
            let (mut app, _) = start_with(state.path(), &path);
            type_text(&mut app, "mine ");
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            fs::write(&path, "theirs").unwrap();

            let mut app = start(state.path());
            let _ = send(&mut app, Message::KeepMyEdits);
            assert!(app.disk_conflict().is_none());
            assert!(app.is_dirty(), "the edits differ from the file");
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);

            let app = start(state.path());
            assert!(app.disk_conflict().is_none(), "decided");
            assert_eq!(app.markdown().unwrap().text(), "mine base");
        }

        #[test]
        fn a_vanished_file_keeps_the_edits_and_says_so() {
            let (state, docs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
            let path = write_file(docs.path(), "doc.md", "");
            let (mut app, _) = start_with(state.path(), &path);
            type_text(&mut app, "x");
            let _ = send(&mut app, Message::Edit(Action::Edit(Edit::Backspace)));
            type_text(&mut app, "y");
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            fs::remove_file(&path).unwrap();

            let mut app = start(state.path());
            assert_eq!(app.disk_conflict(), Some(&Conflict::Missing));
            assert_eq!(app.markdown().unwrap().text(), "y");
            // Nothing to load from disk.
            let _ = send(&mut app, Message::LoadDiskVersion);
            assert!(app.error().unwrap().contains("file not found"));
            assert_eq!(app.markdown().unwrap().text(), "y");

            let _ = send(&mut app, Message::KeepMyEdits);
            assert!(app.disk_conflict().is_none());
            // Saving creates the file again.
            let _ = send(&mut app, Message::Save);
            assert_eq!(fs::read_to_string(&path).unwrap(), "y");
            assert!(!session_file(state.path()).exists());
        }

        #[test]
        fn conflict_choices_without_a_conflict_do_nothing() {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            for message in [
                Message::KeepMyEdits,
                Message::LoadDiskVersion,
                Message::RestoreParked,
                Message::DiscardParked,
                Message::ParkedChecked(Box::new(Restorable::check(StoredDoc {
                    path: None,
                    text: "x".into(),
                    baseline: Baseline::Absent,
                    view_mode: ViewMode::Split,
                    cursor: (0, 0),
                }))),
            ] {
                assert_eq!(drive(app.update(message), None), TaskRun::default());
            }
            assert!(matches!(app.screen(), Screen::Empty));
            // Restore with nothing parked (the bar went away meanwhile).
            assert_eq!(
                drive(app.run(PendingAction::Restore), None),
                TaskRun::default()
            );
        }

        /// A state dir holding an unsaved untitled "parked text".
        fn state_with_untitled() -> tempfile::TempDir {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            let _ = send(&mut app, Message::New);
            type_text(&mut app, "parked text");
            assert!(send(&mut app, Message::CloseRequested));
            state
        }

        #[test]
        fn another_file_on_the_command_line_parks_the_stored_document() {
            let state = state_with_untitled();
            let docs = tempfile::tempdir().unwrap();
            let other = write_file(docs.path(), "other.md", "other");
            let before = fs::read(session_file(state.path())).unwrap();

            let (mut app, platform) = start_with(state.path(), &other);
            assert_eq!(app.markdown().unwrap().text(), "other");
            assert_eq!(app.parked().unwrap().text, "parked text");
            assert!(!app.keeps_unsaved_work());

            // The open document does not touch the stored one...
            type_text(&mut app, "edit ");
            pause(&mut app);
            assert_eq!(fs::read(session_file(state.path())).unwrap(), before);
            // ...so closing asks instead of keeping it.
            assert!(!send(&mut app, Message::CloseRequested));
            assert_eq!(app.pending(), Some(&PendingAction::Quit));
            let _ = send(&mut app, Message::CancelPending);

            // Restoring asks about the open document first.
            let _ = send(&mut app, Message::RestoreParked);
            assert_eq!(app.pending(), Some(&PendingAction::Restore));
            let _ = send(&mut app, Message::SaveAndContinue);
            assert_eq!(fs::read_to_string(&other).unwrap(), "edit other");
            assert_eq!(app.markdown().unwrap().text(), "parked text");
            assert!(app.markdown().unwrap().path().is_none());
            assert!(app.is_dirty());
            assert!(app.parked().is_none());
            assert!(app.keeps_unsaved_work());
            assert!(platform.requests().is_empty(), "no dialog");
        }

        #[test]
        fn a_parked_document_can_be_discarded() {
            let state = state_with_untitled();
            let docs = tempfile::tempdir().unwrap();
            let other = write_file(docs.path(), "other.md", "other");
            let (mut app, _) = start_with(state.path(), &other);

            let _ = send(&mut app, Message::DiscardParked);
            assert!(app.parked().is_none());
            assert!(!session_file(state.path()).exists());
            assert!(app.keeps_unsaved_work());

            // From now on the open document is kept.
            type_text(&mut app, "now kept ");
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            assert_eq!(
                start(state.path()).markdown().unwrap().text(),
                "now kept other"
            );
        }

        #[test]
        fn a_clean_document_closes_and_leaves_the_parked_one_for_next_time() {
            let state = state_with_untitled();
            let (mut app, _) = start_with(state.path(), Path::new("paper.pdf"));
            assert!(app.pdf().is_some(), "PDFs open right away");
            assert!(app.parked().is_some());
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            assert_eq!(
                start(state.path()).markdown().unwrap().text(),
                "parked text"
            );
        }

        #[test]
        fn a_document_started_before_the_session_loaded_parks_it() {
            let state = state_with_untitled();
            let (mut app, task) = App::with_services(
                &Options::default(),
                Arc::new(crate::test_support::FakePlatform::default()),
                Arc::new(FakeEngine::default()),
                Some(state.path().to_owned()),
            );
            let _ = send(&mut app, Message::New);
            settle(&mut app, task);
            assert_eq!(app.markdown().unwrap().text(), "");
            assert_eq!(app.parked().unwrap().text, "parked text");
            drop(app);

            // Even the stored edits of the command-line file do not replace
            // text typed in the meantime, and the file does not either.
            let docs = tempfile::tempdir().unwrap();
            let path = write_file(docs.path(), "doc.md", "base");
            let (mut app, _) = start_with(state.path(), &path);
            let _ = send(&mut app, Message::DiscardParked);
            type_text(&mut app, "edits ");
            assert!(send(&mut app, Message::CloseRequested));
            drop(app);
            let (mut app, task) = App::with_services(
                &options(false, Some(&path)),
                Arc::new(crate::test_support::FakePlatform::default()),
                Arc::new(FakeEngine::default()),
                Some(state.path().to_owned()),
            );
            let _ = send(&mut app, Message::New);
            type_text(&mut app, "typed");
            settle(&mut app, task);
            assert_eq!(app.markdown().unwrap().text(), "typed");
            assert_eq!(app.parked().unwrap().text, "edits base");
        }

        #[test]
        fn a_second_instance_leaves_the_session_alone() {
            let state = state_with_untitled();
            let first = start(state.path());
            assert_eq!(first.markdown().unwrap().text(), "parked text");
            let before = fs::read(session_file(state.path())).unwrap();

            let mut second = start(state.path());
            assert_eq!(second.notice(), Some(view::SECOND_INSTANCE));
            assert!(matches!(second.screen(), Screen::Empty));
            assert!(!second.keeps_unsaved_work());
            let _ = send(&mut second, Message::New);
            type_text(&mut second, "second window");
            pause(&mut second);
            assert!(!send(&mut second, Message::CloseRequested), "asks instead");
            assert_eq!(second.pending(), Some(&PendingAction::Quit));
            assert_eq!(fs::read(session_file(state.path())).unwrap(), before);

            let _ = send(&mut second, Message::DismissNotice);
            assert!(second.notice().is_none());
            drop(first);
        }

        #[test]
        fn a_second_instance_still_opens_its_file() {
            let state = tempfile::tempdir().unwrap();
            let docs = tempfile::tempdir().unwrap();
            let path = write_file(docs.path(), "doc.md", "text");
            let _first = start(state.path());
            let (second, _) = start_with(state.path(), &path);
            assert_eq!(second.markdown().unwrap().text(), "text");
        }

        #[test]
        fn corrupt_session_data_is_skipped_with_a_notice() {
            let state = tempfile::tempdir().unwrap();
            fs::write(session_file(state.path()), "{ not json").unwrap();
            let app = start(state.path());
            assert!(matches!(app.screen(), Screen::Empty));
            let notice = app.notice().unwrap();
            assert!(
                notice.starts_with("Could not restore the last session"),
                "{notice}"
            );
            assert!(app.keeps_unsaved_work(), "hot exit still works");
        }

        #[test]
        fn an_unusable_state_directory_turns_hot_exit_off() {
            let parent = tempfile::tempdir().unwrap();
            let state = write_file(parent.path(), "file-not-dir", "x");
            let docs = tempfile::tempdir().unwrap();
            let path = write_file(docs.path(), "doc.md", "text");
            let (mut app, _) = start_with(&state, &path);
            assert!(app.notice().unwrap().contains("could not use"));
            assert_eq!(app.markdown().unwrap().text(), "text");
            type_text(&mut app, "!");
            assert!(!send(&mut app, Message::CloseRequested), "asks instead");
        }

        #[test]
        fn failed_writes_show_an_error_and_closing_falls_back_to_asking() {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            // A directory where the session file goes: every write fails.
            fs::create_dir(session_file(state.path())).unwrap();
            fs::write(session_file(state.path()).join("x"), "x").unwrap();

            let _ = send(&mut app, Message::New);
            type_text(&mut app, "abc");
            pause(&mut app);
            let error = app.error().unwrap().to_owned();
            assert!(error.starts_with(view::KEEP_FAILED), "{error}");
            // Editing goes on.
            type_text(&mut app, "d");
            assert_eq!(app.markdown().unwrap().text(), "abcd");

            // The final write fails too: ask instead of losing the text.
            assert!(!send(&mut app, Message::CloseRequested));
            assert_eq!(app.pending(), Some(&PendingAction::Quit));
            assert!(!app.keeps_unsaved_work());

            // Once writing works again, closing keeps the document again.
            fs::remove_dir_all(session_file(state.path())).unwrap();
            let _ = send(&mut app, Message::CancelPending);
            type_text(&mut app, "e");
            pause(&mut app);
            assert!(app.keeps_unsaved_work());
            assert!(send(&mut app, Message::CloseRequested));
        }

        #[test]
        fn discarding_after_a_failed_final_write_exits() {
            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            fs::create_dir(session_file(state.path())).unwrap();
            fs::write(session_file(state.path()).join("x"), "x").unwrap();
            let _ = send(&mut app, Message::New);
            type_text(&mut app, "abc");
            assert!(!send(&mut app, Message::CloseRequested));
            assert!(send(&mut app, Message::DiscardAndContinue));
        }

        #[test]
        fn the_tick_subscription_runs_only_while_changes_wait() {
            use iced::futures::{StreamExt, executor::block_on, stream};
            use iced_test::futures::subscription::into_recipes;

            let state = tempfile::tempdir().unwrap();
            let mut app = start(state.path());
            assert_eq!(into_recipes(app.subscription()).len(), 1, "events only");

            let _ = send(&mut app, Message::New);
            type_text(&mut app, "x");
            let mut recipes = into_recipes(app.subscription());
            assert_eq!(recipes.len(), 2, "events and ticks");
            let mut ticks = recipes.pop().unwrap().stream(stream::empty().boxed());
            assert_eq!(block_on(ticks.next()), Some(Message::SessionTick));

            pause(&mut app);
            assert_eq!(into_recipes(app.subscription()).len(), 1, "written");
        }
    }
}
