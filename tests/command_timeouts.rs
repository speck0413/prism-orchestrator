//! Command timeouts: a longer default, per-command overrides in every command list, and a timeout
//! that is reported as a timeout. Fake runners, plus `sh` for the real timeout.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::process_util::{command_timeout, DEFAULT_COMMAND_TIMEOUT_SECS};
use prism_core::scaffold::ScaffoldSpec;
use prism_core::{
    run_orchestrator, CommandExecutionLog, CommandRunner, PrismConfig, ShellCommandRunner,
    TicketDag,
};
use std::path::Path;
use std::sync::Mutex;

#[test]
fn the_default_command_timeout_is_thirty_minutes() {
    assert_eq!(DEFAULT_COMMAND_TIMEOUT_SECS, 1800);
    assert_eq!(command_timeout().as_secs(), 1800);
}

#[test]
fn a_command_entry_may_be_a_string_or_a_table_with_timeout_secs_everywhere() {
    // Config: a state's required commands and the merge gate.
    let repo = init_workspace(
        "ct-parse",
        &Cfg {
            states: &E2E_ONLY_STATES.replace(
                "label = \"QA\"",
                "label = \"QA\"\nrequired_commands = [\"plain\", { command = \"slow --all\", timeout_secs = 3600 }]",
            ),
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let text = std::fs::read_to_string(repo.join("prism.config.toml"))
        .unwrap()
        .replace(
            "stable_tag_prefix = \"prism-stable-\"",
            "stable_tag_prefix = \"prism-stable-\"\nmerge_gate_commands = [{ command = \"gate\", timeout_secs = 90 }, \"lint\"]",
        );
    std::fs::write(repo.join("prism.config.toml"), text).unwrap();
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let qa = config
        .state_machines
        .implementation
        .states
        .iter()
        .find(|s| s.id == "perform_qa")
        .unwrap();
    assert_eq!(
        qa.required_commands,
        vec!["plain", "[timeout 3600s] slow --all"]
    );
    assert_eq!(
        config.git.merge_gate_commands,
        vec!["[timeout 90s] gate", "lint"]
    );

    // Plan: ticket gate commands and setup commands.
    let dag: TicketDag = serde_json::from_str(
        &std::fs::read_to_string(repo.join(".prism/tickets-dag.json"))
            .unwrap()
            .replacen(
                "\"tickets\": [",
                "\"setup_commands\": [\"npm ci\", {\"command\": \"bash scripts/fetch.sh\", \"timeout_secs\": 900}],\n  \"tickets\": [",
                1,
            )
            .replacen(
                "\"id\": \"T01\",",
                "\"id\": \"T01\", \"gate_commands\": [{\"command\": \"e2e\", \"timeout_secs\": 7200}],",
                1,
            ),
    )
    .unwrap();
    assert_eq!(
        dag.setup_commands,
        vec!["npm ci", "[timeout 900s] bash scripts/fetch.sh"]
    );
    assert_eq!(dag.tickets[0].gate_commands, vec!["[timeout 7200s] e2e"]);

    // Scaffold file (and, through the same state type, workflow files).
    let spec: ScaffoldSpec = toml::from_str(
        r#"
id = "x"
name = "X"
description = "d"
gate_commands = ["cargo test", { command = "cargo test --test e2e", timeout_secs = 5400 }]
setup_commands = [{ command = "make fetch", timeout_secs = 1200 }]
"#,
    )
    .unwrap();
    assert_eq!(
        spec.gate_commands,
        vec!["cargo test", "[timeout 5400s] cargo test --test e2e"]
    );
    assert_eq!(spec.setup_commands, vec!["[timeout 1200s] make fetch"]);
    let _ = std::fs::remove_dir_all(&repo);
}

/// Remembers the time limit each command was run with.
#[derive(Default)]
struct Limits(Mutex<Vec<(String, Option<u64>)>>);

impl CommandRunner for Limits {
    fn run_command(&self, command: &str, dir: &Path) -> CommandExecutionLog {
        self.run_command_with_timeout(command, dir, None)
    }
    fn run_command_with_timeout(
        &self,
        command: &str,
        _dir: &Path,
        timeout_secs: Option<u64>,
    ) -> CommandExecutionLog {
        self.0
            .lock()
            .unwrap()
            .push((command.to_string(), timeout_secs));
        CommandExecutionLog {
            command: command.to_string(),
            exit_code: Some(0),
            success: true,
            stdout: String::new(),
            stderr: String::new(),
            timed_out_after_secs: None,
            log_file: None,
            tool_logs: Vec::new(),
        }
    }
}

#[test]
fn a_per_command_timeout_reaches_the_runner_and_the_command_is_run_without_its_prefix() {
    let states = E2E_ONLY_STATES.replace(
        "label = \"QA\"",
        "label = \"QA\"\nrequired_commands = [\"plain-gate\", { command = \"slow-gate\", timeout_secs = 4000 }]",
    );
    let repo = init_workspace(
        "ct-limits",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let runner = Limits::default();
    run_orchestrator(
        &repo,
        &opts(1),
        &FakeHarness::always_advance("opencode"),
        &runner,
    )
    .unwrap();
    let seen = runner.0.lock().unwrap().clone();
    assert!(seen.contains(&("plain-gate".to_string(), None)), "{seen:?}");
    assert!(
        seen.contains(&("slow-gate".to_string(), Some(4000))),
        "{seen:?}"
    );
    assert!(
        seen.iter().all(|(c, _)| !c.contains("[timeout")),
        "{seen:?}"
    );
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn the_shell_runner_stops_a_command_at_its_own_limit_and_says_it_timed_out() {
    let started = std::time::Instant::now();
    let log = ShellCommandRunner.run_command_with_timeout("sleep 30", Path::new("."), Some(1));
    assert!(started.elapsed() < std::time::Duration::from_secs(15));
    assert!(!log.success);
    assert_eq!(log.exit_code, None);
    assert_eq!(log.timed_out_after_secs, Some(1));
    let fine = ShellCommandRunner.run_command("true", Path::new("."));
    assert!(fine.success && fine.timed_out_after_secs.is_none());
    let failed = ShellCommandRunner.run_command("exit 3", Path::new("."));
    assert!(!failed.success && failed.timed_out_after_secs.is_none());
}

/// A gate that times out in the ticket's worktree (the integration checkout is healthy).
struct TimesOut;

impl CommandRunner for TimesOut {
    fn run_command(&self, command: &str, dir: &Path) -> CommandExecutionLog {
        let broken = dir.join("broken.flag").exists();
        CommandExecutionLog {
            command: command.to_string(),
            exit_code: if broken { None } else { Some(0) },
            success: !broken,
            stdout: String::new(),
            stderr: String::new(),
            timed_out_after_secs: broken.then_some(1800),
            log_file: None,
            tool_logs: Vec::new(),
        }
    }
}

#[test]
fn a_timeout_is_reported_to_the_agent_and_the_planner_as_a_timeout_not_a_failure() {
    let states = E2E_ONLY_STATES.replace(
        "label = \"QA\"",
        "label = \"QA\"\nrequired_commands = [\"full-e2e\"]",
    );
    let repo = init_workspace(
        "ct-report",
        &Cfg {
            runner: "dedupe_gate_commands = false",
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|inv, _| {
            std::fs::write(inv.working_dir.join("broken.flag"), "x").unwrap();
            advance("ok")
        }),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &TimesOut).unwrap();
    let esc = state.tickets["T01"].escalation.as_ref().unwrap();
    assert_eq!(esc.kind, "required_command_failed");
    assert!(
        esc.reason.contains("timed out after 1800 s"),
        "{}",
        esc.reason
    );
    assert!(esc.reason.contains("timeout"), "{}", esc.reason);
    assert!(!esc.reason.contains("no exit code"), "{}", esc.reason);
    assert!(!esc.reason.contains("failed ("), "{}", esc.reason);
    let events: Vec<_> = state
        .events
        .iter()
        .filter(|e| e.command.as_deref() == Some("full-e2e"))
        .map(|e| e.message.clone())
        .collect();
    assert!(
        events.iter().any(|m| m.contains("timed out after 1800 s")),
        "{events:?}"
    );
    // The text says so in the workspace's phrase file, so it can be reworded there.
    let records = std::fs::read_to_string(repo.join(".prism/prompts/board/records.md")).unwrap();
    assert!(records.contains("command_timed_out: timed out after {{secs}} s"));
    let _ = std::fs::remove_dir_all(&repo);
}
