//! The folder shown in the sidebar: its tree of subfolders and documents.
//!
//! The tree is read lazily, one directory at a time: the folder itself when
//! it opens, and a subfolder when it is expanded. Nothing is read up front
//! beyond that, so a huge folder costs no more than what is on screen.
//! Reading is blocking I/O ([`read_dir`]); the application runs it in a task
//! and hands the result back with [`Folder::finish_read`].
//!
//! # What is listed
//!
//! Subfolders and every file, whether or not this application can open it
//! (see [`DocumentKind`]). Markdown, PDF and the well-known text formats are
//! recognized by extension. Any other file is listed as plain text if its
//! content is text, which [`read_dir`] decides from the first few KiB of the
//! file ([`SNIFF_LEN`](crate::document::SNIFF_LEN)), never the whole file;
//! everything else (binary files, files that cannot be read) is listed as
//! [`EntryKind::Unsupported`]: the sidebar marks it and offers to open it
//! with the system's default application instead. Names starting with a dot
//! are hidden. Folders come first, then files, each in case-insensitive
//! natural order (`2` before `10`). Names that are not valid Unicode are
//! shown lossily; the entry keeps the real path, so it still opens.
//!
//! # Stale results
//!
//! Every read carries the [`FolderId`] of the folder it was started for and a
//! sequence number. A result for another folder (closed or replaced
//! meanwhile), or one that is not the latest read of its directory, is
//! dropped. A directory that changed while a read was in flight is read
//! again after it.
//!
//! # Symlinks
//!
//! Symlinked files and folders are listed like the real thing (broken links
//! are not listed). A symlinked folder that resolves to a folder on the way
//! from the root to it, or to a folder above one of those, would repeat the
//! tree forever: it is listed as a [`EntryKind::LoopingLink`] and cannot be
//! expanded. Other symlinked folders expand normally; each expansion is a
//! click, so even a long chain of links cannot hang the app.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

use crate::document::DocumentKind;

/// Identifies one opened folder for the lifetime of the process, so results
/// of directory reads and watcher events apply only to the folder that
/// started them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FolderId(u64);

impl FolderId {
    /// A new identity, different from every other one in this process.
    #[must_use]
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, AtomicOrdering::Relaxed))
    }
}

/// What a listed entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    /// A folder (or a symlink to one) that can be expanded.
    Folder,
    /// A symlink to a folder that contains it: listed, never expanded.
    LoopingLink,
    /// A Markdown document.
    Markdown,
    /// A PDF document.
    Pdf,
    /// A plain text document.
    Text,
    /// A file this application cannot open (binary, or unreadable).
    Unsupported,
}

impl EntryKind {
    /// Whether the entry is listed with the folders.
    #[must_use]
    pub fn is_folder(self) -> bool {
        matches!(self, Self::Folder | Self::LoopingLink)
    }
}

/// One entry of a directory listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The name for display (lossy if it is not valid Unicode).
    pub name: String,
    /// The full path: the directory's path joined with the real name.
    pub path: PathBuf,
    /// What it is.
    pub kind: EntryKind,
}

/// Why a directory could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// The directory does not exist (any more).
    NotFound,
    /// Anything else, with the operating system's message.
    Other(String),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("the folder no longer exists"),
            Self::Other(message) => f.write_str(message),
        }
    }
}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::NotFound {
            Self::NotFound
        } else {
            Self::Other(error.to_string())
        }
    }
}

/// The result of reading one directory.
pub type Listing = Result<Vec<Entry>, ReadError>;

/// Whether a file name is hidden (starts with a dot).
fn is_hidden(name: &std::ffi::OsStr) -> bool {
    name.as_encoded_bytes().first() == Some(&b'.')
}

