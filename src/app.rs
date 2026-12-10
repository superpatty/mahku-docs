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
//! New, Open and closing the window are [`PendingAction`]s. When the open
//! Markdown document is dirty, the action is held and the view shows a prompt
//! with three choices: save first, discard the changes, or cancel. Saving
//! continues with the held action only once the save succeeded.
//!
//! # PDFs
//!
//! Opening a PDF shows its screen right away in a loading state while the
//! engine opens the file. After that, every change to the view (scrolling,
//! resizing, navigation, zoom, a finished render) asks the [`PdfDoc`] which
//! pages it still needs and starts one render task per page. Results carry
//! the document's [`DocId`] and render generation; anything for another
//! document or an older zoom is dropped. Replacing a PDF closes it in the
//! engine.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::widget::{markdown, operation, pane_grid, scrollable, text_editor};
use iced::window::{self, Mode};
use iced::{Element, Size, Subscription, Task, event};

use crate::cli::Options;
use crate::document::{DocId, Document, DocumentKind};
use crate::file_io::{self, FileError};
use crate::markdown_doc::MarkdownDoc;
use crate::pdf_doc::{PageImage, PdfDoc};
use crate::pdf_engine::{PageSize, PdfEngine, PdfError};
use crate::pdf_view::PDF_SCROLL_ID;
use crate::pdfium_engine::PdfiumEngine;
use crate::platform::{Platform, System};
use crate::{preview, shortcuts, view, window_mode};

/// Everything that can happen in the application.
#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    /// Switch between windowed and fullscreen (F11).
    ToggleFullscreen,
    /// Leave fullscreen if the window is fullscreen (Esc); while the
    /// unsaved-changes prompt is showing, cancel it instead.
    ExitFullscreen,
    /// The window mode was changed to the given mode.
    WindowModeChanged(Mode),

    /// Start a new, untitled Markdown document (Ctrl+N).
    New,
    /// Pick a file to open (Ctrl+O).
    Open,
    /// Save the Markdown document; asks for a path if it has none (Ctrl+S).
    Save,
    /// Save the Markdown document under a new path (Ctrl+Shift+S).
    SaveAs,
    /// The user closed the window.
    CloseRequested,

    /// The open dialog finished; `None` if cancelled.
    OpenPathPicked(Option<PathBuf>),
    /// A Markdown file finished loading.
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
    /// The user dragged the divider between editor and preview.
    PaneResized(pane_grid::Split, f32),
    /// Show the given panes.
    SetViewMode(ViewMode),
    /// Switch to the next view mode (Ctrl+E).
    CycleViewMode,

    /// The user clicked a link in the preview.
    LinkClicked(markdown::Uri),
    /// The system finished opening a link target.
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
    /// Zoom in one step (Ctrl+=).
    ZoomIn,
    /// Zoom out one step (Ctrl+-).
    ZoomOut,
    /// Fit the page width to the window (Ctrl+0).
    ZoomFitWidth,
    /// The window's scale factor is now this.
    ScaleFactorChanged(f32),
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingAction {
    /// Start a new document.
    New,
    /// Open another file.
    Open,
    /// Quit the application.
    Quit,
}

impl PendingAction {
    /// What the action does, for the prompt ("before ...").
    #[must_use]
    pub fn description(self) -> &'static str {
        match self {
            Self::New => "starting a new document",
            Self::Open => "opening another file",
            Self::Quit => "closing",
        }
    }
}

/// What the window shows.
#[derive(Debug, Default)]
pub enum Screen {
    /// No document: a welcome screen.
    #[default]
    Empty,
    /// A Markdown document in the editor.
    Markdown(Box<MarkdownDoc>),
    /// A PDF in the read-only viewer.
    Pdf(Box<PdfDoc>),
    /// A file of an unsupported type (a placeholder names it).
    Other(Document),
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
            .finish_non_exhaustive()
    }
}

/// A task that gives the Markdown editor keyboard focus, so a document
/// that was just opened or created can be typed into right away.
fn focus_editor() -> Task<Message> {
    operation::focus(view::EDITOR_ID)
}

/// The initial share of the width given to the editor.
pub const INITIAL_SPLIT_RATIO: f32 = 0.5;

impl App {
    /// Creates the initial state from the command-line options, using the
    /// real desktop and PDFium, and the task that opens the requested file.
    pub fn new(options: &Options) -> (Self, Task<Message>) {
        Self::with_services(options, Arc::new(System), Arc::new(PdfiumEngine::default()))
    }

