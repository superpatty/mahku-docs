//! Helpers for unit tests: run iced tasks without a window or event loop, a
//! fake desktop for dialogs and links, and a fake PDF engine.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use iced::keyboard::{self, Key, Modifiers, key::Named};
use iced::window::raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use iced::window::{self, Mode};
use iced::{Event, Font, Pixels, Point, Size, Task, Theme, event, mouse};
use iced_test::core::renderer::Headless;
use iced_test::core::widget::operation::{Outcome, black_box};
use iced_test::core::{clipboard, widget};
use iced_test::futures::futures::StreamExt;
use iced_test::futures::futures::executor::block_on;
use iced_test::runtime::user_interface::{self, UserInterface};
use iced_test::runtime::{Action, clipboard as runtime_clipboard, task};
use iced_test::selector::{Bounded, Selector};

use crate::app::{App, Message};
use crate::cli::Options;
use crate::document::DocId;
use crate::pdf_engine::{PageSize, PdfEngine, PdfError, RenderRequest, RenderTicket, RgbaPage};
use crate::pdfium_engine::{LIBRARY_ENV, PdfiumEngine};
use crate::platform::{BoxFuture, Platform};
use crate::watcher::{RawEvent, WatchBackend, WatchGuard};

/// A pretend window that answers the runtime's window queries.
pub struct FakeWindow {
    pub id: window::Id,
    pub mode: Mode,
    pub scale_factor: f32,
}

impl FakeWindow {
    pub fn new(mode: Mode) -> Self {
        Self {
            id: window::Id::unique(),
            mode,
            scale_factor: 1.0,
        }
    }
}

/// A fake window has no native window: `window::run` callbacks see the
/// handles as unavailable.
impl HasWindowHandle for FakeWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        Err(HandleError::Unavailable)
    }
}

impl HasDisplayHandle for FakeWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Err(HandleError::Unavailable)
    }
}

/// What a task did when driven to completion.
#[derive(Debug, Default, PartialEq)]
pub struct TaskRun {
    /// Every `window::set_mode` the task requested, in order.
    pub set_modes: Vec<(window::Id, Mode)>,
    /// Every message the task produced, in order.
    pub messages: Vec<Message>,
    /// Whether the task asked the runtime to exit.
    pub exited: bool,
    /// How many widget operations (such as focusing) the task requested.
    pub widget_operations: usize,
    /// The windows `window::run` callbacks ran on (with the fake window).
    pub windows_run: Vec<window::Id>,
    /// Everything the task wrote to the standard clipboard, in order.
    pub clipboard_writes: Vec<String>,
}

/// Runs `task` to completion, answering window queries from `window`.
///
/// `None` simulates an application with no open window. Any action other than
/// window-mode queries and changes, `window::run`, widget operations, writes to the
/// standard clipboard, output and exit fails the test.
pub fn drive(task: Task<Message>, window: Option<&FakeWindow>) -> TaskRun {
    let mut run = TaskRun::default();
    let Some(mut stream) = task::into_stream(task) else {
        return run;
    };

    block_on(async {
        while let Some(action) = stream.next().await {
            match action {
                Action::Output(message) => run.messages.push(message),
                Action::Exit => run.exited = true,
                Action::Widget(_) => run.widget_operations += 1,
                Action::Clipboard(runtime_clipboard::Action::Write {
                    target: clipboard::Kind::Standard,
                    contents,
                }) => run.clipboard_writes.push(contents),
                Action::Window(window::Action::GetLatest(reply)) => {
                    reply.send(window.map(|w| w.id)).unwrap();
                }
                Action::Window(window::Action::GetMode(id, reply)) => {
                    let window = window.expect("mode queried without a window");
                    assert_eq!(id, window.id);
                    reply.send(window.mode).unwrap();
                }
                Action::Window(window::Action::SetMode(id, mode)) => {
                    run.set_modes.push((id, mode));
                }
                Action::Window(window::Action::Run(id, callback)) => {
                    let window = window.expect("window::run without a window");
                    assert_eq!(id, window.id);
                    callback(window);
                    run.windows_run.push(id);
                }
                Action::Window(window::Action::GetScaleFactor(id, reply)) => {
                    let window = window.expect("scale factor queried without a window");
                    assert_eq!(id, window.id);
                    reply.send(window.scale_factor).unwrap();
                }
                other => panic!("unexpected action: {other:?}"),
            }
        }
    });

    run
}

