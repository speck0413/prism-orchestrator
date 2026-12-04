//! Base broken versus slice broken: a gate command that also fails on a clean checkout of the
//! integration branch is not the ticket's fault. Fakes only: the command "passes" in a checkout
//! that has the file `FIXED`.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::{
    read_board, run_orchestrator, CommandExecutionLog, CommandRunner, RunStatus, TicketStatus,
};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// `gate` passes where `FIXED` exists (the setup command `bash scripts/provision.sh` creates it); `ticket-only` fails only where `broken.flag` exists.
#[derive(Default)]
struct Gate {
    runs: Mutex<Vec<(String, bool)>>,
}

impl Gate {
    fn base_runs(&self, command: &str) -> Vec<bool> {
        self.runs
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, base)| c == command && *base)
            .map(|_| true)
            .collect()
    }
    fn ticket_runs(&self, command: &str) -> usize {
        self.runs
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, base)| c == command && !*base)
            .count()
    }
}

impl CommandRunner for Gate {
    fn run_command(&self, command: &str, dir: &Path) -> CommandExecutionLog {
        let base = is_base_check(dir);
        self.runs.lock().unwrap().push((command.to_string(), base));
        // The committed provisioning script a setup command runs.
        if command == "bash scripts/provision.sh" {
            fs::write(dir.join("FIXED"), "yes").unwrap();
        }
        let ok = match command {
            "gate" => dir.join("FIXED").exists(),
            "ticket-only" => !dir.join("broken.flag").exists(),
            _ => true,
        };
        CommandExecutionLog {
            command: command.to_string(),
            exit_code: Some(i32::from(!ok)),
            success: ok,
            stdout: String::new(),
            stderr: if ok {
                String::new()
            } else {
                format!("`{command}` failed: models/ocr.bin is missing")
            },
            timed_out_after_secs: None,
            log_file: None,
            tool_logs: Vec::new(),
        }
    }
}

fn qa_gate(command: &str) -> String {
    E2E_ONLY_STATES.replace(
        "label = \"QA\"",
        &format!("label = \"QA\"\nrequired_commands = [\"{command}\"]"),
    )
}

fn fenced(plan: serde_json::Value) -> String {
    format!(
        "Looking at the branch.\n```json\n{}\n```\n",
        serde_json::to_string_pretty(&plan).unwrap()
    )
}

