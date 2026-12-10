//! Reading and writing text documents.
//!
//! Files are read and written byte for byte: no line-ending conversion, no
//! trailing-newline changes, no byte-order-mark handling. A file that is not
//! valid UTF-8 is rejected rather than lossily decoded, so saving can never
//! corrupt it.
//!
//! [`load`] and [`save`] wrap the blocking functions in iced [`Task`]s so the
//! application's `update` never touches the file system itself.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use iced::Task;

/// Why a file could not be read or written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileError {
    /// The file (or a directory on its path) does not exist.
    NotFound,
    /// The operating system refused access.
    PermissionDenied,
    /// The file is not valid UTF-8 text.
    InvalidUtf8,
    /// The path is a folder, not a file.
    IsFolder,
    /// Any other I/O error, with the operating system's description.
    Io(String),
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("file not found"),
            Self::PermissionDenied => f.write_str("permission denied"),
            Self::InvalidUtf8 => f.write_str("the file is not valid UTF-8 text"),
            Self::IsFolder => f.write_str("this is a folder, not a file"),
            Self::Io(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for FileError {}

impl From<io::Error> for FileError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::NotFound,
            io::ErrorKind::PermissionDenied => Self::PermissionDenied,
            io::ErrorKind::InvalidData => Self::InvalidUtf8,
            _ => Self::Io(error.to_string()),
        }
    }
}

/// Reads the whole file at `path` as UTF-8 text, unchanged.
///
/// # Errors
///
/// Returns [`FileError`] if the file cannot be read or is not valid UTF-8.
pub fn read_text(path: &Path) -> Result<String, FileError> {
    let bytes = fs::read(path).map_err(|error| io_error(path, error))?;
    String::from_utf8(bytes).map_err(|_| FileError::InvalidUtf8)
}

/// Writes `text` to `path` exactly as given, creating or truncating the file.
///
/// # Errors
///
/// Returns [`FileError`] if the file cannot be written.
pub fn write_text(path: &Path, text: &str) -> Result<(), FileError> {
    fs::write(path, text.as_bytes()).map_err(|error| io_error(path, error))
}

/// The [`FileError`] for `error`, which happened on `path`. A folder is
/// reported as such: the operating systems disagree (Linux and macOS say "is
/// a directory", Windows says "access is denied"), and "permission denied"
/// would send the user looking in the wrong place.
fn io_error(path: &Path, error: io::Error) -> FileError {
    if path.is_dir() {
        FileError::IsFolder
    } else {
        error.into()
    }
}

/// A task that reads `path` and reports the result to `on_done`.
pub fn load<Message: Send + 'static>(
    path: PathBuf,
    on_done: impl FnOnce(PathBuf, Result<String, FileError>) -> Message + Send + 'static,
) -> Task<Message> {
    Task::perform(
        async move {
            let result = read_text(&path);
            (path, result)
        },
        move |(path, result)| on_done(path, result),
    )
}

/// A task that writes `text` to `path` and reports the result to `on_done`.
pub fn save<Message: Send + 'static>(
    path: PathBuf,
    text: String,
    on_done: impl FnOnce(PathBuf, String, Result<(), FileError>) -> Message + Send + 'static,
) -> Task<Message> {
    Task::perform(
        async move {
            let result = write_text(&path, &text);
            (path, text, result)
        },
        move |(path, text, result)| on_done(path, text, result),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced_test::futures::futures::StreamExt;
    use iced_test::futures::futures::executor::block_on;
    use iced_test::runtime::{Action, task};

    /// Runs a task that only produces output and returns that output.
    fn outputs<T: Send + 'static>(task: Task<T>) -> Vec<T> {
        let Some(stream) = task::into_stream(task) else {
            return Vec::new();
        };
        block_on(stream.collect::<Vec<_>>())
            .into_iter()
            .map(|action| match action {
                Action::Output(output) => output,
                _ => panic!("unexpected action"),
            })
            .collect()
    }

    const TRICKY: &str = "\u{feff}# Title\r\n\r\nmixed\nendings\rhere\ttab  \n\n\n";

    #[test]
    fn round_trip_is_byte_exact() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc.md");

        for text in [TRICKY, "", "no trailing newline", "\n", "é ü 日本 🙂\r\n"] {
            write_text(&path, text).unwrap();
            assert_eq!(fs::read(&path).unwrap(), text.as_bytes());
            assert_eq!(read_text(&path).unwrap(), text);
        }
    }

    #[test]
    fn missing_file_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.md");
        assert_eq!(read_text(&missing), Err(FileError::NotFound));
        assert_eq!(
            write_text(&dir.path().join("no/such/dir.md"), "x"),
            Err(FileError::NotFound)
        );
    }

    #[test]
    fn invalid_utf8_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("latin1.md");
        fs::write(&path, b"caf\xe9\n").unwrap();
        assert_eq!(read_text(&path), Err(FileError::InvalidUtf8));
    }

    #[test]
    fn reading_a_directory_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_text(dir.path()), Err(FileError::IsFolder));
        assert_eq!(write_text(dir.path(), "x"), Err(FileError::IsFolder));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file_is_permission_denied() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.md");
        fs::write(&path, "x").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();

        // Root ignores file permissions; only check where they apply.
        if fs::read(&path).is_err() {
            assert_eq!(read_text(&path), Err(FileError::PermissionDenied));
            assert_eq!(write_text(&path, "y"), Err(FileError::PermissionDenied));
        }
    }

    #[test]
    fn io_errors_map_by_kind() {
        let from = |kind| FileError::from(io::Error::new(kind, "boom"));
        assert_eq!(from(io::ErrorKind::NotFound), FileError::NotFound);
        assert_eq!(
            from(io::ErrorKind::PermissionDenied),
            FileError::PermissionDenied
        );
        assert_eq!(from(io::ErrorKind::InvalidData), FileError::InvalidUtf8);
        assert_eq!(from(io::ErrorKind::Other), FileError::Io("boom".into()));
    }

    #[test]
    fn messages_are_readable() {
        assert_eq!(FileError::NotFound.to_string(), "file not found");
        assert_eq!(FileError::PermissionDenied.to_string(), "permission denied");
        assert_eq!(
            FileError::InvalidUtf8.to_string(),
            "the file is not valid UTF-8 text"
        );
        assert_eq!(
            FileError::IsFolder.to_string(),
            "this is a folder, not a file"
        );
        assert_eq!(FileError::Io("disk full".into()).to_string(), "disk full");
    }

    #[test]
    fn load_and_save_tasks_report_results() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("task.md");

        let saved = outputs(save(path.clone(), TRICKY.to_owned(), |p, t, r| (p, t, r)));
        assert_eq!(saved, vec![(path.clone(), TRICKY.to_owned(), Ok(()))]);

        let loaded = outputs(load(path.clone(), |p, r| (p, r)));
        assert_eq!(loaded, vec![(path.clone(), Ok(TRICKY.to_owned()))]);

        let missing = dir.path().join("missing.md");
        let loaded = outputs(load(missing.clone(), |p, r| (p, r)));
        assert_eq!(loaded, vec![(missing, Err(FileError::NotFound))]);
    }
}
