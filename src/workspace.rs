//! The sidebar remembered across runs: the open folder, its expanded
//! subfolders, whether the sidebar is collapsed, and its width.
//!
//! This lives in its own file, `folder.json`, next to the hot-exit
//! `session.json` in the state directory, and follows the same rules: only
//! the instance that holds the session lock reads or writes it, writes are
//! atomic with mode 0600, and unreadable data is moved aside with a
//! `.corrupt-<time>` suffix. Keeping it in a separate file means document hot
//! exit never touches it: closing or discarding the document removes
//! `session.json` but not the folder, and a parked session stays exactly as
//! it was while the sidebar changes. `session.json` itself is unchanged, so
//! a session written by an earlier version restores as before.
//!
//! ```json
//! {
//!   "format": 1,
//!   "folder": { "path": "/home/me/notes" },
//!   "expanded": [ { "path": "projects" }, { "path": "projects/2026" } ],
//!   "collapsed": false,
//!   "width": 260.0
//! }
//! ```
//!
//! Expanded folders are stored relative to the folder. A path that is not
//! valid Unicode is stored as `{ "bytes": [...] }` instead (Unix). When read
//! back, an expanded folder must be plain names under the folder: anything
//! that could point elsewhere (an absolute path, a root, a drive or share
//! prefix, `.` or `..`) is dropped.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::session::{self, Store};
use crate::sidebar;

/// The file that holds the remembered sidebar.
pub const FOLDER_FILE: &str = "folder.json";

/// The version of the `folder.json` format this build reads and writes.
pub const FORMAT: u32 = 1;

/// The remembered sidebar.
#[derive(Debug, Clone, PartialEq)]
pub struct SidebarState {
    /// The open folder (absolute), if any.
    pub folder: Option<PathBuf>,
    /// Its expanded subfolders (absolute).
    pub expanded: Vec<PathBuf>,
    /// Whether the sidebar is collapsed.
    pub collapsed: bool,
    /// The sidebar's width in logical pixels.
    pub width: f32,
}

impl Default for SidebarState {
    fn default() -> Self {
        Self {
            folder: None,
            expanded: Vec::new(),
            collapsed: false,
            width: sidebar::DEFAULT_WIDTH,
        }
    }
}

/// What [`load`] found.
#[derive(Debug, Clone, PartialEq)]
pub struct SidebarLoad {
    /// The remembered sidebar, if there is one.
    pub state: Option<SidebarState>,
    /// Something the user should know (the folder is gone, bad data moved
    /// aside).
    pub notice: Option<String>,
    /// Whether the file may be written. `false` if unreadable data could not
    /// be moved aside, so it is never overwritten.
    pub writable: bool,
}

impl Default for SidebarLoad {
    fn default() -> Self {
        Self {
            state: None,
            notice: None,
            writable: true,
        }
    }
}

/// A path as stored: text when it is valid Unicode, raw bytes otherwise.
#[derive(Debug, Default, Serialize, Deserialize)]
struct StoredPath {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bytes: Option<Vec<u8>>,
}

impl StoredPath {
    fn of(path: &Path) -> Option<Self> {
        match path.to_str() {
            Some(text) => Some(Self {
                path: Some(text.to_owned()),
                bytes: None,
            }),
            None => session::path_bytes(path).map(|bytes| Self {
                path: None,
                bytes: Some(bytes),
            }),
        }
    }

    fn into_path(self) -> Option<PathBuf> {
        match (self.path, self.bytes) {
            (Some(path), _) => Some(PathBuf::from(path)),
            (None, Some(bytes)) => session::path_from_bytes(bytes),
            (None, None) => None,
        }
    }
}

/// `folder.json` on disk.
#[derive(Debug, Serialize, Deserialize)]
struct FolderFile {
    format: u32,
    #[serde(default)]
    folder: Option<StoredPath>,
    #[serde(default)]
    expanded: Vec<StoredPath>,
    #[serde(default)]
    collapsed: bool,
    #[serde(default = "default_width")]
    width: f32,
}

fn default_width() -> f32 {
    sidebar::DEFAULT_WIDTH
}

fn encode(state: &SidebarState) -> Vec<u8> {
    let folder = state.folder.as_deref();
    let expanded = folder
        .into_iter()
        .flat_map(|root| {
            state
                .expanded
                .iter()
                .filter_map(move |path| path.strip_prefix(root).ok())
                .filter(|relative| !relative.as_os_str().is_empty())
                .filter_map(StoredPath::of)
        })
        .collect();
    let file = FolderFile {
        format: FORMAT,
        folder: folder.and_then(StoredPath::of),
        expanded,
        collapsed: state.collapsed,
        width: state.width,
    };
    serde_json::to_vec_pretty(&file).expect("sidebar data always serializes")
}

