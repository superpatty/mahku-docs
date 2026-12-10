//! Watching the open folder for changes made outside the app.
//!
//! The directories on screen (the folder and its expanded subfolders) are
//! watched, each one non-recursively, so a huge tree costs one watch per
//! visible directory. Events are boiled down to the directories whose
//! listing may have changed and debounced ([`Debounce`]): a burst of events
//! (a `git checkout`, an unpacked archive) becomes one [`Changes`] about a
//! quarter of a second after it ends, and never more than a second after it
//! starts.
//!
//! # Seam
//!
//! The application talks to the operating system through the
//! [`WatchBackend`] trait. The real one, [`NotifyBackend`], uses the `notify`
//! crate (inotify on Linux, `FSEvents` on macOS, `ReadDirectoryChangesW` on
//! Windows); tests use a fake that records what is watched and emits events
//! on demand. [`watch_stream`] runs a backend on a background thread and turns
//! its events into a stream for an iced subscription, whose identity
//! ([`WatchSpec`]) changes when the folder or the set of watched directories
//! does, which restarts the watch.
//!
//! If watching cannot start (for example, the inotify watch limit is
//! reached), the stream reports [`WatchEvent::Failed`] and ends; the sidebar
//! says so and offers Refresh.

use std::any::Any;
use std::collections::BTreeSet;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use iced::futures::SinkExt as _;
use iced::futures::channel::mpsc as async_mpsc;
use iced::futures::executor::block_on;
use notify::event::{EventKind, ModifyKind};
use notify::{RecursiveMode, Watcher as _};

use crate::folder::FolderId;

/// How long the events of a burst must pause before it is reported.
pub const QUIET: Duration = Duration::from_millis(250);

/// The longest a burst waits before it is reported anyway.
pub const MAX_DELAY: Duration = Duration::from_secs(1);

/// How often an idle watch thread checks whether it is still wanted.
pub const IDLE_CHECK: Duration = Duration::from_millis(500);

/// A raw event from a backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawEvent {
    /// These paths were created, removed or renamed.
    Paths(Vec<PathBuf>),
    /// The backend lost track (an overflow or error): everything may have
    /// changed.
    Rescan,
}

/// Keeps a watch running until dropped.
pub type WatchGuard = Box<dyn Any + Send>;

/// Something that can watch directories.
pub trait WatchBackend: Send + Sync {
    /// Starts watching each of `dirs` (not recursively). Events are sent to
    /// `events` until the returned guard is dropped.
    ///
    /// # Errors
    ///
    /// A message for the user if watching cannot start at all, or if a
    /// directory other than one that has just disappeared cannot be watched.
    fn watch(&self, dirs: &[PathBuf], events: mpsc::Sender<RawEvent>)
    -> Result<WatchGuard, String>;
}

/// The real backend, built on the `notify` crate.
#[derive(Debug, Clone, Copy, Default)]
pub struct NotifyBackend;

impl WatchBackend for NotifyBackend {
    fn watch(
        &self,
        dirs: &[PathBuf],
        events: mpsc::Sender<RawEvent>,
    ) -> Result<WatchGuard, String> {
        let mut watcher = notify::recommended_watcher(move |event| {
            if let Some(raw) = raw_event(event) {
                let _ = events.send(raw);
            }
        })
        .map_err(|error| failure(&error))?;
        for dir in dirs {
            match watcher.watch(dir, RecursiveMode::NonRecursive) {
                Ok(()) => {}
                // Deleted meanwhile: its parent's listing will drop it.
                Err(error) if is_not_found(&error) && dir != &dirs[0] => {}
                Err(error) => return Err(failure(&error)),
            }
        }
        Ok(Box::new(watcher))
    }
}

fn is_not_found(error: &notify::Error) -> bool {
    match &error.kind {
        notify::ErrorKind::PathNotFound => true,
        notify::ErrorKind::Io(io) => io.kind() == std::io::ErrorKind::NotFound,
        _ => false,
    }
}

