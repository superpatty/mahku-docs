//! Hot exit: the unsaved document in the editor (Markdown or plain text)
//! survives closing the app.
//!
//! The open document's unsaved buffer is kept in one file, `session.json`, in
//! the per-user state directory (see [`default_dir`]). Closing the window
//! writes it and exits without asking; the next start restores it. Saving the
//! document, discarding it, or undoing every change removes the file.
//!
//! # Layout
//!
//! ```text
//! <state dir>/            mode 0700 on Unix
//!   lock                  held (OS advisory lock) by the instance that owns the session
//!   session.json          the stored buffer, mode 0600; written atomically
//!   session.json.tmp      a write in progress (renamed over session.json)
//!   session.json.corrupt-<time>   unreadable data, moved aside at startup
//!   folder.json           the remembered sidebar, mode 0600; written atomically
//! ```
//!
//! The remembered sidebar (open folder, expanded subfolders) is kept next to
//! it in `folder.json`; see [`workspace`].
//!
//! `session.json` holds the document's text exactly (JSON strings keep line
//! endings, a byte-order mark and the final newline), its path (absolute;
//! absent for an untitled document), a fingerprint of the file contents the
//! edits are based on, the view mode and the cursor.
//!
//! # Seam
//!
//! Everything here takes the state directory as a parameter and does blocking
//! I/O; the application wraps the calls in iced tasks so `update` stays free
//! of I/O. [`Writer`] is the pure debounce and ordering state machine, driven
//! by [`ticks`], and is tested without real sleeps.
//!
//! # Second instance
//!
//! The first instance takes the lock file and owns the session. A second
//! instance that finds it locked does not read or write the session at all
//! ([`Startup::Locked`]); it shows a note and closing it asks to save, as
//! before hot exit. The OS releases the lock when the owner exits, even after
//! a crash or `kill -9`.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use iced::futures::channel::mpsc;
use serde::{Deserialize, Serialize};

use crate::app::ViewMode;
use crate::file_io::{self, FileError};
use crate::workspace::{self, SidebarLoad};

/// Environment variable that overrides the state directory, e.g. to point
/// tests or a trial run at a temporary directory.
pub const STATE_DIR_ENV: &str = "MAHKU_STATE_DIR";

/// The file that holds the stored buffer.
pub const SESSION_FILE: &str = "session.json";

/// The lock file held by the instance that owns the session.
pub const LOCK_FILE: &str = "lock";

/// The version of the `session.json` format this build reads and writes.
pub const FORMAT: u32 = 1;

/// How often [`ticks`] fires while there are unwritten changes.
pub const TICK: Duration = Duration::from_millis(500);

/// Ticks without a change before the buffer is written (1 to 1.5 seconds).
pub const IDLE_TICKS: u32 = 3;

/// Ticks after the first unwritten change before the buffer is written even
/// while typing continues (about 5 seconds).
pub const MAX_WAIT_TICKS: u32 = 10;

/// The state directory: [`STATE_DIR_ENV`] if set, otherwise the platform's
/// per-user state directory plus `mahku-docs`. `None` if neither is known.
///
/// - Linux and other Unix: `$XDG_STATE_HOME/mahku-docs`, or
///   `~/.local/state/mahku-docs`.
/// - macOS: `~/Library/Application Support/mahku-docs`.
/// - Windows: `%LOCALAPPDATA%\mahku-docs`.
#[must_use]
pub fn default_dir() -> Option<PathBuf> {
    state_dir_from(|key| std::env::var_os(key))
}

/// [`default_dir`] with the environment given as a lookup function.
pub fn state_dir_from(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if let Some(dir) = env(STATE_DIR_ENV).filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    platform_dir(&env).map(|dir| dir.join(crate::APP_ID))
}

/// An absolute path from an environment variable; relative values are
/// ignored, as the XDG base directory specification asks.
fn absolute_var(env: &impl Fn(&str) -> Option<OsString>, key: &str) -> Option<PathBuf> {
    env(key)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

#[cfg(windows)]
fn platform_dir(env: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    absolute_var(env, "LOCALAPPDATA")
}

#[cfg(target_os = "macos")]
fn platform_dir(env: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    absolute_var(env, "HOME").map(|home| home.join("Library/Application Support"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn platform_dir(env: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    absolute_var(env, "XDG_STATE_HOME")
        .or_else(|| absolute_var(env, "HOME").map(|home| home.join(".local/state")))
}

/// A short summary of a text: its length and 64-bit FNV-1a hash. Stable
/// across builds and platforms, unlike the standard library's hasher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint {
    len: u64,
    hash: u64,
}

impl Fingerprint {
    /// The fingerprint of `text`.
    #[must_use]
    pub fn of(text: &str) -> Self {
        let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        Self {
            len: text.len() as u64,
            hash,
        }
    }

    fn parse(value: &str) -> Option<Self> {
        let (len, hash) = value.split_once(':')?;
        Some(Self {
            len: len.parse().ok()?,
            hash: u64::from_str_radix(hash, 16).ok()?,
        })
    }
}

impl fmt::Display for Fingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{:016x}", self.len, self.hash)
    }
}

/// What the unsaved edits of a file are based on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Baseline {
    /// No known file contents: an untitled document, or a file that was
    /// missing or unreadable.
    Absent,
    /// The file had these contents.
    Contents(Fingerprint),
}

