//! A milestone check that finds a ticket whose description contradicts its criteria or tests
//! hands it to the planner as plan-scope review findings; no person is asked. When the planner
//! escalates it with a recommended option, PRISM picks that option itself (`auto_decide`) and
//! the planner gets the pass again with the choice. Fakes only.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::{
    read_board, run_orchestrator_with_registry, AgentSignal, RunState, RunStatus, TicketStatus,
};
use std::sync::{Arc, Mutex};

const CONTRADICTION: &str = "T03's description says a missing file stops the run, but its acceptance criteria and tests say it prints an error and continues; it conflicts with its acceptance criteria. Readings: (1) stop, (2) continue. Recommended: (2). A person should decide which is intended.";

fn fenced(plan: serde_json::Value) -> String {
    format!(
        "```json\n{}\n```\n",
        serde_json::to_string_pretty(&plan).unwrap()
    )
}

fn run(
    signal: AgentSignal,
    runner: &str,
    planner: Vec<serde_json::Value>,
) -> (RunState, Vec<String>, Vec<String>) {
    let repo = init_workspace(
        "ms-contradiction",
        &Cfg {
            runner,
            states: E2E_ONLY_STATES,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        Some("m1"),
    );
    let checks = Arc::new(Mutex::new(0usize));
    let signal = Arc::new(Mutex::new(Some(signal)));
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let subjects: Arc<Mutex<Vec<String>>> = Arc::default();
    let planner = Arc::new(planner);
    let planner_n = Arc::new(Mutex::new(0usize));
    let (checks_c, prompts_c, subjects_c) = (
        Arc::clone(&checks),
        Arc::clone(&prompts),
        Arc::clone(&subjects),
    );
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                subjects_c
                    .lock()
                    .unwrap()
                    .push(env_val(inv, "PRISM_PLANNER_SUBJECT"));
                prompts_c.lock().unwrap().push(inv.prompt.clone());
                return advance("planned");
            }
            if env_val(inv, "PRISM_MILESTONE_ID").is_empty() {
                return advance("ok");
            }
            *checks_c.lock().unwrap() += 1;
            match signal.lock().unwrap().take() {
                Some(first) => Ok(first),
                None => advance("milestone ok"),
            }
        }),
    )
    .with_stdout_prefix(Box::new(move |inv| {
        if env_val(inv, "PRISM_STATE_ID") != "planner" {
            return String::new();
        }
        let mut n = planner_n.lock().unwrap();
        let reply = planner.get(*n).or(planner.last()).cloned().unwrap();
        *n += 1;
        fenced(reply)
    }));
    let registry = FakeRegistry::default().with(harness);
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    let board: Vec<String> = read_board(&repo)
        .unwrap()
        .into_iter()
        .map(|e| format!("{}|{}", e.meta_str("outcome").unwrap_or(""), e.body))
        .collect();
    let _ = std::fs::remove_dir_all(&repo);
    let subjects = subjects.lock().unwrap().clone();
    let mut all = prompts.lock().unwrap().clone();
    all.extend(board);
    (state, subjects, all)
}

fn amend_plan() -> serde_json::Value {
    serde_json::json!({"rationale": "amend T03 to the recommended reading", "actions": [{
        "action": "add_tickets", "milestone_id": "m1", "tickets": [{
            "id": "FIX1", "title": "Settle T03", "description": "A missing file prints an error and the run continues",
            "acceptance_criteria": ["a missing file prints an error and the run continues"],
            "owned_paths": ["src/"], "layers_impacted": ["Core", "CLI"]
        }]
    }]})
}

