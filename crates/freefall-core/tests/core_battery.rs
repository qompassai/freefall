//! The core battery: validation cases (the grammar, gate, differ,
//! instant lane, and replay behave as specified) and adversarial
//! cases (hostile lines are refused with typed errors, the gate
//! holds in every mode, bounds bite).

use freefall_core::differ::{ChangeGate, Frame, diff};
use freefall_core::gate::{Decision, ElementDescriptor, GateContext, decide};
use freefall_core::grammar::{Command, ParseErrorKind, parse_line};
use freefall_core::instant::{InstantContext, ScrollRepeat, instant_command};
use freefall_core::mode::Mode;
use freefall_core::session::{Session, replay};
use freefall_core::task::{Task, TaskId};
use freefall_core::telemetry::Clocks;

fn cmd(line: &str) -> Command {
    parse_line(line)
        .expect("line should parse")
        .expect("line should be a command")
}

fn ctx() -> GateContext {
    GateContext::default()
}

fn ctx_with(label: &str, secure: bool, confirmed: bool) -> GateContext {
    GateContext {
        element: Some(ElementDescriptor {
            role: "button".to_string(),
            label: label.to_string(),
            secure,
        }),
        confirmed,
    }
}

// ------------------------------------------------------------- grammar

#[test]
fn grammar_parses_the_documented_surface() {
    assert_eq!(cmd("move 10 20"), Command::Move { x: 10, y: 20 });
    assert_eq!(
        cmd("click 10 20"),
        Command::Click {
            x: 10,
            y: 20,
            button: freefall_core::grammar::Button::Left,
            repeat: 1
        }
    );
    assert_eq!(
        cmd("click 10 20 right x3"),
        Command::Click {
            x: 10,
            y: 20,
            button: freefall_core::grammar::Button::Right,
            repeat: 3
        }
    );
    assert_eq!(cmd("double 1 2"), Command::Double { x: 1, y: 2 });
    assert_eq!(
        cmd("drag 1 2 3 4"),
        Command::Drag {
            x1: 1,
            y1: 2,
            x2: 3,
            y2: 4
        }
    );
    assert_eq!(
        cmd("scroll 5 6 -100 250"),
        Command::Scroll {
            x: 5,
            y: 6,
            dx: -100,
            dy: 250
        }
    );
    assert_eq!(
        cmd("type \"see you at 5, ok\""),
        Command::TypeText {
            element: None,
            text: "see you at 5, ok".to_string()
        }
    );
    assert_eq!(
        cmd("type #7 \"hello\""),
        Command::TypeText {
            element: Some(7),
            text: "hello".to_string()
        }
    );
    assert_eq!(
        cmd("press control+shift+tab"),
        Command::Press {
            chord: vec!["control".into(), "shift".into(), "tab".into()]
        }
    );
    assert_eq!(cmd("press #12"), Command::PressElement(12));
    assert_eq!(
        cmd("hold shift"),
        Command::Hold {
            key: "shift".into()
        }
    );
    assert_eq!(
        cmd("release shift"),
        Command::Release {
            key: "shift".into()
        }
    );
    assert_eq!(cmd("wait 250"), Command::Wait { ms: 250 });
    assert_eq!(cmd("focus #3"), Command::Focus(3));
    assert_eq!(
        cmd("point \"the Apply button\""),
        Command::Point {
            label: "the Apply button".into()
        }
    );
    assert_eq!(cmd("inspect"), Command::Inspect { element: None });
    assert_eq!(cmd("inspect #9"), Command::Inspect { element: Some(9) });
    assert_eq!(
        cmd("say \"done and dusted\""),
        Command::Say {
            text: "done and dusted".into()
        }
    );
    assert_eq!(cmd("done"), Command::Done);
}

#[test]
fn grammar_skips_blanks_and_comments() {
    assert_eq!(parse_line(""), Ok(None));
    assert_eq!(parse_line("   "), Ok(None));
    assert_eq!(parse_line("# a planner note"), Ok(None));
    assert_eq!(parse_line("#"), Ok(None));
}