#[test]
fn a_gate_that_fails_on_the_integration_branch_too_parks_every_ticket_raises_one_planner_subject_and_requeues_after_the_fix(
) {
    let states = qa_gate("gate");
    let repo = init_workspace(
        "bb-required",
        &Cfg {
            runner: "max_replans_per_subject = 2\nmax_human_wait_secs = 0",
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[]), ("B", &[])],
        Some("m1"),
    );
    fs::create_dir_all(repo.join("scripts")).unwrap();
    fs::write(repo.join("scripts/provision.sh"), "#!/bin/sh\ntrue\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "provisioning script"]);
    let subjects: Arc<Mutex<Vec<String>>> = Arc::default();
    let planner_prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (subjects_c, prompts_c) = (Arc::clone(&subjects), Arc::clone(&planner_prompts));
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            let s = env_val(inv, "PRISM_STATE_ID");
            if s == "planner" {
                subjects_c
                    .lock()
                    .unwrap()
                    .push(env_val(inv, "PRISM_PLANNER_SUBJECT"));
                prompts_c.lock().unwrap().push(inv.prompt.clone());
            }
            advance("ok")
        }),
    )
    .with_stdout_prefix(Box::new(|inv| {
        if env_val(inv, "PRISM_STATE_ID") != "planner" {
            return String::new();
        }
        fenced(serde_json::json!({
            "rationale": "the base needs the missing models",
            "actions": [{"action": "setup_commands_add", "commands": ["bash scripts/provision.sh"]}]
        }))
    }));
    let gate = Gate::default();
    let done = run_orchestrator(&repo, &opts(2), &harness, &gate).unwrap();

    assert_eq!(
        done.status,
        RunStatus::Completed,
        "{:#?}",
        done.events
            .iter()
            .map(|e| (&e.event_type, &e.message))
            .collect::<Vec<_>>()
    );
    assert!(done
        .tickets
        .values()
        .all(|t| t.status == TicketStatus::Verified));
    // ONE planner subject for both tickets, named after the command.
    assert_eq!(
        subjects.lock().unwrap().clone(),
        vec!["base:gate".to_string()],
        "one intervention, not one per ticket"
    );
    let prompt = planner_prompts.lock().unwrap()[0].clone();
    assert!(prompt.contains("models/ocr.bin is missing"), "{prompt}");
    assert!(prompt.contains("on the integration branch"), "{prompt}");
    // (Which tickets the prompt lists depends on how many had parked when the pass started.)
    assert!(
        prompt.contains("ONE pass") && prompt.contains("`setup_commands_add`"),
        "the planner is told it has one pass and what it may do: {prompt}"
    );
    assert!(
        !prompt.contains("`add_tickets`: fix tickets"),
        "no ticket-editing actions are offered for an environment subject: {prompt}"
    );
    // The tickets were never charged for it.
    for id in ["A", "B"] {
        assert!(done.tickets[id].escalation.is_none(), "{id}");
        assert_eq!(done.tickets[id].merge_gate_failures, 0, "{id}");
        assert!(done.tickets[id].waiting_for_base.is_none(), "{id}");
    }
    assert!(done.base_broken.is_empty(), "released after the fix merged");
    // The base was checked once for the failing head (cached across both tickets), and again at
    // the new head after the fix merged.
    let base = gate.base_runs("gate");
    assert_eq!(base.len(), 2, "{:?}", gate.runs.lock().unwrap());
    let board = read_board(&repo).unwrap();
    assert!(board.iter().any(|e| e.subject == "base:gate"));
    // Whichever ticket failed its gate before the planner's setup fix was parked or, when it
    // failed in a worktree prepared before the fix, simply run again: never charged either way
    // (asserted above). At least one was parked.
    let parked: Vec<String> = ["A", "B"]
        .iter()
        .filter(|id| {
            board
                .iter()
                .any(|e| e.subject == **id && e.body.contains("waiting for the integration branch"))
        })
        .map(|id| id.to_string())
        .collect();
    assert!(!parked.is_empty(), "{board:#?}");
    assert!(board
        .iter()
        .any(|e| e.body.contains("passes on the integration branch again")));
    // The waiting tickets got the fix merged into their worktrees before they went on.
    for id in &parked {
        assert!(
            harness
                .dispatches()
                .into_iter()
                .filter(|c| &c.ticket == id)
                .any(|c| c.prompt.contains("BASE FIXED")),
            "the requeued ticket {id} is told the branch is fixed"
        );
    }
    // One planner pass for the broken base, however the two tickets interleaved.
    assert_eq!(
        done.events
            .iter()
            .filter(|e| e.event_type == "planner" && e.message.contains("for base:gate"))
            .filter(|e| e.message.starts_with("Dispatching"))
            .count(),
        1
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_gate_that_fails_only_in_the_ticket_is_the_tickets_failure() {
    let states = qa_gate("ticket-only");
    let repo = init_workspace(
        "bb-slice",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        None,
    );
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|inv, _| {
            fs::write(inv.working_dir.join("broken.flag"), "x").unwrap();
            advance("ok")
        }),
    );
    let gate = Gate::default();
    let done = run_orchestrator(&repo, &opts(1), &harness, &gate).unwrap();
    let esc = done.tickets["A"].escalation.as_ref().unwrap();
    assert_eq!(esc.kind, "required_command_failed");
    assert!(done.base_broken.is_empty());
    assert!(done.tickets["A"].waiting_for_base.is_none());
    assert_eq!(
        gate.base_runs("ticket-only").len(),
        1,
        "checked once on the base"
    );
    assert_eq!(gate.ticket_runs("ticket-only"), 1);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_merge_gate_that_fails_on_the_integration_branch_too_does_not_count_against_the_slice() {
    let repo = init_workspace(
        "bb-merge-gate",
        &Cfg {
            runner: "max_human_wait_secs = 0",
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        None,
    );
    let text = fs::read_to_string(repo.join("prism.config.toml"))
        .unwrap()
        .replace(
            "stable_tag_prefix = \"prism-stable-\"",
            "stable_tag_prefix = \"prism-stable-\"\nmerge_gate_commands = [\"gate\"]",
        );
    fs::write(repo.join("prism.config.toml"), text).unwrap();
    run_git(&repo, &["commit", "-q", "-am", "merge gate"]);
    let harness = FakeHarness::always_advance("opencode");
    let gate = Gate::default();
    let done = run_orchestrator(&repo, &opts(1), &harness, &gate).unwrap();
    let a = &done.tickets["A"];
    assert_eq!(a.merge_gate_failures, 0, "not counted");
    assert!(a.escalation.is_none());
    // The planner's one pass produced no environment fix (the fake answers without a plan), so
    // the ticket waits for a person: awaiting_human, on one request about `gate`.
    assert_eq!(a.status, TicketStatus::AwaitingHuman);
    assert_eq!(a.awaiting_request.as_deref(), Some("base:gate"));
    assert!(done.base_broken.contains_key("gate"));
    assert!(done.human_requests["base:gate"]
        .tickets
        .contains(&"A".to_string()));
    // Nothing else can move: the run stops as blocked.
    assert_ne!(done.status, RunStatus::Completed);
    let _ = fs::remove_dir_all(&repo);
}

/// A base broken by CODE: one planner pass may add a fix ticket owning the broken files.
fn code_broken_run(tag: &str, owned: &str) -> (prism_core::RunState, std::path::PathBuf, usize) {
    let states = qa_gate("gate");
    let repo = init_workspace(
        tag,
        &Cfg {
            runner: "max_replans_per_subject = 3\nmax_human_wait_secs = 0",
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[]), ("B", &[])],
        Some("m1"),
    );
    let passes: Arc<Mutex<usize>> = Arc::default();
    let passes_c = Arc::clone(&passes);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            let t = env_val(inv, "PRISM_TICKET_ID");
            let s = env_val(inv, "PRISM_STATE_ID");
            if s == "planner" {
                *passes_c.lock().unwrap() += 1;
            }
            if t.starts_with("FIX") && s == "implement" {
                fs::write(inv.working_dir.join("FIXED"), "yes").unwrap();
            }
            advance("ok")
        }),
    )
    .with_stdout_prefix(Box::new({
        let owned = owned.to_string();
        move |inv| {
            if env_val(inv, "PRISM_STATE_ID") != "planner" {
                return String::new();
            }
            fenced(serde_json::json!({
                "rationale": "the integration branch does not compile",
                "actions": [{"action": "add_tickets", "milestone_id": "m1", "tickets": [{
                    "id": "FIX1", "title": "Fix the broken integration branch",
                    "description": "Make `gate` pass on the integration branch",
                    "acceptance_criteria": ["`gate` passes on the integration branch"],
                    "owned_paths": [owned, "FIXED"], "depends_on": [],
                    "layers_impacted": ["Core", "CLI"]
                }]}]
            }))
        }
    }));
    let done = run_orchestrator(&repo, &opts(2), &harness, &Gate::default()).unwrap();
    let n = *passes.lock().unwrap();
    (done, repo, n)
}

