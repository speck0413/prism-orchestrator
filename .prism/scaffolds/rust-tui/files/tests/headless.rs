//! End-to-end: the real binary in headless script mode.

use std::process::Command;

fn script(keys: &str) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_{{project_slug}}"))
        .args(["--script", keys])
        .output()
        .expect("the binary runs");
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn the_first_screen_is_shown_and_quit_ends_the_script() {
    let screen = script("q");
    assert!(screen.contains("quit"), "{screen}");
}

#[test]
fn n_and_p_switch_screens() {
    assert_ne!(script("q"), script("nq"));
    assert_eq!(script("q"), script("npq"));
}
