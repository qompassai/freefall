//! A session: one task, one run-scoped gate context, and the run
//! log the task produces. The session is the core's decision
//! engine — it parses each line, asks the gate, and records the
//! outcome. It executes nothing: posting input is a surface's job,
//! behind a platform backend this rung does not ship.

use std::fmt;

use crate::gate::{GateContext, decide};
use crate::grammar::parse_line;
use crate::mode::Mode;
use crate::task::{Task, TaskState};
use crate::telemetry::{Clocks, LogError, RunHeader, RunRecord, parse_log};

/// Largest number of lines a session will apply (bound on run-log
/// growth behind a friendly surface).
pub const MAX_LINES_PER_RUN: u64 = 10_000;

/// A session-level failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionError {
    /// The task is not running (already done, stopped, or failed).
    NotRunning,
    /// The task is stopped; every further line is refused.
    Stopped,
    /// The run exceeded [`MAX_LINES_PER_RUN`].
    TooManyLines,
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SessionError::NotRunning => write!(f, "task is not running"),
            SessionError::Stopped => write!(f, "task is stopped"),
            SessionError::TooManyLines => {
                write!(f, "run exceeds {MAX_LINES_PER_RUN} lines")
            }
        }
    }
}

impl std::error::Error for SessionError {}

/// One task being run line by line.
#[derive(Clone, Debug)]
pub struct Session {
    task: Task,
    context: GateContext,
    records: Vec<RunRecord>,
}

impl Session {
    /// Start a session for a task under a run-scoped gate context.
    /// The task moves to [`TaskState::Running`].
    ///
    /// # Errors
    /// [`SessionError::NotRunning`] when the task cannot start.
    pub fn new(mut task: Task, context: GateContext) -> Result<Session, SessionError> {
        task.start().map_err(|_| SessionError::NotRunning)?;
        Ok(Session {
            task,
            context,
            records: Vec::new(),
        })
    }

    /// The session's task.
    #[must_use]
    pub fn task(&self) -> &Task {
        &self.task
    }

    /// The records applied so far.
    #[must_use]
    pub fn records(&self) -> &[RunRecord] {
        &self.records
    }

    /// Apply one raw line: parse it, gate it, record the outcome.
    /// Blank and comment lines record nothing and return `Ok(None)`.
    /// A malformed line is recorded as a refusal (the parse error is
    /// the reason) and returned in the record — a bad line never
    /// aborts the run, mirroring line-by-line streaming.
    ///
    /// # Errors
    /// [`SessionError::Stopped`] after a stop,
    /// [`SessionError::NotRunning`] after the task ends,
    /// [`SessionError::TooManyLines`] past the bound.
    pub fn apply_line(
        &mut self,
        line: &str,
        clocks: Clocks,
    ) -> Result<Option<RunRecord>, SessionError> {
        if self.task.state == TaskState::Stopped {
            return Err(SessionError::Stopped);
        }
        if self.task.state != TaskState::Running {
            return Err(SessionError::NotRunning);
        }
        if self.records.len() as u64 >= MAX_LINES_PER_RUN {
            return Err(SessionError::TooManyLines);
        }
        let seq = self.records.len() as u64 + 1;
        let record = match parse_line(line) {
            Ok(None) => return Ok(None),
            Ok(Some(cmd)) => {
                let verdict = decide(&cmd, self.task.mode, &self.context);
                let would_post = verdict.decision == crate::gate::Decision::Allow
                    && cmd.is_actuation()
                    && self.task.mode.would_post();
                let record = RunRecord {
                    seq,
                    line: line.trim_end().to_string(),
                    parsed: true,
                    decision: verdict.decision.name().to_string(),
                    risk: Some(verdict.risk.name().to_string()),
                    reason: verdict.reason.to_string(),
                    would_post,
                    clocks,
                };
                if matches!(cmd, crate::grammar::Command::Done) {
                    // A done line ends the task after being recorded.
                    let _ = self.task.finish();
                }
                record
            }
            Err(err) => RunRecord {
                seq,
                line: line.trim_end().to_string(),
                parsed: false,
                decision: "refuse".to_string(),
                risk: None,
                reason: format!("parse-error: {}", err.kind.name()),
                would_post: false,
                clocks,
            },
        };
        self.records.push(record.clone());
        Ok(Some(record))
    }

    /// Annotate the most recent record's dispatch clock. A surface
    /// measures dispatch around [`Session::apply_line`], so the
    /// value can only exist after the call; this is the one
    /// sanctioned post-hoc annotation, and it changes no decision.
    pub fn annotate_last_dispatch(&mut self, dispatch_ms: u64) {
        if let Some(record) = self.records.last_mut() {
            record.clocks.dispatch_ms = dispatch_ms;
        }
    }

    /// Stop the task (the kill-switch path). Lines already applied
    /// stay recorded; every later line is refused at the session
    /// boundary.
    ///
    /// # Errors
    /// [`SessionError::NotRunning`] from a terminal state.
    pub fn stop(&mut self) -> Result<(), SessionError> {
        self.task.stop().map_err(|_| SessionError::NotRunning)
    }

    /// Finish the task normally when the input simply ends.
    ///
    /// # Errors
    /// [`SessionError::NotRunning`] when the task is not running.
    pub fn finish(&mut self) -> Result<(), SessionError> {
        if self.task.state == TaskState::Done {
            return Ok(());
        }
        self.task.finish().map_err(|_| SessionError::NotRunning)
    }

    /// Render the run log (JSONL: header, then one record per line).
    #[must_use]
    pub fn render_log(&self) -> String {
        let header = RunHeader {
            task: self.task.id,
            mode: self.task.mode,
            context: self.context.clone(),
        };
        let mut out = header.to_json_line();
        out.push('\n');
        for record in &self.records {
            out.push_str(&record.to_json_line());
            out.push('\n');
        }
        out
    }
}

/// One replay divergence: the decision the log carries vs the
/// decision re-derived from its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mismatch {
    /// The record's sequence number.
    pub seq: u64,
    /// The decision in the log.
    pub logged: String,
    /// The decision re-derived on replay.
    pub derived: String,
}

/// The outcome of replaying a run log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayReport {
    /// The mode the log's header declares.
    pub mode: Mode,
    /// How many records were checked.
    pub checked: usize,
    /// Every divergence, in order.
    pub mismatches: Vec<Mismatch>,
}

/// Replay a run log: re-parse and re-gate every recorded line
/// under the header's mode and context, and compare decisions.
/// Deterministic by construction — the gate is pure, and the
/// header carries its whole context.
///
/// # Errors
/// [`LogError`] when the log cannot be read.
pub fn replay(log: &str) -> Result<ReplayReport, LogError> {
    let (header, records) = parse_log(log)?;
    let mut mismatches = Vec::new();
    for record in &records {
        let derived = match parse_line(&record.line) {
            Ok(Some(cmd)) => decide(&cmd, header.mode, &header.context)
                .decision
                .name()
                .to_string(),
            Ok(None) => {
                // A blank/comment line should never have been
                // recorded; count it as a divergence.
                "not-a-command".to_string()
            }
            Err(_) => "refuse".to_string(),
        };
        if derived != record.decision {
            mismatches.push(Mismatch {
                seq: record.seq,
                logged: record.decision.clone(),
                derived,
            });
        }
    }
    Ok(ReplayReport {
        mode: header.mode,
        checked: records.len(),
        mismatches,
    })
}
