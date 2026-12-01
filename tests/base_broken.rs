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

/// `gate` passes where `FIXED` exists; `ticket-only` fails only where `broken.flag` exists.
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
            runner: "max_replans_per_subject = 2",
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[]), ("B", &[])],
        Some("m1"),
    );
    let subjects: Arc<Mutex<Vec<String>>> = Arc::default();
    let planner_prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let (subjects_c, prompts_c) = (Arc::clone(&subjects), Arc::clone(&planner_prompts));
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            let (t, s) = (
                env_val(inv, "PRISM_TICKET_ID"),
                env_val(inv, "PRISM_STATE_ID"),
            );
            if s == "planner" {
                subjects_c
                    .lock()
                    .unwrap()
                    .push(env_val(inv, "PRISM_PLANNER_SUBJECT"));
                prompts_c.lock().unwrap().push(inv.prompt.clone());
            }
            // The fix ticket provisions what the gate needs.
            if t.starts_with("FIX") && s == "implement" {
                fs::write(inv.working_dir.join("FIXED"), "yes").unwrap();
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
            "actions": [{"action": "add_tickets", "milestone_id": "m1", "tickets": [{
                "id": "FIX1", "title": "Provision the OCR models",
                "description": "Make `gate` pass on the integration branch",
                "acceptance_criteria": ["`gate` passes on the integration branch"],
                "owned_paths": ["scripts/"], "depends_on": [],
                "layers_impacted": ["Core", "CLI"]
            }]}]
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
    assert!(
        prompt.contains("A, B") || prompt.contains("B, A"),
        "both tickets are named: {prompt}"
    );
    assert!(
        prompt.contains("NEW FIX TICKET") && prompt.contains("not a resume")
            || prompt.contains("Do not `resume`"),
        "the planner is told what such a subject needs: {prompt}"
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
    assert!(board
        .iter()
        .any(|e| e.subject == "A" && e.body.contains("waiting for the integration branch")));
    assert!(board
        .iter()
        .any(|e| e.body.contains("passes on the integration branch again")));
    // The waiting tickets got the fix merged into their worktrees before they went on.
    let a_calls: Vec<_> = harness
        .dispatches()
        .into_iter()
        .filter(|c| c.ticket == "A")
        .collect();
    assert!(
        a_calls.iter().any(|c| c.prompt.contains("BASE FIXED")),
        "the requeued ticket is told the branch is fixed"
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
        &Cfg::default(),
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
    assert_eq!(a.waiting_for_base.as_deref(), Some("gate"));
    assert_eq!(a.status, TicketStatus::InProgress);
    assert!(done.base_broken.contains_key("gate"));
    // Nothing else can move: the run stops as blocked, and says so in the status text.
    assert_ne!(done.status, RunStatus::Completed);
    let status = prism_core::run_control::run_control_status(&repo).unwrap();
    assert_eq!(status.waiting_for_base, vec!["A".to_string()]);
    let _ = fs::remove_dir_all(&repo);
}