/// Lists `dir`, which is `root` or a folder below it in the tree, as the
/// sidebar shows it: hidden names skipped, folders and files, sorted.
/// Blocking. Files whose extension does not say what they are have their
/// first bytes read to tell text from binary (a bounded read each, see
/// [`DocumentKind::from_path`]).
///
/// `root` is used to detect symlinked folders that loop (see the module
/// documentation).
///
/// # Errors
///
/// [`ReadError`] if `dir` itself cannot be read. Entries that cannot be
/// inspected (vanished meanwhile, broken links) are left out.
pub fn read_dir(dir: &Path, root: &Path) -> Listing {
    let reader = fs::read_dir(dir)?;
    let chain = canonical_chain(dir, root);
    let mut entries: Vec<Entry> = reader
        .filter_map(Result::ok)
        .filter_map(|entry| classify(&entry, &chain))
        .collect();
    entries.sort_by(compare_entries);
    Ok(entries)
}

/// The resolved paths of every folder from `root` down to `dir`.
fn canonical_chain(dir: &Path, root: &Path) -> Vec<PathBuf> {
    let mut chain = Vec::new();
    let mut current = root.to_owned();
    chain.extend(fs::canonicalize(&current));
    if let Ok(relative) = dir.strip_prefix(root) {
        for component in relative.components() {
            current.push(component);
            chain.extend(fs::canonicalize(&current));
        }
    }
    chain
}

/// The entry for one directory item, or `None` if it is not listed.
fn classify(item: &fs::DirEntry, chain: &[PathBuf]) -> Option<Entry> {
    let name = item.file_name();
    if is_hidden(&name) {
        return None;
    }
    let path = item.path();
    let file_type = item.file_type().ok()?;
    let kind = if file_type.is_symlink() {
        // Follow the link; broken links are not listed.
        let target = fs::metadata(&path).ok()?;
        if target.is_dir() {
            let resolved = fs::canonicalize(&path).ok()?;
            if chain.iter().any(|folder| folder.starts_with(&resolved)) {
                EntryKind::LoopingLink
            } else {
                EntryKind::Folder
            }
        } else {
            file_kind(&path)
        }
    } else if file_type.is_dir() {
        EntryKind::Folder
    } else {
        file_kind(&path)
    };
    Some(Entry {
        name: name.to_string_lossy().into_owned(),
        path,
        kind,
    })
}

/// What the file at `path` is listed as.
fn file_kind(path: &Path) -> EntryKind {
    match DocumentKind::from_path(path) {
        DocumentKind::Markdown => EntryKind::Markdown,
        DocumentKind::Pdf => EntryKind::Pdf,
        DocumentKind::PlainText => EntryKind::Text,
        DocumentKind::Unsupported => EntryKind::Unsupported,
    }
}

/// Folders first, then files; each by [`natural_cmp`] of the name.
fn compare_entries(a: &Entry, b: &Entry) -> Ordering {
    b.kind
        .is_folder()
        .cmp(&a.kind.is_folder())
        .then_with(|| natural_cmp(&a.name, &b.name))
        .then_with(|| a.path.cmp(&b.path))
}

/// Case-insensitive natural order: runs of digits compare by their value,
/// everything else character by character, ignoring case. Names that differ
/// only in case fall back to plain order, so the result is total.
#[must_use]
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut left = a.chars().peekable();
    let mut right = b.chars().peekable();
    loop {
        match (left.peek().copied(), right.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let x = digit_run(&mut left);
                let y = digit_run(&mut right);
                let order = x
                    .trim_start_matches('0')
                    .len()
                    .cmp(&y.trim_start_matches('0').len())
                    .then_with(|| x.trim_start_matches('0').cmp(y.trim_start_matches('0')));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                let order = x.to_lowercase().cmp(y.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                left.next();
                right.next();
            }
        }
    }
}

fn digit_run(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut run = String::new();
    while let Some(c) = chars.next_if(char::is_ascii_digit) {
        run.push(c);
    }
    run
}

/// One directory of the tree that has been read or is being read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Dir {
    /// The latest listing, kept while a newer read runs.
    listing: Option<Listing>,
    /// The sequence number of the read in flight.
    in_flight: Option<u64>,
    /// Changed since the listing was read: read again.
    stale: bool,
}

/// A read the application should start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadRequest {
    /// The folder it belongs to.
    pub folder: FolderId,
    /// The directory to read.
    pub dir: PathBuf,
    /// The root, for [`read_dir`].
    pub root: PathBuf,
    /// The read's sequence number.
    pub seq: u64,
}

