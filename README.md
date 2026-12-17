# freefall

Gated screen actuation for the Qompass AI fleet: a planner emits a
line-based command grammar, and every line passes a pure safety
gate before anything acts.

This repository is a clean-room adaptation of the mechanism set of
the upstream [freefall](https://github.com/walidboulanouar/freefall)
project (MIT) — no code, text, or assets are carried over; the
mechanisms were re-derived and rebuilt in Rust under Tiger Style.
The design record is the estate's freefall review and host
determination of 2026-12-16: the capability could not be hosted in
any existing fleet server (actuation in the fleet is always
charter-bound to the thing actuated, and the desktop-as-such is the
one surface no charter covers), so it lands in its own repo, core
first.

## Rung 1: core + CLI

- **`freefall-core`** — a framework-free core crate with no
  dependencies and no OS calls:
  - the line command grammar (`click`, `type`, `press`, `drag`,
    `scroll`, `point`, `inspect`, `say`, `done`, …), one command
    per line, each line independently parseable, gateable, and
    loggable, with element addressing (`#N`) preferred over raw
    coordinates;
  - the four-mode actuation ladder — dry-run (the default),
    background, drive, guide — with Guide refusing actuation by
    construction, in the mode itself;
  - the gate: a pure `decide(command, mode, context)` returning
    allow / confirm / refuse, with confirmation reserved for the
    irreversible classes (send, delete, pay, credentials) and
    secure fields never read;
  - the change-gated frame differ, the task model, the
    deterministic instant-command fast lane (which bypasses the
    model, never the gate), and six-clock run telemetry as JSONL
    with exact replay.
- **`freefall-cli`** — the CLI surface (the only crate that
  depends on clap): `parse`, `decide`, `run`, `say`, `diff`,
  `replay`. Every operation delegates to the core.

Rung 1 posts no input in any mode — there is no platform backend
yet. `freefall run` plans and gates a script of command lines and
writes the run log; the log is the artefact the next rung
executes against.

## Rung 2 (pre-designed, not built)

An rmcp MCP server in this repository — observe / act / decide /
point / stop / set-mode, stdio first, dry-run by default, live
actuation only behind an explicit mode grant — with Wayland-first
platform backends (ydotool-class input injection, XDG-portal /
PipeWire capture, AT-SPI for `#N` addressing). It is commissioned
when a real MCP consumer (phlow's consumption of actuation) is
commissioned.

## Use

```console
$ freefall parse 'click 120 240 right x2'
click 120 240 right x2
$ freefall decide --mode guide 'click 120 240'
decision=refuse risk=effectful reason="guide-mode: actuation refused by construction"
$ freefall say 'next tab'
command="press control+tab" decision=allow risk=effectful reason="within mode and risk class"
$ freefall run --mode drive --label Send script.txt --out run.jsonl
mode=drive lines=4 allow=2 confirm=2 refuse=0 unparsed=0 posted=0 (rung 1: no platform backend)
$ freefall replay run.jsonl
replay ok: mode=drive records=4 mismatches=0
```

## Gates

`cargo test --locked` across the workspace (grammar, gate, differ,
instant-lane, session/replay batteries, half validation and half
adversarial), `cargo clippy --locked -- -D warnings`,
`cargo fmt --check`. The core crate's dependency list is empty by
construction — that is the core/surface contract, enforced by
inspection of `crates/freefall-core/Cargo.toml`.

## Licence

Apache-2.0; see `LICENSE`.
