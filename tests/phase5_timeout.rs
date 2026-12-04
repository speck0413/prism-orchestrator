//! Phase 5, B3: the command timeout is configurable. Its own test binary, because the timeout is
//! a process-wide setting.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))] // the tests that use these are unix-only

mod phase4_support;

use phase4_support::*;
use prism_core::{run_orchestrator, PrismConfig, ShellCommandRunner};

#[cfg(unix)]
#[test]
fn runner_command_timeout_secs_bounds_gate_commands() {
    let states = E2E_ONLY_STATES.replace(
        "label = \"QA\"",
        "label = \"QA\"\nrequired_commands = [\"test ! -f broken.flag || sleep 20\"]",
    );
    let repo = init_workspace(
        "timeout",
        &Cfg {
            runner: "command_timeout_secs = 1",
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    assert_eq!(config.runner_config().command_timeout_secs, Some(1));
    // Unset keeps the old default.
    assert_eq!(prism_core::process_util::command_timeout().as_secs(), 1800);

    let started = std::time::Instant::now();
    let state = run_orchestrator(
        &repo,
        &opts(1),
        &FakeHarness::new(
            "opencode",
            Box::new(|inv, _| {
                std::fs::write(inv.working_dir.join("broken.flag"), "x").unwrap();
                advance("ok")
            }),
        ),
        &ShellCommandRunner,
    )
    .unwrap();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(15),
        "the 20 second command was stopped by the 1 second limit"
    );
    let esc = state.tickets["T01"].escalation.as_ref().unwrap();
    assert_eq!(esc.kind, "required_command_failed");
    assert!(esc.reason.contains("timed out after 1s"), "{}", esc.reason);
    assert_eq!(prism_core::process_util::command_timeout().as_secs(), 1);
    let _ = std::fs::remove_dir_all(&repo);
}
