//! The line command grammar.
//!
//! One command per line; every line is independently parseable,
//! gateable, loggable, and (in a live surface) executable the moment
//! it completes. The grammar is deliberately small and total: a line
//! either parses to exactly one [`Command`] or fails with a typed
//! [`ParseError`]. All values are bounded — see the `MAX_*` constants.
//!
//! Grammar (terminals in caps are bounded integers, `TEXT` is a
//! double-quoted string supporting `\"` and `\\` escapes):
//!
//! ```text
//! move X Y
//! click X Y [left|right|middle] [xN]
//! double X Y
//! drag X1 Y1 X2 Y2
//! scroll X Y DX DY
//! type "TEXT"            type #N "TEXT"
//! press KEY[+KEY...]     press #N
//! hold KEY               release KEY
//! wait MS
//! focus #N
//! point "TEXT"
//! inspect [#N]
//! say "TEXT"
//! done
//! ```
//!
//! Blank lines and lines starting with `# ` are not commands;
//! [`parse_line`] returns `Ok(None)` for them.

use std::fmt;

/// Largest accepted coordinate value (inclusive).
pub const MAX_COORD: u32 = 16_384;
/// Largest accepted scroll delta magnitude (inclusive).
pub const MAX_SCROLL_DELTA: i32 = 100_000;
/// Largest accepted `wait` duration in milliseconds (inclusive).
pub const MAX_WAIT_MS: u32 = 60_000;
/// Largest accepted element number (inclusive). Element numbers are
/// one-based; `#0` is never valid.
pub const MAX_ELEMENT: u32 = 9_999;
/// Largest accepted click repeat count (`xN`, inclusive).
pub const MAX_REPEAT: u32 = 16;
/// Largest accepted key-chord length, in keys.
pub const MAX_CHORD_KEYS: usize = 8;
/// Largest accepted length of one key name, in bytes.
pub const MAX_KEY_BYTES: usize = 24;
/// Largest accepted text payload (`type` / `say` / `point`), in bytes.
pub const MAX_TEXT_BYTES: usize = 4_096;
/// Largest accepted input line, in bytes.
pub const MAX_LINE_BYTES: usize = 8_192;

/// A mouse button named by a `click` command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// The primary (left) button; the default when none is named.
    Left,
    /// The right (secondary) button.
    Right,
    /// The middle button.
    Middle,
}

impl Button {
    /// The grammar spelling of the button.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Button::Left => "left",
            Button::Right => "right",
            Button::Middle => "middle",
        }
    }
}

/// One parsed command. The unit of gating and logging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Move the pointer to a point. Posts input in a live surface.
    Move {
        /// Target x coordinate.
        x: u32,
        /// Target y coordinate.
        y: u32,
    },
    /// Click at a point, `repeat` times with `button`.
    Click {
        /// Target x coordinate.
        x: u32,
        /// Target y coordinate.
        y: u32,
        /// The button to click.
        button: Button,
        /// How many clicks (1..=[`MAX_REPEAT`]).
        repeat: u32,
    },
    /// Double-click at a point.
    Double {
        /// Target x coordinate.
        x: u32,
        /// Target y coordinate.
        y: u32,
    },
    /// Drag from one point to another.
    Drag {
        /// Start x coordinate.
        x1: u32,
        /// Start y coordinate.
        y1: u32,
        /// End x coordinate.
        x2: u32,
        /// End y coordinate.
        y2: u32,
    },
    /// Scroll at a point by a signed delta.
    Scroll {
        /// Anchor x coordinate.
        x: u32,
        /// Anchor y coordinate.
        y: u32,
        /// Horizontal delta (signed, bounded by [`MAX_SCROLL_DELTA`]).
        dx: i32,
        /// Vertical delta (signed, bounded by [`MAX_SCROLL_DELTA`]).
        dy: i32,
    },
    /// Type text, either at the current focus or into element
    /// `element` when one is addressed.
    TypeText {
        /// The addressed element, if any.
        element: Option<u32>,
        /// The text to type.
        text: String,
    },
    /// Press a key chord, e.g. `cmd+shift+t`.
    Press {
        /// The chord's keys, in order.
        chord: Vec<String>,
    },
    /// Press (activate) accessibility element `N`.
    PressElement(u32),
    /// Hold a single key down.
    Hold {
        /// The key name.
        key: String,
    },
    /// Release a single key.
    Release {
        /// The key name.
        key: String,
    },
    /// Wait for a bounded number of milliseconds.
    Wait {
        /// The wait duration.
        ms: u32,
    },
    /// Move focus to accessibility element `N`.
    Focus(u32),
    /// Ask the pointer-grounding lane to locate a labelled target.
    /// Observation-class: posts no input.
    Point {
        /// The target's description.
        label: String,
    },
    /// Read the accessibility tree, or one element when addressed.
    /// Observation-class: posts no input.
    Inspect {
        /// The element to read, if one is addressed.
        element: Option<u32>,
    },
    /// Speak text aloud. Observation-class: posts no input.
    Say {
        /// The text to speak.
        text: String,
    },
    /// End the task. Observation-class.
    Done,
}

