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

/// Run until the promotion card of `ticket`, approve it, and run on.
fn run_approving(
    repo: &Path,
    reg: &FakeRegistry,
    gate: &Gate,
    ticket: &str,
) -> prism_core::RunState {
    let state = run_orchestrator_with_registry(repo, &opts(1), reg, gate).unwrap();
    let ts = &state.tickets[ticket];
    assert_eq!(ts.status, TicketStatus::Blocked, "{:#?}", state.events);
    assert_eq!(ts.escalation.as_ref().unwrap().kind, "promotion");
    assert!(ts.promotion.is_none() && ts.pending_promotion.is_some());
    prism_core::resolve_ticket_escalation(repo, ticket, "approve", None, None).unwrap();
    run_orchestrator_with_registry(repo, &opts(1), reg, gate).unwrap()
}

#[test]
fn the_agent_reporting_the_same_gate_failure_twice_on_haiku_promotes_to_sonnet_once_approved() {
    let repo = workspace("esc-promote", "", &[("T1", &[])]);
    let reg = registry(0);
    let gate = Gate::new(2, OWN_FAILURE);
    let state = run_approving(&repo, &reg, &gate, "T1");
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
    let state = run_approving(&repo, &reg, &gate, "T1");
    assert_eq!(state.tickets["T1"].status, TicketStatus::Verified);
    assert_eq!(state.tickets["T2"].status, TicketStatus::Verified);
    assert!(state.tickets["T1"].promotion.is_some());
    assert!(state.tickets["T2"].promotion.is_none());
    assert_eq!(models_of(&reg, "T2", "implement"), vec!["claude-haiku"]);
    assert_eq!(models_of(&reg, "T2", "perform_qa"), vec!["claude-haiku"]);
}

