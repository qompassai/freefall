//! The surface battery: the documented headless route —
//! `debug_assert()` on the command definition and
//! `try_parse_from` argument vectors — plus end-to-end runs of the
//! surface library against real script files.

use clap::{CommandFactory, Parser};
use freefall_cli::{Cli, run};

fn parse_ok(args: &[&str]) -> String {
    let cli = Cli::try_parse_from(args).expect("args should parse");
    run(cli).expect("run should succeed")
}

fn parse_err(args: &[&str]) -> String {
    let cli = Cli::try_parse_from(args).expect("args should parse");
    run(cli).expect_err("run should fail").to_string()
}

#[test]
fn cli_definition_is_valid() {
    Cli::command().debug_assert();
}

#[test]
fn help_and_version_are_clap_displays_not_failures() {
    let help = Cli::try_parse_from(["freefall", "--help"]).unwrap_err();
    assert_eq!(help.kind(), clap::error::ErrorKind::DisplayHelp);
    let version = Cli::try_parse_from(["freefall", "--version"]).unwrap_err();
    assert_eq!(version.kind(), clap::error::ErrorKind::DisplayVersion);
}

#[test]
fn unknown_subcommand_and_bad_values_are_clap_errors() {
    assert!(Cli::try_parse_from(["freefall", "frobnicate"]).is_err());
    assert!(Cli::try_parse_from(["freefall", "say", "--pointer-x", "abc", "click"]).is_err());
    assert!(Cli::try_parse_from(["freefall", "run"]).is_err());
}

#[test]
fn parse_subcommand_renders_canonical_lines() {
    assert_eq!(
        parse_ok(&["freefall", "parse", "click 120 240 right x2"]),
        "click 120 240 right x2"
    );
    assert_eq!(
        parse_ok(&["freefall", "parse", "press control+tab"]),
        "press control+tab"
    );
    assert!(parse_err(&["freefall", "parse", "click 1"]).contains("missing-argument"));
}

#[test]
fn decide_subcommand_applies_modes_and_context() {
    let out = parse_ok(&["freefall", "decide", "click 1 2"]);
    assert!(out.contains("decision=allow"), "{out}");
    let out = parse_ok(&["freefall", "decide", "--mode", "guide", "click 1 2"]);
    assert!(out.contains("decision=refuse"), "{out}");
    let out = parse_ok(&[
        "freefall", "decide", "--mode", "drive", "--label", "Send", "press #4",
    ]);
    assert!(out.contains("decision=confirm"), "{out}");
    let out = parse_ok(&[
        "freefall",
        "decide",
        "--mode",
        "drive",
        "--label",
        "Send",
        "--confirm",
        "press #4",
    ]);
    assert!(out.contains("decision=allow"), "{out}");
    assert!(
        parse_err(&["freefall", "decide", "--mode", "ludicrous", "click 1 2"])
            .contains("unknown mode")
    );
}

#[test]
fn say_subcommand_uses_the_instant_lane() {
    let out = parse_ok(&["freefall", "say", "scroll", "down"]);
    assert!(out.contains("scroll 960 540 0 600"), "{out}");
    let out = parse_ok(&["freefall", "say", "--mode", "guide", "scroll", "down"]);
    assert!(out.contains("decision=refuse"), "{out}");
    assert!(
        parse_err(&["freefall", "say", "write", "my", "emails"]).contains("not an instant command")
    );
}

#[test]
fn run_and_replay_round_trip_through_files() {
    let dir = std::env::temp_dir().join(format!("freefall-cli-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let script = dir.join("script.txt");
    let log = dir.join("run.jsonl");
    std::fs::write(&script, "inspect\nclick 10 20\npress #4\ndone\n").expect("write script");
    let summary = parse_ok(&[
        "freefall",
        "run",
        "--mode",
        "drive",
        "--label",
        "Send",
        "--out",
        log.to_str().expect("utf8 path"),
        script.to_str().expect("utf8 path"),
    ]);
    assert!(summary.contains("allow=2"), "{summary}");
    assert!(summary.contains("confirm=2"), "{summary}");
    assert!(summary.contains("posted=0"), "{summary}");
    let out = parse_ok(&["freefall", "replay", log.to_str().expect("utf8 path")]);
    assert!(out.contains("replay ok"), "{out}");
    assert!(out.contains("records=4"), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn diff_subcommand_compares_frames() {
    let dir = std::env::temp_dir().join(format!("freefall-cli-diff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let a = dir.join("a.rgba");
    let b = dir.join("b.rgba");
    std::fs::write(&a, vec![0u8; 4 * 4 * 4]).expect("write a");
    let mut changed = vec![0u8; 4 * 4 * 4];
    changed[0] = 200;
    std::fs::write(&b, changed).expect("write b");
    let out = parse_ok(&[
        "freefall",
        "diff",
        "--width",
        "4",
        "--height",
        "4",
        "--tile",
        "2",
        a.to_str().expect("utf8 path"),
        b.to_str().expect("utf8 path"),
    ]);
    assert!(out.contains("changed=1"), "{out}");
    assert!(out.contains("admitted=true"), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}
