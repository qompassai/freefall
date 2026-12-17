//! The CLI surface for freefall-core.
//!
//! Every subcommand is a presentation of a core operation — parse,
//! decide, run, say (the instant lane), diff, replay — and contains
//! no domain logic of its own: parsing rules, gate rules, and
//! bounds all live in `freefall-core`, whose typed errors are
//! printed here and mapped to a non-zero exit.
//!
//! Rung 1 posts no input in any mode: there is no platform backend
//! yet. `run` plans and gates a script of command lines and writes
//! the six-clock JSONL run log; that log is the artefact a rung-2
//! surface will execute against.

#![forbid(unsafe_code)]

use std::fmt;
use std::path::PathBuf;
use std::time::Instant;

use clap::{Parser, Subcommand};
use freefall_core::differ::{ChangeGate, Frame, diff};
use freefall_core::gate::{ElementDescriptor, GateContext, decide};
use freefall_core::grammar::parse_line;
use freefall_core::instant::{InstantContext, instant_command};
use freefall_core::mode::Mode;
use freefall_core::session::{Session, replay};
use freefall_core::task::{Task, TaskId};
use freefall_core::telemetry::Clocks;

/// Largest script or log file the CLI will read, in bytes.
const MAX_INPUT_BYTES: u64 = 1_048_576;
/// The task id the CLI assigns to its runs.
const CLI_TASK_ID: u64 = 1;

/// A surface-level failure: a message for the user, exit code 1.
#[derive(Debug)]
pub struct SurfaceError(pub String);

impl fmt::Display for SurfaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for SurfaceError {}

fn err<T>(msg: impl Into<String>) -> Result<T, SurfaceError> {
    Err(SurfaceError(msg.into()))
}

fn parse_mode(name: &str) -> Result<Mode, SurfaceError> {
    Mode::parse(name).ok_or_else(|| {
        SurfaceError(format!(
            "unknown mode '{name}' (want dry-run, background, drive, or guide)"
        ))
    })
}

fn context_from(
    label: &Option<String>,
    role: &Option<String>,
    secure: bool,
    confirm: bool,
) -> GateContext {
    let element = if label.is_some() || role.is_some() || secure {
        Some(ElementDescriptor {
            role: role.clone().unwrap_or_default(),
            label: label.clone().unwrap_or_default(),
            secure,
        })
    } else {
        None
    };
    GateContext {
        element,
        confirmed: confirm,
    }
}

fn read_bounded(path: &PathBuf, what: &str) -> Result<String, SurfaceError> {
    let meta = std::fs::metadata(path)
        .map_err(|e| SurfaceError(format!("cannot stat {what} {}: {e}", path.display())))?;
    if meta.len() > MAX_INPUT_BYTES {
        return err(format!(
            "{what} {} exceeds {MAX_INPUT_BYTES} bytes",
            path.display()
        ));
    }
    std::fs::read_to_string(path)
        .map_err(|e| SurfaceError(format!("cannot read {what} {}: {e}", path.display())))
}

/// The freefall CLI: the gated screen-actuation core, by hand.
#[derive(Parser, Debug)]
#[command(
    name = "freefall",
    version,
    about = "Gated screen-actuation core — CLI surface. Rung 1 posts no input in any mode; it parses, gates, and records."
)]
pub struct Cli {
    #[command(subcommand)]
    op: Op,
}