fn failure(error: &notify::Error) -> String {
    let hint = match &error.kind {
        notify::ErrorKind::MaxFilesWatch => " (the system limit on watched folders is reached)",
        _ => "",
    };
    format!("{error}{hint}")
}

/// The [`RawEvent`] for a `notify` event, if it can change a listing.
/// Reading files, writing their contents and metadata changes cannot.
#[must_use]
pub fn raw_event(event: notify::Result<notify::Event>) -> Option<RawEvent> {
    let Ok(event) = event else {
        return Some(RawEvent::Rescan);
    };
    if event.need_rescan() {
        return Some(RawEvent::Rescan);
    }
    match event.kind {
        EventKind::Access(_) | EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Metadata(_)) => {
            None
        }
        _ => Some(RawEvent::Paths(event.paths)),
    }
}

/// Debounced changes: the directories whose listing may have changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    /// Directories to read again: for every event path, the path itself
    /// (in case it is a watched directory) and its parent. The application
    /// ignores those it has not read.
    pub dirs: Vec<PathBuf>,
    /// Everything may have changed: read every directory again.
    pub everything: bool,
}

/// What a watch reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    /// Watching started (again).
    Started,
    /// Directories changed.
    Changed(Changes),
    /// Watching failed; the message says why. Nothing more is reported.
    Failed(String),
}

/// Collects raw events and decides when to report them.
#[derive(Debug, Default)]
pub struct Debounce {
    dirs: BTreeSet<PathBuf>,
    everything: bool,
    first: Option<Instant>,
    last: Option<Instant>,
}

impl Debounce {
    /// Records `event`, which arrived at `now`.
    pub fn add(&mut self, now: Instant, event: RawEvent) {
        match event {
            RawEvent::Paths(paths) => {
                for path in paths {
                    if let Some(parent) = path.parent() {
                        self.dirs.insert(parent.to_owned());
                    }
                    self.dirs.insert(path);
                }
            }
            RawEvent::Rescan => self.everything = true,
        }
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    /// When the collected events are due, if there are any.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        let (first, last) = (self.first?, self.last?);
        Some((last + QUIET).min(first + MAX_DELAY))
    }

    /// Whether the collected events should be reported at `now`.
    #[must_use]
    pub fn is_due(&self, now: Instant) -> bool {
        self.deadline().is_some_and(|deadline| now >= deadline)
    }

    /// Takes the collected changes, starting over.
    pub fn take(&mut self) -> Changes {
        let changes = Changes {
            dirs: std::mem::take(&mut self.dirs).into_iter().collect(),
            everything: self.everything,
        };
        *self = Self::default();
        changes
    }
}

/// A shared backend, compared and hashed by identity so it can be part of a
/// subscription's [`WatchSpec`].
#[derive(Clone)]
pub struct Backend(pub Arc<dyn WatchBackend>);

impl fmt::Debug for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Backend")
    }
}

impl Backend {
    fn address(&self) -> usize {
        Arc::as_ptr(&self.0).cast::<()>() as usize
    }
}

impl PartialEq for Backend {
    fn eq(&self, other: &Self) -> bool {
        self.address() == other.address()
    }
}

impl Hash for Backend {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.address().hash(state);
    }
}

/// What to watch: the identity of the watch subscription.
#[derive(Debug, Clone, PartialEq, Hash)]
pub struct WatchSpec {
    /// The backend to use.
    pub backend: Backend,
    /// The folder the events belong to.
    pub folder: FolderId,
    /// Bumped to restart a watch (Refresh after a failure).
    pub epoch: u64,
    /// The directories to watch; the folder itself first.
    pub dirs: Vec<PathBuf>,
}