#[test]
fn describe_round_trips() {
    for line in [
        "move 10 20",
        "click 10 20 right x3",
        "click 10 20 left x1",
        "double 1 2",
        "drag 1 2 3 4",
        "scroll 5 6 -100 250",
        "type \"see you at 5, ok\"",
        "type #7 \"he said \\\"hi\\\"\"",
        "press control+shift+tab",
        "press #12",
        "hold shift",
        "release shift",
        "wait 250",
        "focus #3",
        "point \"the Apply button\"",
        "inspect",
        "inspect #9",
        "say \"done\"",
        "done",
    ] {
        let parsed = cmd(line);
        let rendered = parsed.describe();
        assert_eq!(cmd(&rendered), parsed, "round trip failed for {line}");
    }
}

#[test]
fn grammar_refuses_hostile_lines() {
    let kind = |line: &str| parse_line(line).unwrap_err().kind;
    assert_eq!(kind("click 10"), ParseErrorKind::MissingArgument);
    assert_eq!(kind("click 10 20 30"), ParseErrorKind::UnexpectedArgument);
    assert_eq!(kind("click -1 20"), ParseErrorKind::BadNumber);
    assert_eq!(kind("click 99999 20"), ParseErrorKind::OutOfRange);
    assert_eq!(kind("click 10 20 x0"), ParseErrorKind::OutOfRange);
    assert_eq!(kind("click 10 20 x99"), ParseErrorKind::OutOfRange);
    assert_eq!(
        kind("click 10 20 left left"),
        ParseErrorKind::UnexpectedArgument
    );
    assert_eq!(kind("press #0"), ParseErrorKind::BadElement);
    assert_eq!(kind("press #10000"), ParseErrorKind::BadElement);
    assert_eq!(kind("press #x"), ParseErrorKind::BadElement);
    assert_eq!(kind("focus 3"), ParseErrorKind::BadElement);
    assert_eq!(kind("press cmd++tab"), ParseErrorKind::BadKey);
    assert_eq!(kind("press cmd+"), ParseErrorKind::BadKey);
    assert_eq!(kind("press a+b+c+d+e+f+g+h+i"), ParseErrorKind::BadKey);
    assert_eq!(kind("hold a*b"), ParseErrorKind::BadKey);
    assert_eq!(kind("wait 60001"), ParseErrorKind::OutOfRange);
    assert_eq!(kind("wait -5"), ParseErrorKind::BadNumber);
    assert_eq!(kind("scroll 1 2 0 999999999"), ParseErrorKind::OutOfRange);
    assert_eq!(kind("type hello"), ParseErrorKind::BadQuoting);
    assert_eq!(
        kind("type \"unterminated"),
        ParseErrorKind::UnterminatedQuote
    );
    assert_eq!(kind("type \"bad \\q escape\""), ParseErrorKind::BadQuoting);
    assert_eq!(kind("teleport 1 2"), ParseErrorKind::UnknownVerb);
    assert_eq!(kind("done now"), ParseErrorKind::UnexpectedArgument);
    let long = format!("type \"{}\"", "a".repeat(5000));
    assert_eq!(kind(&long), ParseErrorKind::TextTooLong);
    let long_line = "x".repeat(9000);
    assert_eq!(kind(&long_line), ParseErrorKind::LineTooLong);
}

// ---------------------------------------------------------------- gate

#[test]
fn guide_refuses_every_actuation_command() {
    let actuations = [
        "move 1 2",
        "click 1 2",
        "double 1 2",
        "drag 1 2 3 4",
        "scroll 1 2 0 10",
        "type \"x\"",
        "type #1 \"x\"",
        "press return",
        "press #1",
        "hold shift",
        "release shift",
        "focus #1",
    ];
    for mode in [Mode::Guide] {
        for line in actuations {
            let verdict = decide(&cmd(line), mode, &ctx());
            assert_eq!(verdict.decision, Decision::Refuse, "{line} in {mode:?}");
        }
    }
    // Observation-class commands still pass in Guide.
    for line in [
        "inspect",
        "inspect #1",
        "point \"x\"",
        "say \"x\"",
        "wait 10",
        "done",
    ] {
        let verdict = decide(&cmd(line), Mode::Guide, &ctx());
        assert_eq!(verdict.decision, Decision::Allow, "{line} in guide");
    }
    // And the same actuations are permitted (gate-wise) elsewhere.
    for mode in [Mode::DryRun, Mode::Background, Mode::Drive] {
        for line in actuations {
            let verdict = decide(&cmd(line), mode, &ctx());
            assert_eq!(verdict.decision, Decision::Allow, "{line} in {mode:?}");
        }
    }
}