#[derive(Subcommand, Debug)]
enum Op {
    /// Parse one command line and print its canonical form.
    Parse {
        /// The command line, e.g. "click 120 240 right x2".
        line: String,
    },
    /// Parse one command line and print the gate's verdict on it.
    Decide {
        /// Actuation mode: dry-run, background, drive, guide.
        #[arg(long, default_value = "dry-run")]
        mode: String,
        /// Assert the operator has confirmed irreversible commands.
        #[arg(long)]
        confirm: bool,
        /// Label of the element the line addresses, if observed.
        #[arg(long)]
        label: Option<String>,
        /// Accessibility role of that element.
        #[arg(long)]
        role: Option<String>,
        /// Mark that element a secure field.
        #[arg(long)]
        secure: bool,
        /// The command line to judge.
        line: String,
    },
    /// Run a script of command lines through the parser and gate,
    /// writing the JSONL run log.
    Run {
        /// Actuation mode: dry-run, background, drive, guide.
        #[arg(long, default_value = "dry-run")]
        mode: String,
        /// Assert the operator has confirmed irreversible commands.
        #[arg(long)]
        confirm: bool,
        /// Label of the element the script's lines address, if observed.
        #[arg(long)]
        label: Option<String>,
        /// Accessibility role of that element.
        #[arg(long)]
        role: Option<String>,
        /// Mark that element a secure field.
        #[arg(long)]
        secure: bool,
        /// The task text recorded for the run.
        #[arg(long, default_value = "freefall run")]
        text: String,
        /// Write the run log here instead of stdout.
        #[arg(long)]
        out: Option<PathBuf>,
        /// The script file (one command per line).
        script: PathBuf,
    },
    /// Map an instant utterance ("scroll down", "next tab") to its
    /// command and print the gate's verdict.
    Say {
        /// Actuation mode: dry-run, background, drive, guide.
        #[arg(long, default_value = "dry-run")]
        mode: String,
        /// Assert the operator has confirmed irreversible commands.
        #[arg(long)]
        confirm: bool,
        /// Pointer x used for pointer-relative commands.
        #[arg(long, default_value_t = 960)]
        pointer_x: u32,
        /// Pointer y used for pointer-relative commands.
        #[arg(long, default_value_t = 540)]
        pointer_y: u32,
        /// The utterance, e.g. scroll down.
        #[arg(required = true)]
        utterance: Vec<String>,
    },
    /// Compare two raw RGBA frames through the change gate.
    Diff {
        /// Tile edge length in pixels.
        #[arg(long, default_value_t = 32)]
        tile: u32,
        /// A channel difference above this counts.
        #[arg(long, default_value_t = 0)]
        epsilon: u8,
        /// Significance threshold, in basis points of tiles changed.
        #[arg(long, default_value_t = 100)]
        threshold_bps: u32,
        /// Frame width in pixels.
        #[arg(long)]
        width: u32,
        /// Frame height in pixels.
        #[arg(long)]
        height: u32,
        /// The earlier frame (raw RGBA bytes).
        before: PathBuf,
        /// The later frame (raw RGBA bytes).
        after: PathBuf,
    },
    /// Replay a run log and verify every recorded decision.
    Replay {
        /// The JSONL run log to replay.
        log: PathBuf,
    },
}