#[test]
fn a_missing_same_failure_report_never_promotes_however_often_the_gate_fails() {
    // A bound above the failures, so the anti-spiral card does not stop the ticket first.
    let repo = workspace("esc-never", "max_qa_rounds = 5", &[("T1", &[])]);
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
fn a_promotion_card_weighs_the_estimate_against_the_rest_of_the_run_cap() {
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
    assert_eq!(ticket.escalation.as_ref().unwrap().kind, "promotion");
    assert!(ticket.promotion.is_none());
    assert!(
        models_of(&reg, "T1", "implement")
            .iter()
            .all(|m| m == "claude-haiku"),
        "nothing ran on Sonnet"
    );
    let reason = &ticket.escalation.as_ref().unwrap().reason;
    assert!(reason.contains("Promote T1 to claude-sonnet?"), "{reason}");
    // Three Haiku passes at $0.10 so far, at three times the price.
    assert!(reason.contains("estimated at $0.90"), "{reason}");
    assert!(reason.contains("spending cap"), "{reason}");
    assert!(reason.contains("raise the cap"), "{reason}");
    assert!(
        promotions(&repo).is_empty(),
        "no promotion record without a promotion"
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

// ---------------------------------------------------------------------------------------------
// A person approves promotions; the anti-spiral bound; agent logs
// ---------------------------------------------------------------------------------------------

#[test]
fn a_trigger_raises_a_card_and_switches_no_model_until_a_person_answers() {
    let repo = workspace("esc-card", "", &[("T1", &[]), ("T2", &[])]);
    let reg = registry(0);
    let gate = Gate::new(2, OWN_FAILURE);
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    let ts = &state.tickets["T1"];
    assert_eq!(ts.status, TicketStatus::Blocked);
    let esc = ts.escalation.as_ref().unwrap();
    assert_eq!(esc.kind, "promotion");
    assert!(
        esc.reason.contains("Promote T1 to claude-sonnet?")
            && esc
                .reason
                .contains("the agent reports the same failure as last time")
            && esc.reason.contains("(no spending cap)"),
        "{}",
        esc.reason
    );
    let pending = ts.pending_promotion.as_ref().unwrap();
    assert_eq!(pending.to_pair.model, "claude-sonnet");
    assert!(ts.promotion.is_none());
    assert!(
        reg.get("claude")
            .dispatches()
            .iter()
            .all(|c| c.model == "claude-haiku"),
        "nothing ran on the stronger model"
    );
    assert!(promotions(&repo).is_empty());
    // The other ticket carried on while the card waited.
    assert_eq!(state.tickets["T2"].status, TicketStatus::Verified);
}

#[test]
fn an_approved_promotion_whose_model_is_gone_by_the_next_dispatch_says_so_and_takes_the_decline_path(
) {
    let repo = workspace("esc-gone", "", &[("T1", &[])]);
    let reg = registry(0);
    let gate = Gate::new(2, OWN_FAILURE);
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    assert_eq!(
        state.tickets["T1"].escalation.as_ref().unwrap().kind,
        "promotion"
    );
    prism_core::resolve_ticket_escalation(&repo, "T1", "approve", None, None).unwrap();
    // Between the approval and the next dispatch, Sonnet stops being usable.
    let path = repo.join("prism.config.toml");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        text.replace("denied = []", "denied = [\"claude-sonnet\"]"),
    )
    .unwrap();
    run_git(&repo, &["commit", "-q", "-am", "deny sonnet"]);

    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    let ts = &state.tickets["T1"];
    assert_eq!(ts.status, TicketStatus::Verified, "{:#?}", state.events);
    assert!(ts.promotion.is_none());
    assert_eq!(ts.declined_promotions, vec!["same_failure".to_string()]);
    assert_eq!(state.lineage_promotions.get("T1").copied().unwrap_or(0), 0);
    assert!(
        reg.get("claude")
            .dispatches()
            .iter()
            .all(|c| c.model == "claude-haiku"),
        "nothing ran on the model that is gone"
    );
    let board = read_board(&repo).unwrap();
    let note = board
        .iter()
        .find(|e| e.meta_str("outcome") == Some("promotion_unavailable"))
        .expect("a note says the promotion could not be carried out");
    assert!(
        note.body
            .contains("claude-sonnet is no longer available, so T1 continues on claude-haiku"),
        "{}",
        note.body
    );
    assert!(
        promotions(&repo).len() == 1,
        "the approval itself was recorded"
    );
}

#[test]
fn declining_a_promotion_takes_the_normal_path_and_the_trigger_does_not_ask_again() {
    let repo = workspace("esc-decline", "", &[("T1", &[])]);
    let reg = registry(0);
    let gate = Gate::new(2, OWN_FAILURE);
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    assert_eq!(
        state.tickets["T1"].escalation.as_ref().unwrap().kind,
        "promotion"
    );
    prism_core::resolve_ticket_escalation(&repo, "T1", "decline", None, None).unwrap();
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    let ts = &state.tickets["T1"];
    assert_eq!(ts.status, TicketStatus::Verified, "{:#?}", state.events);
    assert!(ts.promotion.is_none() && ts.pending_promotion.is_none());
    assert_eq!(ts.declined_promotions, vec!["same_failure".to_string()]);
    assert!(models_of(&reg, "T1", "implement")
        .iter()
        .all(|m| m == "claude-haiku"));
    assert!(!state.lineage_promotions.contains_key("T1"));
    let board = read_board(&repo).unwrap();
    assert!(
        board
            .iter()
            .any(|e| e.meta_str("outcome") == Some("promotion_declined")),
        "{board:#?}"
    );
}

#[test]
fn a_step_failing_as_often_in_a_row_as_the_round_limit_stops_with_a_card_whatever_the_agent_says() {
    // The agent never reports the same failure, so no promotion is ever asked for.
    let repo = workspace("esc-spiral", "", &[("T1", &[])]);
    let reg = registry_reporting(0, false);
    let gate = Gate::new(5, OWN_FAILURE);
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    let ts = &state.tickets["T1"];
    assert_eq!(ts.status, TicketStatus::Blocked, "{:#?}", state.events);
    let esc = ts.escalation.as_ref().unwrap();
    assert_eq!(esc.kind, "spiral");
    // The default limit is three rounds: one line per failure, with its gate and exit code.
    for round in 1..=3 {
        assert!(
            esc.reason
                .contains(&format!("- Round {round}: `gate-cmd`, exit code 1")),
            "{}",
            esc.reason
        );
    }
    assert!(esc.reason.contains("'Gate' failed 3 times in a row"));
    assert_eq!(ts.failure_streak("gate").len(), 3);
    assert_eq!(models_of(&reg, "T1", "implement").len(), 3);
    // Not the planner's: only a person answers it.
    assert!(!prism_core::PLANNER_RESOLVABLE_KINDS.contains(&"spiral"));

    // Retry: a person answered, so the count starts again; the gate fails twice more and passes.
    prism_core::resolve_ticket_escalation(&repo, "T1", "Look at the parser first.", None, None)
        .unwrap();
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    assert_eq!(
        state.tickets["T1"].status,
        TicketStatus::Verified,
        "{:#?}",
        state.events
    );
}

#[test]
fn stop_on_a_spiral_card_hands_the_ticket_to_the_person() {
    let repo = workspace("esc-spiral-stop", "", &[("T1", &[])]);
    let reg = registry_reporting(0, false);
    let gate = Gate::new(9, OWN_FAILURE);
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    assert_eq!(
        state.tickets["T1"].escalation.as_ref().unwrap().kind,
        "spiral"
    );
    prism_core::resolve_ticket_escalation(&repo, "T1", "stop", None, None).unwrap();
    let dag: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(repo.join(".prism/tickets-dag.json")).unwrap())
            .unwrap();
    assert_eq!(dag["tickets"][0]["assignee"], "human");
    let dispatched = reg.get("claude").dispatches().len();
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    assert_eq!(state.tickets["T1"].status, TicketStatus::AwaitingHuman);
    assert_eq!(
        reg.get("claude").dispatches().len(),
        dispatched,
        "no agent works on it any more"
    );
}

#[test]
fn every_dispatch_saves_the_agent_output_and_status_lists_the_runs_with_their_logs() {
    let repo = workspace("esc-logs", "", &[("T1", &[])]);
    let reg = registry_reporting(0, false);
    let gate = Gate::new(1, OWN_FAILURE);
    let state = run_orchestrator_with_registry(&repo, &opts(1), &reg, &gate).unwrap();
    let ts = &state.tickets["T1"];
    assert_eq!(ts.status, TicketStatus::Verified, "{:#?}", state.events);
    let steps: Vec<(&str, u32, &str)> = ts
        .runs
        .iter()
        .map(|r| (r.state_id.as_str(), r.round, r.result.as_str()))
        .collect();
    assert_eq!(
        steps,
        vec![
            ("implement", 1, "advance"),
            ("gate", 1, "failed"),
            ("implement", 2, "advance"),
            ("gate", 2, "passed"),
            ("perform_qa", 1, "advance"),
        ]
    );
    assert!(ts.runs[1].failed && !ts.runs[3].failed);
    for run in ts.runs.iter().filter(|r| r.model != "commands") {
        assert_eq!(run.model, "claude-haiku");
        let log = run.log.as_deref().expect("every agent run has a log");
        assert_eq!(
            log,
            format!(
                ".prism/state/logs/T1/{}-{}-agent.log",
                run.state_id, run.round
            )
        );
        assert!(
            fs::read_to_string(repo.join(log))
                .unwrap()
                .contains("\"signal\""),
            "{log}"
        );
    }
    let status = prism_core::cli::run_cli(["status", "T1"], &repo).unwrap();
    assert!(status.contains("Runs of T1:"), "{status}");
    assert!(
        status.contains(
            "  - implement round 2 on claude-haiku: advance; log: .prism/state/logs/T1/implement-2-agent.log"
        ),
        "{status}"
    );
    assert!(
        status.contains(
            "  - gate round 1 on commands: failed: `gate-cmd` (exit 1); log: (none saved)"
        ),
        "{status}"
    );
}