fn decode(bytes: &[u8]) -> Result<SidebarState, String> {
    let file: FolderFile = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if file.format != FORMAT {
        return Err(format!("unsupported format version {}", file.format));
    }
    let folder = file.folder.and_then(StoredPath::into_path);
    let expanded = match &folder {
        Some(root) => file
            .expanded
            .into_iter()
            .filter_map(StoredPath::into_path)
            .filter_map(|relative| inside(root, &relative))
            .collect(),
        None => Vec::new(),
    };
    Ok(SidebarState {
        folder,
        expanded,
        collapsed: file.collapsed,
        width: file.width.clamp(sidebar::MIN_WIDTH, sidebar::MAX_WIDTH),
    })
}

/// `relative` under `root`, if it is one or more plain names, so the result
/// is inside `root` on every platform. `Path::is_relative` is not enough:
/// on Windows `\etc` and `C:x` are relative but joining them leaves `root`,
/// and `..` is relative everywhere. Built name by name, so the result uses
/// the platform's separator whatever the file says.
fn inside(root: &Path, relative: &Path) -> Option<PathBuf> {
    let mut components = relative.components().peekable();
    components.peek()?;
    let mut path = root.to_owned();
    for component in components {
        match component {
            Component::Normal(name) if is_plain_name(name) => path.push(name),
            _ => return None,
        }
    }
    Some(path)
}

/// Whether `name` is a single plain name on its own too. On Windows a later
/// component such as `C:x` parses as a name, but pushing it would replace
/// the whole path.
fn is_plain_name(name: &OsStr) -> bool {
    let mut components = Path::new(name).components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    )
}

/// The path of `folder.json` in the store's directory.
#[must_use]
pub fn file(store: &Store) -> PathBuf {
    store.dir().join(FOLDER_FILE)
}

/// Reads the remembered sidebar. A remembered folder that no longer exists
/// is dropped (with a notice); unreadable data is moved aside (with a
/// notice).
#[must_use]
pub fn load(store: &Store) -> SidebarLoad {
    let path = file(store);
    let decoded = match fs::read(&path) {
        Ok(bytes) => decode(&bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return SidebarLoad::default();
        }
        Err(error) => Err(error.to_string()),
    };
    match decoded {
        Ok(mut state) => {
            let mut notice = None;
            if let Some(folder) = state.folder.take_if(|folder| !folder.is_dir()) {
                notice = Some(format!(
                    "The folder {} from your last session no longer exists, so the sidebar is \
                     empty.",
                    folder.display()
                ));
                state.expanded.clear();
            }
            SidebarLoad {
                state: Some(state),
                notice,
                writable: true,
            }
        }
        Err(reason) => match session::move_aside(&path) {
            Ok(moved) => SidebarLoad {
                state: None,
                notice: Some(format!(
                    "Could not restore the folder from the last session ({reason}). The data \
                     was moved to {}.",
                    moved.display()
                )),
                writable: true,
            },
            Err(error) => SidebarLoad {
                state: None,
                notice: Some(format!(
                    "The open folder is not remembered: {} cannot be read ({reason}) or moved \
                     aside ({error}).",
                    path.display()
                )),
                writable: false,
            },
        },
    }
}

