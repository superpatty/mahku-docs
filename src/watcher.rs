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
//!
//! # Paths in events
//!
//! The app knows each directory by the path it was opened as, which may go
//! through symlinks (`/tmp/notes` on macOS is `/private/tmp/notes`; a
//! symlinked subfolder). `notify` 9 reports events under the path each
//! directory was watched as on every platform: inotify and
//! `ReadDirectoryChangesW` name the watched path, and its `FSEvents` backend,
//! which sees resolved paths, maps them back. One case is left: `FSEvents`
//! keeps one watch per resolved directory, so of two watched paths that lead
//! to the same directory (a symlinked subfolder whose target is also on
//! screen) only the last one gets events. So the watch thread resolves every
//! watched directory when it starts ([`DirAliases`]) and reports a change to
//! any name of a directory under every path it is watched as. A directory
//! that cannot be resolved (it just vanished) is known by its own path only.

use std::any::Any;
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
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

/// The watched directories by what they resolve to, so that an event that
/// names a directory one way can be reported under every path the
/// directory is watched as (see the module documentation).
#[derive(Debug, Default)]
pub struct DirAliases {
    /// Every watched path and every resolved path, to its group.
    groups: HashMap<PathBuf, usize>,
    /// The watched paths of each group: those that lead to one directory.
    members: Vec<Vec<PathBuf>>,
}

impl DirAliases {
    /// Resolves each of `dirs` with [`fs::canonicalize`] (blocking: call it
    /// off the UI thread). A directory that cannot be resolved is known by
    /// its own path only.
    #[must_use]
    pub fn resolve(dirs: &[PathBuf]) -> Self {
        Self::new(
            dirs.iter()
                .map(|dir| (dir.clone(), fs::canonicalize(dir).ok())),
        )
    }

    /// From watched directories and what they resolve to, if known.
    pub fn new(dirs: impl IntoIterator<Item = (PathBuf, Option<PathBuf>)>) -> Self {
        let mut aliases = Self::default();
        for (dir, resolved) in dirs {
            let key = resolved.unwrap_or_else(|| dir.clone());
            let found = aliases
                .groups
                .get(&key)
                .or_else(|| aliases.groups.get(&dir));
            let group = if let Some(&group) = found {
                group
            } else {
                aliases.members.push(Vec::new());
                aliases.members.len() - 1
            };
            if !aliases.members[group].contains(&dir) {
                aliases.members[group].push(dir.clone());
            }
            aliases.groups.entry(key).or_insert(group);
            aliases.groups.entry(dir).or_insert(group);
        }
        aliases
    }

    /// The watched paths of the directory that `path` names, as watched or
    /// resolved; empty if it names no watched directory.
    #[must_use]
    pub fn of(&self, path: &Path) -> &[PathBuf] {
        self.groups
            .get(path)
            .map_or(&[], |&group| self.members[group].as_slice())
    }
}

/// Debounced changes: the directories whose listing may have changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    /// Directories to read again: for every event path, the path itself
    /// (in case it is a watched directory) and its parent, each also under
    /// every path its directory is watched as ([`DirAliases`]). The
    /// application ignores those it has not read.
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
    aliases: DirAliases,
    dirs: BTreeSet<PathBuf>,
    everything: bool,
    first: Option<Instant>,
    last: Option<Instant>,
}

impl Debounce {
    /// A debounce that reports the directories in events under the paths
    /// they are watched as, using `aliases`. ([`Debounce::default`] reports
    /// paths as they come.)
    #[must_use]
    pub fn new(aliases: DirAliases) -> Self {
        Self {
            aliases,
            ..Self::default()
        }
    }