/// What the sidebar shows for one row of the tree, in display order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row<'a> {
    /// A listed entry at a depth (0 for the root's entries). `expanded` is
    /// for folders.
    Entry {
        /// The entry.
        entry: &'a Entry,
        /// How deep it is.
        depth: usize,
        /// Whether a folder is expanded.
        expanded: bool,
    },
    /// An expanded folder being read for the first time.
    Loading {
        /// The depth of the folder's contents.
        depth: usize,
    },
    /// An expanded folder that could not be read.
    Error {
        /// The depth of the folder's contents.
        depth: usize,
        /// Why.
        error: &'a ReadError,
    },
    /// An expanded folder with nothing to list.
    Empty {
        /// The depth of the folder's contents.
        depth: usize,
    },
}

/// An open folder: its root, which subfolders are expanded, and what has
/// been read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    id: FolderId,
    root: PathBuf,
    expanded: BTreeSet<PathBuf>,
    dirs: HashMap<PathBuf, Dir>,
    last_seq: u64,
}

impl Folder {
    /// Opens `root` (made absolute) with the given subfolders expanded. Nothing
    /// is read yet: see [`Folder::start_reads`].
    #[must_use]
    pub fn new(root: &Path, expanded: impl IntoIterator<Item = PathBuf>) -> Self {
        let root = std::path::absolute(root).unwrap_or_else(|_| root.to_owned());
        let expanded = expanded
            .into_iter()
            .filter(|path| path.starts_with(&root) && *path != root)
            .collect();
        Self {
            id: FolderId::next(),
            root,
            expanded,
            dirs: HashMap::new(),
            last_seq: 0,
        }
    }

    /// The folder's identity.
    #[must_use]
    pub fn id(&self) -> FolderId {
        self.id
    }

    /// The folder's absolute path.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folder's name for display.
    #[must_use]
    pub fn name(&self) -> String {
        crate::document::display_name(&self.root)
    }

    /// The expanded subfolders, in path order.
    pub fn expanded(&self) -> impl Iterator<Item = &Path> {
        self.expanded.iter().map(PathBuf::as_path)
    }

    /// Whether the subfolder `dir` is expanded.
    #[must_use]
    pub fn is_expanded(&self, dir: &Path) -> bool {
        self.expanded.contains(dir)
    }

    /// Adds `dirs` to the expanded subfolders (paths outside the folder are
    /// ignored).
    pub fn expand_all(&mut self, dirs: impl IntoIterator<Item = PathBuf>) {
        let root = self.root.clone();
        self.expanded.extend(
            dirs.into_iter()
                .filter(|path| path.starts_with(&root) && *path != root),
        );
    }

    /// The root's listing: `None` until it has been read.
    #[must_use]
    pub fn root_listing(&self) -> Option<&Listing> {
        self.listing(&self.root)
    }

    fn listing(&self, dir: &Path) -> Option<&Listing> {
        self.dirs.get(dir).and_then(|dir| dir.listing.as_ref())
    }

    /// Expands or collapses the subfolder `dir`. Collapsing keeps what was
    /// read and which folders inside are expanded, for when it opens again.
    pub fn toggle(&mut self, dir: &Path) {
        if !self.expanded.remove(dir) && dir.starts_with(&self.root) && dir != self.root {
            self.expanded.insert(dir.to_owned());
            // Show what is there now, not what was there when it closed.
            if let Some(known) = self.dirs.get_mut(dir) {
                known.stale = true;
            }
        }
    }