    /// Like [`App::new`], with the given desktop services and PDF engine.
    pub fn with_services(
        options: &Options,
        platform: Arc<dyn Platform>,
        engine: Arc<dyn PdfEngine>,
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
        };
        let task = match options.file.clone() {
            Some(path) => app.open_path(path),
            None => Task::none(),
        };
        (app, task)
    }

    /// What the window shows.
    #[must_use]
    pub fn screen(&self) -> &Screen {
        &self.screen
    }

    /// The open Markdown document, if any.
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
    pub fn pending(&self) -> Option<PendingAction> {
        self.pending
    }

    /// The error message being shown, if any.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The window title: the document name, `*` marking unsaved changes.
    #[must_use]
    pub fn title(&self) -> String {
        match &self.screen {
            Screen::Empty => crate::APP_NAME.to_owned(),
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

    /// Applies a message to the state and returns any follow-up work.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ToggleFullscreen => window_mode::toggle(),
            Message::ExitFullscreen => {
                if self.pending.take().is_some() {
                    Task::none()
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
            Message::CloseRequested => self.guard(PendingAction::Quit),
            Message::Save => self.save(false),
            Message::SaveAs => self.save(true),

            Message::OpenPathPicked(Some(path)) => self.open_path(path),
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
                    doc.perform(action);
                }
                Task::none()
            }
            Message::PaneResized(split, ratio) => {
                self.panes.resize(split, ratio);
                Task::none()
            }
            Message::SetViewMode(mode) => {
                self.view_mode = mode;
                Task::none()
            }
            Message::CycleViewMode => {
                self.view_mode = self.view_mode.next();
                Task::none()
            }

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

            message @ (Message::PdfOpened(..)
            | Message::PdfPageRendered { .. }
            | Message::PdfScrolled(_)
            | Message::PdfViewportResized(_)
            | Message::NextPage
            | Message::PreviousPage
            | Message::FirstPage
            | Message::LastPage
            | Message::ZoomIn
            | Message::ZoomOut
            | Message::ZoomFitWidth
            | Message::ScaleFactorChanged(_)) => self.update_pdf(message),
        }
    }

    /// A Markdown file finished loading: show it, or keep the current
    /// document and report the error.
    fn loaded(&mut self, path: PathBuf, result: Result<String, FileError>) -> Task<Message> {
        match result {
            Ok(text) => {
                self.set_screen(Screen::Markdown(Box::new(MarkdownDoc::from_file(
                    path, text,
                ))));
                self.error = None;
                focus_editor()
            }
            Err(error) => {
                self.error = Some(format!("Could not open {}: {error}", path.display()));
                Task::none()
            }
        }
    }

    /// Opens a link clicked in the preview with the system's default program.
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
            Message::ZoomIn => self.with_current_pdf(PdfDoc::zoom_in),
            Message::ZoomOut => self.with_current_pdf(PdfDoc::zoom_out),
            Message::ZoomFitWidth => self.with_current_pdf(PdfDoc::fit_width),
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

    /// Shows `screen`, closing the PDF it replaces in the engine.
    fn set_screen(&mut self, screen: Screen) {
        if let Screen::Pdf(old) = std::mem::replace(&mut self.screen, screen) {
            self.engine.close(old.id());
        }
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
                focus_editor()
            }
            PendingAction::Open => {
                Task::perform(self.platform.pick_file_to_open(), Message::OpenPathPicked)
            }
            PendingAction::Quit => iced::exit(),
        }
    }

    /// Opens `path`: Markdown is loaded into the editor (the current
    /// document stays if that fails); a PDF replaces the screen right away
    /// and opens in the background; other files show a placeholder.
    fn open_path(&mut self, path: PathBuf) -> Task<Message> {
        let document = Document::new(path);
        match document.kind() {
            DocumentKind::Markdown => file_io::load(document.path().to_owned(), Message::Loaded),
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

    /// Saves the open Markdown document, asking for a path when it has none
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
    /// and close requests).
    pub fn subscription(&self) -> Subscription<Message> {
        event::listen_with(shortcuts::from_event)
    }
}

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
    fn starts_windowed_with_no_document_by_default() {
        let (app, task) = App::new(&Options::default());
        assert_eq!(task.units(), 0);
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
    fn unsupported_files_show_the_placeholder_without_reading() {
        let (app, task) = App::new(&options(false, Some(Path::new("photo.png"))));
        assert_eq!(task.units(), 0, "no file I/O");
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
            Message::ZoomIn,
            Message::ZoomOut,
            Message::ZoomFitWidth,
            Message::ScaleFactorChanged(2.0),
        ] {
            assert_eq!(drive(app.update(message), None), TaskRun::default());
        }
        assert!(matches!(app.screen(), Screen::Empty));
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
        ] {
            let (mut app, platform, _dir, _) = opened("text");
            type_text(&mut app, "!");

            let exited = send(&mut app, message);
            assert!(!exited);
            assert_eq!(app.pending(), Some(action));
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
        assert_eq!(
            platform.requests(),
            vec![
                Request::Open("https://iced.rs".into()),
                Request::Open(dir.path().join("other.md").display().to_string()),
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
}