impl Command {
    /// Whether this command posts input (pointer, keys, or text) in a
    /// live surface. Observation-class commands — inspect, point,
    /// say, wait, done — are not actuation; every other command is.
    /// The Guide mode's refusal is defined over exactly this set.
    #[must_use]
    pub fn is_actuation(&self) -> bool {
        !matches!(
            self,
            Command::Inspect { .. }
                | Command::Point { .. }
                | Command::Say { .. }
                | Command::Wait { .. }
                | Command::Done
        )
    }

    /// The accessibility element this command addresses, if any.
    #[must_use]
    pub fn addressed_element(&self) -> Option<u32> {
        match self {
            Command::TypeText { element, .. } => *element,
            Command::PressElement(n) | Command::Focus(n) => Some(*n),
            Command::Inspect { element } => *element,
            _ => None,
        }
    }

    /// The canonical one-line rendering of this command. Reparsing
    /// the rendering yields the same command.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Command::Move { x, y } => format!("move {x} {y}"),
            Command::Click {
                x,
                y,
                button,
                repeat,
            } => format!("click {x} {y} {} x{repeat}", button.name()),
            Command::Double { x, y } => format!("double {x} {y}"),
            Command::Drag { x1, y1, x2, y2 } => format!("drag {x1} {y1} {x2} {y2}"),
            Command::Scroll { x, y, dx, dy } => format!("scroll {x} {y} {dx} {dy}"),
            Command::TypeText { element, text } => match element {
                Some(n) => format!("type #{n} \"{}\"", escape_text(text)),
                None => format!("type \"{}\"", escape_text(text)),
            },
            Command::Press { chord } => format!("press {}", chord.join("+")),
            Command::PressElement(n) => format!("press #{n}"),
            Command::Hold { key } => format!("hold {key}"),
            Command::Release { key } => format!("release {key}"),
            Command::Wait { ms } => format!("wait {ms}"),
            Command::Focus(n) => format!("focus #{n}"),
            Command::Point { label } => format!("point \"{}\"", escape_text(label)),
            Command::Inspect { element } => match element {
                Some(n) => format!("inspect #{n}"),
                None => "inspect".to_string(),
            },
            Command::Say { text } => format!("say \"{}\"", escape_text(text)),
            Command::Done => "done".to_string(),
        }
    }
}

/// The kind of a [`ParseError`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseErrorKind {
    /// The line exceeds [`MAX_LINE_BYTES`].
    LineTooLong,
    /// The verb is not part of the grammar.
    UnknownVerb,
    /// A required argument is absent.
    MissingArgument,
    /// An argument is present that the verb does not take.
    UnexpectedArgument,
    /// A numeric argument is not a number.
    BadNumber,
    /// A numeric argument is a number outside its bound.
    OutOfRange,
    /// An element reference is malformed or zero.
    BadElement,
    /// A key name or chord is malformed.
    BadKey,
    /// A quote appears where the grammar cannot accept one.
    BadQuoting,
    /// A quoted string is never closed.
    UnterminatedQuote,
    /// A text payload exceeds [`MAX_TEXT_BYTES`].
    TextTooLong,
}