impl Baseline {
    /// The baseline for a document whose last loaded or saved text is
    /// `saved` (`None` when nothing on disk matches).
    #[must_use]
    pub fn of(saved: Option<&str>) -> Self {
        saved.map_or(Self::Absent, |text| Self::Contents(Fingerprint::of(text)))
    }
}

/// One document's unsaved buffer, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredDoc {
    /// Where the document is saved; `None` for an untitled document.
    pub path: Option<PathBuf>,
    /// The editor text, byte for byte.
    pub text: String,
    /// What the edits are based on.
    pub baseline: Baseline,
    /// Which panes were visible.
    pub view_mode: ViewMode,
    /// The cursor: line and byte column.
    pub cursor: (usize, usize),
}

impl StoredDoc {
    /// The name to show for the document.
    #[must_use]
    pub fn display_name(&self) -> String {
        self.path.as_deref().map_or_else(
            || crate::markdown_doc::UNTITLED.to_owned(),
            crate::document::display_name,
        )
    }
}

/// `session.json` on disk.
#[derive(Debug, Serialize, Deserialize)]
struct SessionFile {
    format: u32,
    document: DocFile,
}

#[derive(Debug, Serialize, Deserialize)]
struct DocFile {
    /// The path, when it is valid Unicode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    /// The path's raw bytes, for Unix paths that are not valid Unicode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path_bytes: Option<Vec<u8>>,
    text: String,
    /// `len:hash` of the file contents the edits are based on, if any.
    #[serde(default)]
    baseline: Option<String>,
    #[serde(default)]
    view_mode: String,
    #[serde(default)]
    cursor: [usize; 2],
}

fn view_mode_name(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::Split => "split",
        ViewMode::Editor => "editor",
        ViewMode::Preview => "preview",
    }
}

fn view_mode_from(name: &str) -> ViewMode {
    match name {
        "editor" => ViewMode::Editor,
        "preview" => ViewMode::Preview,
        _ => ViewMode::Split,
    }
}

#[cfg(unix)]
#[allow(
    clippy::unnecessary_wraps,
    reason = "same signature as the non-Unix version, which can fail"
)]
pub(crate) fn path_bytes(path: &Path) -> Option<Vec<u8>> {
    use std::os::unix::ffi::OsStrExt;
    Some(path.as_os_str().as_bytes().to_vec())
}

#[cfg(not(unix))]
pub(crate) fn path_bytes(_path: &Path) -> Option<Vec<u8>> {
    // Windows paths that are not valid Unicode are stored as untitled: the
    // text is kept, the file association is not.
    None
}

#[cfg(unix)]
#[allow(
    clippy::unnecessary_wraps,
    reason = "same signature as the non-Unix version, which can fail"
)]
pub(crate) fn path_from_bytes(bytes: Vec<u8>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Some(OsString::from_vec(bytes).into())
}

#[cfg(not(unix))]
pub(crate) fn path_from_bytes(_bytes: Vec<u8>) -> Option<PathBuf> {
    None
}

/// Serializes `doc`; relative paths are made absolute so the next start
/// finds the file from any working directory.
fn encode(doc: &StoredDoc) -> Vec<u8> {
    let path = doc
        .path
        .as_deref()
        .map(|path| std::path::absolute(path).unwrap_or_else(|_| path.to_owned()));
    let (text_path, raw_path) = match path.as_deref().map(|path| (path.to_str(), path)) {
        Some((Some(text), _)) => (Some(text.to_owned()), None),
        Some((None, path)) => (None, path_bytes(path)),
        None => (None, None),
    };
    let file = SessionFile {
        format: FORMAT,
        document: DocFile {
            path: text_path,
            path_bytes: raw_path,
            text: doc.text.clone(),
            baseline: match doc.baseline {
                Baseline::Absent => None,
                Baseline::Contents(fingerprint) => Some(fingerprint.to_string()),
            },
            view_mode: view_mode_name(doc.view_mode).to_owned(),
            cursor: [doc.cursor.0, doc.cursor.1],
        },
    };
    serde_json::to_vec_pretty(&file).expect("session data always serializes")
}