/// A request the application made to the desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    PickOpen,
    PickFolder,
    PickSave {
        file_name: String,
        directory: Option<PathBuf>,
    },
    Open(String),
    OpenPath(PathBuf),
}

/// A fake desktop: records requests and answers with preset results.
#[derive(Debug, Default)]
pub struct FakePlatform {
    requests: Mutex<Vec<Request>>,
    open_answer: Mutex<Option<PathBuf>>,
    folder_answer: Mutex<Option<PathBuf>>,
    save_answer: Mutex<Option<PathBuf>>,
    link_error: Mutex<Option<String>>,
}

impl FakePlatform {
    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }

    pub fn answer_open(&self, path: Option<&Path>) {
        *self.open_answer.lock().unwrap() = path.map(Path::to_owned);
    }

    pub fn answer_folder(&self, path: Option<&Path>) {
        *self.folder_answer.lock().unwrap() = path.map(Path::to_owned);
    }

    pub fn answer_save(&self, path: Option<&Path>) {
        *self.save_answer.lock().unwrap() = path.map(Path::to_owned);
    }

    /// Makes opening links and files in other programs fail with `error`.
    pub fn fail_links(&self, error: &str) {
        *self.link_error.lock().unwrap() = Some(error.to_owned());
    }

    fn record(&self, request: Request) {
        self.requests.lock().unwrap().push(request);
    }

    fn open_result(&self) -> Result<(), String> {
        match self.link_error.lock().unwrap().clone() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

impl Platform for FakePlatform {
    fn pick_file_to_open(&self) -> BoxFuture<Option<PathBuf>> {
        self.record(Request::PickOpen);
        let answer = self.open_answer.lock().unwrap().clone();
        Box::pin(async move { answer })
    }

    fn pick_folder(&self) -> BoxFuture<Option<PathBuf>> {
        self.record(Request::PickFolder);
        let answer = self.folder_answer.lock().unwrap().clone();
        Box::pin(async move { answer })
    }

    fn pick_save_path(
        &self,
        file_name: &str,
        directory: Option<&Path>,
    ) -> BoxFuture<Option<PathBuf>> {
        self.record(Request::PickSave {
            file_name: file_name.to_owned(),
            directory: directory.map(Path::to_owned),
        });
        let answer = self.save_answer.lock().unwrap().clone();
        Box::pin(async move { answer })
    }

    fn open(&self, target: &str) -> BoxFuture<Result<(), String>> {
        self.record(Request::Open(target.to_owned()));
        let result = self.open_result();
        Box::pin(async move { result })
    }

    fn open_path(&self, path: &Path) -> BoxFuture<Result<(), String>> {
        self.record(Request::OpenPath(path.to_owned()));
        let result = self.open_result();
        Box::pin(async move { result })
    }
}

/// A call the application made to the PDF engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineCall {
    Open(DocId, PathBuf),
    Render(RenderRequest),
    Close(DocId),
}

/// A fake PDF engine: every file it is asked to open has the preset pages
/// (or fails with the preset error), and renders are solid grey images of
/// the requested size.
#[derive(Debug)]
pub struct FakeEngine {
    calls: Mutex<Vec<EngineCall>>,
    pages: Mutex<Result<Vec<PageSize>, PdfError>>,
    open_errors: Mutex<HashMap<PathBuf, PdfError>>,
    render_error: Mutex<Option<PdfError>>,
}

impl Default for FakeEngine {
    fn default() -> Self {
        Self {
            calls: Mutex::default(),
            pages: Mutex::new(Ok(vec![PageSize::new(612.0, 792.0); 3])),
            open_errors: Mutex::default(),
            render_error: Mutex::default(),
        }
    }
}

impl FakeEngine {
    pub fn calls(&self) -> Vec<EngineCall> {
        self.calls.lock().unwrap().clone()
    }

    pub fn renders(&self) -> Vec<RenderRequest> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                EngineCall::Render(request) => Some(request),
                _ => None,
            })
            .collect()
    }

    pub fn closed(&self) -> Vec<DocId> {
        self.calls()
            .into_iter()
            .filter_map(|call| match call {
                EngineCall::Close(doc) => Some(doc),
                _ => None,
            })
            .collect()
    }

    pub fn set_pages(&self, pages: Result<Vec<PageSize>, PdfError>) {
        *self.pages.lock().unwrap() = pages;
    }

    pub fn fail_open(&self, path: &Path, error: PdfError) {
        self.open_errors
            .lock()
            .unwrap()
            .insert(path.to_owned(), error);
    }

    pub fn fail_renders(&self, error: Option<PdfError>) {
        *self.render_error.lock().unwrap() = error;
    }

    fn record(&self, call: EngineCall) {
        self.calls.lock().unwrap().push(call);
    }
}