/// Runs the watch described by `spec` on a background thread and returns
/// its events, tagged with the folder. The thread (and the watch) ends soon
/// after the stream is dropped.
#[must_use]
pub fn watch_stream(spec: &WatchSpec) -> async_mpsc::Receiver<(FolderId, WatchEvent)> {
    let (sender, receiver) = async_mpsc::channel(1);
    let backend = spec.backend.0.clone();
    let dirs = spec.dirs.clone();
    let folder = spec.folder;
    std::thread::spawn(move || run(backend.as_ref(), &dirs, folder, sender));
    receiver
}

fn run(
    backend: &dyn WatchBackend,
    dirs: &[PathBuf],
    folder: FolderId,
    mut out: async_mpsc::Sender<(FolderId, WatchEvent)>,
) {
    let (events, raw) = mpsc::channel();
    let _guard = match backend.watch(dirs, events) {
        Ok(guard) => guard,
        Err(error) => {
            let _ = block_on(out.send((folder, WatchEvent::Failed(error))));
            return;
        }
    };
    if block_on(out.send((folder, WatchEvent::Started))).is_err() {
        return;
    }
    let mut debounce = Debounce::default();
    loop {
        let wait = debounce.deadline().map_or(IDLE_CHECK, |deadline| {
            deadline.saturating_duration_since(Instant::now())
        });
        match raw.recv_timeout(wait) {
            Ok(event) => debounce.add(Instant::now(), event),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                let stopped = WatchEvent::Failed("the folder watcher stopped".to_owned());
                let _ = block_on(out.send((folder, stopped)));
                return;
            }
        }
        if debounce.is_due(Instant::now()) {
            let changes = WatchEvent::Changed(debounce.take());
            if block_on(out.send((folder, changes))).is_err() {
                return;
            }
        }
        if out.is_closed() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeWatcher, next_within};
    use notify::event::{AccessKind, CreateKind, DataChange, MetadataKind, RemoveKind, RenameMode};
    use std::fs;

    fn event(kind: EventKind, path: &str) -> notify::Event {
        notify::Event::new(kind).add_path(path.into())
    }

    #[test]
    fn only_listing_changes_are_reported() {
        for kind in [
            EventKind::Create(CreateKind::File),
            EventKind::Remove(RemoveKind::Folder),
            EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
            EventKind::Modify(ModifyKind::Any),
            EventKind::Any,
            EventKind::Other,
        ] {
            assert_eq!(
                raw_event(Ok(event(kind, "/d/a.md"))),
                Some(RawEvent::Paths(vec!["/d/a.md".into()])),
                "{kind:?}"
            );
        }
        for kind in [
            EventKind::Access(AccessKind::Any),
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            EventKind::Modify(ModifyKind::Metadata(MetadataKind::Permissions)),
        ] {
            assert_eq!(raw_event(Ok(event(kind, "/d/a.md"))), None, "{kind:?}");
        }
        let rescan = notify::Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);
        assert_eq!(raw_event(Ok(rescan)), Some(RawEvent::Rescan));
        assert_eq!(
            raw_event(Err(notify::Error::generic("overflow"))),
            Some(RawEvent::Rescan)
        );
    }

    #[test]
    fn a_burst_is_reported_once_after_a_pause() {
        let start = Instant::now();
        let mut debounce = Debounce::default();
        assert_eq!(debounce.deadline(), None);
        assert!(!debounce.is_due(start + MAX_DELAY));

        debounce.add(start, RawEvent::Paths(vec!["/d/a.md".into()]));
        let step = Duration::from_millis(100);
        debounce.add(start + step, RawEvent::Paths(vec!["/d/sub/b.md".into()]));
        assert_eq!(debounce.deadline(), Some(start + step + QUIET));
        let almost = start + step + QUIET.saturating_sub(Duration::from_millis(1));
        assert!(!debounce.is_due(almost));
        assert!(debounce.is_due(start + step + QUIET));

        let changes = debounce.take();
        assert_eq!(
            changes.dirs,
            vec![
                PathBuf::from("/d"),
                "/d/a.md".into(),
                "/d/sub".into(),
                "/d/sub/b.md".into()
            ]
        );
        assert!(!changes.everything);
        assert_eq!(debounce.deadline(), None, "starts over");
    }

    #[test]
    fn a_long_burst_is_reported_after_the_maximum_delay() {
        let start = Instant::now();
        let mut debounce = Debounce::default();
        let mut now = start;
        while now < start + MAX_DELAY {
            debounce.add(now, RawEvent::Rescan);
            now += Duration::from_millis(100);
        }
        assert_eq!(debounce.deadline(), Some(start + MAX_DELAY));
        assert!(debounce.is_due(now));
        let changes = debounce.take();
        assert!(changes.everything);
        assert_eq!(changes.dirs, Vec::<PathBuf>::new());
        // A root path has no parent.
        debounce.add(now, RawEvent::Paths(vec!["/".into()]));
        assert_eq!(debounce.take().dirs, vec![PathBuf::from("/")]);
    }

    fn spec(backend: Arc<dyn WatchBackend>, dirs: Vec<PathBuf>) -> WatchSpec {
        WatchSpec {
            backend: Backend(backend),
            folder: FolderId::next(),
            epoch: 0,
            dirs,
        }
    }

    #[test]
    fn specs_compare_backends_by_identity() {
        let a: Arc<dyn WatchBackend> = Arc::new(NotifyBackend);
        let b: Arc<dyn WatchBackend> = Arc::new(FakeWatcher::default());
        assert_eq!(Backend(a.clone()), Backend(a.clone()));
        assert_ne!(Backend(a.clone()), Backend(b));
        assert_eq!(format!("{:?}", Backend(a)), "Backend");
    }

    #[test]
    fn the_stream_debounces_fake_events() {
        let fake = Arc::new(FakeWatcher::default());
        let spec = spec(fake.clone(), vec!["/d".into(), "/d/sub".into()]);
        let folder = spec.folder;
        let mut stream = watch_stream(&spec);
        fake.wait_until_watching(1);
        assert_eq!(
            fake.watched(),
            vec![vec![PathBuf::from("/d"), "/d/sub".into()]]
        );
        let started = next_within(&mut stream, Duration::from_secs(5));
        assert_eq!(started, Some((folder, WatchEvent::Started)));

        for name in ["a.md", "b.md", "c.md"] {
            fake.emit(RawEvent::Paths(vec![PathBuf::from("/d").join(name)]));
        }
        let (id, event) = next_within(&mut stream, Duration::from_secs(5)).expect("event");
        assert_eq!(id, folder);
        let WatchEvent::Changed(changes) = event else {
            panic!("changes expected, got {event:?}");
        };
        assert_eq!(
            changes.dirs,
            vec![
                PathBuf::from("/d"),
                "/d/a.md".into(),
                "/d/b.md".into(),
                "/d/c.md".into()
            ],
            "one report for the burst"
        );

        fake.emit(RawEvent::Rescan);
        let (_, event) = next_within(&mut stream, Duration::from_secs(5)).expect("event");
        assert_eq!(
            event,
            WatchEvent::Changed(Changes {
                dirs: vec![],
                everything: true
            })
        );

        // Dropping the stream ends the watch.
        drop(stream);
        fake.wait_until_released();
    }

    #[test]
    fn a_watch_that_cannot_start_reports_it() {
        let fake = Arc::new(FakeWatcher::default());
        fake.fail_with("too many watches");
        let mut stream = watch_stream(&spec(fake, vec!["/d".into()]));
        let (_, event) = next_within(&mut stream, Duration::from_secs(5)).expect("event");
        assert_eq!(event, WatchEvent::Failed("too many watches".into()));
        assert_eq!(next_within(&mut stream, Duration::from_secs(5)), None);
    }

    #[test]
    fn a_backend_that_stops_is_reported() {
        let fake = Arc::new(FakeWatcher::default());
        let mut stream = watch_stream(&spec(fake.clone(), vec!["/d".into()]));
        fake.wait_until_watching(1);
        fake.disconnect();
        let (_, started) = next_within(&mut stream, Duration::from_secs(5)).expect("event");
        assert_eq!(started, WatchEvent::Started);
        let (_, event) = next_within(&mut stream, Duration::from_secs(5)).expect("event");
        assert_eq!(
            event,
            WatchEvent::Failed("the folder watcher stopped".into())
        );
    }

    #[test]
    fn a_stream_dropped_mid_burst_ends_the_watch() {
        let fake = Arc::new(FakeWatcher::default());
        let stream = watch_stream(&spec(fake.clone(), vec!["/d".into()]));
        fake.wait_until_watching(1);
        fake.emit(RawEvent::Rescan);
        drop(stream);
        fake.wait_until_released();
    }

    /// The real backend against a temporary directory: creating, renaming
    /// and deleting a file are each reported, debounced, within a couple of
    /// seconds. Files are created until the first event arrives, so the test
    /// does not depend on how fast the watch thread starts.
    #[test]
    fn the_real_watcher_reports_changes_in_a_temp_dir() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        fs::create_dir(root.join("sub")).unwrap();
        let spec = spec(
            Arc::new(NotifyBackend),
            vec![root.clone(), root.join("sub")],
        );
        let mut stream = watch_stream(&spec);
        let started = next_within(&mut stream, Duration::from_secs(5)).map(|(_, event)| event);
        assert_eq!(started, Some(WatchEvent::Started));

        let mut created = None;
        for n in 0..20 {
            let path = root.join(format!("new-{n}.md"));
            fs::write(&path, "x").unwrap();
            if let Some((_, event)) = next_within(&mut stream, Duration::from_millis(500)) {
                created = Some((path, event));
                break;
            }
        }
        let (path, event) = created.expect("a create event within 10 seconds");
        let WatchEvent::Changed(changes) = event else {
            panic!("changes expected, got {event:?}");
        };
        assert!(
            changes.everything || changes.dirs.contains(&root),
            "{changes:?}"
        );

        let wait = Duration::from_secs(3);
        let renamed = root.join("sub/renamed.md");
        fs::rename(&path, &renamed).unwrap();
        let WatchEvent::Changed(changes) = next_within(&mut stream, wait).unwrap().1 else {
            panic!("changes expected");
        };
        assert!(
            changes.everything || changes.dirs.contains(&root.join("sub")),
            "{changes:?}"
        );

        fs::remove_file(&renamed).unwrap();
        let WatchEvent::Changed(changes) = next_within(&mut stream, wait).unwrap().1 else {
            panic!("changes expected");
        };
        assert!(
            changes.everything || changes.dirs.contains(&root.join("sub")),
            "{changes:?}"
        );
    }

    #[test]
    fn the_real_watcher_fails_for_a_missing_folder() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        let (events, _raw) = mpsc::channel();
        assert!(
            NotifyBackend
                .watch(std::slice::from_ref(&gone), events.clone())
                .is_err()
        );
        // A vanished subfolder is fine.
        assert!(
            NotifyBackend
                .watch(&[dir.path().to_owned(), gone], events)
                .is_ok()
        );
    }

    #[test]
    fn failures_explain_the_watch_limit() {
        let limit = notify::Error::new(notify::ErrorKind::MaxFilesWatch);
        assert!(failure(&limit).contains("system limit"));
        assert!(!failure(&notify::Error::generic("x")).contains("system limit"));
        assert!(is_not_found(&notify::Error::path_not_found()));
        assert!(is_not_found(&notify::Error::io(std::io::Error::from(
            std::io::ErrorKind::NotFound
        ))));
        assert!(!is_not_found(&notify::Error::generic("x")));
    }
}