/// Parses `session.json`, or says why it cannot be used.
fn decode(bytes: &[u8]) -> Result<StoredDoc, String> {
    let file: SessionFile = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if file.format != FORMAT {
        return Err(format!("unsupported format version {}", file.format));
    }
    let document = file.document;
    let baseline = match document.baseline {
        None => Baseline::Absent,
        Some(value) => Baseline::Contents(
            Fingerprint::parse(&value).ok_or_else(|| format!("bad baseline {value:?}"))?,
        ),
    };
    let path = match (document.path, document.path_bytes) {
        (Some(path), _) => Some(PathBuf::from(path)),
        (None, Some(bytes)) => path_from_bytes(bytes),
        (None, None) => None,
    };
    Ok(StoredDoc {
        path,
        text: document.text,
        baseline,
        view_mode: view_mode_from(&document.view_mode),
        cursor: (document.cursor[0], document.cursor[1]),
    })
}

/// Creates `dir` (and its parents) if needed; on Unix new directories get
/// mode 0700. An existing directory keeps its permissions.
pub(crate) fn ensure_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

/// Options that open a file for writing; on Unix a new file gets mode 0600.
fn private_file() -> fs::OpenOptions {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}

/// Writes `bytes` to `dir/name` atomically: to a temporary file first, flushed
/// to disk, then renamed over the target. A crash leaves either the old or the
/// new file, never a partial one.
pub(crate) fn write_atomic(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let temp = dir.join(format!("{name}.tmp"));
    let mut file = private_file().truncate(true).open(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temp, dir.join(name))?;
    sync_dir(dir);
    Ok(())
}

/// Flushes a directory entry change (a rename) to disk where the platform
/// supports it. Best effort: the rename itself already happened.
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(dir) = fs::File::open(dir) {
        let _ = dir.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Moves a bad session file aside (next to it, with a `.corrupt-<time>`
/// suffix) so it is kept for inspection but no longer loaded.
pub(crate) fn move_aside(file: &Path) -> io::Result<PathBuf> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let mut target = file.with_file_name(format!("{name}.corrupt-{seconds}"));
    let mut n = 1;
    while target.exists() {
        n += 1;
        target = file.with_file_name(format!("{name}.corrupt-{seconds}-{n}"));
    }
    fs::rename(file, &target)?;
    Ok(target)
}

/// Why the session directory could not be opened.
#[derive(Debug)]
pub enum OpenError {
    /// Another instance holds the lock.
    Locked,
    /// The directory or lock file could not be created or opened.
    Io(io::Error),
}

/// The session store owned by this instance: the state directory and the
/// held lock. Cloning shares the lock; it is released when the last clone is
/// dropped or the process exits.
#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
    lock: Arc<fs::File>,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl PartialEq for Store {
    fn eq(&self, other: &Self) -> bool {
        self.dir == other.dir && Arc::ptr_eq(&self.lock, &other.lock)
    }
}

impl Store {
    /// Creates the state directory if needed and takes its lock.
    ///
    /// # Errors
    ///
    /// [`OpenError::Locked`] if another instance holds the lock,
    /// [`OpenError::Io`] if the directory or lock file cannot be used.
    pub fn open(dir: &Path) -> Result<Self, OpenError> {
        ensure_dir(dir).map_err(OpenError::Io)?;
        let lock = private_file()
            .open(dir.join(LOCK_FILE))
            .map_err(OpenError::Io)?;
        match lock.try_lock() {
            Ok(()) => Ok(Self {
                dir: dir.to_owned(),
                lock: Arc::new(lock),
            }),
            Err(fs::TryLockError::WouldBlock) => Err(OpenError::Locked),
            Err(fs::TryLockError::Error(error)) => Err(OpenError::Io(error)),
        }
    }

    /// The state directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The path of `session.json`.
    #[must_use]
    pub fn session_file(&self) -> PathBuf {
        self.dir.join(SESSION_FILE)
    }

    /// Reads the stored buffer, if there is one.
    ///
    /// # Errors
    ///
    /// Returns why the data cannot be used (unreadable, truncated, not this
    /// format). The caller decides what to do with the file; see
    /// [`startup`].
    pub fn load(&self) -> Result<Option<StoredDoc>, String> {
        match fs::read(self.session_file()) {
            Ok(bytes) => decode(&bytes).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Stores `doc`, or removes the stored buffer when `doc` is `None`.
    ///
    /// # Errors
    ///
    /// Returns the operating system's error message if writing fails.
    pub fn write(&self, doc: Option<&StoredDoc>) -> Result<(), String> {
        let result = match doc {
            Some(doc) => ensure_dir(&self.dir)
                .and_then(|()| write_atomic(&self.dir, SESSION_FILE, &encode(doc))),
            None => match fs::remove_file(self.session_file()) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                other => other,
            },
        };
        result.map_err(|error| error.to_string())
    }
}

/// A stored buffer together with the current state of its file on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restorable {
    /// The stored buffer.
    pub doc: StoredDoc,
    /// The file's current contents; `None` for an untitled document.
    pub disk: Option<Result<String, FileError>>,
}

/// How the file on disk differs from what the stored edits are based on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Conflict {
    /// The file has other contents now.
    Changed,
    /// The file no longer exists.
    Missing,
    /// The file could not be read.
    Unreadable(FileError),
}