#[test]
fn a_base_broken_by_code_gets_one_pass_that_adds_a_fix_ticket_and_the_parked_tickets_are_released()
{
    let (done, repo, passes) = code_broken_run("bb-code-fix", "src/");
    assert_eq!(passes, 1);
    assert_eq!(
        done.status,
        RunStatus::Completed,
        "{:#?}",
        done.events.iter().map(|e| &e.message).collect::<Vec<_>>()
    );
    assert!(done.human_requests.is_empty());
    assert!(done
        .tickets
        .values()
        .all(|t| t.status == TicketStatus::Verified));
    assert!(done.tickets.contains_key("FIX1"));
    assert!(read_board(&repo)
        .unwrap()
        .iter()
        .all(|e| e.meta_str("outcome") != Some("human_request")));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_fix_ticket_that_owns_tests_is_a_workaround_and_is_rejected_for_a_person() {
    let (done, repo, passes) = code_broken_run("bb-code-tests", "src-tauri/tests/");
    assert_eq!(passes, 1);
    assert!(!done.tickets.contains_key("FIX1"));
    assert_eq!(done.tickets["A"].status, TicketStatus::AwaitingHuman);
    assert_eq!(done.human_requests.len(), 1);
    let _ = fs::remove_dir_all(&repo);
}
