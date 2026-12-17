//! Six-clock run telemetry and the JSONL run log.
//!
//! Every applied line produces one [`RunRecord`]: the raw line, the
//! gate's decision and its reason, and six clocks (observation,
//! transport, inference, dispatch, app-response, feedback) so the
//! latency of a run is a first-class artefact. The log is JSONL — a
//! header line carrying the run's task, mode, and gate context,
//! then one record per line. Because the gate is pure and the
//! header carries its whole context, a log replays to identical
//! decisions (see [`crate::session::replay`]).
//!
//! The JSON reader/writer here is deliberately minimal: it covers
//! exactly the shapes this module writes, with bounded input, and
//! rejects everything else. The core has no dependencies; this is
//! the price, paid once, in one place.

use std::fmt;

use crate::gate::{ElementDescriptor, GateContext};
use crate::mode::Mode;
use crate::task::TaskId;

/// Largest accepted run log, in bytes.
pub const MAX_LOG_BYTES: usize = 16 * 1024 * 1024;

/// The six clocks of one applied line, in milliseconds. A clock a
/// rung does not have reads zero: rung 1 has no capture, transport,
/// or model, so only dispatch is ever non-zero in its logs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clocks {
    /// Screen observation.
    pub observed_ms: u64,
    /// Transport to the planner.
    pub transport_ms: u64,
    /// Planner inference.
    pub inference_ms: u64,
    /// Parse + gate dispatch (measured by the surface).
    pub dispatch_ms: u64,
    /// The target app's response.
    pub app_response_ms: u64,
    /// Feedback to the user.
    pub feedback_ms: u64,
}

/// The run log's header: everything replay needs besides the lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunHeader {
    /// The task the run belongs to.
    pub task: TaskId,
    /// The mode the run ran under.
    pub mode: Mode,
    /// The run-scoped gate context.
    pub context: GateContext,
}

/// One applied line, as logged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRecord {
    /// Sequence number within the run, from 1.
    pub seq: u64,
    /// The raw line, as given.
    pub line: String,
    /// Whether the line parsed to a command.
    pub parsed: bool,
    /// The gate's decision name (`allow` / `confirm` / `refuse`).
    pub decision: String,
    /// The risk class name, when the line parsed.
    pub risk: Option<String>,
    /// The rule that produced the decision.
    pub reason: String,
    /// Whether a live surface would have posted input for this line.
    pub would_post: bool,
    /// The six clocks.
    pub clocks: Clocks,
}

/// A run log that cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogError {
    /// The log exceeds [`MAX_LOG_BYTES`].
    TooLarge,
    /// A line is not valid JSON of the expected shape.
    BadJson(String),
    /// The first line is not a run header.
    MissingHeader,
    /// A required field is absent or of the wrong type.
    BadField(&'static str),
}

impl fmt::Display for LogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LogError::TooLarge => write!(f, "run log exceeds {MAX_LOG_BYTES} bytes"),
            LogError::BadJson(why) => write!(f, "run log is not valid: {why}"),
            LogError::MissingHeader => write!(f, "run log has no header line"),
            LogError::BadField(name) => write!(f, "run log field missing or mistyped: {name}"),
        }
    }
}

impl std::error::Error for LogError {}

fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}

fn element_json(element: &ElementDescriptor) -> String {
    format!(
        "{{\"role\":\"{}\",\"label\":\"{}\",\"secure\":{}}}",
        esc(&element.role),
        esc(&element.label),
        element.secure
    )
}

impl RunHeader {
    /// Render the header as one JSONL line (no trailing newline).
    #[must_use]
    pub fn to_json_line(&self) -> String {
        let element = match &self.context.element {
            Some(el) => element_json(el),
            None => "null".to_string(),
        };
        format!(
            "{{\"header\":true,\"task\":{},\"mode\":\"{}\",\"confirmed\":{},\"element\":{}}}",
            self.task.0,
            self.mode.name(),
            self.context.confirmed,
            element
        )
    }
}

impl RunRecord {
    /// Render the record as one JSONL line (no trailing newline).
    #[must_use]
    pub fn to_json_line(&self) -> String {
        let risk = match &self.risk {
            Some(r) => format!("\"{}\"", esc(r)),
            None => "null".to_string(),
        };
        let c = &self.clocks;
        format!(
            "{{\"seq\":{},\"line\":\"{}\",\"parsed\":{},\"decision\":\"{}\",\"risk\":{},\"reason\":\"{}\",\"would_post\":{},\"clocks\":{{\"observed_ms\":{},\"transport_ms\":{},\"inference_ms\":{},\"dispatch_ms\":{},\"app_response_ms\":{},\"feedback_ms\":{}}}}}",
            self.seq,
            esc(&self.line),
            self.parsed,
            esc(&self.decision),
            risk,
            esc(&self.reason),
            self.would_post,
            c.observed_ms,
            c.transport_ms,
            c.inference_ms,
            c.dispatch_ms,
            c.app_response_ms,
            c.feedback_ms
        )
    }
}