/// Stores `state`.
///
/// # Errors
///
/// The operating system's error message if writing fails.
pub fn write(store: &Store, state: &SidebarState) -> Result<(), String> {
    session::ensure_dir(store.dir())
        .and_then(|()| session::write_atomic(store.dir(), FOLDER_FILE, &encode(state)))
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(folder: &Path) -> SidebarState {
        SidebarState {
            folder: Some(folder.to_owned()),
            expanded: vec![folder.join("a"), folder.join("a").join("b c")],
            collapsed: true,
            width: 321.5,
        }
    }

    #[test]
    fn the_sidebar_round_trips() {
        let state_dir = tempfile::tempdir().unwrap();
        let docs = tempfile::tempdir().unwrap();
        let store = Store::open(state_dir.path()).unwrap();
        assert_eq!(load(&store), SidebarLoad::default());

        let original = state(docs.path());
        write(&store, &original).unwrap();
        let loaded = load(&store);
        assert_eq!(loaded.state, Some(original));
        assert_eq!(loaded.notice, None);
        assert!(loaded.writable);
        assert!(!state_dir.path().join("folder.json.tmp").exists());

        let empty = SidebarState::default();
        write(&store, &empty).unwrap();
        assert_eq!(load(&store).state, Some(empty));
    }

    #[test]
    fn expanded_folders_are_stored_relative_to_the_folder() {
        let docs = tempfile::tempdir().unwrap();
        let mut original = state(docs.path());
        original.expanded.push(PathBuf::from("/elsewhere"));
        original.expanded.push(docs.path().to_owned());
        let text = String::from_utf8(encode(&original)).unwrap();
        // Stored with the platform's separator (`a/b c` on Unix, `a\b c` on Windows).
        let stored = serde_json::to_string(&Path::new("a").join("b c")).unwrap();
        assert!(text.contains(&stored), "{text}");
        assert!(!text.contains("elsewhere"), "{text}");
        let decoded = decode(text.as_bytes()).unwrap();
        assert_eq!(decoded.expanded, state(docs.path()).expanded);
    }

    /// `folder.json` with `expanded` set to `paths` under the folder `root`.
    fn with_expanded(root: &Path, paths: &[&str]) -> Vec<u8> {
        let expanded: Vec<_> = paths
            .iter()
            .map(|path| serde_json::json!({ "path": path }))
            .collect();
        serde_json::to_vec(&serde_json::json!({
            "format": 1,
            "folder": { "path": root },
            "expanded": expanded,
        }))
        .unwrap()
    }

    #[test]
    fn absolute_expanded_paths_and_odd_widths_are_not_trusted() {
        let root = std::env::temp_dir().join("r");
        let absolute = std::env::temp_dir().join("etc");
        let json = serde_json::json!({
            "format": 1,
            "folder": { "path": root },
            "expanded": [{ "path": absolute }, { "path": "ok" }, {}],
            "width": 99999,
        });
        let decoded = decode(&serde_json::to_vec(&json).unwrap()).unwrap();
        assert_eq!(decoded.expanded, vec![root.join("ok")]);
        assert!((decoded.width - sidebar::MAX_WIDTH).abs() < f32::EPSILON);
        let decoded = decode(br#"{"format": 1, "width": 1}"#).unwrap();
        assert!((decoded.width - sidebar::MIN_WIDTH).abs() < f32::EPSILON);
        let decoded = decode(br#"{"format": 1, "expanded": [{"path": "x"}]}"#).unwrap();
        assert_eq!(decoded, SidebarState::default());
    }

    /// Expanded folders that would leave the folder are dropped, whatever
    /// the platform; plain names are kept, joined with its separator.
    #[test]
    fn expanded_folders_must_stay_inside_the_folder() {
        let root = std::env::temp_dir().join("r");
        let rejected = ["", "..", "../x", "a/..", "a/../../x", "./a", "/etc", "/"];
        let decoded = decode(&with_expanded(&root, &rejected)).unwrap();
        assert_eq!(decoded.expanded, Vec::<PathBuf>::new());

        let decoded = decode(&with_expanded(&root, &["a", "a/b c", "a//b/"])).unwrap();
        let a_b = root.join("a").join("b");
        assert_eq!(
            decoded.expanded,
            vec![root.join("a"), root.join("a").join("b c"), a_b.clone()]
        );
        assert_eq!(
            decoded.expanded[2].as_os_str(),
            a_b.as_os_str(),
            "native separators"
        );
    }

    /// Windows has more ways out: a root without a drive, drive-relative and
    /// absolute drive paths, UNC shares, verbatim paths, `\` before `..`, and
    /// a drive hidden in a later component. Only Windows parses these so.
    #[cfg(windows)]
    #[test]
    fn windows_expanded_folders_must_stay_inside_the_folder() {
        let root = PathBuf::from(r"C:\notes");
        let rejected = [
            r"\etc",
            r"C:\x",
            "C:x",
            "C:/x",
            "D:",
            r"\\server\share\x",
            "//server/share/x",
            r"\\?\C:\x",
            r"\\.\C:\x",
            r"a\..\..\x",
            r"a\C:x",
            "a/D:/x",
        ];
        let decoded = decode(&with_expanded(&root, &rejected)).unwrap();
        assert_eq!(decoded.expanded, Vec::<PathBuf>::new());

        let decoded = decode(&with_expanded(&root, &[r"a\b", "a/b"])).unwrap();
        let expected = PathBuf::from(r"C:\notes\a\b");
        assert_eq!(decoded.expanded, vec![expected.clone(), expected.clone()]);
        assert_eq!(decoded.expanded[1].as_os_str(), expected.as_os_str());
    }

    #[cfg(unix)]
    #[test]
    fn non_unicode_paths_round_trip() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let root = PathBuf::from(OsStr::from_bytes(b"/tmp/caf\xe9"));
        let original = SidebarState {
            folder: Some(root.clone()),
            expanded: vec![root.join(OsStr::from_bytes(b"\xff"))],
            ..SidebarState::default()
        };
        assert_eq!(decode(&encode(&original)).unwrap(), original);
    }

    #[test]
    fn a_remembered_folder_that_is_gone_is_dropped_with_a_notice() {
        let state_dir = tempfile::tempdir().unwrap();
        let docs = tempfile::tempdir().unwrap();
        let store = Store::open(state_dir.path()).unwrap();
        let gone = docs.path().join("gone");
        write(&store, &state(&gone)).unwrap();
        let loaded = load(&store);
        let notice = loaded.notice.unwrap();
        assert!(notice.contains("no longer exists"), "{notice}");
        assert!(notice.contains(&gone.display().to_string()));
        let state = loaded.state.unwrap();
        assert_eq!(state.folder, None);
        assert_eq!(state.expanded, Vec::<PathBuf>::new());
        assert!(state.collapsed, "the rest is kept");
    }

    #[test]
    fn corrupt_data_is_moved_aside() {
        for (bytes, reason) in [
            (&b"{\"format\": 1, \"fol"[..], "EOF"),
            (b"{\"format\": 7}", "format version 7"),
            (b"{\"format\": 1, \"collapsed\": \"yes\"}", "invalid type"),
        ] {
            let state_dir = tempfile::tempdir().unwrap();
            let store = Store::open(state_dir.path()).unwrap();
            fs::write(file(&store), bytes).unwrap();
            let loaded = load(&store);
            let notice = loaded.notice.unwrap();
            assert!(notice.contains(reason), "{notice}");
            assert!(notice.starts_with("Could not restore the folder"));
            assert_eq!(loaded.state, None);
            assert!(loaded.writable);
            assert!(!file(&store).exists());
            let moved: Vec<PathBuf> = fs::read_dir(state_dir.path())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|path| path.to_string_lossy().contains("folder.json.corrupt-"))
                .collect();
            assert_eq!(moved.len(), 1);
            assert_eq!(fs::read(&moved[0]).unwrap(), bytes);
        }
    }

    #[cfg(unix)]
    #[test]
    fn data_that_cannot_be_moved_aside_is_never_overwritten() {
        use std::os::unix::fs::PermissionsExt;

        let state_dir = tempfile::tempdir().unwrap();
        let store = Store::open(state_dir.path()).unwrap();
        fs::write(file(&store), "garbage").unwrap();
        fs::set_permissions(state_dir.path(), fs::Permissions::from_mode(0o500)).unwrap();
        let loaded = load(&store);
        let written = write(&store, &SidebarState::default());
        fs::set_permissions(state_dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        if written.is_ok() {
            return; // permissions do not apply (root)
        }
        assert!(!loaded.writable);
        assert!(loaded.notice.unwrap().contains("moved aside"));
        assert_eq!(fs::read(file(&store)).unwrap(), b"garbage");
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_file_is_moved_aside() {
        use std::os::unix::fs::PermissionsExt;

        let state_dir = tempfile::tempdir().unwrap();
        let store = Store::open(state_dir.path()).unwrap();
        fs::write(file(&store), "{}").unwrap();
        fs::set_permissions(file(&store), fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(file(&store)).is_ok() {
            return; // permissions do not apply (root)
        }
        let loaded = load(&store);
        assert!(loaded.notice.unwrap().contains("ermission denied"));
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_private() {
        use std::os::unix::fs::PermissionsExt;

        let state_dir = tempfile::tempdir().unwrap();
        let store = Store::open(state_dir.path()).unwrap();
        write(&store, &SidebarState::default()).unwrap();
        let mode = fs::metadata(file(&store)).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn write_failures_are_reported() {
        let state_dir = tempfile::tempdir().unwrap();
        let store = Store::open(state_dir.path()).unwrap();
        fs::create_dir(file(&store)).unwrap();
        fs::write(file(&store).join("keep"), "x").unwrap();
        assert!(write(&store, &SidebarState::default()).is_err());
    }
}
