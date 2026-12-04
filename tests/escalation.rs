//! Model escalation in the runner: a ticket whose gate fails twice on Haiku, with the implementer
//! reporting the same failure as last time, is promoted to Sonnet for the rest of the ticket, in a fresh session; the next ticket starts on
//! Haiku again; a run cap that cannot pay for the next rung raises a card; failures that are not
//! the model's never promote. Stub harness and commands only, no real model.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::{
    load_run_state, read_board, run_orchestrator_with_registry, CommandExecutionLog, CommandRunner,
    TicketStatus,
};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

const STATES: &str = r#"
[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement"
agent_spec = ".prism/agents/implementer.md"

[[state_machines.implementation.states]]
id = "gate"
role = "check"
label = "Gate"
kind = "commands"
required_commands = ["gate-cmd"]

[[state_machines.implementation.states]]
id = "perform_qa"
role = "qa"
label = "QA"
agent_spec = ".prism/agents/qa.md"
"#;

/// A failure, as a test runner prints it.
const OWN_FAILURE: &str = "FAIL tests/parser.test.ts\n  AssertionError: expected [] to equal [ 'a' ]\n    at parseList (src/parser/list.ts:42:11)\n";

/// `gate-cmd` fails `fails` times with `output`, then passes; the clean integration checkout is
/// always healthy.
struct Gate {
    fails: usize,
    output: &'static str,
    seen: AtomicUsize,
}

impl Gate {
    fn new(fails: usize, output: &'static str) -> Self {
        Self {
            fails,
            output,
            seen: AtomicUsize::new(0),
        }
    }
}

impl CommandRunner for Gate {
    fn run_command(&self, command: &str, working_dir: &Path) -> CommandExecutionLog {
        let failing = !is_base_check(working_dir)
            && command == "gate-cmd"
            && self.seen.fetch_add(1, Ordering::SeqCst) < self.fails;
        CommandExecutionLog {
            command: command.to_string(),
            exit_code: Some(i32::from(failing)),
            success: !failing,
            stdout: if failing {
                self.output.to_string()
            } else {
                String::new()
            },
            stderr: String::new(),
            timed_out_after_secs: None,
            log_file: None,
            tool_logs: Vec::new(),
        }
    }
}

fn patch_dag(repo: &Path, patch: impl FnOnce(&mut serde_json::Value)) {
    let path = repo.join(".prism/tickets-dag.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    patch(&mut value);
    fs::write(&path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    run_git(repo, &["commit", "-q", "-am", "plan"]);
}

/// A workspace whose tickets run on `claude-haiku`, own `src/parser/` and its test, and are
/// built by the harness named `claude`.
fn workspace(prefix: &str, runner: &str, tickets: &[(&str, &[&str])]) -> std::path::PathBuf {
    let repo = init_workspace(
        prefix,
        &Cfg {
            harness: "active = \"claude\"",
            runner,
            states: STATES,
            ..Cfg::default()
        },
        "implement",
        tickets,
        None,
    );
    let config_path = repo.join("prism.config.toml");
    let text = fs::read_to_string(&config_path).unwrap();
    fs::write(
        &config_path,
        text.replace(
            "default_execution_model = \"exec-model\"",
            "default_execution_model = \"claude-haiku\"",
        ),
    )
    .unwrap();
    patch_dag(&repo, |dag| {
        for ticket in dag["tickets"].as_array_mut().unwrap() {
            ticket["model_assignment"]["model"] = "claude-haiku".into();
            ticket["owned_paths"] = serde_json::json!(["src/parser/", "tests/parser.test.ts"]);
        }
    });
    repo
}

/// An implementer that reports `same_failure_as_last: true` on every advance (the QA step just
/// advances).
fn registry(cost_micro_usd: u64) -> FakeRegistry {
    registry_reporting(cost_micro_usd, true)
}

fn registry_reporting(cost_micro_usd: u64, same_failure_as_last: bool) -> FakeRegistry {
    FakeRegistry::default().with(
        FakeHarness::new(
            "claude",
            Box::new(move |inv, _| {
                Ok(prism_core::AgentSignal::Advance {
                    target_state: None,
                    summary: "ok".into(),
                    notes: None,
                    setup_commands_add: Vec::new(),
                    same_failure_as_last: same_failure_as_last
                        && env_val(inv, "PRISM_STATE_ID") == "implement",
                })
            }),
        )
        .with_models(&["claude-haiku", "claude-sonnet", "claude-opus"])
        .with_sessions()
        .with_cost_micro_usd(cost_micro_usd),
    )
}

fn models_of(registry: &FakeRegistry, ticket: &str, state: &str) -> Vec<String> {
    registry
        .get("claude")
        .dispatches()
        .into_iter()
        .filter(|c| c.ticket == ticket && c.state == state)
        .map(|c| c.model)
        .collect()
}

fn promotions(repo: &Path) -> Vec<prism_core::BoardEntry> {
    read_board(repo)
        .unwrap()
        .into_iter()
        .filter(|e| e.meta_str("outcome") == Some("promotion"))
        .collect()
}

#[test]
fn the_agent_reporting_the_same_gate_failure_twice_on_haiku_promotes_to_sonnet_and_the_ticket_is_verified(
) {
    let repo = workspace("esc-promote", "", &[("T1", &[])]);
    let reg = registry(0);
    let gate = Gate::new(2, OWN_FAILURE);
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    assert_eq!(
        state.tickets["T1"].status,
        TicketStatus::Verified,
        "{:#?}",
        state.events
    );

    // Haiku built it three times (the third said "the same failure as last time"), Sonnet the
    // fourth time (a fresh session, not a resume).
    assert_eq!(
        models_of(&reg, "T1", "implement"),
        vec![
            "claude-haiku",
            "claude-haiku",
            "claude-haiku",
            "claude-sonnet"
        ]
    );
    let calls = reg.get("claude").dispatches();
    let third = calls
        .iter()
        .filter(|c| c.ticket == "T1" && c.state == "implement")
        .nth(3)
        .unwrap();
    let earlier_sessions: Vec<_> = calls
        .iter()
        .filter(|c| c.ticket == "T1" && c.model == "claude-haiku")
        .filter_map(|c| c.session.clone())
        .collect();
    assert!(
        third.session.is_none() || !earlier_sessions.contains(third.session.as_ref().unwrap()),
        "no resume across models: {third:?}"
    );
    // Sticky: the review runs on the stronger model too.
    assert_eq!(models_of(&reg, "T1", "perform_qa"), vec!["claude-sonnet"]);

    let promotion = state.tickets["T1"]
        .promotion
        .as_ref()
        .expect("promotion recorded");
    assert_eq!(promotion.trigger, "same_failure");
    assert_eq!(promotion.from_pair.model, "claude-haiku");
    assert_eq!(promotion.to_pair.model, "claude-sonnet");
    assert!(promotion.counted);
    assert_eq!(state.lineage_promotions["T1"], 1);
    assert!(state.events.iter().any(|e| e.event_type == "promotion"));

    let records = promotions(&repo);
    assert_eq!(records.len(), 1, "{records:#?}");
    let body = &records[0].body;
    assert!(
        body.contains("claude-haiku") && body.contains("claude-sonnet"),
        "{body}"
    );
    assert!(
        body.contains("same failure"),
        "wording comes from board/records.md: {body}"
    );
    assert!(!body.contains("promotion_"), "no bare key: {body}");

    // The state survives a reload and `prism status` lists the promoted ticket.
    assert!(load_run_state(&repo).unwrap().unwrap().tickets["T1"]
        .promotion
        .is_some());
    let status = prism_core::cli::run_cli(["status"], &repo).unwrap();
    assert!(status.contains("Promoted to a stronger model"), "{status}");
    assert!(status.contains("T1"), "{status}");
}

#[test]
fn the_next_ticket_starts_on_haiku_again() {
    let repo = workspace("esc-reset", "", &[("T1", &[]), ("T2", &["T1"])]);
    let reg = registry(0);
    let gate = Gate::new(2, OWN_FAILURE);
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    assert_eq!(state.tickets["T1"].status, TicketStatus::Verified);
    assert_eq!(state.tickets["T2"].status, TicketStatus::Verified);
    assert!(state.tickets["T1"].promotion.is_some());
    assert!(state.tickets["T2"].promotion.is_none());
    assert_eq!(models_of(&reg, "T2", "implement"), vec!["claude-haiku"]);
    assert_eq!(models_of(&reg, "T2", "perform_qa"), vec!["claude-haiku"]);
}

#[test]
fn a_missing_same_failure_report_never_promotes_however_often_the_gate_fails() {
    let repo = workspace("esc-never", "", &[("T1", &[])]);
    let reg = registry_reporting(0, false);
    let gate = Gate::new(3, OWN_FAILURE);
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    assert_eq!(
        state.tickets["T1"].status,
        TicketStatus::Verified,
        "{:#?}",
        state.events
    );
    assert!(state.tickets["T1"].promotion.is_none());
    assert!(
        models_of(&reg, "T1", "implement")
            .iter()
            .all(|m| m == "claude-haiku"),
        "{:?}",
        models_of(&reg, "T1", "implement")
    );
    assert!(promotions(&repo).is_empty());
    assert!(!state.events.iter().any(|e| e.event_type == "promotion"));
}

#[test]
fn a_promotion_the_run_cap_cannot_pay_for_raises_a_card_instead() {
    let repo = workspace("esc-cap", "max_run_usd = 0.45", &[("T1", &[])]);
    // Prices so that Sonnet costs three times Haiku: one more pass is estimated at $0.60.
    fs::create_dir_all(repo.join(".prism")).unwrap();
    fs::write(
        repo.join(".prism/pricing.toml"),
        "[anthropic.\"claude-haiku\"]\ninput = 1.0\noutput = 5.0\n[anthropic.\"claude-sonnet\"]\ninput = 3.0\noutput = 15.0\n[anthropic.\"claude-opus\"]\ninput = 15.0\noutput = 75.0\n",
    )
    .unwrap();
    let reg = registry(100_000);
    let gate = Gate::new(5, OWN_FAILURE);
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    let ticket = &state.tickets["T1"];
    assert_eq!(ticket.status, TicketStatus::Blocked, "{:#?}", state.events);
    assert_eq!(ticket.escalation.as_ref().unwrap().kind, "promotion_cap");
    assert!(ticket.promotion.is_none());
    assert!(
        models_of(&reg, "T1", "implement")
            .iter()
            .all(|m| m == "claude-haiku"),
        "nothing ran on Sonnet"
    );
    let reason = &ticket.escalation.as_ref().unwrap().reason;
    assert!(reason.contains("spending cap"), "{reason}");
    assert!(reason.contains("claude-sonnet"), "{reason}");
    assert!(
        promotions(&repo).is_empty(),
        "no promotion record without a promotion"
    );
    let board = read_board(&repo).unwrap();
    assert!(
        board
            .iter()
            .any(|e| e.body.contains("spending cap") && e.body.contains("stronger model")),
        "{board:#?}"
    );
}

#[test]
fn a_denied_top_model_is_never_promoted_to_and_the_normal_path_continues() {
    // Sonnet is denied: from Haiku there is no usable higher rung, so the same failure goes the
    // normal way (rework until the gate passes) and nothing is promoted or blocked for it.
    let repo = workspace("esc-denied", "", &[("T1", &[])]);
    let path = repo.join("prism.config.toml");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        text.replace(
            "denied = []",
            "denied = [\"claude-sonnet\", \"claude-opus\"]",
        ),
    )
    .unwrap();
    run_git(&repo, &["commit", "-q", "-am", "deny"]);
    let reg = registry(0);
    let gate = Gate::new(2, OWN_FAILURE);
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    assert_eq!(
        state.tickets["T1"].status,
        TicketStatus::Verified,
        "{:#?}",
        state.events
    );
    assert!(state.tickets["T1"].promotion.is_none());
    assert!(models_of(&reg, "T1", "implement")
        .iter()
        .all(|m| m == "claude-haiku"));
}
