//! Helpers for unit tests: run iced tasks without a window or event loop, and
//! a fake desktop for dialogs and links.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use iced::Task;
use iced::window::{self, Mode};
use iced_test::futures::futures::StreamExt;
use iced_test::futures::futures::executor::block_on;
use iced_test::runtime::{Action, task};

use crate::app::{App, Message};
use crate::cli::Options;
use crate::platform::{BoxFuture, Platform};

/// A pretend window that answers the runtime's window queries.
pub struct FakeWindow {
    pub id: window::Id,
    pub mode: Mode,
}

impl FakeWindow {
    pub fn new(mode: Mode) -> Self {
        Self {
            id: window::Id::unique(),
            mode,
        }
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
}

/// Runs `task` to completion, answering window queries from `window`.
///
/// `None` simulates an application with no open window. Any action other than
/// window-mode queries and changes, widget operations, output and exit fails
/// the test.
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
    PickSave {
        file_name: String,
        directory: Option<PathBuf>,
    },
    Open(String),
}

/// A fake desktop: records requests and answers with preset results.
#[derive(Debug, Default)]
pub struct FakePlatform {
    requests: Mutex<Vec<Request>>,
    open_answer: Mutex<Option<PathBuf>>,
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

    pub fn answer_save(&self, path: Option<&Path>) {
        *self.save_answer.lock().unwrap() = path.map(Path::to_owned);
    }

    pub fn fail_links(&self, error: &str) {
        *self.link_error.lock().unwrap() = Some(error.to_owned());
    }

    fn record(&self, request: Request) {
        self.requests.lock().unwrap().push(request);
    }
}

impl Platform for FakePlatform {
    fn pick_file_to_open(&self) -> BoxFuture<Option<PathBuf>> {
        self.record(Request::PickOpen);
        let answer = self.open_answer.lock().unwrap().clone();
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
        let result = match self.link_error.lock().unwrap().clone() {
            Some(error) => Err(error),
            None => Ok(()),
        };
        Box::pin(async move { result })
    }
}

/// An app on a fake desktop, with its startup task already run.
pub fn app_with(options: &Options) -> (App, Arc<FakePlatform>) {
    let platform = Arc::new(FakePlatform::default());
    let (mut app, task) = App::with_platform(options, platform.clone());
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

#[test]
fn an_empty_task_does_nothing() {
    let run = drive(Task::none(), None);
    assert_eq!(run, TaskRun::default());
}

#[test]
fn exit_is_recorded() {
    let run = drive(iced::exit(), None);
    assert!(run.exited);
}