// ---------------------------------------------------------------------
// A minimal JSON reader: objects, arrays, strings, numbers, booleans,
// null. Bounded depth and string length; rejects trailing input.
// ---------------------------------------------------------------------

const MAX_JSON_DEPTH: usize = 24;
const MAX_JSON_STRING: usize = 65_536;

#[derive(Clone, Debug, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(b) => Some(*b),
            _ => None,
        }
    }

    fn as_u64(&self) -> Option<u64> {
        match self {
            Json::Num(n) if *n >= 0.0 && n.fract() == 0.0 && *n <= u64::MAX as f64 => {
                Some(*n as u64)
            }
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(text: &'a str) -> Self {
        JsonParser {
            bytes: text.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse(&mut self) -> Result<Json, LogError> {
        let value = self.value(0)?;
        self.skip_ws();
        if self.pos != self.bytes.len() {
            return Err(LogError::BadJson("trailing input".to_string()));
        }
        Ok(value)
    }

    fn value(&mut self, depth: usize) -> Result<Json, LogError> {
        if depth > MAX_JSON_DEPTH {
            return Err(LogError::BadJson("nesting too deep".to_string()));
        }
        self.skip_ws();
        match self.peek() {
            Some(b'{') => {
                self.pos += 1;
                let mut pairs = Vec::new();
                self.skip_ws();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(Json::Obj(pairs));
                }
                loop {
                    let key = match self.value(depth + 1)? {
                        Json::Str(s) => s,
                        _ => return Err(LogError::BadJson("object key is not a string".into())),
                    };
                    self.skip_ws();
                    if self.peek() != Some(b':') {
                        return Err(LogError::BadJson("expected ':'".into()));
                    }
                    self.pos += 1;
                    let val = self.value(depth + 1)?;
                    pairs.push((key, val));
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => {
                            self.pos += 1;
                        }
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(Json::Obj(pairs));
                        }
                        _ => return Err(LogError::BadJson("expected ',' or '}'".into())),
                    }
                }
            }
            Some(b'[') => {
                self.pos += 1;
                let mut items = Vec::new();
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(Json::Arr(items));
                }
                loop {
                    items.push(self.value(depth + 1)?);
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => {
                            self.pos += 1;
                        }
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(Json::Arr(items));
                        }
                        _ => return Err(LogError::BadJson("expected ',' or ']'".into())),
                    }
                }
            }
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') => {
                self.literal("true")?;
                Ok(Json::Bool(true))
            }
            Some(b'f') => {
                self.literal("false")?;
                Ok(Json::Bool(false))
            }
            Some(b'n') => {
                self.literal("null")?;
                Ok(Json::Null)
            }
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(LogError::BadJson("unexpected character".into())),
        }
    }

    fn literal(&mut self, word: &str) -> Result<(), LogError> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(())
        } else {
            Err(LogError::BadJson(format!("bad literal, expected {word}")))
        }
    }

    fn number(&mut self) -> Result<Json, LogError> {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b'e' | b'E') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| LogError::BadJson("bad number".into()))?;
        text.parse::<f64>()
            .map(Json::Num)
            .map_err(|_| LogError::BadJson("bad number".into()))
    }

    fn string(&mut self) -> Result<String, LogError> {
        // Caller has peeked the opening quote.
        self.pos += 1;
        let mut out = String::new();
        loop {
            let b = self
                .peek()
                .ok_or_else(|| LogError::BadJson("unterminated string".into()))?;
            self.pos += 1;
            match b {
                b'"' => return Ok(out),
                b'\\' => {
                    let e = self
                        .peek()
                        .ok_or_else(|| LogError::BadJson("unterminated escape".into()))?;
                    self.pos += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000C}'),
                        b'u' => {
                            if self.pos + 4 > self.bytes.len() {
                                return Err(LogError::BadJson("bad \\u escape".into()));
                            }
                            let hex = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
                                .map_err(|_| LogError::BadJson("bad \\u escape".into()))?;
                            let code = u32::from_str_radix(hex, 16)
                                .map_err(|_| LogError::BadJson("bad \\u escape".into()))?;
                            self.pos += 4;
                            let c = char::from_u32(code)
                                .ok_or_else(|| LogError::BadJson("bad \\u code point".into()))?;
                            out.push(c);
                        }
                        _ => return Err(LogError::BadJson("bad escape".into())),
                    }
                }
                _ => {
                    // Consume one full UTF-8 character.
                    let rest = &self.bytes[self.pos - 1..];
                    let s = std::str::from_utf8(rest)
                        .map_err(|_| LogError::BadJson("invalid utf-8".into()))?;
                    let c = s
                        .chars()
                        .next()
                        .ok_or_else(|| LogError::BadJson("invalid utf-8".into()))?;
                    out.push(c);
                    self.pos += c.len_utf8() - 1;
                }
            }
            if out.len() > MAX_JSON_STRING {
                return Err(LogError::BadJson("string too long".into()));
            }
        }
    }
}

