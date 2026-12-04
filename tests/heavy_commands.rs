//! Heavy commands run once per ticket (a heavy QA command that the merge gate also runs is left
//! to the gate), a failure there goes back to the implementer, and a failure that looks like a
//! timeout is re-checked on a quiet machine before any ticket is parked. Fakes only.
//!
//! One test binary shares the process-wide heavy gate, so every test here uses the default limit.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::{
    run_orchestrator, CommandExecutionLog, CommandRunner, RunState, RunStatus, TicketStatus,
};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

const E2E: &str = "npm run test:e2e";

/// `npm run test:e2e` fails while `broken.flag` exists in the checkout (with an e2e failure text);
/// everything else passes. Records every run as (command, in a base check).
#[derive(Default)]
struct Suite {
    runs: Mutex<Vec<(String, bool)>>,
}

impl Suite {
    fn count(&self, command: &str, base: bool) -> usize {
        self.runs
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, b)| c == command && *b == base)
            .count()
    }
}

fn log(command: &str, ok: bool, stderr: &str) -> CommandExecutionLog {
    CommandExecutionLog {
        command: command.to_string(),
        exit_code: Some(i32::from(!ok)),
        success: ok,
        stdout: String::new(),
        stderr: if ok {
            String::new()
        } else {
            stderr.to_string()
        },
        timed_out_after_secs: None,
        log_file: None,
        tool_logs: Vec::new(),
    }
}

impl CommandRunner for Suite {
    fn run_command(&self, command: &str, dir: &Path) -> CommandExecutionLog {
        self.runs
            .lock()
            .unwrap()
            .push((command.to_string(), is_base_check(dir)));
        let ok = !(command == E2E && dir.join("broken.flag").exists());
        log(
            command,
            ok,
            "e2e: export.e2e.ts failed: expected 3 pages, got 2",
        )
    }
}

fn qa_states() -> String {
    E2E_ONLY_STATES.replace(
        "label = \"QA\"",
        &format!("label = \"QA\"\nrequired_commands = [\"npx tsc --noEmit\", \"{E2E}\"]"),
    )
}

fn event_commands(state: &RunState, event_type: &str, command: &str) -> usize {
    state
        .events
        .iter()
        .filter(|e| e.event_type == event_type && e.command.as_deref() == Some(command))
        .count()
}

#[test]
fn a_heavy_qa_command_that_the_merge_gate_runs_too_runs_once_at_the_gate() {
    let states = qa_states();
    let repo = init_workspace(
        "heavy-dedupe",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        None,
    );
    let harness = FakeHarness::always_advance("opencode");
    let suite = Suite::default();
    let done = run_orchestrator(&repo, &opts(1), &harness, &suite).unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    assert_eq!(done.tickets["A"].status, TicketStatus::Verified);
    // The cheap command runs at QA and at the gate; the e2e suite only at the gate.
    assert_eq!(suite.count("npx tsc --noEmit", false), 2);
    assert_eq!(
        suite.count(E2E, false),
        1,
        "{:?}",
        suite.runs.lock().unwrap()
    );
    assert_eq!(event_commands(&done, "command_deferred", E2E), 1);
    assert!(done
        .events
        .iter()
        .any(|e| e.event_type == "command_deferred"
            && e.message.contains("deferred to the merge gate")));
    assert_eq!(
        done.events
            .iter()
            .filter(|e| e.event_type == "command_exit"
                && e.command.as_deref() == Some(E2E)
                && e.state.as_deref() == Some("perform_qa"))
            .count(),
        0,
        "QA never ran it"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn with_dedupe_off_the_heavy_command_runs_at_qa_and_at_the_gate() {
    let states = qa_states();
    let repo = init_workspace(
        "heavy-nodedupe",
        &Cfg {
            runner: "dedupe_gate_commands = false",
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        None,
    );
    let suite = Suite::default();
    let done = run_orchestrator(
        &repo,
        &opts(1),
        &FakeHarness::always_advance("opencode"),
        &suite,
    )
    .unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(suite.count(E2E, false), 2);
    assert_eq!(event_commands(&done, "command_deferred", E2E), 0);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_deferred_command_that_fails_at_the_gate_goes_back_to_the_implementer_with_its_output() {
    let states = qa_states();
    let repo = init_workspace(
        "heavy-dedupe-fail",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        None,
    );
    let implement_prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let prompts = Arc::clone(&implement_prompts);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "implement" {
                let mut seen = prompts.lock().unwrap();
                seen.push(inv.prompt.clone());
                let flag = inv.working_dir.join("broken.flag");
                if seen.len() == 1 {
                    fs::write(flag, "x").unwrap();
                } else {
                    let _ = fs::remove_file(flag);
                }
            }
            advance("ok")
        }),
    );
    let suite = Suite::default();
    let done = run_orchestrator(&repo, &opts(1), &harness, &suite).unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    let a = &done.tickets["A"];
    assert_eq!(a.status, TicketStatus::Verified);
    assert_eq!(a.merge_gate_failures, 1, "the gate failure counts like any");
    let prompts = implement_prompts.lock().unwrap();
    assert_eq!(prompts.len(), 2, "the implementer is dispatched again");
    assert!(
        prompts[1].contains("expected 3 pages, got 2"),
        "it gets the failing output: {}",
        prompts[1]
    );
    // Never at QA: the failing run and the passing rerun were both at the gate.
    assert_eq!(
        suite.count(E2E, false),
        2,
        "{:?}",
        suite.runs.lock().unwrap()
    );
    let _ = fs::remove_dir_all(&repo);
}

/// The e2e command times out (with a vitest wording) in the ticket's checkout until the machine
/// is "quiet" (the first base check ran); `always` makes it time out everywhere.
struct Loaded {
    quiet: Mutex<bool>,
    always: bool,
    runs: Mutex<Vec<(String, bool)>>,
}

impl Loaded {
    fn new(always: bool) -> Self {
        Self {
            quiet: Mutex::new(false),
            always,
            runs: Mutex::new(Vec::new()),
        }
    }
    fn count(&self, base: bool) -> usize {
        self.runs
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, b)| c == E2E && *b == base)
            .count()
    }
}

