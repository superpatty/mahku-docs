//! End-to-end check of hot exit through the public API, without a window:
//! type into a new document, close, start a second app on the same state
//! directory and find the document again.

use std::path::Path;
use std::sync::Arc;

use iced::widget::text_editor::{Action, Edit};
use iced_test::futures::futures::StreamExt;
use iced_test::futures::futures::executor::block_on;
use iced_test::runtime::{Action as RuntimeAction, task};
use mahku_docs::app::{App, Message};
use mahku_docs::cli::Options;
use mahku_docs::pdfium_engine::PdfiumEngine;
use mahku_docs::platform::System;
use mahku_docs::session::SESSION_FILE;

/// Runs `task` and every message it produces through `app`, like the iced
/// runtime would. Returns whether the app asked to exit.
fn settle(app: &mut App, task: iced::Task<Message>) -> bool {
    let Some(mut stream) = task::into_stream(task) else {
        return false;
    };
    let (messages, mut exited) = block_on(async {
        let mut messages = Vec::new();
        let mut exited = false;
        while let Some(action) = stream.next().await {
            match action {
                RuntimeAction::Output(message) => messages.push(message),
                RuntimeAction::Exit => exited = true,
                _ => {}
            }
        }
        (messages, exited)
    });
    for message in messages {
        let task = app.update(message);
        exited |= settle(app, task);
    }
    exited
}

fn send(app: &mut App, message: Message) -> bool {
    let task = app.update(message);
    settle(app, task)
}

/// The real app (real desktop services, which are never asked for anything
/// here) with its session in `state`.
fn start(state: &Path) -> App {
    let (mut app, task) = App::with_services(
        &Options::default(),
        Arc::new(System),
        Arc::new(PdfiumEngine::default()),
        Some(state.to_owned()),
    );
    settle(&mut app, task);
    app
}

#[test]
fn an_unsaved_new_document_survives_a_restart() {
    let state = tempfile::tempdir().unwrap();

    let mut app = start(state.path());
    let _ = send(&mut app, Message::New);
    for c in "# Notes\nkept".chars() {
        let edit = if c == '\n' {
            Edit::Enter
        } else {
            Edit::Insert(c)
        };
        let _ = send(&mut app, Message::Edit(Action::Edit(edit)));
    }
    assert_eq!(app.markdown().unwrap().text(), "# Notes\nkept");
    assert!(send(&mut app, Message::CloseRequested), "closing exits");
    assert!(app.pending().is_none(), "without asking");
    assert!(state.path().join(SESSION_FILE).exists());
    drop(app);

    let app = start(state.path());
    let doc = app.markdown().expect("restored document");
    assert_eq!(doc.text(), "# Notes\nkept");
    assert!(doc.path().is_none());
    assert!(app.is_dirty());
    assert_eq!(app.title(), "*Untitled - Mahku Docs");
}