impl Restorable {
    /// Reads the file `doc` belongs to, if it has one.
    #[must_use]
    pub fn check(doc: StoredDoc) -> Self {
        let disk = doc.path.as_deref().map(file_io::read_text);
        Self { doc, disk }
    }

    /// The text the restored document counts as saved: empty for an untitled
    /// document, the file's contents, or `None` if the file cannot be read.
    #[must_use]
    pub fn saved(&self) -> Option<String> {
        match &self.disk {
            None => Some(String::new()),
            Some(Ok(text)) => Some(text.clone()),
            Some(Err(_)) => None,
        }
    }

    /// Whether the file changed since the edits were stored. A file that now
    /// holds exactly the stored text is not a conflict (the document is just
    /// clean).
    #[must_use]
    pub fn conflict(&self) -> Option<Conflict> {
        match &self.disk {
            None => None,
            Some(Ok(text)) if *text == self.doc.text => None,
            Some(Ok(text)) => {
                (self.doc.baseline != Baseline::of(Some(text))).then_some(Conflict::Changed)
            }
            Some(Err(FileError::NotFound)) => {
                (self.doc.baseline != Baseline::Absent).then_some(Conflict::Missing)
            }
            Some(Err(error)) => Some(Conflict::Unreadable(error.clone())),
        }
    }
}

/// The result of opening the session at startup.
#[derive(Debug, Clone, PartialEq)]
pub enum Startup {
    /// Another instance owns the session; this one does not use it.
    Locked,
    /// The session cannot be used; the message says why.
    Unavailable(String),
    /// This instance owns the session.
    Ready {
        /// The store, holding the lock.
        store: Store,
        /// Something the user should know (bad data moved aside).
        notice: Option<String>,
        /// The stored buffer, checked against its file.
        stored: Option<Restorable>,
        /// Whether the stored buffer belongs to the file given on the
        /// command line.
        for_file: bool,
        /// The remembered sidebar ([`workspace`]).
        sidebar: Box<SidebarLoad>,
    },
}

/// Opens the session in `dir`: takes the lock, loads the stored buffer and
/// checks it against its file, and loads the remembered sidebar. `file` is
/// the Markdown or plain text file from the command line, if any, to tell
/// whether the buffer belongs to it.
///
/// Unusable data is moved aside and reported in the notice. If it cannot be
/// moved, the session is not used at all, so it is never overwritten.
#[must_use]
pub fn startup(dir: &Path, file: Option<&Path>) -> Startup {
    let store = match Store::open(dir) {
        Ok(store) => store,
        Err(OpenError::Locked) => return Startup::Locked,
        Err(OpenError::Io(error)) => {
            return Startup::Unavailable(format!(
                "Unsaved work is not kept when closing: could not use {}: {error}.",
                dir.display()
            ));
        }
    };
    let (stored, notice) = match store.load() {
        Ok(stored) => (stored, None),
        Err(reason) => match move_aside(&store.session_file()) {
            Ok(moved) => (
                None,
                Some(format!(
                    "Could not restore the last session ({reason}). The data was moved to {}.",
                    moved.display()
                )),
            ),
            Err(error) => {
                return Startup::Unavailable(format!(
                    "Unsaved work is not kept when closing: {} cannot be read ({reason}) or \
                     moved aside ({error}).",
                    store.session_file().display()
                ));
            }
        },
    };
    let for_file = match (&stored, file) {
        (Some(doc), Some(file)) => doc
            .path
            .as_deref()
            .is_some_and(|path| same_file(path, file)),
        _ => false,
    };
    let sidebar = Box::new(workspace::load(&store));
    Startup::Ready {
        sidebar,
        store,
        notice,
        stored: stored.map(Restorable::check),
        for_file,
    }
}

/// Whether two paths name the same file: compared after resolving symlinks
/// when both exist, as absolute paths otherwise.
fn same_file(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => std::path::absolute(a).ok() == std::path::absolute(b).ok(),
    }
}

/// A stream that yields every [`TICK`] until it is dropped. Runs a small
/// timer thread, which ends once the stream is gone.
#[must_use]
pub fn ticks() -> mpsc::Receiver<()> {
    ticks_every(TICK)
}

/// [`ticks`] with the given period.
#[must_use]
pub fn ticks_every(period: Duration) -> mpsc::Receiver<()> {
    let (mut sender, receiver) = mpsc::channel(1);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(period);
            if let Err(error) = sender.try_send(())
                && error.is_disconnected()
            {
                break;
            }
        }
    });
    receiver
}

/// When to write the stored buffer, and that only one write runs at a time.
///
/// - [`Writer::changed`] after an edit: written once nothing changed for
///   [`IDLE_TICKS`] ticks, or after [`MAX_WAIT_TICKS`] ticks of continuous
///   changes.
/// - [`Writer::changed_now`] after a save, discard or document switch, and
///   [`Writer::flush`] on close: written right away.
/// - At most one write is in flight. A change during a write waits for it to
///   finish, then starts the next one, so writes reach the disk in order and
///   an older write can never land after a newer one. Each write carries a
///   sequence number; a result for any other number is ignored.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Writer {
    changed: bool,
    urgent: bool,
    failed: bool,
    idle: u32,
    waiting: u32,
    in_flight: Option<u64>,
    last: u64,
}