    /// The directories on screen: the root and every expanded folder whose
    /// parent is on screen and lists it.
    #[must_use]
    pub fn visible_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = vec![self.root.clone()];
        let mut index = 0;
        while index < dirs.len() {
            if let Some(Ok(entries)) = self.listing(&dirs[index]) {
                let children: Vec<PathBuf> = entries
                    .iter()
                    .filter(|entry| entry.kind == EntryKind::Folder)
                    .filter(|entry| self.expanded.contains(&entry.path))
                    .map(|entry| entry.path.clone())
                    .collect();
                dirs.extend(children);
            }
            index += 1;
        }
        dirs
    }

    /// The directories to watch for changes: those on screen. Sorted.
    #[must_use]
    pub fn watched_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = self.visible_dirs();
        dirs.sort();
        dirs
    }

    /// Records reads for every directory on screen that has not been read, or
    /// changed since, and returns them for the application to start.
    pub fn start_reads(&mut self) -> Vec<ReadRequest> {
        let mut requests = Vec::new();
        for dir in self.visible_dirs() {
            let state = self.dirs.entry(dir.clone()).or_default();
            if state.in_flight.is_none() && (state.listing.is_none() || state.stale) {
                self.last_seq += 1;
                state.in_flight = Some(self.last_seq);
                state.stale = false;
                requests.push(ReadRequest {
                    folder: self.id,
                    dir,
                    root: self.root.clone(),
                    seq: self.last_seq,
                });
            }
        }
        requests
    }

    /// Applies the result of read `seq` of `dir`. Returns `false` (and
    /// changes nothing) if it is not the latest read of that directory.
    ///
    /// A subfolder that no longer exists is collapsed and forgotten, and so
    /// are expanded subfolders that a fresh listing no longer contains.
    pub fn finish_read(&mut self, dir: &Path, seq: u64, listing: Listing) -> bool {
        let Some(state) = self.dirs.get_mut(dir) else {
            return false;
        };
        if state.in_flight != Some(seq) {
            return false;
        }
        state.in_flight = None;
        match &listing {
            Err(ReadError::NotFound) if dir != self.root => {
                self.forget(dir);
                return true;
            }
            Ok(entries) => {
                let gone: Vec<PathBuf> = self
                    .expanded
                    .iter()
                    .filter(|path| path.parent() == Some(dir))
                    .filter(|path| {
                        !entries
                            .iter()
                            .any(|entry| entry.path == **path && entry.kind == EntryKind::Folder)
                    })
                    .cloned()
                    .collect();
                for path in gone {
                    self.forget(&path);
                }
            }
            Err(_) => {}
        }
        if let Some(state) = self.dirs.get_mut(dir) {
            state.listing = Some(listing);
        }
        true
    }

    /// Drops `dir` and everything below it from the tree state.
    fn forget(&mut self, dir: &Path) {
        self.expanded.retain(|path| !path.starts_with(dir));
        self.dirs.retain(|path, _| !path.starts_with(dir));
    }

    /// Marks directories as changed on disk, so they are read again when on
    /// screen. Paths that are not read directories are ignored.
    pub fn mark_changed<'a>(&mut self, dirs: impl IntoIterator<Item = &'a Path>) {
        for dir in dirs {
            if let Some(state) = self.dirs.get_mut(dir) {
                state.stale = true;
            }
        }
    }

    /// Marks every read directory as changed (a manual refresh, or the
    /// watcher lost track).
    pub fn mark_all_changed(&mut self) {
        for state in self.dirs.values_mut() {
            state.stale = true;
        }
    }

    /// The rows the sidebar shows, in order.
    #[must_use]
    pub fn rows(&self) -> Vec<Row<'_>> {
        let mut rows = Vec::new();
        if let Some(Ok(entries)) = self.root_listing() {
            self.push_rows(entries, 0, &mut rows);
        }
        rows
    }

    fn push_rows<'a>(&'a self, entries: &'a [Entry], depth: usize, rows: &mut Vec<Row<'a>>) {
        for entry in entries {
            let expanded = entry.kind == EntryKind::Folder && self.expanded.contains(&entry.path);
            rows.push(Row::Entry {
                entry,
                depth,
                expanded,
            });
            if !expanded {
                continue;
            }
            let depth = depth + 1;
            match self.listing(&entry.path) {
                None => rows.push(Row::Loading { depth }),
                Some(Err(error)) => rows.push(Row::Error { depth, error }),
                Some(Ok(children)) if children.is_empty() => rows.push(Row::Empty { depth }),
                Some(Ok(children)) => self.push_rows(children, depth, rows),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(listing: &Listing) -> Vec<&str> {
        listing
            .as_ref()
            .unwrap()
            .iter()
            .map(|entry| entry.name.as_str())
            .collect()
    }

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, "x").unwrap();
    }

    #[test]
    fn natural_order_ignores_case_and_compares_numbers() {
        let mut names = vec![
            "b.md",
            "A.md",
            "file10.md",
            "file2.md",
            "file02.md",
            "a.md",
            "Zeta",
            "ä.md",
            "x1y2",
            "x1y10",
            "file",
            "",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            vec![
                "",
                "A.md",
                "a.md",
                "b.md",
                "file",
                "file02.md",
                "file2.md",
                "file10.md",
                "x1y2",
                "x1y10",
                "Zeta",
                "ä.md",
            ]
        );
        assert_eq!(natural_cmp("a", "a"), Ordering::Equal);
        assert_eq!(natural_cmp("2", "10"), Ordering::Less);
        assert_eq!(natural_cmp("10", "9"), Ordering::Greater);
    }

    #[test]
    fn lists_folders_first_then_files_and_hides_dot_names() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in [
            "b.md",
            "A.PDF",
            "notes.markdown",
            "README",
            ".hidden.md",
            ".hidden.txt",
            "zeta/inner.md",
            "Alpha/x.txt",
            ".git/config",
        ] {
            touch(&root.join(name));
        }
        fs::write(root.join("image.png"), b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
        fs::create_dir(root.join("empty")).unwrap();

        let listing = read_dir(root, root);
        assert_eq!(
            names(&listing),
            vec![
                "Alpha",
                "empty",
                "zeta",
                "A.PDF",
                "b.md",
                "image.png",
                "notes.markdown",
                "README"
            ]
        );
        let entries = listing.unwrap();
        assert_eq!(entries[0].kind, EntryKind::Folder);
        assert_eq!(entries[0].path, root.join("Alpha"));
        assert_eq!(entries[3].kind, EntryKind::Pdf);
        assert_eq!(entries[4].kind, EntryKind::Markdown);
        assert_eq!(entries[5].kind, EntryKind::Unsupported);
        assert_eq!(entries[7].kind, EntryKind::Text);
        assert!(entries[0].kind.is_folder());
        assert!(!entries[3].kind.is_folder());
        assert!(!entries[5].kind.is_folder());
        assert!(!entries[7].kind.is_folder());
    }

    #[test]
    fn text_files_are_documents_and_binary_files_are_unsupported() {
        use crate::document::SNIFF_LEN;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let files: [(&str, &[u8]); 12] = [
            ("notes.txt", b"notes"),
            ("SERVER.LOG", b"12:00 started\n"),
            ("data.csv", b"a,b\n1,2\n"),
            ("config.json", b"{}"),
            ("settings.yaml", b"key: value\n"),
            ("main.rs", b"fn main() {}\n"),
            ("LICENSE", b"MIT License\n"),
            ("Makefile", b"all:\n"),
            ("empty.dat", b""),
            ("photo.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"),
            ("archive.zip", b"PK\x03\x04\x14\0\0\0\x08\0"),
            ("latin1.dat", b"caf\xe9"),
        ];
        for (name, contents) in files {
            fs::write(root.join(name), contents).unwrap();
        }
        // Only the start of a file is read: what follows it is not seen.
        let mut long = vec![b'x'; SNIFF_LEN];
        long.extend_from_slice(&[0, 0xff, 0]);
        fs::write(root.join("long.out"), long).unwrap();

        let entries = read_dir(root, root).unwrap();
        let listed = |kind| -> Vec<&str> {
            entries
                .iter()
                .filter(|e| e.kind == kind)
                .map(|e| e.name.as_str())
                .collect()
        };
        assert_eq!(
            listed(EntryKind::Unsupported),
            vec!["archive.zip", "latin1.dat", "photo.png"]
        );
        assert_eq!(entries.len(), 13, "every file is listed");
        assert_eq!(
            listed(EntryKind::Text),
            vec![
                "config.json",
                "data.csv",
                "empty.dat",
                "LICENSE",
                "long.out",
                "main.rs",
                "Makefile",
                "notes.txt",
                "SERVER.LOG",
                "settings.yaml",
            ]
        );
    }

    #[test]
    fn missing_and_unreadable_directories_are_errors() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            read_dir(&dir.path().join("gone"), dir.path()),
            Err(ReadError::NotFound)
        );
        let file = dir.path().join("file.md");
        touch(&file);
        let Err(ReadError::Other(message)) = read_dir(&file, dir.path()) else {
            panic!("a file is not a directory");
        };
        assert_ne!(message, "");
        assert_eq!(
            ReadError::NotFound.to_string(),
            "the folder no longer exists"
        );
        assert_eq!(ReadError::Other("boom".into()).to_string(), "boom");
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_listed_but_loops_do_not_expand() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        touch(&root.join("sub/doc.md"));
        touch(&outside.path().join("target.md"));
        symlink(outside.path().join("target.md"), root.join("link.md")).unwrap();
        symlink(outside.path(), root.join("elsewhere")).unwrap();
        symlink(&root, root.join("sub/up")).unwrap();
        symlink(root.join("sub"), root.join("sub/self")).unwrap();
        symlink(dir.path(), root.join("sub/grandparent")).unwrap();
        symlink(root.join("missing.md"), root.join("broken.md")).unwrap();
        symlink(outside.path().join("target.md"), root.join("dir-named.txt")).unwrap();

        let top = read_dir(&root, &root).unwrap();
        let kinds: Vec<(&str, EntryKind)> = top.iter().map(|e| (e.name.as_str(), e.kind)).collect();
        assert_eq!(
            kinds,
            vec![
                ("elsewhere", EntryKind::Folder),
                ("sub", EntryKind::Folder),
                ("dir-named.txt", EntryKind::Text),
                ("link.md", EntryKind::Markdown),
            ]
        );

        let sub = read_dir(&root.join("sub"), &root).unwrap();
        let kinds: Vec<(&str, EntryKind)> = sub.iter().map(|e| (e.name.as_str(), e.kind)).collect();
        assert_eq!(
            kinds,
            vec![
                ("grandparent", EntryKind::LoopingLink),
                ("self", EntryKind::LoopingLink),
                ("up", EntryKind::LoopingLink),
                ("doc.md", EntryKind::Markdown),
            ]
        );

        // A link out of the tree that points back into it loops too.
        symlink(&root, outside.path().join("back")).unwrap();
        let elsewhere = read_dir(&root.join("elsewhere"), &root).unwrap();
        let back = elsewhere.iter().find(|e| e.name == "back").unwrap();
        assert_eq!(back.kind, EntryKind::LoopingLink);
    }

    #[cfg(unix)]
    #[test]
    fn non_unicode_names_are_shown_lossily_and_keep_their_path() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let dir = tempfile::tempdir().unwrap();
        let name = OsStr::from_bytes(b"caf\xe9.md");
        let path = dir.path().join(name);
        if fs::write(&path, "x").is_err() {
            return; // the file system insists on Unicode names
        }
        let entries = read_dir(dir.path(), dir.path()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "caf\u{fffd}.md");
        assert_eq!(entries[0].path, path);
        assert_eq!(entries[0].kind, EntryKind::Markdown);
    }

    #[test]
    fn folder_ids_are_unique() {
        assert_ne!(FolderId::next(), FolderId::next());
    }

    /// A folder with its reads answered from the disk until nothing is left.
    fn settle(folder: &mut Folder) {
        loop {
            let requests = folder.start_reads();
            if requests.is_empty() {
                break;
            }
            for request in requests {
                assert_eq!(request.folder, folder.id());
                let listing = read_dir(&request.dir, &request.root);
                assert!(folder.finish_read(&request.dir, request.seq, listing));
            }
        }
    }

    fn row_names(folder: &Folder) -> Vec<String> {
        folder
            .rows()
            .iter()
            .map(|row| match row {
                Row::Entry {
                    entry,
                    depth,
                    expanded,
                } => {
                    let mark = if *expanded { "-" } else { "" };
                    format!("{}{mark}{}", "  ".repeat(*depth), entry.name)
                }
                Row::Loading { depth } => format!("{}(loading)", "  ".repeat(*depth)),
                Row::Error { depth, .. } => format!("{}(error)", "  ".repeat(*depth)),
                Row::Empty { depth } => format!("{}(empty)", "  ".repeat(*depth)),
            })
            .collect()
    }

    #[test]
    fn reads_lazily_one_level_per_expanded_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(&root.join("a/b/deep.md"));
        touch(&root.join("a/one.md"));
        touch(&root.join("top.pdf"));
        fs::create_dir(root.join("c")).unwrap();

        let mut folder = Folder::new(root, []);
        assert_eq!(folder.root(), root);
        assert_eq!(folder.root_listing(), None);
        assert_eq!(folder.rows(), vec![]);
        let requests = folder.start_reads();
        assert_eq!(requests.len(), 1, "only the root");
        assert_eq!(requests[0].dir, root);
        assert!(folder.start_reads().is_empty(), "already in flight");
        let listing = read_dir(root, root);
        assert!(folder.finish_read(root, requests[0].seq, listing));
        assert_eq!(row_names(&folder), vec!["a", "c", "top.pdf"]);

        folder.toggle(&root.join("a"));
        assert!(folder.is_expanded(&root.join("a")));
        assert_eq!(
            row_names(&folder),
            vec!["-a", "  (loading)", "c", "top.pdf"]
        );
        let requests = folder.start_reads();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].dir, root.join("a"));
        let listing = read_dir(&requests[0].dir, root);
        assert!(folder.finish_read(&requests[0].dir, requests[0].seq, listing));
        assert_eq!(
            row_names(&folder),
            vec!["-a", "  b", "  one.md", "c", "top.pdf"]
        );

        folder.toggle(&root.join("c"));
        folder.toggle(&root.join("a/b"));
        settle(&mut folder);
        assert_eq!(
            row_names(&folder),
            vec![
                "-a",
                "  -b",
                "    deep.md",
                "  one.md",
                "-c",
                "  (empty)",
                "top.pdf"
            ]
        );
        assert_eq!(
            folder.watched_dirs(),
            vec![
                root.to_owned(),
                root.join("a"),
                root.join("a/b"),
                root.join("c")
            ]
        );

        // Collapsing keeps the state inside.
        folder.toggle(&root.join("a"));
        assert_eq!(row_names(&folder), vec!["a", "-c", "  (empty)", "top.pdf"]);
        assert_eq!(folder.watched_dirs(), vec![root.to_owned(), root.join("c")]);
        folder.toggle(&root.join("a"));
        assert!(folder.is_expanded(&root.join("a/b")));
        assert_eq!(row_names(&folder)[1], "  -b");
        // Opening again reads it again.
        assert_eq!(folder.start_reads().len(), 1);
    }

    #[test]
    fn restored_expansions_are_read_level_by_level() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(&root.join("a/b/deep.md"));
        let outside = PathBuf::from("/elsewhere/x");
        let mut folder = Folder::new(
            root,
            [root.join("a/b"), root.join("a"), outside, root.to_owned()],
        );
        assert_eq!(
            folder.expanded().collect::<Vec<_>>(),
            vec![root.join("a"), root.join("a/b")]
        );
        let mut levels = 0;
        loop {
            let requests = folder.start_reads();
            if requests.is_empty() {
                break;
            }
            levels += 1;
            assert_eq!(requests.len(), 1);
            let listing = read_dir(&requests[0].dir, root);
            assert!(folder.finish_read(&requests[0].dir, requests[0].seq, listing));
        }
        assert_eq!(levels, 3);
        assert_eq!(row_names(&folder), vec!["-a", "  -b", "    deep.md"]);

        folder.expand_all([PathBuf::from("/not/inside"), root.join("a/b/c")]);
        assert!(folder.is_expanded(&root.join("a/b/c")));
        assert!(!folder.is_expanded(Path::new("/not/inside")));
    }

    #[test]
    fn stale_and_unknown_results_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(&root.join("one.md"));
        let mut folder = Folder::new(root, []);
        let first = folder.start_reads().remove(0);

        assert!(!folder.finish_read(Path::new("/unknown"), first.seq, Ok(vec![])));
        assert!(!folder.finish_read(root, first.seq + 1, Ok(vec![])));
        assert_eq!(folder.root_listing(), None);

        // A change while the read runs: its result shows, then a new read.
        folder.mark_changed([root]);
        assert!(folder.start_reads().is_empty(), "one read at a time");
        assert!(folder.finish_read(root, first.seq, read_dir(root, root)));
        assert!(
            !folder.finish_read(root, first.seq, Ok(vec![])),
            "only once"
        );
        touch(&root.join("two.md"));
        let second = folder.start_reads();
        assert_eq!(second.len(), 1);
        assert!(second[0].seq > first.seq);
        assert!(folder.finish_read(root, second[0].seq, read_dir(root, root)));
        assert_eq!(row_names(&folder), vec!["one.md", "two.md"]);

        // Unknown paths are ignored; refreshing everything re-reads.
        folder.mark_changed([Path::new("/unknown")]);
        assert_eq!(folder.start_reads(), vec![]);
        folder.mark_all_changed();
        assert_eq!(folder.start_reads().len(), 1);
    }

    #[test]
    fn vanished_folders_are_collapsed_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(&root.join("a/b/deep.md"));
        touch(&root.join("keep/x.md"));
        let mut folder = Folder::new(root, [root.join("a"), root.join("a/b"), root.join("keep")]);
        settle(&mut folder);
        assert_eq!(
            row_names(&folder),
            vec!["-a", "  -b", "    deep.md", "-keep", "  x.md"]
        );

        fs::remove_dir_all(root.join("a")).unwrap();
        folder.mark_changed([root]);
        settle(&mut folder);
        assert_eq!(row_names(&folder), vec!["-keep", "  x.md"]);
        assert!(!folder.is_expanded(&root.join("a")));
        assert!(!folder.is_expanded(&root.join("a/b")));

        // A subfolder read that finds it gone forgets it too.
        fs::remove_dir_all(root.join("keep")).unwrap();
        folder.mark_changed([root.join("keep").as_path()]);
        let requests = folder.start_reads();
        assert_eq!(requests[0].dir, root.join("keep"));
        let listing = read_dir(&requests[0].dir, root);
        assert_eq!(listing, Err(ReadError::NotFound));
        assert!(folder.finish_read(&requests[0].dir, requests[0].seq, listing));
        assert!(!folder.is_expanded(&root.join("keep")));
        assert_eq!(folder.expanded().count(), 0);
    }

    #[test]
    fn a_missing_root_shows_its_error() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("gone");
        let mut folder = Folder::new(&root, []);
        settle(&mut folder);
        assert_eq!(folder.root_listing(), Some(&Err(ReadError::NotFound)));
        assert_eq!(folder.rows(), vec![]);
        assert_eq!(folder.name(), "gone");
    }

    #[test]
    fn unreadable_subfolders_show_an_error_row() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(&root.join("a/x.md"));
        let mut folder = Folder::new(root, [root.join("a")]);
        let requests = folder.start_reads();
        assert!(folder.finish_read(root, requests[0].seq, read_dir(root, root)));
        let requests = folder.start_reads();
        assert!(folder.finish_read(
            &requests[0].dir,
            requests[0].seq,
            Err(ReadError::Other("permission denied".into()))
        ));
        assert_eq!(row_names(&folder), vec!["-a", "  (error)"]);
        // A failed parent read keeps its expanded folders.
        folder.mark_changed([root]);
        let requests = folder.start_reads();
        assert!(folder.finish_read(root, requests[0].seq, Err(ReadError::Other("x".into()))));
        assert!(folder.is_expanded(&root.join("a")));
    }

    #[test]
    fn relative_roots_are_made_absolute() {
        let folder = Folder::new(Path::new("some/dir"), []);
        assert!(folder.root().is_absolute());
        assert!(folder.root().ends_with("some/dir"));
        assert_eq!(folder.name(), "dir");
    }

    #[test]
    fn toggling_outside_the_folder_does_nothing() {
        let mut folder = Folder::new(Path::new("/r"), []);
        folder.toggle(Path::new("/other"));
        folder.toggle(Path::new("/r"));
        assert_eq!(folder.expanded().count(), 0);
    }
}
