//! What happens when the PDFium library cannot be found.
//!
//! PDFium can only be bound once per process, so these checks live in their
//! own test binary, where nothing has loaded the library: every engine here
//! searches only locations that do not exist.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced_test::futures::futures::StreamExt;
use iced_test::futures::futures::executor::block_on;
use iced_test::runtime::{Action, task};
use iced_test::simulator;
use mahku_docs::app::{App, Message};
use mahku_docs::cli::Options;
use mahku_docs::document::DocId;
use mahku_docs::pdf_doc::PdfStatus;
use mahku_docs::pdf_engine::{PdfEngine, PdfError};
use mahku_docs::pdf_view::PDF_LIBRARY_MISSING;
use mahku_docs::pdfium_engine::{FETCH_HINT, LibraryLocation, LibrarySearch, PdfiumEngine};
use mahku_docs::platform::System;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/three-pages.pdf")
}

/// An engine that looks for PDFium in a file that does not exist and in an
/// empty directory (deleted with the returned guard).
fn nowhere() -> (PdfiumEngine, tempfile::TempDir) {
    let empty = tempfile::tempdir().unwrap();
    let engine = PdfiumEngine::new(LibrarySearch::only(vec![
        LibraryLocation::Path(empty.path().join("no-pdfium-here/libpdfium-missing.so")),
        LibraryLocation::Path(empty.path().to_owned()),
    ]));
    (engine, empty)
}

#[test]
fn opening_fails_with_the_locations_tried() {
    let (engine, _dir) = nowhere();
    let result = block_on(engine.open(DocId::next(), fixture()));
    let Err(PdfError::LibraryUnavailable(details)) = result else {
        panic!("expected a missing library, got {result:?}");
    };
    assert!(details.contains("libpdfium-missing.so"), "{details}");
    assert!(details.contains("no-pdfium-here"), "{details}");
}

/// Runs `task` and every message it produces through `app`, like the iced
/// runtime would, without a window.
fn settle(app: &mut App, task: iced::Task<Message>) {
    let Some(mut stream) = task::into_stream(task) else {
        return;
    };
    let messages: Vec<Message> = block_on(async {
        let mut messages = Vec::new();
        while let Some(action) = stream.next().await {
            match action {
                Action::Output(message) => messages.push(message),
                Action::Window(iced::window::Action::GetLatest(reply)) => {
                    let _ = reply.send(None);
                }
                _ => {}
            }
        }
        messages
    });
    for message in messages {
        let task = app.update(message);
        settle(app, task);
    }
}

#[test]
fn the_app_shows_how_to_get_pdfium() {
    let options = Options {
        fullscreen: false,
        file: Some(fixture()),
    };
    let (engine, _dir) = nowhere();
    let (mut app, task) = App::with_services(&options, Arc::new(System), Arc::new(engine), None);
    settle(&mut app, task);

    let pdf = app.pdf().expect("PDF screen");
    assert!(
        matches!(
            pdf.status(),
            PdfStatus::Failed(PdfError::LibraryUnavailable(_))
        ),
        "{:?}",
        pdf.status()
    );

    let mut ui = simulator(app.view());
    assert!(ui.find(PDF_LIBRARY_MISSING).is_ok());
    assert!(ui.find(FETCH_HINT).is_ok());
    assert!(ui.find("three-pages.pdf").is_ok());
}
