//! Helpers for unit tests: run iced tasks without a window or event loop.

use iced::Task;
use iced::window::{self, Mode};
use iced_test::futures::futures::StreamExt;
use iced_test::futures::futures::executor::block_on;
use iced_test::runtime::{Action, task};

use crate::app::Message;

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
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TaskRun {
    /// Every `window::set_mode` the task requested, in order.
    pub set_modes: Vec<(window::Id, Mode)>,
    /// Every message the task produced, in order.
    pub messages: Vec<Message>,
}

/// Runs `task` to completion, answering window queries from `window`.
///
/// `None` simulates an application with no open window. Any action other than
/// window-mode queries and changes fails the test.
pub fn drive(task: Task<Message>, window: Option<&FakeWindow>) -> TaskRun {
    let mut run = TaskRun::default();
    let Some(mut stream) = task::into_stream(task) else {
        return run;
    };

    block_on(async {
        while let Some(action) = stream.next().await {
            match action {
                Action::Output(message) => run.messages.push(message),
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

#[test]
fn an_empty_task_does_nothing() {
    let run = drive(Task::none(), None);
    assert_eq!(run, TaskRun::default());
}