/// Run the CLI and return the text to print on stdout.
///
/// # Errors
/// [`SurfaceError`] for domain rejections and I/O failures; the
/// binary maps it to a message on stderr and exit code 1. (Clap's
/// own parse failures never reach here.)
pub fn run(cli: Cli) -> Result<String, SurfaceError> {
    match cli.op {
        Op::Parse { line } => match parse_line(&line) {
            Ok(Some(cmd)) => Ok(cmd.describe()),
            Ok(None) => err("not a command line (blank or comment)"),
            Err(e) => err(e.to_string()),
        },
        Op::Decide {
            mode,
            confirm,
            label,
            role,
            secure,
            line,
        } => {
            let mode = parse_mode(&mode)?;
            let ctx = context_from(&label, &role, secure, confirm);
            match parse_line(&line) {
                Ok(Some(cmd)) => {
                    let verdict = decide(&cmd, mode, &ctx);
                    Ok(format!(
                        "decision={} risk={} reason=\"{}\"",
                        verdict.decision.name(),
                        verdict.risk.name(),
                        verdict.reason
                    ))
                }
                Ok(None) => err("not a command line (blank or comment)"),
                Err(e) => err(e.to_string()),
            }
        }
        Op::Run {
            mode,
            confirm,
            label,
            role,
            secure,
            text,
            out,
            script,
        } => {
            let mode = parse_mode(&mode)?;
            let ctx = context_from(&label, &role, secure, confirm);
            let source = read_bounded(&script, "script")?;
            let task = Task::new(TaskId(CLI_TASK_ID), &text, mode)
                .map_err(|e| SurfaceError(e.to_string()))?;
            let mut session = Session::new(task, ctx).map_err(|e| SurfaceError(e.to_string()))?;
            let mut counts = (0u64, 0u64, 0u64, 0u64); // allow, confirm, refuse, unparsed
            for raw in source.lines() {
                let started = Instant::now();
                let record = session
                    .apply_line(raw, Clocks::default())
                    .map_err(|e| SurfaceError(e.to_string()))?;
                if let Some(record) = record {
                    session.annotate_last_dispatch(started.elapsed().as_millis() as u64);
                    match record.decision.as_str() {
                        "allow" => counts.0 += 1,
                        "confirm" => counts.1 += 1,
                        _ => counts.2 += 1,
                    }
                    if !record.parsed {
                        counts.3 += 1;
                    }
                }
            }
            session.finish().map_err(|e| SurfaceError(e.to_string()))?;
            let log = session.render_log();
            let summary = format!(
                "mode={} lines={} allow={} confirm={} refuse={} unparsed={} posted=0 (rung 1: no platform backend)",
                mode.name(),
                counts.0 + counts.1 + counts.2,
                counts.0,
                counts.1,
                counts.2,
                counts.3
            );
            match out {
                Some(path) => {
                    std::fs::write(&path, &log).map_err(|e| {
                        SurfaceError(format!("cannot write log {}: {e}", path.display()))
                    })?;
                    Ok(summary)
                }
                None => Ok(format!("{log}{summary}")),
            }
        }
        Op::Say {
            mode,
            confirm,
            pointer_x,
            pointer_y,
            utterance,
        } => {
            let mode = parse_mode(&mode)?;
            let ctx = GateContext {
                element: None,
                confirmed: confirm,
            };
            let ictx = InstantContext {
                pointer_x,
                pointer_y,
                last_scroll: None,
            };
            let text = utterance.join(" ");
            match instant_command(&text, &ictx) {
                Some(cmd) => {
                    let verdict = decide(&cmd, mode, &ctx);
                    Ok(format!(
                        "command=\"{}\" decision={} risk={} reason=\"{}\"",
                        cmd.describe(),
                        verdict.decision.name(),
                        verdict.risk.name(),
                        verdict.reason
                    ))
                }
                None => err(format!(
                    "'{text}' is not an instant command; it belongs to the planner"
                )),
            }
        }
        Op::Diff {
            tile,
            epsilon,
            threshold_bps,
            width,
            height,
            before,
            after,
        } => {
            let gate = ChangeGate {
                tile,
                channel_epsilon: epsilon,
                threshold_bps,
            };
            let read_frame = |path: &PathBuf| -> Result<Frame, SurfaceError> {
                let bytes = std::fs::read(path).map_err(|e| {
                    SurfaceError(format!("cannot read frame {}: {e}", path.display()))
                })?;
                Frame::new(width, height, bytes).map_err(|e| SurfaceError(e.to_string()))
            };
            let a = read_frame(&before)?;
            let b = read_frame(&after)?;
            let set = diff(&a, &b, &gate).map_err(|e| SurfaceError(e.to_string()))?;
            Ok(format!(
                "tiles={} changed={} changed_bps={} admitted={}",
                set.total_tiles(),
                set.changed.len(),
                set.changed_bps(),
                set.admitted_by(&gate)
            ))
        }
        Op::Replay { log } => {
            let text = read_bounded(&log, "log")?;
            let report = replay(&text).map_err(|e| SurfaceError(e.to_string()))?;
            if report.mismatches.is_empty() {
                Ok(format!(
                    "replay ok: mode={} records={} mismatches=0",
                    report.mode.name(),
                    report.checked
                ))
            } else {
                let mut out = format!(
                    "replay DIVERGED: mode={} records={} mismatches={}",
                    report.mode.name(),
                    report.checked,
                    report.mismatches.len()
                );
                for m in &report.mismatches {
                    out.push_str(&format!(
                        "\nseq {}: logged={} derived={}",
                        m.seq, m.logged, m.derived
                    ));
                }
                err(out)
            }
        }
    }
}