impl ParseErrorKind {
    /// The stable machine-readable name of the kind, as written to
    /// run logs.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            ParseErrorKind::LineTooLong => "line-too-long",
            ParseErrorKind::UnknownVerb => "unknown-verb",
            ParseErrorKind::MissingArgument => "missing-argument",
            ParseErrorKind::UnexpectedArgument => "unexpected-argument",
            ParseErrorKind::BadNumber => "bad-number",
            ParseErrorKind::OutOfRange => "out-of-range",
            ParseErrorKind::BadElement => "bad-element",
            ParseErrorKind::BadKey => "bad-key",
            ParseErrorKind::BadQuoting => "bad-quoting",
            ParseErrorKind::UnterminatedQuote => "unterminated-quote",
            ParseErrorKind::TextTooLong => "text-too-long",
        }
    }
}

/// A line that does not parse. Carries the kind and the offending
/// fragment for the caller's message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    /// What went wrong.
    pub kind: ParseErrorKind,
    /// The offending fragment (never the whole line).
    pub detail: String,
}

impl ParseError {
    fn new(kind: ParseErrorKind, detail: &str) -> Self {
        // Keep the detail bounded even for hostile input.
        let detail: String = detail.chars().take(64).collect();
        ParseError { kind, detail }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "parse error ({})", self.kind.name())?;
        if !self.detail.is_empty() {
            write!(f, ": {}", self.detail)?;
        }
        Ok(())
    }
}

impl std::error::Error for ParseError {}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Word(String),
    Quoted(String),
}

fn tokenize(line: &str) -> Result<Vec<Tok>, ParseError> {
    let mut toks = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            chars.next();
            let mut text = String::new();
            let mut closed = false;
            while let Some(inner) = chars.next() {
                match inner {
                    '"' => {
                        closed = true;
                        break;
                    }
                    '\\' => match chars.next() {
                        Some('"') => text.push('"'),
                        Some('\\') => text.push('\\'),
                        Some(other) => {
                            return Err(ParseError::new(
                                ParseErrorKind::BadQuoting,
                                &format!("\\{other}"),
                            ));
                        }
                        None => {
                            return Err(ParseError::new(
                                ParseErrorKind::UnterminatedQuote,
                                "trailing backslash",
                            ));
                        }
                    },
                    _ => text.push(inner),
                }
            }
            if !closed {
                return Err(ParseError::new(
                    ParseErrorKind::UnterminatedQuote,
                    "missing closing quote",
                ));
            }
            if text.len() > MAX_TEXT_BYTES {
                return Err(ParseError::new(ParseErrorKind::TextTooLong, "quoted text"));
            }
            toks.push(Tok::Quoted(text));
        } else {
            let mut word = String::new();
            while let Some(&inner) = chars.peek() {
                if inner.is_whitespace() {
                    break;
                }
                if inner == '"' {
                    return Err(ParseError::new(
                        ParseErrorKind::BadQuoting,
                        "quote inside word",
                    ));
                }
                word.push(inner);
                chars.next();
            }
            toks.push(Tok::Word(word));
        }
    }
    Ok(toks)
}

struct Cursor {
    toks: Vec<Tok>,
    pos: usize,
}

impl Cursor {
    fn word(&mut self) -> Result<String, ParseError> {
        match self.toks.get(self.pos) {
            Some(Tok::Word(w)) => {
                self.pos += 1;
                Ok(w.clone())
            }
            Some(Tok::Quoted(_)) => Err(ParseError::new(
                ParseErrorKind::BadQuoting,
                "quoted string where a word belongs",
            )),
            None => Err(ParseError::new(
                ParseErrorKind::MissingArgument,
                "end of line",
            )),
        }
    }

    fn quoted(&mut self) -> Result<String, ParseError> {
        match self.toks.get(self.pos) {
            Some(Tok::Quoted(t)) => {
                self.pos += 1;
                Ok(t.clone())
            }
            Some(Tok::Word(w)) => Err(ParseError::new(
                ParseErrorKind::BadQuoting,
                &format!("text must be quoted: {w}"),
            )),
            None => Err(ParseError::new(
                ParseErrorKind::MissingArgument,
                "end of line",
            )),
        }
    }

