//! The four-mode actuation ladder.
//!
//! Mode is first-class state the gate enforces, not a prompt hint:
//!
//! - **Dry-run** — plan everything, post nothing. The default.
//! - **Background** — act through accessibility APIs in a live
//!   surface; the user's pointer and focus never move.
//! - **Drive** — act through real input devices in a live surface;
//!   an explicit opt-in.
//! - **Guide** — point and annotate only. Actuation is refused *by
//!   construction*: [`Mode::permits`] is defined on the mode itself,
//!   and the gate consults it before any risk judgement, so no
//!   context or confirmation can make a Guide session act.

use crate::grammar::Command;

/// One rung of the actuation ladder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Plan, post nothing. The default mode.
    DryRun,
    /// Act via accessibility APIs; the user's pointer never moves.
    Background,
    /// Act via real input devices; explicit opt-in.
    Drive,
    /// Never act; point and annotate only.
    Guide,
}

impl Mode {
    /// The stable machine-readable name of the mode.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Mode::DryRun => "dry-run",
            Mode::Background => "background",
            Mode::Drive => "drive",
            Mode::Guide => "guide",
        }
    }

    /// Parse a mode from its machine-readable name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Mode> {
        match name {
            "dry-run" => Some(Mode::DryRun),
            "background" => Some(Mode::Background),
            "drive" => Some(Mode::Drive),
            "guide" => Some(Mode::Guide),
            _ => None,
        }
    }

    /// Whether a session in this mode may act on `cmd` at all. This
    /// is the whole of Guide's refusal: an actuation command is not
    /// permitted in Guide, whatever the gate would otherwise say.
    #[must_use]
    pub fn permits(self, cmd: &Command) -> bool {
        match self {
            Mode::Guide => !cmd.is_actuation(),
            _ => true,
        }
    }

    /// Whether a live surface in this mode would post real input for
    /// an allowed command. (Rung 1 ships no platform backend, so
    /// nothing posts in any mode yet; this records what a surface
    /// would do.)
    #[must_use]
    pub fn would_post(self) -> bool {
        matches!(self, Mode::Background | Mode::Drive)
    }
}