    /// Records `event`, which arrived at `now`.
    pub fn add(&mut self, now: Instant, event: RawEvent) {
        match event {
            RawEvent::Paths(paths) => {
                for path in paths {
                    if let Some(parent) = path.parent() {
                        self.insert(parent);
                    }
                    self.insert(&path);
                }
            }
            RawEvent::Rescan => self.everything = true,
        }
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    /// Records `dir` and the paths its directory is watched as.
    fn insert(&mut self, dir: &Path) {
        self.dirs.extend(self.aliases.of(dir).iter().cloned());
        self.dirs.insert(dir.to_owned());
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

    /// Takes the collected changes, starting over (with the same aliases).
    pub fn take(&mut self) -> Changes {
        self.first = None;
        self.last = None;
        Changes {
            dirs: std::mem::take(&mut self.dirs).into_iter().collect(),
            everything: std::mem::take(&mut self.everything),
        }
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
    // Resolved here, on the watch thread, once per watch.
    let mut debounce = Debounce::new(DirAliases::resolve(dirs));
    if block_on(out.send((folder, WatchEvent::Started))).is_err() {
        return;
    }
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

    #[test]
    fn aliases_name_every_watched_path_of_a_directory() {
        let p = PathBuf::from;
        let aliases = DirAliases::new([
            // A root opened through a symlink, as on macOS.
            (p("/tmp/x"), Some(p("/private/tmp/x"))),
            // A subfolder and a symlink to it, both watched (twice, even).
            (p("/tmp/x/real"), Some(p("/private/tmp/x/real"))),
            (p("/tmp/x/link"), Some(p("/private/tmp/x/real"))),
            (p("/tmp/x/link"), Some(p("/private/tmp/x/real"))),
            // Vanished before it could be resolved.
            (p("/tmp/x/gone"), None),
            // Already resolved, and a later path that resolves to it.
            (p("/r"), None),
            (p("/s"), Some(p("/r"))),
            // Resolved differently twice (it was replaced meanwhile).
            (p("/t"), Some(p("/t1"))),
            (p("/t"), Some(p("/t2"))),
        ]);
        let of = |path: &str| aliases.of(Path::new(path)).to_vec();
        assert_eq!(of("/tmp/x"), [p("/tmp/x")]);
        assert_eq!(of("/private/tmp/x"), [p("/tmp/x")]);
        let both = [p("/tmp/x/real"), p("/tmp/x/link")];
        assert_eq!(of("/tmp/x/real"), both);
        assert_eq!(of("/tmp/x/link"), both);
        assert_eq!(of("/private/tmp/x/real"), both);
        assert_eq!(of("/tmp/x/gone"), [p("/tmp/x/gone")]);
        assert_eq!(of("/s"), [p("/r"), p("/s")]);
        assert_eq!(of("/t2"), [p("/t")]);
        assert_eq!(of("/tmp/x/real/a.md"), Vec::<PathBuf>::new());
        assert_eq!(of("/elsewhere"), Vec::<PathBuf>::new());
    }

    #[test]
    fn events_are_reported_under_the_watched_paths() {
        let p = PathBuf::from;
        let mut debounce = Debounce::new(DirAliases::new([
            (p("/tmp/x"), Some(p("/private/tmp/x"))),
            (p("/tmp/x/real"), Some(p("/private/tmp/x/real"))),
            (p("/tmp/x/link"), Some(p("/private/tmp/x/real"))),
        ]));
        let now = Instant::now();
        // A resolved path, and a path under one of two links to a folder.
        debounce.add(now, RawEvent::Paths(vec![p("/private/tmp/x/a.md")]));
        debounce.add(now, RawEvent::Paths(vec![p("/tmp/x/link/b.md")]));
        assert_eq!(
            debounce.take().dirs,
            vec![
                p("/private/tmp/x"),
                p("/private/tmp/x/a.md"),
                p("/tmp/x"),
                p("/tmp/x/link"),
                p("/tmp/x/link/b.md"),
                p("/tmp/x/real"),
            ]
        );
        // The aliases outlive a report. A watched folder itself removed:
        debounce.add(now, RawEvent::Paths(vec![p("/private/tmp/x/real")]));
        assert_eq!(
            debounce.take().dirs,
            vec![
                p("/private/tmp/x"),
                p("/private/tmp/x/real"),
                p("/tmp/x"),
                p("/tmp/x/link"),
                p("/tmp/x/real"),
            ]
        );
    }

    #[test]
    fn resolving_knows_present_and_vanished_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_owned();
        let gone = root.join("gone");
        let aliases = DirAliases::resolve(&[root.clone(), gone.clone()]);
        let resolved = fs::canonicalize(&root).unwrap();
        assert_eq!(aliases.of(&resolved), std::slice::from_ref(&root));
        assert_eq!(aliases.of(&root), std::slice::from_ref(&root));
        assert_eq!(aliases.of(&gone), std::slice::from_ref(&gone));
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

    /// A backend that reports resolved paths for a folder watched through
    /// a symlink: the stream reports them under the watched paths.
    #[cfg(unix)]
    #[test]
    fn the_stream_maps_resolved_paths_to_a_symlinked_folder() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        fs::create_dir_all(real.join("sub")).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let resolved = fs::canonicalize(&real).unwrap();

        let fake = Arc::new(FakeWatcher::default());
        let mut stream = watch_stream(&spec(fake.clone(), vec![link.clone(), link.join("sub")]));
        fake.wait_until_watching(1);
        let (_, started) = next_within(&mut stream, Duration::from_secs(5)).expect("event");
        assert_eq!(started, WatchEvent::Started);

        fake.emit(RawEvent::Paths(vec![resolved.join("sub").join("a.md")]));
        let (_, event) = next_within(&mut stream, Duration::from_secs(5)).expect("event");
        let WatchEvent::Changed(changes) = event else {
            panic!("changes expected, got {event:?}");
        };
        assert!(changes.dirs.contains(&link.join("sub")), "{changes:?}");
        assert!(!changes.dirs.contains(&link), "{changes:?}");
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
    /// does not depend on how fast the watch thread starts. The directory is
    /// used as the temp dir gives it, not resolved: on macOS it goes through
    /// a symlink (`/var` is `/private/var`).
    #[test]
    fn the_real_watcher_reports_changes_in_a_temp_dir() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_owned();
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

    /// Collects changes from `stream` until every one of `dirs` has been
    /// reported (or everything was), for up to `wait`.
    #[cfg(unix)]
    fn changes_until(
        stream: &mut async_mpsc::Receiver<(FolderId, WatchEvent)>,
        dirs: &[PathBuf],
        wait: Duration,
    ) {
        let end = Instant::now() + wait;
        let mut seen = BTreeSet::new();
        while !dirs.iter().all(|dir| seen.contains(dir)) {
            let left = end.saturating_duration_since(Instant::now());
            match next_within(stream, left) {
                Some((_, WatchEvent::Changed(changes))) if changes.everything => return,
                Some((_, WatchEvent::Changed(changes))) => seen.extend(changes.dirs),
                other => panic!("waiting for {dirs:?}, saw {seen:?}, then {other:?}"),
            }
        }
    }

    /// The real backend on a folder watched through a symlink to it, with a
    /// symlinked subfolder (`alias`) whose target (`sub`) is watched too:
    /// a change in the shared directory is reported under both paths.
    /// `FSEvents` keeps one watch per resolved directory and reports its
    /// events under the path watched last, so on macOS `alias` (watched
    /// before `sub`) is only reported through [`DirAliases`].
    #[cfg(unix)]
    #[test]
    fn the_real_watcher_reports_changes_through_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        fs::create_dir_all(real.join("sub")).unwrap();
        std::os::unix::fs::symlink("sub", real.join("alias")).unwrap();
        let root = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &root).unwrap();
        let (alias, sub) = (root.join("alias"), root.join("sub"));
        let spec = spec(
            Arc::new(NotifyBackend),
            vec![root.clone(), alias.clone(), sub.clone()],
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
        fs::rename(&path, sub.join("renamed.md")).unwrap();
        changes_until(&mut stream, &[alias.clone(), sub.clone()], wait);
        fs::remove_file(alias.join("renamed.md")).unwrap();
        changes_until(&mut stream, &[alias, sub], wait);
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