    fn optional_word(&mut self) -> Option<String> {
        match self.toks.get(self.pos) {
            Some(Tok::Word(w)) => {
                self.pos += 1;
                Some(w.clone())
            }
            _ => None,
        }
    }

    fn finish(&self) -> Result<(), ParseError> {
        match self.toks.get(self.pos) {
            Some(Tok::Word(w)) => Err(ParseError::new(ParseErrorKind::UnexpectedArgument, w)),
            Some(Tok::Quoted(_)) => Err(ParseError::new(
                ParseErrorKind::UnexpectedArgument,
                "quoted string",
            )),
            None => Ok(()),
        }
    }

    fn coord(&mut self) -> Result<u32, ParseError> {
        let w = self.word()?;
        parse_bounded_u32(&w, MAX_COORD)
    }

    fn element(&mut self) -> Result<u32, ParseError> {
        let w = self.word()?;
        parse_element(&w)
    }
}

fn parse_bounded_u32(word: &str, max: u32) -> Result<u32, ParseError> {
    if word.is_empty() || !word.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ParseError::new(ParseErrorKind::BadNumber, word));
    }
    let value: u64 = word
        .parse()
        .map_err(|_| ParseError::new(ParseErrorKind::OutOfRange, word))?;
    if value > u64::from(max) {
        return Err(ParseError::new(ParseErrorKind::OutOfRange, word));
    }
    Ok(value as u32)
}

fn parse_bounded_i32(word: &str, max_abs: i32) -> Result<i32, ParseError> {
    let digits = word.strip_prefix('-').unwrap_or(word);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ParseError::new(ParseErrorKind::BadNumber, word));
    }
    let value: i64 = word
        .parse()
        .map_err(|_| ParseError::new(ParseErrorKind::OutOfRange, word))?;
    if value.abs() > i64::from(max_abs) {
        return Err(ParseError::new(ParseErrorKind::OutOfRange, word));
    }
    Ok(value as i32)
}

fn parse_element(word: &str) -> Result<u32, ParseError> {
    let digits = word
        .strip_prefix('#')
        .ok_or_else(|| ParseError::new(ParseErrorKind::BadElement, word))?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ParseError::new(ParseErrorKind::BadElement, word));
    }
    let value: u64 = digits
        .parse()
        .map_err(|_| ParseError::new(ParseErrorKind::BadElement, word))?;
    if value == 0 || value > u64::from(MAX_ELEMENT) {
        return Err(ParseError::new(ParseErrorKind::BadElement, word));
    }
    Ok(value as u32)
}

fn is_element_word(word: &str) -> bool {
    word.starts_with('#')
}

/// Validate one key name: bounded length, restricted alphabet.
pub fn validate_key(key: &str) -> Result<(), ParseError> {
    if key.is_empty() || key.len() > MAX_KEY_BYTES {
        return Err(ParseError::new(ParseErrorKind::BadKey, key));
    }
    let ok = key.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'=' | b',' | b'.' | b'/' | b';' | b'\'' | b'[' | b']' | b'\\' | b'`'
            )
    });
    if !ok {
        return Err(ParseError::new(ParseErrorKind::BadKey, key));
    }
    Ok(())
}

fn parse_chord(word: &str) -> Result<Vec<String>, ParseError> {
    let parts: Vec<&str> = word.split('+').collect();
    if parts.len() > MAX_CHORD_KEYS {
        return Err(ParseError::new(ParseErrorKind::BadKey, word));
    }
    let mut chord = Vec::with_capacity(parts.len());
    for part in parts {
        validate_key(part)?;
        chord.push(part.to_string());
    }
    Ok(chord)
}

fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            _ => out.push(c),
        }
    }
    out
}