impl Writer {
    /// The stored state may be out of date: write after the debounce.
    pub fn changed(&mut self) {
        self.changed = true;
        self.idle = 0;
    }

    /// The stored state is out of date: write as soon as possible.
    pub fn changed_now(&mut self) {
        self.changed();
        self.urgent = true;
    }

    /// Write anything not yet written right away (closing). A failed last
    /// write is retried.
    pub fn flush(&mut self) {
        if self.changed || self.failed {
            self.changed_now();
        }
    }

    /// One [`TICK`] passed.
    pub fn tick(&mut self) {
        if self.changed {
            self.idle += 1;
            self.waiting += 1;
        }
    }

    /// Whether [`ticks`] are needed to make progress.
    #[must_use]
    pub fn wants_ticks(&self) -> bool {
        self.changed
    }

    /// Whether a write should start now.
    #[must_use]
    pub fn is_due(&self) -> bool {
        self.changed
            && self.in_flight.is_none()
            && (self.urgent || self.idle >= IDLE_TICKS || self.waiting >= MAX_WAIT_TICKS)
    }

    /// Records that a write of the current state started; returns its
    /// sequence number.
    pub fn start(&mut self) -> u64 {
        self.last += 1;
        self.in_flight = Some(self.last);
        self.changed = false;
        self.urgent = false;
        self.failed = false;
        self.idle = 0;
        self.waiting = 0;
        self.last
    }

    /// Records that write `seq` finished. Returns `false` (and changes
    /// nothing) if `seq` is not the write in flight.
    pub fn finish(&mut self, seq: u64, ok: bool) -> bool {
        if self.in_flight != Some(seq) {
            return false;
        }
        self.in_flight = None;
        self.failed = !ok;
        true
    }

    /// Whether a write is in flight.
    #[must_use]
    pub fn is_writing(&self) -> bool {
        self.in_flight.is_some()
    }

    /// Whether the stored state is up to date: nothing changed since the last
    /// write, which finished and succeeded.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        !self.changed && self.in_flight.is_none() && !self.failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::futures::StreamExt;
    use iced::futures::executor::block_on;

    const TRICKY: &str = "\u{feff}# Title\r\n\r\nmixed\nendings\rhere\ttab  \n\n\n";

    fn doc(path: Option<&Path>, text: &str, baseline: Baseline) -> StoredDoc {
        StoredDoc {
            path: path.map(Path::to_owned),
            text: text.to_owned(),
            baseline,
            view_mode: ViewMode::Editor,
            cursor: (1, 2),
        }
    }

    fn untitled(text: &str) -> StoredDoc {
        doc(None, text, Baseline::Absent)
    }

    fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let pairs: Vec<(String, OsString)> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), OsString::from(v)))
            .collect();
        move |key| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// Whether file permissions apply (they do not for root).
    #[cfg(unix)]
    fn permissions_apply(dir: &Path) -> bool {
        use std::os::unix::fs::PermissionsExt;
        let probe = dir.join("probe");
        fs::write(&probe, "x").unwrap();
        fs::set_permissions(&probe, fs::Permissions::from_mode(0o000)).unwrap();
        let applies = fs::read(&probe).is_err();
        fs::remove_file(&probe).unwrap();
        applies
    }

    #[test]
    fn the_override_wins_over_the_platform_directory() {
        let env = env_of(&[(STATE_DIR_ENV, "/tmp/x"), ("HOME", "/home/u")]);
        assert_eq!(state_dir_from(env), Some(PathBuf::from("/tmp/x")));
        // An empty override counts as unset.
        let env = env_of(&[(STATE_DIR_ENV, ""), ("HOME", "/home/u")]);
        assert_ne!(state_dir_from(env), Some(PathBuf::new()));
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn xdg_state_home_then_local_state() {
        let env = env_of(&[("XDG_STATE_HOME", "/s"), ("HOME", "/home/u")]);
        assert_eq!(state_dir_from(env), Some(PathBuf::from("/s/mahku-docs")));
        let env = env_of(&[("XDG_STATE_HOME", "relative"), ("HOME", "/home/u")]);
        assert_eq!(
            state_dir_from(env),
            Some(PathBuf::from("/home/u/.local/state/mahku-docs"))
        );
        assert_eq!(state_dir_from(env_of(&[])), None);
        assert_eq!(state_dir_from(env_of(&[("HOME", "rel")])), None);
    }

    #[test]
    fn the_real_default_is_absolute_or_overridden() {
        if let Some(dir) = default_dir()
            && std::env::var_os(STATE_DIR_ENV).is_none()
        {
            assert!(dir.is_absolute());
            assert!(dir.ends_with(crate::APP_ID));
        }
    }

    #[test]
    fn fingerprints_are_stable_and_round_trip() {
        let fingerprint = Fingerprint::of("hello");
        assert_eq!(fingerprint.to_string(), "5:a430d84680aabd0b");
        assert_eq!(
            Fingerprint::parse(&fingerprint.to_string()),
            Some(fingerprint)
        );
        assert_ne!(Fingerprint::of("hello"), Fingerprint::of("hellp"));
        for bad in ["", "5", "x:1", "5:zz"] {
            assert_eq!(Fingerprint::parse(bad), None, "{bad:?}");
        }
        assert_eq!(Baseline::of(None), Baseline::Absent);
        assert_eq!(Baseline::of(Some("hello")), Baseline::Contents(fingerprint));
    }

    #[test]
    fn stored_documents_round_trip_byte_exact() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(store.dir(), dir.path());
        assert_eq!(store.load(), Ok(None));

        for text in [TRICKY, "", "no trailing newline", "\n", "é ü 日本 🙂\r\n"] {
            let file = dir.path().join("a b.md");
            let original = doc(Some(&file), text, Baseline::of(Some("base")));
            store.write(Some(&original)).unwrap();
            assert_eq!(store.load(), Ok(Some(original)));

            let original = untitled(text);
            store.write(Some(&original)).unwrap();
            assert_eq!(store.load(), Ok(Some(original)));
        }
        // No temporary file is left behind.
        assert!(!dir.path().join("session.json.tmp").exists());

        store.write(None).unwrap();
        assert_eq!(store.load(), Ok(None));
        store.write(None).unwrap(); // removing nothing is fine
    }

    #[test]
    fn view_modes_are_stored_by_name() {
        for mode in ViewMode::ALL {
            assert_eq!(view_mode_from(view_mode_name(mode)), mode);
        }
        assert_eq!(view_mode_from("nonsense"), ViewMode::Split);
    }

    #[test]
    fn relative_paths_are_stored_absolute() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        store
            .write(Some(&doc(Some(Path::new("rel.md")), "x", Baseline::Absent)))
            .unwrap();
        let path = store.load().unwrap().unwrap().path.unwrap();
        assert!(path.is_absolute());
        assert!(path.ends_with("rel.md"));
    }

    #[cfg(unix)]
    #[test]
    fn non_unicode_paths_round_trip() {
        use std::os::unix::ffi::OsStrExt;

        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let path = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/a\xffb.md"));
        let original = doc(Some(path), "x", Baseline::Absent);
        store.write(Some(&original)).unwrap();
        assert_eq!(store.load().unwrap().unwrap().path.as_deref(), Some(path));
    }

    #[cfg(unix)]
    #[test]
    fn files_are_private() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("state/mahku-docs");
        let store = Store::open(&dir).unwrap();
        store.write(Some(&untitled("secret"))).unwrap();
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&parent.path().join("state")), 0o700);
        assert_eq!(mode(&dir.join(SESSION_FILE)), 0o600);
        assert_eq!(mode(&dir.join(LOCK_FILE)), 0o600);
    }

    #[test]
    fn writing_recreates_a_deleted_directory() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("state");
        let store = Store::open(&dir).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        store.write(Some(&untitled("x"))).unwrap();
        assert_eq!(store.load(), Ok(Some(untitled("x"))));
    }

    #[test]
    fn write_failures_are_reported() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("state");
        let store = Store::open(&dir).unwrap();
        // A directory where the session file should be: neither writing
        // (renaming over it) nor removing works.
        fs::create_dir(store.session_file()).unwrap();
        fs::write(store.session_file().join("keep"), "x").unwrap();
        assert!(store.write(Some(&untitled("x"))).is_err());
        assert!(store.write(None).is_err());
    }

    #[test]
    fn a_second_open_is_locked_until_the_first_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let first = Store::open(dir.path()).unwrap();
        assert!(matches!(Store::open(dir.path()), Err(OpenError::Locked)));
        assert_eq!(startup(dir.path(), None), Startup::Locked);

        let clone = first.clone();
        assert_eq!(clone, first);
        assert!(format!("{first:?}").contains("Store"));
        drop(first);
        assert!(matches!(Store::open(dir.path()), Err(OpenError::Locked)));
        drop(clone);
        let second = Store::open(dir.path()).unwrap();
        let other = tempfile::tempdir().unwrap();
        assert_ne!(second, Store::open(other.path()).unwrap());
    }

    #[test]
    fn an_unusable_directory_is_reported() {
        let parent = tempfile::tempdir().unwrap();
        let file = parent.path().join("not-a-dir");
        fs::write(&file, "x").unwrap();
        assert!(matches!(Store::open(&file), Err(OpenError::Io(_))));
        let Startup::Unavailable(message) = startup(&file, None) else {
            panic!("unavailable expected");
        };
        assert!(message.contains("not-a-dir"), "{message}");
    }

    #[test]
    fn startup_without_a_session() {
        let dir = tempfile::tempdir().unwrap();
        let Startup::Ready {
            notice,
            stored,
            for_file,
            ..
        } = startup(dir.path(), Some(Path::new("x.md")))
        else {
            panic!("ready expected");
        };
        assert_eq!((notice, stored, for_file), (None, None, false));
    }

    fn store_in(dir: &Path, doc: &StoredDoc) {
        let store = Store::open(dir).unwrap();
        store.write(Some(doc)).unwrap();
    }

    #[test]
    fn startup_restores_an_untitled_buffer() {
        let dir = tempfile::tempdir().unwrap();
        store_in(dir.path(), &untitled(TRICKY));
        let Startup::Ready {
            stored, for_file, ..
        } = startup(dir.path(), None)
        else {
            panic!("ready expected");
        };
        let stored = stored.unwrap();
        assert_eq!(stored.doc, untitled(TRICKY));
        assert_eq!(stored.disk, None);
        assert_eq!(stored.saved(), Some(String::new()));
        assert_eq!(stored.conflict(), None);
        assert!(!for_file);
    }

    #[test]
    fn startup_tells_whether_the_buffer_belongs_to_the_command_line_file() {
        let dir = tempfile::tempdir().unwrap();
        let docs = tempfile::tempdir().unwrap();
        let file = docs.path().join("notes.md");
        fs::write(&file, "base").unwrap();
        store_in(
            dir.path(),
            &doc(Some(&file), "edited", Baseline::of(Some("base"))),
        );

        let for_file = |cli: &Path| match startup(dir.path(), Some(cli)) {
            Startup::Ready { for_file, .. } => for_file,
            other => panic!("{other:?}"),
        };
        assert!(for_file(&file));
        assert!(for_file(&docs.path().join("./notes.md")));
        assert!(!for_file(&docs.path().join("other.md")));

        store_in(dir.path(), &untitled("x"));
        assert!(!for_file(&file));
    }

    #[test]
    fn same_file_falls_back_to_absolute_paths() {
        assert!(same_file(
            Path::new("missing.md"),
            Path::new("./missing.md")
        ));
        assert!(!same_file(Path::new("missing.md"), Path::new("other.md")));
    }

    #[test]
    fn conflicts_compare_the_file_with_the_baseline() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("doc.md");
        let stored = doc(Some(&file), "edited", Baseline::of(Some("base")));

        // Missing file.
        let check = Restorable::check(stored.clone());
        assert_eq!(check.conflict(), Some(Conflict::Missing));
        assert_eq!(check.saved(), None);
        // ...unless the edits were already based on a missing file.
        let absent = doc(Some(&file), "edited", Baseline::Absent);
        assert_eq!(Restorable::check(absent.clone()).conflict(), None);

        // Unchanged file.
        fs::write(&file, "base").unwrap();
        let check = Restorable::check(stored.clone());
        assert_eq!(check.conflict(), None);
        assert_eq!(check.saved(), Some("base".to_owned()));

        // Changed file; a file created after it went missing also counts.
        fs::write(&file, "changed elsewhere").unwrap();
        assert_eq!(
            Restorable::check(stored.clone()).conflict(),
            Some(Conflict::Changed)
        );
        assert_eq!(
            Restorable::check(absent).conflict(),
            Some(Conflict::Changed)
        );

        // A file that now holds the stored text is just clean.
        fs::write(&file, "edited").unwrap();
        assert_eq!(Restorable::check(stored.clone()).conflict(), None);

        // Unreadable file.
        fs::remove_file(&file).unwrap();
        fs::create_dir(&file).unwrap();
        let check = Restorable::check(stored);
        assert!(matches!(check.conflict(), Some(Conflict::Unreadable(_))));
        assert_eq!(check.saved(), None);
    }

    #[test]
    fn corrupt_sessions_are_moved_aside_with_a_notice() {
        for (bytes, reason) in [
            (&b"{\"format\": 1, \"document\": {\"te"[..], "EOF"),
            (b"\xff\xfe garbage", "expected value"),
            (
                b"{\"format\": 2, \"document\": {\"text\": \"\"}}",
                "format version 2",
            ),
            (
                b"{\"format\": 1, \"document\": {\"text\": \"\", \"baseline\": \"x\"}}",
                "bad baseline",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let session = dir.path().join(SESSION_FILE);
            fs::write(&session, bytes).unwrap();

            let Startup::Ready { notice, stored, .. } = startup(dir.path(), None) else {
                panic!("ready expected");
            };
            let notice = notice.expect("notice");
            assert!(notice.contains(reason), "{notice}");
            assert!(notice.starts_with("Could not restore the last session"));
            assert_eq!(stored, None);
            assert!(!session.exists());

            let moved: Vec<PathBuf> = fs::read_dir(dir.path())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.to_string_lossy().contains(".corrupt-"))
                .collect();
            assert_eq!(moved.len(), 1);
            assert_eq!(fs::read(&moved[0]).unwrap(), bytes, "kept, not deleted");
            assert!(notice.contains(&moved[0].display().to_string()));
        }
    }

    #[test]
    fn moving_aside_never_overwrites_earlier_data() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(SESSION_FILE);
        let mut moved = Vec::new();
        for n in 0..3 {
            fs::write(&file, format!("bad {n}")).unwrap();
            moved.push(move_aside(&file).unwrap());
        }
        moved.sort();
        moved.dedup();
        assert_eq!(moved.len(), 3);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_sessions_that_cannot_be_moved_disable_hot_exit() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        if !permissions_apply(dir.path()) {
            return;
        }
        drop(Store::open(dir.path()).unwrap()); // creates the lock file
        let session = dir.path().join(SESSION_FILE);
        fs::write(&session, "garbage").unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o500)).unwrap();

        let result = startup(dir.path(), None);
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let Startup::Unavailable(message) = result else {
            panic!("unavailable expected, got {result:?}");
        };
        assert!(message.contains("moved aside"), "{message}");
        assert_eq!(fs::read(&session).unwrap(), b"garbage", "left untouched");
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_session_file_is_reported() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        if !permissions_apply(dir.path()) {
            return;
        }
        let session = dir.path().join(SESSION_FILE);
        fs::write(&session, "x").unwrap();
        fs::set_permissions(&session, fs::Permissions::from_mode(0o000)).unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert!(store.load().unwrap_err().contains("ermission denied"));
    }

    #[test]
    fn display_names() {
        assert_eq!(untitled("x").display_name(), "Untitled");
        let named = doc(Some(Path::new("/a/notes.md")), "x", Baseline::Absent);
        assert_eq!(named.display_name(), "notes.md");
    }

    #[test]
    fn ticks_arrive_until_dropped() {
        let mut ticks = ticks_every(Duration::from_millis(1));
        block_on(async {
            assert_eq!(ticks.next().await, Some(()));
            assert_eq!(ticks.next().await, Some(()));
        });
        drop(ticks);
        // The default period is the documented one.
        drop(super::ticks());
        assert_eq!(TICK, Duration::from_millis(500));
    }

    #[test]
    fn edits_are_written_after_a_pause() {
        let mut writer = Writer::default();
        assert!(writer.is_settled());
        assert!(!writer.wants_ticks());
        writer.tick(); // nothing to do
        assert!(!writer.is_due());

        writer.changed();
        assert!(writer.wants_ticks());
        assert!(!writer.is_settled());
        for _ in 1..IDLE_TICKS {
            writer.tick();
            assert!(!writer.is_due());
        }
        // Another edit restarts the pause.
        writer.changed();
        for _ in 1..IDLE_TICKS {
            writer.tick();
        }
        assert!(!writer.is_due());
        writer.tick();
        assert!(writer.is_due());

        assert!(!writer.is_writing());
        let seq = writer.start();
        assert!(!writer.wants_ticks());
        assert!(!writer.is_settled(), "in flight");
        assert!(writer.is_writing());
        assert!(writer.finish(seq, true));
        assert!(writer.is_settled());
        assert!(!writer.is_writing());
    }

    #[test]
    fn continuous_typing_is_written_after_the_maximum_wait() {
        let mut writer = Writer::default();
        for n in 1..=MAX_WAIT_TICKS {
            writer.changed();
            writer.tick();
            assert_eq!(writer.is_due(), n == MAX_WAIT_TICKS, "tick {n}");
        }
    }

    #[test]
    fn urgent_changes_and_flushes_are_due_at_once() {
        let mut writer = Writer::default();
        writer.flush();
        assert!(!writer.is_due(), "nothing to flush");
        writer.changed_now();
        assert!(writer.is_due());

        let mut writer = Writer::default();
        writer.changed();
        writer.flush();
        assert!(writer.is_due());
    }

    #[test]
    fn only_one_write_runs_at_a_time_and_stale_results_are_ignored() {
        let mut writer = Writer::default();
        writer.changed_now();
        let first = writer.start();

        // A change while the first write runs waits for it.
        writer.changed_now();
        assert!(!writer.is_due());
        assert!(!writer.finish(first + 7, true), "unknown write");
        assert!(!writer.is_due());

        assert!(writer.finish(first, true));
        assert!(writer.is_due());
        let second = writer.start();
        assert!(second > first);
        assert!(!writer.finish(first, true), "an old result changes nothing");
        assert!(!writer.is_settled());
        assert!(writer.finish(second, true));
        assert!(writer.is_settled());
    }

    #[test]
    fn a_failed_write_is_retried_on_flush() {
        let mut writer = Writer::default();
        writer.changed_now();
        let seq = writer.start();
        assert!(writer.finish(seq, false));
        assert!(!writer.is_settled());
        assert!(!writer.is_due(), "not retried by itself");
        writer.flush();
        assert!(writer.is_due());
        let seq = writer.start();
        assert!(writer.finish(seq, true));
        assert!(writer.is_settled());
    }
}