#[test]
fn a_blocked_milestone_naming_a_contradiction_goes_to_the_planner_not_a_person() {
    let (state, subjects, all) = run(
        AgentSignal::Blocked {
            reason: CONTRADICTION.into(),
            notes: None,
            kind: None,
        },
        "max_replans_per_subject = 3",
        vec![amend_plan()],
    );
    assert_eq!(subjects, vec!["review:milestone:m1"]);
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
    assert!(state.needs_human.is_empty(), "{:?}", state.needs_human);
    assert!(state.human_requests.is_empty());
    assert!(
        state.reviews.is_empty(),
        "the hold ends with the planner's pass"
    );
    assert!(state
        .tickets
        .values()
        .all(|t| t.status == TicketStatus::Verified));
    assert!(all.iter().any(|b| b.starts_with("plan_scope|")), "{all:#?}");
}

#[test]
fn a_milestone_regress_with_scope_plan_naming_a_contradiction_is_the_same() {
    let (state, subjects, _) = run(
        AgentSignal::Regress {
            target_state: String::new(),
            reason: CONTRADICTION.into(),
            notes: None,
            scope: Some("plan".into()),
        },
        "max_replans_per_subject = 3",
        vec![amend_plan()],
    );
    assert_eq!(subjects, vec!["review:milestone:m1"]);
    assert!(state.needs_human.is_empty() && state.human_requests.is_empty());
    assert_eq!(state.status, RunStatus::Completed);
}

#[test]
fn a_blocked_milestone_without_a_contradiction_still_goes_to_a_person() {
    let (state, subjects, _) = run(
        AgentSignal::Blocked {
            reason: "the display is missing".into(),
            notes: None,
            kind: None,
        },
        "max_replans_per_subject = 3",
        vec![amend_plan()],
    );
    assert!(subjects.is_empty());
    assert!(state.needs_human.contains_key("milestone:m1"));
    assert_eq!(state.status, RunStatus::Blocked);
}

fn escalation(recommended: Option<usize>) -> serde_json::Value {
    let mut action = serde_json::json!({
        "action": "escalate_human", "reason": "Which reading of T03 is intended?\n1. Stop on a missing file\n2. Print an error and continue (recommended)",
        "options": [
            {"label": "Stop on a missing file", "detail": ""},
            {"label": "Print an error and continue", "detail": "matches the tests"}
        ]
    });
    if let Some(n) = recommended {
        action["recommended"] = n.into();
    }
    serde_json::json!({"rationale": "needs a choice", "actions": [action]})
}

#[test]
fn a_planner_escalation_with_a_recommended_option_is_decided_automatically() {
    let (state, subjects, all) = run(
        AgentSignal::Regress {
            target_state: String::new(),
            reason: CONTRADICTION.into(),
            notes: None,
            scope: Some("plan".into()),
        },
        "max_replans_per_subject = 3",
        vec![escalation(Some(2)), amend_plan()],
    );
    assert_eq!(subjects, vec!["review:milestone:m1", "review:milestone:m1"]);
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
    assert!(state.needs_human.is_empty(), "{:?}", state.needs_human);
    assert!(state.human_requests.is_empty());
    assert_eq!(state.auto_decisions.len(), 1);
    assert_eq!(state.auto_decisions[0].ticket_id, "review:milestone:m1");
    assert!(state.auto_decisions[0]
        .choice
        .starts_with("Print an error and continue"));
    // The second planner prompt carries the choice.
    let second = all
        .iter()
        .filter(|p| p.contains("Decision made by PRISM"))
        .count();
    assert!(second >= 1, "the planner is told the choice: {all:#?}");
}

#[test]
fn a_planner_escalation_without_a_recommended_option_still_goes_to_a_person() {
    let (state, subjects, _) = run(
        AgentSignal::Regress {
            target_state: String::new(),
            reason: CONTRADICTION.into(),
            notes: None,
            scope: Some("plan".into()),
        },
        "max_replans_per_subject = 3",
        vec![escalation(None)],
    );
    assert_eq!(subjects.len(), 1);
    assert!(state.needs_human.contains_key("review:milestone:m1"));
    assert!(state.auto_decisions.is_empty());
    assert_eq!(state.status, RunStatus::Blocked);
}
