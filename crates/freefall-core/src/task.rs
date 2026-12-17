//! The task/session model: a task is a unit of requested work with
//! a mode and a lifecycle. Transitions are explicit and total — an
//! illegal transition is a typed error, never a silent no-op.

use std::fmt;

use crate::mode::Mode;

/// Largest accepted task text, in bytes.
pub const MAX_TASK_TEXT_BYTES: usize = 4_096;

/// A task identifier. Assigned by the caller; the core only carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskId(pub u64);

/// Where a task is in its lifecycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskState {
    /// Created, not yet started.
    Pending,
    /// Started; commands may be applied.
    Running,
    /// Finished normally (a `done` command, or the input ended).
    Done,
    /// Stopped by the operator (the kill-switch path).
    Stopped,
    /// Failed (reserved for surfaces that execute).
    Failed,
}

impl TaskState {
    /// The stable machine-readable name of the state.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            TaskState::Pending => "pending",
            TaskState::Running => "running",
            TaskState::Done => "done",
            TaskState::Stopped => "stopped",
            TaskState::Failed => "failed",
        }
    }
}

/// One task: what was asked, under which mode, and where it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// The task's identifier.
    pub id: TaskId,
    /// The request text, as given.
    pub text: String,
    /// The mode the task runs under.
    pub mode: Mode,
    /// The task's lifecycle state.
    pub state: TaskState,
}

/// A task construction or transition failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskError {
    /// The request text was empty.
    EmptyText,
    /// The request text exceeded [`MAX_TASK_TEXT_BYTES`].
    TextTooLong,
    /// The requested transition is not legal from the current state.
    BadTransition {
        /// The state the task is in.
        from: TaskState,
        /// The state the caller tried to move to.
        to: TaskState,
    },
}

impl fmt::Display for TaskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TaskError::EmptyText => write!(f, "task text is empty"),
            TaskError::TextTooLong => {
                write!(f, "task text exceeds {MAX_TASK_TEXT_BYTES} bytes")
            }
            TaskError::BadTransition { from, to } => {
                write!(f, "task cannot move {} -> {}", from.name(), to.name())
            }
        }
    }
}

impl std::error::Error for TaskError {}

impl Task {
    /// Create a task in [`TaskState::Pending`].
    ///
    /// # Errors
    /// [`TaskError::EmptyText`] for blank text,
    /// [`TaskError::TextTooLong`] past the bound.
    pub fn new(id: TaskId, text: &str, mode: Mode) -> Result<Task, TaskError> {
        if text.trim().is_empty() {
            return Err(TaskError::EmptyText);
        }
        if text.len() > MAX_TASK_TEXT_BYTES {
            return Err(TaskError::TextTooLong);
        }
        Ok(Task {
            id,
            text: text.to_string(),
            mode,
            state: TaskState::Pending,
        })
    }

    fn transition(&mut self, to: TaskState, from: &[TaskState]) -> Result<(), TaskError> {
        if from.contains(&self.state) {
            self.state = to;
            Ok(())
        } else {
            Err(TaskError::BadTransition {
                from: self.state,
                to,
            })
        }
    }

    /// Pending → Running.
    ///
    /// # Errors
    /// [`TaskError::BadTransition`] from any other state.
    pub fn start(&mut self) -> Result<(), TaskError> {
        self.transition(TaskState::Running, &[TaskState::Pending])
    }

    /// Running → Done.
    ///
    /// # Errors
    /// [`TaskError::BadTransition`] from any other state.
    pub fn finish(&mut self) -> Result<(), TaskError> {
        self.transition(TaskState::Done, &[TaskState::Running])
    }

    /// Pending | Running → Stopped. The kill-switch path: a surface
    /// calls this on operator stop, after which the session refuses
    /// every further line.
    ///
    /// # Errors
    /// [`TaskError::BadTransition`] from a terminal state.
    pub fn stop(&mut self) -> Result<(), TaskError> {
        self.transition(
            TaskState::Stopped,
            &[TaskState::Pending, TaskState::Running],
        )
    }

    /// Running → Failed.
    ///
    /// # Errors
    /// [`TaskError::BadTransition`] from any other state.
    pub fn fail(&mut self) -> Result<(), TaskError> {
        self.transition(TaskState::Failed, &[TaskState::Running])
    }
}