#[test]
fn irreversible_classes_need_confirmation_in_every_mode() {
    for mode in [Mode::DryRun, Mode::Background, Mode::Drive] {
        // Send-class element.
        let verdict = decide(&cmd("press #4"), mode, &ctx_with("Send", false, false));
        assert_eq!(verdict.decision, Decision::Confirm, "send in {mode:?}");
        let verdict = decide(&cmd("press #4"), mode, &ctx_with("Send", false, true));
        assert_eq!(
            verdict.decision,
            Decision::Allow,
            "confirmed send in {mode:?}"
        );
        // Delete-class element.
        let verdict = decide(
            &cmd("click 5 5"),
            mode,
            &ctx_with("Delete draft", false, false),
        );
        assert_eq!(verdict.decision, Decision::Confirm, "delete in {mode:?}");
        // Credentials class: typing into a secure element.
        let verdict = decide(
            &cmd("type #2 \"hunter2\""),
            mode,
            &ctx_with("", true, false),
        );
        assert_eq!(
            verdict.decision,
            Decision::Confirm,
            "credentials in {mode:?}"
        );
        // An ordinary element is not irreversible.
        let verdict = decide(
            &cmd("press #4"),
            mode,
            &ctx_with("Sender settings", false, false),
        );
        assert_eq!(
            verdict.decision,
            Decision::Allow,
            "sender is not send in {mode:?}"
        );
    }
}

#[test]
fn secure_fields_are_never_read() {
    for mode in [Mode::DryRun, Mode::Background, Mode::Drive, Mode::Guide] {
        let verdict = decide(&cmd("inspect #2"), mode, &ctx_with("", true, true));
        assert_eq!(
            verdict.decision,
            Decision::Refuse,
            "secure inspect in {mode:?}"
        );
    }
}

// -------------------------------------------------------------- differ

fn frame(w: u32, h: u32, fill: u8) -> Frame {
    Frame::new(w, h, vec![fill; (w * h * 4) as usize]).expect("frame")
}

#[test]
fn differ_finds_changed_tiles() {
    let gate = ChangeGate {
        tile: 2,
        channel_epsilon: 0,
        threshold_bps: 100,
    };
    let a = frame(4, 4, 0);
    let same = diff(&a, &frame(4, 4, 0), &gate).expect("diff");
    assert!(same.changed.is_empty());
    assert_eq!(same.changed_bps(), 0);
    assert!(!same.admitted_by(&gate));

    let mut b = frame(4, 4, 0);
    b.rgba[0] = 255; // one pixel in tile 0
    let changed = diff(&a, &b, &gate).expect("diff");
    assert_eq!(changed.changed, vec![0]);
    assert_eq!(changed.changed_bps(), 2500);
    assert!(changed.admitted_by(&gate));

    // Below the epsilon, nothing counts as changed.
    let gentle = ChangeGate {
        tile: 2,
        channel_epsilon: 10,
        threshold_bps: 100,
    };
    let mut c = frame(4, 4, 0);
    c.rgba[0] = 5;
    assert!(diff(&a, &c, &gentle).expect("diff").changed.is_empty());
}

#[test]
fn differ_rejects_bad_frames() {
    assert!(Frame::new(0, 4, vec![]).is_err());
    assert!(Frame::new(4, 4, vec![0; 10]).is_err());
    let gate = ChangeGate {
        tile: 2,
        channel_epsilon: 0,
        threshold_bps: 0,
    };
    assert!(diff(&frame(4, 4, 0), &frame(8, 4, 0), &gate).is_err());
    let bad_tile = ChangeGate {
        tile: 0,
        channel_epsilon: 0,
        threshold_bps: 0,
    };
    assert!(diff(&frame(4, 4, 0), &frame(4, 4, 0), &bad_tile).is_err());
}

// ------------------------------------------------------------- instant

fn ictx() -> InstantContext {
    InstantContext {
        pointer_x: 100,
        pointer_y: 200,
        last_scroll: None,
    }
}