impl PdfEngine for FakeEngine {
    fn open(&self, doc: DocId, path: PathBuf) -> BoxFuture<Result<Vec<PageSize>, PdfError>> {
        self.record(EngineCall::Open(doc, path.clone()));
        let result = match self.open_errors.lock().unwrap().get(&path) {
            Some(error) => Err(error.clone()),
            None => self.pages.lock().unwrap().clone(),
        };
        Box::pin(async move { result })
    }

    fn render(
        &self,
        request: RenderRequest,
        ticket: RenderTicket,
    ) -> BoxFuture<Result<RgbaPage, PdfError>> {
        self.record(EngineCall::Render(request));
        let result = match self.render_error.lock().unwrap().clone() {
            Some(error) => Err(error),
            None if !ticket.is_current() => Err(PdfError::Cancelled),
            None => Ok(RgbaPage {
                width: request.width,
                height: request.height,
                pixels: vec![128; request.width as usize * request.height as usize * 4],
            }),
        };
        Box::pin(async move { result })
    }

    fn close(&self, doc: DocId) {
        self.record(EngineCall::Close(doc));
    }
}

/// A fake folder watcher: records the directories it is asked to watch and
/// emits events when told to.
#[derive(Debug, Default)]
pub struct FakeWatcher {
    watched: Mutex<Vec<Vec<PathBuf>>>,
    sender: Mutex<Option<mpsc::Sender<RawEvent>>>,
    failure: Mutex<Option<String>>,
    live: Arc<AtomicUsize>,
}

/// Counts a running fake watch until dropped.
struct FakeGuard(Arc<AtomicUsize>);

impl Drop for FakeGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Polls `done` every few milliseconds for up to five seconds.
fn wait_for(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < end, "timed out waiting until {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl FakeWatcher {
    /// Every set of directories watched so far, in order.
    pub fn watched(&self) -> Vec<Vec<PathBuf>> {
        self.watched.lock().unwrap().clone()
    }

    /// Makes the next watches fail with `message`.
    pub fn fail_with(&self, message: &str) {
        *self.failure.lock().unwrap() = Some(message.to_owned());
    }

    /// Sends `event` to the latest watch.
    pub fn emit(&self, event: RawEvent) {
        let sender = self.sender.lock().unwrap();
        sender.as_ref().expect("watching").send(event).unwrap();
    }

    /// Drops the latest watch's sender, as if the backend stopped.
    pub fn disconnect(&self) {
        *self.sender.lock().unwrap() = None;
    }

    /// Waits until `count` watches have started.
    pub fn wait_until_watching(&self, count: usize) {
        wait_for("watching", || self.watched.lock().unwrap().len() >= count);
    }

    /// Waits until no watch is running.
    pub fn wait_until_released(&self) {
        wait_for("released", || self.live.load(Ordering::SeqCst) == 0);
    }
}

impl WatchBackend for FakeWatcher {
    fn watch(
        &self,
        dirs: &[PathBuf],
        events: mpsc::Sender<RawEvent>,
    ) -> Result<WatchGuard, String> {
        if let Some(message) = self.failure.lock().unwrap().clone() {
            return Err(message);
        }
        self.live.fetch_add(1, Ordering::SeqCst);
        *self.sender.lock().unwrap() = Some(events);
        self.watched.lock().unwrap().push(dirs.to_vec());
        Ok(Box::new(FakeGuard(self.live.clone())))
    }
}

