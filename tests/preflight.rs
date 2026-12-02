//! The command preflight at the start of a run: a program some command needs that this computer
//! lacks is reported once, in one card, before any agent works; the run is not stopped by it.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::{read_board, run_orchestrator};
use std::fs;

const STATES: &str = r#"
[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement"
agent_spec = ".prism/agents/implementer.md"

[[state_machines.implementation.states]]
id = "perform_qa"
role = "qa"
label = "QA"
agent_spec = ".prism/agents/qa.md"
required_commands = ["prism-no-such-tool --check", "cargo --version"]
"#;

#[test]
fn a_missing_program_gets_one_preflight_card_before_work_and_a_present_one_none() {
    let repo = init_workspace(
        "preflight-card",
        &Cfg {
            states: STATES,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        Some("m1"),
    );
    let harness = FakeHarness::always_advance("opencode");
    let _ = run_orchestrator(&repo, &opts(1), &harness, &prism_core::ShellCommandRunner).unwrap();
    let cards: Vec<String> = read_board(&repo)
        .unwrap()
        .into_iter()
        .filter(|e| e.meta_str("outcome") == Some("preflight"))
        .map(|e| e.body)
        .collect();
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(
        cards[0].contains("`prism-no-such-tool` is not installed"),
        "{}",
        cards[0]
    );
    assert!(
        !cards[0].contains("`cargo` is not installed"),
        "{}",
        cards[0]
    );
    let _ = fs::remove_dir_all(&repo);
}