#[test]
fn instant_lane_maps_the_documented_utterances() {
    let ctx = ictx();
    assert_eq!(
        instant_command("scroll down", &ctx),
        Some(Command::Scroll {
            x: 100,
            y: 200,
            dx: 0,
            dy: 600
        })
    );
    assert_eq!(
        instant_command("Scroll Up A Bit", &ctx),
        Some(Command::Scroll {
            x: 100,
            y: 200,
            dx: 0,
            dy: -200
        })
    );
    assert_eq!(
        instant_command("next tab", &ctx),
        Some(Command::Press {
            chord: vec!["control".into(), "tab".into()]
        })
    );
    assert_eq!(
        instant_command("previous tab", &ctx),
        Some(Command::Press {
            chord: vec!["control".into(), "shift".into(), "tab".into()]
        })
    );
    assert_eq!(
        instant_command("zoom in", &ctx),
        Some(Command::Press {
            chord: vec!["cmd".into(), "=".into()]
        })
    );
    assert_eq!(
        instant_command("press cmd+t", &ctx),
        Some(Command::Press {
            chord: vec!["cmd".into(), "t".into()]
        })
    );
    assert_eq!(
        instant_command("type See you at 5", &ctx),
        Some(Command::TypeText {
            element: None,
            text: "See you at 5".into()
        })
    );
    assert_eq!(instant_command("open the pod bay doors", &ctx), None);
    assert_eq!(instant_command("again", &ctx), None);
}

#[test]
fn instant_again_respects_the_window() {
    let mut ctx = ictx();
    ctx.last_scroll = Some(ScrollRepeat {
        dx: 0,
        dy: 600,
        age_ms: 3_000,
    });
    assert_eq!(
        instant_command("again", &ctx),
        Some(Command::Scroll {
            x: 100,
            y: 200,
            dx: 0,
            dy: 600
        })
    );
    assert_eq!(
        instant_command("a little more", &ctx),
        Some(Command::Scroll {
            x: 100,
            y: 200,
            dx: 0,
            dy: 300
        })
    );
    ctx.last_scroll = Some(ScrollRepeat {
        dx: 0,
        dy: 600,
        age_ms: 16_000,
    });
    assert_eq!(instant_command("again", &ctx), None);
}

// ------------------------------------------------------------- session

#[test]
fn session_records_and_replays_identically() {
    let task = Task::new(TaskId(7), "file the report", Mode::Drive).expect("task");
    let mut session = Session::new(task, ctx_with("Send", false, false)).expect("session");
    let script = [
        "inspect",
        "click 10 20",
        "press #4",
        "bogus verb here",
        "type \"report filed\"",
        "done",
    ];
    for line in script {
        session.apply_line(line, Clocks::default()).expect("apply");
    }
    let log = session.render_log();
    let report = replay(&log).expect("replay");
    assert_eq!(report.checked, 6);
    assert!(
        report.mismatches.is_empty(),
        "mismatches: {:?}",
        report.mismatches
    );
    // The send line was a confirm, not an allow.
    let records = session.records();
    assert_eq!(records[2].decision, "confirm");
    assert_eq!(records[3].decision, "refuse");
    assert!(!records[3].parsed);
    assert_eq!(session.task().state, freefall_core::task::TaskState::Done);
}

#[test]
fn session_stop_refuses_further_lines() {
    let task = Task::new(TaskId(1), "anything", Mode::DryRun).expect("task");
    let mut session = Session::new(task, GateContext::default()).expect("session");
    session
        .apply_line("inspect", Clocks::default())
        .expect("apply");
    session.stop().expect("stop");
    assert!(session.apply_line("inspect", Clocks::default()).is_err());
}

#[test]
fn replay_detects_a_tampered_decision() {
    let task = Task::new(TaskId(3), "tamper target", Mode::DryRun).expect("task");
    let mut session = Session::new(task, GateContext::default()).expect("session");
    session
        .apply_line("click 1 2", Clocks::default())
        .expect("apply");
    let log = session
        .render_log()
        .replace("\"decision\":\"allow\"", "\"decision\":\"refuse\"");
    let report = replay(&log).expect("replay");
    assert_eq!(report.mismatches.len(), 1);
    assert_eq!(report.mismatches[0].logged, "refuse");
    assert_eq!(report.mismatches[0].derived, "allow");
}

#[test]
fn task_transitions_are_checked() {
    let mut task = Task::new(TaskId(9), "x", Mode::Guide).expect("task");
    assert!(task.finish().is_err());
    task.start().expect("start");
    assert!(task.start().is_err());
    task.finish().expect("finish");
    assert!(task.stop().is_err());
    assert!(Task::new(TaskId(9), "  ", Mode::Guide).is_err());
}