/// The next item of `stream`, waiting up to `timeout`; `None` if the stream
/// ended or nothing came.
pub fn next_within<T>(
    stream: &mut iced::futures::channel::mpsc::Receiver<T>,
    timeout: Duration,
) -> Option<T> {
    use iced::futures::channel::mpsc::TryRecvError;
    let end = Instant::now() + timeout;
    loop {
        match stream.try_recv() {
            Ok(item) => return Some(item),
            Err(TryRecvError::Closed) => return None,
            Err(TryRecvError::Empty) if Instant::now() >= end => return None,
            Err(TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

/// A PDF from `tests/fixtures`.
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Where to write a headless snapshot: `MAHKU_SNAPSHOT_DIR`, or a temp dir
/// that lives as long as the returned guard.
pub fn snapshot_dir() -> (PathBuf, Option<tempfile::TempDir>) {
    if let Some(dir) = std::env::var_os("MAHKU_SNAPSHOT_DIR") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        (dir, None)
    } else {
        let temp = tempfile::tempdir().unwrap();
        (temp.path().to_owned(), Some(temp))
    }
}

/// The real PDFium engine, for tests that render real PDFs.
///
/// Panics with instructions when PDFium is not installed, instead of letting
/// the test skip: a skipped test would hide the drop in coverage.
pub fn real_engine() -> Arc<PdfiumEngine> {
    let engine = PdfiumEngine::default();
    let probe = engine.open(DocId::next(), fixture("three-pages.pdf"));
    if let Err(PdfError::LibraryUnavailable(details)) = block_on(probe) {
        panic!(
            "PDFium is required for this test. Run scripts/fetch-pdfium.sh (or set \
             {LIBRARY_ENV} to the library) and try again. Details: {details}"
        );
    }
    Arc::new(engine)
}

/// An app on a fake desktop, with its startup task already run.
pub fn app_with(options: &Options) -> (App, Arc<FakePlatform>) {
    let (app, platform, _) = app_with_engine(options, Arc::new(FakeEngine::default()));
    (app, platform)
}

/// Like [`app_with`], with the given PDF engine.
pub fn app_with_engine<E: PdfEngine + 'static>(
    options: &Options,
    engine: Arc<E>,
) -> (App, Arc<FakePlatform>, Arc<E>) {
    let platform = Arc::new(FakePlatform::default());
    let (mut app, task) = App::with_services(options, platform.clone(), engine.clone(), None);
    app.set_watcher(Arc::new(FakeWatcher::default()));
    settle(&mut app, task);
    (app, platform, engine)
}

/// An app on a fake desktop with hot exit on, keeping its session in `dir`,
/// with its startup task already run.
pub fn app_with_state(options: &Options, dir: &Path) -> (App, Arc<FakePlatform>) {
    let platform = Arc::new(FakePlatform::default());
    let (mut app, task) = App::with_services(
        options,
        platform.clone(),
        Arc::new(FakeEngine::default()),
        Some(dir.to_owned()),
    );
    app.set_watcher(Arc::new(FakeWatcher::default()));
    settle(&mut app, task);
    (app, platform)
}

/// Feeds `message` to `app` and runs every resulting task (and the tasks of
/// the messages those produce) to completion. Returns whether any task asked
/// the runtime to exit.
pub fn send(app: &mut App, message: Message) -> bool {
    let task = app.update(message);
    settle(app, task)
}

/// Runs `task` and every follow-up message to completion.
pub fn settle(app: &mut App, task: Task<Message>) -> bool {
    let run = drive(task, None);
    let mut exited = run.exited;
    for message in run.messages {
        exited |= send(app, message);
    }
    exited
}

/// The clipboard the widgets of a [`Harness`] see: text in memory, never
/// the system's clipboard.
struct FakeClipboard {
    text: Option<String>,
    writes: Vec<String>,
}

impl clipboard::Clipboard for FakeClipboard {
    fn read(&self, kind: clipboard::Kind) -> Option<String> {
        assert_eq!(kind, clipboard::Kind::Standard, "only the standard one");
        self.text.clone()
    }

    fn write(&mut self, kind: clipboard::Kind, contents: String) {
        assert_eq!(kind, clipboard::Kind::Standard, "only the standard one");
        self.text = Some(contents.clone());
        self.writes.push(contents);
    }
}

/// A key press as the window system reports it: `key` with `modifiers`
/// held, and the text the key produces (the character, unless Ctrl, Alt or
/// the logo key is held; a control character for Enter, Tab, Backspace,
/// Delete and Esc; nothing for the keys that move the cursor).
pub fn key_press(key: impl Into<Key>, modifiers: Modifiers) -> Event {
    let key = key.into();
    let held = modifiers.intersects(Modifiers::CTRL | Modifiers::ALT | Modifiers::LOGO);
    let text = match &key {
        Key::Character(c) if !held => Some(c.as_str()),
        Key::Named(Named::Enter) => Some("\r"),
        Key::Named(Named::Tab) => Some("\t"),
        Key::Named(Named::Backspace) => Some("\u{8}"),
        Key::Named(Named::Delete) => Some("\u{7f}"),
        Key::Named(Named::Escape) => Some("\u{1b}"),
        _ => None,
    };
    Event::Keyboard(keyboard::Event::KeyPressed {
        text: text.map(Into::into),
        modified_key: key.clone(),
        key,
        physical_key: keyboard::key::Physical::Unidentified(
            keyboard::key::NativeCode::Unidentified,
        ),
        location: keyboard::Location::Standard,
        modifiers,
        repeat: false,
    })
}

/// The simulator's renderer: the backend from `ICED_TEST_BACKEND`
/// (tiny-skia, see .cargo/config.toml), never a GPU by accident.
pub fn headless_renderer() -> iced::Renderer {
    let backend = std::env::var("ICED_TEST_BACKEND").unwrap_or_else(|_| "tiny-skia".to_owned());
    block_on(iced::Renderer::new(
        Font::with_name("Fira Sans"),
        Pixels(16.0),
        Some(&backend),
    ))
    .expect("a headless renderer")
}

/// Drives an app through its real view, like the runtime does and unlike
/// the one-shot `iced_test` simulator: widget state (such as focus) survives
/// between frames, the view is rebuilt after every message, widget
/// operations from tasks (focus, select all, "is it focused?") are applied,
/// and each event also goes through the app's shortcut subscription
/// ([`App::event_handler`]) with the status the widgets gave it.
///
/// The widgets copy to and paste from a clipboard in memory
/// ([`Harness::clipboard_text`]), never the system's.
pub struct Harness {
    pub app: App,
    /// Every message the app received through the harness, in order.
    pub sent: Vec<Message>,
    /// Everything written to the standard clipboard, by the app's tasks and
    /// by its widgets (the editor's copy and cut), in order.
    pub clipboard: Vec<String>,
    /// What the standard clipboard holds: the last thing written, or what a
    /// test put there for the widgets to paste.
    pub clipboard_text: Option<String>,
    renderer: iced::Renderer,
    cache: Option<user_interface::Cache>,
    cursor: mouse::Cursor,
    window: window::Id,
}

impl Harness {
    /// The window size, the same as the simulator's default.
    pub const SIZE: Size = Size::new(1024.0, 768.0);

    pub fn new(app: App) -> Self {
        Self {
            app,
            sent: Vec::new(),
            clipboard: Vec::new(),
            clipboard_text: None,
            renderer: headless_renderer(),
            cache: Some(user_interface::Cache::default()),
            cursor: mouse::Cursor::Unavailable,
            window: window::Id::unique(),
        }
    }

    /// An app on a fake desktop, started with `options` and shown from the
    /// start: unlike [`app_with`], the startup task runs with the view in
    /// place, so its widget operations (focusing the editor) are applied.
    /// With `state`, hot exit is on and keeps its session there.
    pub fn start(options: &Options, state: Option<&Path>) -> (Self, Arc<FakePlatform>) {
        let platform = Arc::new(FakePlatform::default());
        let (mut app, task) = App::with_services(
            options,
            platform.clone(),
            Arc::new(FakeEngine::default()),
            state.map(Path::to_owned),
        );
        app.set_watcher(Arc::new(FakeWatcher::default()));
        let mut ui = Self::new(app);
        // The first frame, as the runtime builds it when the window opens.
        ui.with_ui(|_, _| ());
        ui.run(task);
        (ui, platform)
    }

    fn with_ui<T>(
        &mut self,
        f: impl FnOnce(&mut UserInterface<'_, Message, Theme, iced::Renderer>, &mut iced::Renderer) -> T,
    ) -> T {
        let cache = self.cache.take().expect("the cache is back");
        let mut ui = UserInterface::build(self.app.view(), Self::SIZE, cache, &mut self.renderer);
        let output = f(&mut ui, &mut self.renderer);
        self.cache = Some(ui.into_cache());
        output
    }

    /// The first widget `selector` matches in the current view.
    pub fn find<S>(&mut self, selector: S) -> Option<S::Output>
    where
        S: Selector + Send,
        S::Output: Clone + Send,
    {
        let mut operation = selector.find();
        self.with_ui(|ui, renderer| ui.operate(renderer, &mut black_box(&mut operation)));
        match widget::Operation::finish(&operation) {
            Outcome::Some(output) => output,
            _ => None,
        }
    }

    /// Points at the middle of what `selector` matches and clicks there.
    pub fn click<S>(&mut self, selector: S) -> Vec<event::Status>
    where
        S: Selector + Send,
        S::Output: Bounded + Clone + Send,
    {
        let description = selector.description();
        let target = self
            .find(selector)
            .unwrap_or_else(|| panic!("nothing matches {description}"));
        let bounds = target.visible_bounds().expect("the target is visible");
        self.click_at(bounds.center())
    }

    /// Points at `position` and clicks there, whatever is there.
    pub fn click_at(&mut self, position: Point) -> Vec<event::Status> {
        self.cursor = mouse::Cursor::Available(position);
        self.simulate(iced_test::simulator::click())
    }

    /// Points at `position` and turns the wheel by `lines` (down if
    /// positive, as the editor counts them).
    pub fn scroll_at(&mut self, position: Point, lines: f32) -> Vec<event::Status> {
        self.cursor = mouse::Cursor::Available(position);
        self.simulate([Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y: -lines },
        })])
    }

    /// Types `text` one key at a time.
    pub fn typewrite(&mut self, text: &str) -> Vec<event::Status> {
        self.simulate(iced_test::simulator::typewrite(text))
    }

    /// Presses and releases `key`; returns the status of the press.
    pub fn tap_key(&mut self, key: impl Into<Key>) -> event::Status {
        self.simulate(iced_test::simulator::tap_key(key, None))[0]
    }

    /// Presses `key` with `modifiers` held (see [`key_press`]); returns the
    /// status the widgets gave the press.
    pub fn press(&mut self, key: impl Into<Key>, modifiers: Modifiers) -> event::Status {
        self.simulate([key_press(key, modifiers)])[0]
    }

    /// Feeds `events` one at a time to the widgets and then to the shortcut
    /// subscription, applying the messages they produce (and their tasks)
    /// before the next event. Returns the widgets' status for each event.
    pub fn simulate(&mut self, events: impl IntoIterator<Item = Event>) -> Vec<event::Status> {
        let mut statuses = Vec::new();
        for event in events {
            let handler = self.app.event_handler();
            let cursor = self.cursor;
            let mut messages = Vec::new();
            let mut clipboard = FakeClipboard {
                text: self.clipboard_text.take(),
                writes: std::mem::take(&mut self.clipboard),
            };
            let status = self.with_ui(|ui, renderer| {
                let (_, statuses) = ui.update(
                    std::slice::from_ref(&event),
                    cursor,
                    renderer,
                    &mut clipboard,
                    &mut messages,
                );
                statuses[0]
            });
            self.clipboard_text = clipboard.text;
            self.clipboard = clipboard.writes;
            messages.extend(handler(event, status, self.window));
            for message in messages {
                self.send(message);
            }
            statuses.push(status);
        }
        statuses
    }

    /// Applies `message` and runs its tasks to completion.
    pub fn send(&mut self, message: Message) {
        self.sent.push(message.clone());
        let task = self.app.update(message);
        self.run(task);
    }

    /// Runs `task` to completion as the runtime does: its widget operations
    /// are applied to the view, and its messages go to the app.
    pub fn run(&mut self, task: Task<Message>) {
        let Some(mut stream) = task::into_stream(task) else {
            return;
        };
        let mut messages = Vec::new();
        block_on(async {
            while let Some(action) = stream.next().await {
                match action {
                    Action::Output(message) => messages.push(message),
                    Action::Widget(operation) => self.operate(operation),
                    Action::Clipboard(runtime_clipboard::Action::Write {
                        target: clipboard::Kind::Standard,
                        contents,
                    }) => {
                        self.clipboard_text = Some(contents.clone());
                        self.clipboard.push(contents);
                    }
                    Action::Window(window::Action::GetLatest(reply)) => {
                        reply.send(None).unwrap();
                    }
                    other => panic!("unexpected action: {other:?}"),
                }
            }
        });
        for message in messages {
            self.send(message);
        }
    }

    fn operate(&mut self, operation: Box<dyn widget::Operation>) {
        self.with_ui(|ui, renderer| {
            let mut next = Some(operation);
            while let Some(mut current) = next.take() {
                ui.operate(renderer, current.as_mut());
                if let Outcome::Chain(chained) = current.finish() {
                    next = Some(chained);
                }
            }
        });
    }
}

#[test]
fn an_empty_task_does_nothing() {
    let run = drive(Task::none(), None);
    assert_eq!(run, TaskRun::default());
}

#[test]
fn clipboard_writes_are_recorded() {
    let run = drive(iced::clipboard::write("copied text".to_owned()), None);
    assert_eq!(run.clipboard_writes, ["copied text"]);
}

#[test]
#[should_panic(expected = "unexpected action")]
fn other_clipboard_actions_fail_the_test() {
    let _ = drive(iced::clipboard::write_primary("selection".to_owned()), None);
}

#[test]
fn exit_is_recorded() {
    let run = drive(iced::exit(), None);
    assert!(run.exited);
}
