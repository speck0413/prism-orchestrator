//! End-to-end tests run the real binary.

use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_{{project_slug}}"))
        .args(args)
        .output()
        .expect("the binary runs")
}

#[test]
fn version_prints_name_and_version() {
    let out = run(&["version"]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with("{{project_slug}} "), "{text}");
}

#[test]
fn help_lists_the_commands() {
    let out = run(&["--help"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("version"));
}

#[test]
fn unknown_command_exits_with_usage_error() {
    let out = run(&["nope"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown command"));
}