fn parse_json_line(line: &str) -> Result<Json, LogError> {
    JsonParser::new(line).parse()
}

fn header_from_json(json: &Json) -> Result<RunHeader, LogError> {
    if json.get("header").and_then(Json::as_bool) != Some(true) {
        return Err(LogError::MissingHeader);
    }
    let task = json
        .get("task")
        .and_then(Json::as_u64)
        .ok_or(LogError::BadField("task"))?;
    let mode_name = json
        .get("mode")
        .and_then(Json::as_str)
        .ok_or(LogError::BadField("mode"))?;
    let mode = Mode::parse(mode_name).ok_or(LogError::BadField("mode"))?;
    let confirmed = json
        .get("confirmed")
        .and_then(Json::as_bool)
        .ok_or(LogError::BadField("confirmed"))?;
    let element = match json.get("element") {
        Some(Json::Null) | None => None,
        Some(el) => {
            let role = el
                .get("role")
                .and_then(Json::as_str)
                .ok_or(LogError::BadField("element.role"))?
                .to_string();
            let label = el
                .get("label")
                .and_then(Json::as_str)
                .ok_or(LogError::BadField("element.label"))?
                .to_string();
            let secure = el
                .get("secure")
                .and_then(Json::as_bool)
                .ok_or(LogError::BadField("element.secure"))?;
            Some(ElementDescriptor {
                role,
                label,
                secure,
            })
        }
    };
    Ok(RunHeader {
        task: TaskId(task),
        mode,
        context: GateContext { element, confirmed },
    })
}

fn record_from_json(json: &Json) -> Result<RunRecord, LogError> {
    let seq = json
        .get("seq")
        .and_then(Json::as_u64)
        .ok_or(LogError::BadField("seq"))?;
    let line = json
        .get("line")
        .and_then(Json::as_str)
        .ok_or(LogError::BadField("line"))?
        .to_string();
    let parsed = json
        .get("parsed")
        .and_then(Json::as_bool)
        .ok_or(LogError::BadField("parsed"))?;
    let decision = json
        .get("decision")
        .and_then(Json::as_str)
        .ok_or(LogError::BadField("decision"))?
        .to_string();
    let risk = match json.get("risk") {
        Some(Json::Null) | None => None,
        Some(r) => Some(r.as_str().ok_or(LogError::BadField("risk"))?.to_string()),
    };
    let reason = json
        .get("reason")
        .and_then(Json::as_str)
        .ok_or(LogError::BadField("reason"))?
        .to_string();
    let would_post = json
        .get("would_post")
        .and_then(Json::as_bool)
        .ok_or(LogError::BadField("would_post"))?;
    let clocks_json = json.get("clocks").ok_or(LogError::BadField("clocks"))?;
    let clock = |name: &'static str| -> Result<u64, LogError> {
        clocks_json
            .get(name)
            .and_then(Json::as_u64)
            .ok_or(LogError::BadField(name))
    };
    let clocks = Clocks {
        observed_ms: clock("observed_ms")?,
        transport_ms: clock("transport_ms")?,
        inference_ms: clock("inference_ms")?,
        dispatch_ms: clock("dispatch_ms")?,
        app_response_ms: clock("app_response_ms")?,
        feedback_ms: clock("feedback_ms")?,
    };
    Ok(RunRecord {
        seq,
        line,
        parsed,
        decision,
        risk,
        reason,
        would_post,
        clocks,
    })
}

/// Parse a whole run log: header plus records.
///
/// # Errors
/// [`LogError`] on oversize input, a missing header, or any
/// malformed line.
pub fn parse_log(text: &str) -> Result<(RunHeader, Vec<RunRecord>), LogError> {
    if text.len() > MAX_LOG_BYTES {
        return Err(LogError::TooLarge);
    }
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let first = lines.next().ok_or(LogError::MissingHeader)?;
    let header = header_from_json(&parse_json_line(first)?)?;
    let mut records = Vec::new();
    for line in lines {
        records.push(record_from_json(&parse_json_line(line)?)?);
    }
    Ok((header, records))
}
