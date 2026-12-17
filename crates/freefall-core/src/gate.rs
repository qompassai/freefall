//! The gate: a pure per-command decision function.
//!
//! `decide(command, mode, context) -> Verdict` is the only path a
//! command takes toward execution. It is pure and total — no I/O, no
//! clock, no ambient state — so a recorded run replays to identical
//! decisions.
//!
//! Rules, in the order they are applied:
//!
//! 1. **Mode construction.** In Guide mode, actuation commands are
//!    refused before any other judgement ([`Mode::permits`]).
//! 2. **Secure fields are never read.** An `inspect` of an element
//!    the observation layer marks secure is refused in every mode.
//! 3. **Risk class.** Commands classify as observe / reversible /
//!    effectful / irreversible. The irreversible classes are the
//!    ones the review names — send, delete, pay, credentials —
//!    recognised two ways: typing into a secure element is the
//!    credentials class, and an element whose label carries an
//!    irreversible verb (the observation layer's own words for its
//!    button) makes click / element-press / type on it
//!    irreversible. Irreversible commands need an operator
//!    confirmation already present in the context; without one the
//!    verdict is [`Decision::Confirm`], never Allow.

use crate::grammar::Command;
use crate::mode::Mode;

/// What the observation layer knows about one accessibility element.
/// Supplied by the caller; the core never observes anything itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ElementDescriptor {
    /// The element's accessibility role (e.g. `button`, `textfield`).
    pub role: String,
    /// The element's visible label (e.g. `Send`, `Delete draft`).
    pub label: String,
    /// Whether the element is a secure field. Secure fields are
    /// never read, and typing into one is the credentials class.
    pub secure: bool,
}

/// Everything the gate may look at besides the command and the
/// mode. Run-scoped in rung 1: a surface asserts one context for a
/// run, which is what makes run logs exactly replayable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GateContext {
    /// The element the run's element-addressed commands refer to,
    /// when the caller has observed one.
    pub element: Option<ElementDescriptor>,
    /// Whether the operator has already confirmed irreversible
    /// commands for this run.
    pub confirmed: bool,
}

/// The gate's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// The command may proceed (in Dry-run: may be planned).
    Allow,
    /// The command is irreversible and unconfirmed; it must not
    /// proceed until an operator confirms.
    Confirm,
    /// The command must not proceed.
    Refuse,
}

impl Decision {
    /// The stable machine-readable name of the decision.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Decision::Allow => "allow",
            Decision::Confirm => "confirm",
            Decision::Refuse => "refuse",
        }
    }

    /// Parse a decision from its machine-readable name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Decision> {
        match name {
            "allow" => Some(Decision::Allow),
            "confirm" => Some(Decision::Confirm),
            "refuse" => Some(Decision::Refuse),
            _ => None,
        }
    }
}

/// A decision with the rule that produced it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// The decision.
    pub decision: Decision,
    /// The risk class the command was judged under.
    pub risk: RiskClass,
    /// The named rule that produced the decision.
    pub reason: &'static str,
}

/// How much a command can do, before mode and confirmation are
/// considered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RiskClass {
    /// Posts no input: inspect, point, say, wait, done.
    Observe,
    /// Posts input that is trivially undone: pointer moves,
    /// scrolls, focus changes.
    Reversible,
    /// Posts input that changes application state in ordinary ways:
    /// clicks, drags, typing, key presses.
    Effectful,
    /// Send / delete / pay / credentials: cannot be unsent, undeleted,
    /// unpaid, or un-typed once posted.
    Irreversible,
}

impl RiskClass {
    /// The stable machine-readable name of the class.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            RiskClass::Observe => "observe",
            RiskClass::Reversible => "reversible",
            RiskClass::Effectful => "effectful",
            RiskClass::Irreversible => "irreversible",
        }
    }
}

/// Verbs that mark an element's label as an irreversible action.
/// Matched as whole words against the lowercased label, so `Send`
/// and `Send now` match while `Sender` does not.
const IRREVERSIBLE_VERBS: &[&str] = &[
    "send", "delete", "pay", "purchase", "buy", "transfer", "withdraw", "publish", "submit",
];

fn label_is_irreversible(label: &str) -> bool {
    label
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .any(|w| IRREVERSIBLE_VERBS.contains(&w.to_ascii_lowercase().as_str()))
}

/// Classify a command's risk under a context. Pure; the mode is not
/// consulted here (mode refusal is [`Mode::permits`], applied by
/// [`decide`] before classification is even reported).
#[must_use]
pub fn classify(cmd: &Command, ctx: &GateContext) -> RiskClass {
    let base = match cmd {
        Command::Inspect { .. }
        | Command::Point { .. }
        | Command::Say { .. }
        | Command::Wait { .. }
        | Command::Done => RiskClass::Observe,
        Command::Move { .. } | Command::Scroll { .. } | Command::Focus(_) => RiskClass::Reversible,
        Command::Click { .. }
        | Command::Double { .. }
        | Command::Drag { .. }
        | Command::TypeText { .. }
        | Command::Press { .. }
        | Command::PressElement(_)
        | Command::Hold { .. }
        | Command::Release { .. } => RiskClass::Effectful,
    };
    if base != RiskClass::Effectful {
        return base;
    }
    let Some(el) = &ctx.element else {
        return base;
    };
    // Credentials class: typing into a secure field.
    if el.secure && matches!(cmd, Command::TypeText { .. }) {
        return RiskClass::Irreversible;
    }
    // Send / delete / pay class: acting on an element whose own
    // label names an irreversible action.
    if matches!(
        cmd,
        Command::Click { .. } | Command::PressElement(_) | Command::TypeText { .. }
    ) && label_is_irreversible(&el.label)
    {
        return RiskClass::Irreversible;
    }
    base
}

/// Decide one command. The gate's single entry point.
#[must_use]
pub fn decide(cmd: &Command, mode: Mode, ctx: &GateContext) -> Verdict {
    let risk = classify(cmd, ctx);
    if !mode.permits(cmd) {
        return Verdict {
            decision: Decision::Refuse,
            risk,
            reason: "guide-mode: actuation refused by construction",
        };
    }
    if matches!(cmd, Command::Inspect { .. })
        && let Some(el) = &ctx.element
        && el.secure
    {
        return Verdict {
            decision: Decision::Refuse,
            risk,
            reason: "secure-field: never read",
        };
    }
    match risk {
        RiskClass::Irreversible => {
            if ctx.confirmed {
                Verdict {
                    decision: Decision::Allow,
                    risk,
                    reason: "irreversible: operator confirmed",
                }
            } else {
                Verdict {
                    decision: Decision::Confirm,
                    risk,
                    reason: "irreversible: confirmation required",
                }
            }
        }
        _ => Verdict {
            decision: Decision::Allow,
            risk,
            reason: "within mode and risk class",
        },
    }
}