impl CommandRunner for Loaded {
    fn run_command(&self, command: &str, dir: &Path) -> CommandExecutionLog {
        let base = is_base_check(dir);
        self.runs.lock().unwrap().push((command.to_string(), base));
        if command != E2E {
            return log(command, true, "");
        }
        let mut quiet = self.quiet.lock().unwrap();
        // The base check is what the test calls "quiet": nothing else runs while it does.
        if base {
            *quiet = true;
        }
        let ok = !self.always && *quiet;
        log(
            command,
            ok,
            "FAIL tests/e2e/ocr-module.e2e.ts > cargo check\nError: Test timed out in 60000ms.",
        )
    }
}

#[test]
fn a_timeout_that_passes_on_a_quiet_base_is_retried_quietly_and_parks_nobody() {
    let states = qa_states();
    let repo = init_workspace(
        "heavy-quiet",
        &Cfg {
            runner: "quiet_wait_secs = 5",
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        None,
    );
    let suite = Loaded::new(false);
    let done = run_orchestrator(
        &repo,
        &opts(1),
        &FakeHarness::always_advance("opencode"),
        &suite,
    )
    .unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    let a = &done.tickets["A"];
    assert_eq!(a.status, TicketStatus::Verified);
    assert_eq!(a.merge_gate_failures, 0, "not charged");
    assert!(a.escalation.is_none());
    assert!(done.base_broken.is_empty(), "nothing parked");
    assert!(done
        .events
        .iter()
        .any(|e| e.event_type == "quiet_timeout_retry"));
    assert!(done.events.iter().all(|e| e.event_type != "base_broken"));
    // The gate failed once under load, the base passed once quietly, the gate passed on retry.
    assert_eq!(suite.count(false), 2);
    assert_eq!(suite.count(true), 1);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_timeout_that_also_fails_on_the_quiet_base_still_parks_the_ticket() {
    let states = qa_states();
    let repo = init_workspace(
        "heavy-quiet-broken",
        &Cfg {
            runner: "quiet_wait_secs = 5\nmax_human_wait_secs = 0",
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        None,
    );
    let suite = Loaded::new(true);
    let done = run_orchestrator(
        &repo,
        &opts(1),
        &FakeHarness::always_advance("opencode"),
        &suite,
    )
    .unwrap();
    let a = &done.tickets["A"];
    assert_eq!(a.merge_gate_failures, 0, "not charged");
    assert!(done.base_broken.contains_key(E2E), "the base is broken");
    assert_ne!(a.status, TicketStatus::Verified);
    assert_eq!(suite.count(true), 1, "checked once, quietly");
    assert!(done
        .events
        .iter()
        .all(|e| e.event_type != "quiet_timeout_retry"));
    let _ = fs::remove_dir_all(&repo);
}
