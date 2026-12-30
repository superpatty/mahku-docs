//! The seam between the application and the desktop: file and folder
//! dialogs and opening links and files in other programs.
//!
//! [`App`](crate::app::App) talks to the desktop only through the [`Platform`]
//! trait and turns the returned futures into iced tasks. The real
//! implementation, [`System`], shows native dialogs with `rfd` (the XDG
//! desktop portal on Linux, so no GTK libraries are needed) and opens links
//! and files with the `open` crate. Tests substitute a fake, so update logic
//! runs without a display, a portal, a browser or any other program.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use crate::document::{DocumentKind, MARKDOWN_EXTENSIONS, PDF_EXTENSIONS, TEXT_EXTENSIONS};

/// A boxed future that can run on iced's executor.
pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// Desktop services the application needs.
pub trait Platform {
    /// Asks the user for a document to open; `None` if they cancel. Any
    /// file can be picked: what opens is decided from the file itself
    /// ([`DocumentKind`]).
    fn pick_file_to_open(&self) -> BoxFuture<Option<PathBuf>>;

    /// Asks the user for a folder to show in the sidebar; `None` if they
    /// cancel.
    fn pick_folder(&self) -> BoxFuture<Option<PathBuf>>;

    /// Asks the user where to save a document; `None` if they cancel.
    ///
    /// `file_name` and `directory` pre-fill the dialog. `file_name` also
    /// says what is being saved: a Markdown name, or any other name for
    /// plain text.
    fn pick_save_path(
        &self,
        file_name: &str,
        directory: Option<&Path>,
    ) -> BoxFuture<Option<PathBuf>>;

    /// Opens a URL or file path with the system's default program.
    fn open(&self, target: &str) -> BoxFuture<Result<(), String>>;

    /// Opens the file at `path` with the system's default application for
    /// it. Unlike [`Platform::open`] this takes the path as it is, so a name
    /// that is not valid Unicode still opens.
    ///
    /// The system's launcher runs detached: an error means it could not be
    /// started. What it does with the file afterwards is not reported.
    fn open_path(&self, path: &Path) -> BoxFuture<Result<(), String>>;
}

/// The real desktop: native file dialogs and the system URL handler.
#[derive(Debug, Clone, Copy, Default)]
pub struct System;

impl Platform for System {
    fn pick_file_to_open(&self) -> BoxFuture<Option<PathBuf>> {
        // Text files without a well-known extension (or without any, like
        // LICENSE) are picked under "All files".
        let documents: Vec<&str> = MARKDOWN_EXTENSIONS
            .iter()
            .chain(PDF_EXTENSIONS)
            .chain(TEXT_EXTENSIONS)
            .copied()
            .collect();
        let picked = rfd::AsyncFileDialog::new()
            .set_title("Open document")
            .add_filter("Markdown, PDF and plain text", &documents)
            .add_filter("Markdown", MARKDOWN_EXTENSIONS)
            .add_filter("PDF", PDF_EXTENSIONS)
            .add_filter("Plain text", TEXT_EXTENSIONS)
            .add_filter("All files", &["*"])
            .pick_file();
        Box::pin(async move { picked.await.map(|file| file.path().to_owned()) })
    }

    fn pick_folder(&self) -> BoxFuture<Option<PathBuf>> {
        let picked = rfd::AsyncFileDialog::new()
            .set_title("Open folder")
            .pick_folder();
        Box::pin(async move { picked.await.map(|folder| folder.path().to_owned()) })
    }

    fn pick_save_path(
        &self,
        file_name: &str,
        directory: Option<&Path>,
    ) -> BoxFuture<Option<PathBuf>> {
        let markdown =
            DocumentKind::from_extension(Path::new(file_name)) == Some(DocumentKind::Markdown);
        let mut dialog = rfd::AsyncFileDialog::new().set_file_name(file_name);
        dialog = if markdown {
            dialog
                .set_title("Save Markdown document")
                .add_filter("Markdown", MARKDOWN_EXTENSIONS)
        } else {
            // Plain text keeps whatever name it has: no filter that would
            // hide it or suggest another extension.
            dialog.set_title("Save text document")
        };
        if let Some(directory) = directory {
            dialog = dialog.set_directory(directory);
        }
        let picked = dialog.save_file();
        Box::pin(async move { picked.await.map(|file| file.path().to_owned()) })
    }

    fn open(&self, target: &str) -> BoxFuture<Result<(), String>> {
        let target = target.to_owned();
        Box::pin(async move { open::that_detached(&target).map_err(|error| error.to_string()) })
    }

    fn open_path(&self, path: &Path) -> BoxFuture<Result<(), String>> {
        let path = path.to_owned();
        Box::pin(async move { open::that_detached(&path).map_err(|error| error.to_string()) })
    }
}

// Linux only: the dialog futures are lazy there, so the test can build them
// without showing anything.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// Building the real requests must not panic or block. The futures are
    /// lazy on Linux (nothing is shown until they are polled), so they are
    /// dropped unpolled: no dialog opens and no browser starts.
    #[test]
    fn system_requests_are_lazy() {
        let system = System;
        drop(system.pick_file_to_open());
        drop(system.pick_folder());
        drop(system.pick_save_path("notes.md", Some(Path::new("/tmp"))));
        drop(system.pick_save_path("Untitled.md", None));
        drop(system.pick_save_path("server.log", Some(Path::new("/tmp"))));
        drop(system.pick_save_path("LICENSE", None));
        drop(system.open("https://iced.rs"));
        drop(system.open_path(Path::new("/tmp/photo.png")));
    }
}