/// Parse one line. Returns `Ok(None)` for blank lines and comment
/// lines (starting with `# `), `Ok(Some(command))` for a command, and
/// `Err` for a malformed command line.
pub fn parse_line(line: &str) -> Result<Option<Command>, ParseError> {
    if line.len() > MAX_LINE_BYTES {
        return Err(ParseError::new(ParseErrorKind::LineTooLong, "line"));
    }
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed == "#" || trimmed.starts_with("# ") {
        return Ok(None);
    }
    let mut cur = Cursor {
        toks: tokenize(trimmed)?,
        pos: 0,
    };
    let verb = cur.word()?;
    let cmd = match verb.as_str() {
        "move" => {
            let x = cur.coord()?;
            let y = cur.coord()?;
            Command::Move { x, y }
        }
        "click" => {
            let x = cur.coord()?;
            let y = cur.coord()?;
            let mut button = Button::Left;
            let mut repeat = 1;
            let mut seen_button = false;
            let mut seen_repeat = false;
            while let Some(w) = cur.optional_word() {
                match w.as_str() {
                    "left" | "right" | "middle" if !seen_button => {
                        seen_button = true;
                        button = match w.as_str() {
                            "right" => Button::Right,
                            "middle" => Button::Middle,
                            _ => Button::Left,
                        };
                    }
                    _ if w.starts_with('x') && !seen_repeat => {
                        seen_repeat = true;
                        repeat = parse_bounded_u32(&w[1..], MAX_REPEAT)
                            .map_err(|_| ParseError::new(ParseErrorKind::OutOfRange, &w))?;
                        if repeat == 0 {
                            return Err(ParseError::new(ParseErrorKind::OutOfRange, &w));
                        }
                    }
                    _ => return Err(ParseError::new(ParseErrorKind::UnexpectedArgument, &w)),
                }
            }
            Command::Click {
                x,
                y,
                button,
                repeat,
            }
        }
        "double" => {
            let x = cur.coord()?;
            let y = cur.coord()?;
            Command::Double { x, y }
        }
        "drag" => {
            let x1 = cur.coord()?;
            let y1 = cur.coord()?;
            let x2 = cur.coord()?;
            let y2 = cur.coord()?;
            Command::Drag { x1, y1, x2, y2 }
        }
        "scroll" => {
            let x = cur.coord()?;
            let y = cur.coord()?;
            let dxw = cur.word()?;
            let dx = parse_bounded_i32(&dxw, MAX_SCROLL_DELTA)?;
            let dyw = cur.word()?;
            let dy = parse_bounded_i32(&dyw, MAX_SCROLL_DELTA)?;
            Command::Scroll { x, y, dx, dy }
        }
        "type" => {
            // Either `type "text"` or `type #N "text"`.
            match cur.toks.get(cur.pos) {
                Some(Tok::Word(w)) if is_element_word(w) => {
                    let element = cur.element()?;
                    let text = cur.quoted()?;
                    Command::TypeText {
                        element: Some(element),
                        text,
                    }
                }
                _ => {
                    let text = cur.quoted()?;
                    Command::TypeText {
                        element: None,
                        text,
                    }
                }
            }
        }
        "press" => {
            let w = cur.word()?;
            if is_element_word(&w) {
                Command::PressElement(parse_element(&w)?)
            } else {
                Command::Press {
                    chord: parse_chord(&w)?,
                }
            }
        }
        "hold" => {
            let key = cur.word()?;
            validate_key(&key)?;
            Command::Hold { key }
        }
        "release" => {
            let key = cur.word()?;
            validate_key(&key)?;
            Command::Release { key }
        }
        "wait" => {
            let w = cur.word()?;
            let ms = parse_bounded_u32(&w, MAX_WAIT_MS)?;
            Command::Wait { ms }
        }
        "focus" => {
            let n = cur.element()?;
            Command::Focus(n)
        }
        "point" => {
            let label = cur.quoted()?;
            Command::Point { label }
        }
        "inspect" => {
            let element = match cur.toks.get(cur.pos) {
                Some(Tok::Word(w)) if is_element_word(w) => Some(cur.element()?),
                Some(_) => {
                    return Err(ParseError::new(
                        ParseErrorKind::UnexpectedArgument,
                        "inspect takes at most one #N",
                    ));
                }
                None => None,
            };
            Command::Inspect { element }
        }
        "say" => {
            let text = cur.quoted()?;
            Command::Say { text }
        }
        "done" => Command::Done,
        _ => return Err(ParseError::new(ParseErrorKind::UnknownVerb, &verb)),
    };
    cur.finish()?;
    Ok(Some(cmd))
}
