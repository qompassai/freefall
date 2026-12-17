//! The instant-command fast lane: a deterministic local grammar
//! for high-frequency utterances ("scroll down", "next tab", "zoom
//! in", "again") that skips any model entirely. What it returns is
//! an ordinary [`Command`], which passes through the same gate and
//! modes as everything else — the fast lane bypasses the model,
//! never the gate.

use crate::grammar::{Command, MAX_TEXT_BYTES, validate_key};

/// The window within which `again` may repeat the last scroll.
pub const AGAIN_WINDOW_MS: u64 = 15_000;
/// One full scroll step, in delta units.
pub const SCROLL_STEP: i32 = 600;
/// A "bit" of a scroll step.
pub const SCROLL_BIT: i32 = 200;

/// The last scroll a session performed, for `again` / `a little more`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollRepeat {
    /// Horizontal delta of the last scroll.
    pub dx: i32,
    /// Vertical delta of the last scroll.
    pub dy: i32,
    /// How long ago it happened, in milliseconds.
    pub age_ms: u64,
}

/// What the fast lane may look at: where the pointer is, and what
/// scrolled last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstantContext {
    /// Pointer x coordinate.
    pub pointer_x: u32,
    /// Pointer y coordinate.
    pub pointer_y: u32,
    /// The last scroll, if the session has one.
    pub last_scroll: Option<ScrollRepeat>,
}

fn scroll(ctx: &InstantContext, dx: i32, dy: i32) -> Command {
    Command::Scroll {
        x: ctx.pointer_x,
        y: ctx.pointer_y,
        dx,
        dy,
    }
}

fn press(chord: &[&str]) -> Command {
    Command::Press {
        chord: chord.iter().map(|s| (*s).to_string()).collect(),
    }
}

/// Map an utterance to a command, or `None` when the utterance is
/// not an instant command (it belongs to the planner). Matching is
/// case-insensitive and whitespace-tolerant.
#[must_use]
pub fn instant_command(utterance: &str, ctx: &InstantContext) -> Option<Command> {
    let normalized = utterance
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let words: Vec<&str> = normalized.split(' ').filter(|w| !w.is_empty()).collect();
    match words.as_slice() {
        ["scroll", "down"] => Some(scroll(ctx, 0, SCROLL_STEP)),
        ["scroll", "up"] => Some(scroll(ctx, 0, -SCROLL_STEP)),
        ["scroll", "down", "a", "bit"] => Some(scroll(ctx, 0, SCROLL_BIT)),
        ["scroll", "up", "a", "bit"] => Some(scroll(ctx, 0, -SCROLL_BIT)),
        ["scroll", dir, n] => {
            let count: i32 = n.parse().ok()?;
            if !(1..=10).contains(&count) {
                return None;
            }
            match *dir {
                "down" => Some(scroll(ctx, 0, SCROLL_STEP * count)),
                "up" => Some(scroll(ctx, 0, -SCROLL_STEP * count)),
                _ => None,
            }
        }
        ["next", "tab"] => Some(press(&["control", "tab"])),
        ["previous", "tab"] => Some(press(&["control", "shift", "tab"])),
        ["zoom", "in"] => Some(press(&["cmd", "="])),
        ["zoom", "out"] => Some(press(&["cmd", "-"])),
        ["click"] => Some(Command::Click {
            x: ctx.pointer_x,
            y: ctx.pointer_y,
            button: crate::grammar::Button::Left,
            repeat: 1,
        }),
        ["double", "click"] => Some(Command::Double {
            x: ctx.pointer_x,
            y: ctx.pointer_y,
        }),
        ["right", "click"] => Some(Command::Click {
            x: ctx.pointer_x,
            y: ctx.pointer_y,
            button: crate::grammar::Button::Right,
            repeat: 1,
        }),
        ["again"] => {
            let last = ctx.last_scroll?;
            if last.age_ms > AGAIN_WINDOW_MS {
                return None;
            }
            Some(scroll(ctx, last.dx, last.dy))
        }
        ["a", "little", "more"] => {
            let last = ctx.last_scroll?;
            if last.age_ms > AGAIN_WINDOW_MS {
                return None;
            }
            Some(scroll(ctx, last.dx / 2, last.dy / 2))
        }
        _ => {
            if let Some(rest) = normalized.strip_prefix("press ") {
                let parts: Vec<&str> = rest.split('+').map(str::trim).collect();
                if parts.is_empty() || parts.len() > crate::grammar::MAX_CHORD_KEYS {
                    return None;
                }
                for part in &parts {
                    validate_key(part).ok()?;
                }
                return Some(press(&parts));
            }
            if let Some(rest) = normalized.strip_prefix("type ") {
                // The utterance's own casing is the text; recover it
                // from the original (positions match: the prefix is
                // the same length in both).
                let original = utterance.trim_start();
                let text = original[5..].trim();
                if rest.is_empty()
                    || rest.len() > MAX_TEXT_BYTES
                    || text.is_empty()
                    || text.len() > MAX_TEXT_BYTES
                {
                    return None;
                }
                return Some(Command::TypeText {
                    element: None,
                    text: text.to_string(),
                });
            }
            None
        }
    }
}
