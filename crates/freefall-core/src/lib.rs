//! freefall-core — the framework-free core of the freefall
//! adaptation.
//!
//! Freefall is a gated screen-actuation capability, adapted
//! clean-room from the mechanism set of the upstream freefall
//! project (a voice + screen computer-use agent): a planner emits
//! a line-based command grammar, and every line passes a safety
//! gate before anything acts. This crate is the mechanism core,
//! with no OS calls and no dependencies:
//!
//! - [`grammar`] — the line command grammar and its typed parser.
//! - [`mode`] — the four-mode actuation ladder (dry-run,
//!   background, drive, guide), with Guide's refusal carried by
//!   the mode itself.
//! - [`gate`] — the pure gate: `decide(command, mode, context)`.
//! - [`task`] — the task model and its lifecycle.
//! - [`differ`] — the change gate for screen frames.
//! - [`telemetry`] — six-clock run records and the JSONL run log.
//! - [`instant`] — the deterministic instant-command fast lane.
//! - [`session`] — a task run line by line, and run-log replay.
//!
//! Rung 1 ships this core plus a CLI surface (`freefall-cli`).
//! The MCP server surface is a pre-designed second rung in the
//! same repository; platform backends (Wayland first) belong to
//! that rung, so nothing in this crate — or rung 1 at all — posts
//! input to a live desktop.

#![forbid(unsafe_code)]

pub mod differ;
pub mod gate;
pub mod grammar;
pub mod instant;
pub mod mode;
pub mod session;
pub mod task;
pub mod telemetry;
