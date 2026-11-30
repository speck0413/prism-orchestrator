//! Phase 4, part 2: state machines that are not locked to PRISM's own flow. Every flow here runs
//! end to end against fake agents and fake commands; each test asserts completion, the exact
//! sequence of states visited, failure routing and round limits.

mod phase4_support;

use phase4_support::*;
use prism_core::cli::run_cli;
use prism_core::{
    decide_ticket_gate, load_run_state, read_board, run_orchestrator,
    run_orchestrator_with_registry, submit_ticket, AgentSignal, BoardKind, ConfigValidationError,
    PrismConfig, RunState, RunStatus, RunnerError, StateDefinition, StepKind, TicketStatus,
};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

fn load_config(repo: &Path) -> PrismConfig {
    PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap()
}

fn assert_valid(repo: &Path) {
    if let Err(errors) = load_config(repo).validate(repo) {
        panic!("the flow must validate: {errors:?}");
    }
}

fn strs(items: &[String]) -> Vec<&str> {
    items.iter().map(String::as_str).collect()
}

fn escalation_kind(state: &RunState, ticket: &str) -> Option<String> {
    state.tickets[ticket]
        .escalation
        .as_ref()
        .filter(|e| !e.resolved)
        .map(|e| e.kind.clone())
}

/// No prompt of a custom flow may carry one of PRISM's own state names.
fn assert_no_prism_names(harness: &FakeHarness) {
    for call in harness.dispatches() {
        for name in [
            "make_it_red",
            "make_it_green",
            "perform_qa",
            "vision_e2e",
            "test_author",
            "milestone_e2e",
        ] {
            assert!(
                !call.prompt.contains(name),
                "prompt of '{}' mentions '{name}':\n{}",
                call.state,
                call.prompt
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// PRISM's own flows (regression)
// ---------------------------------------------------------------------------------------------

#[test]
fn prism_default_e2e_only_flow_is_unchanged() {
    let repo = init_workspace(
        "e2e-only",
        &Cfg {
            runner: "max_qa_rounds = 2",
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[]), ("T02", &[])],
        Some("m1"),
    );
    assert_valid(&repo);
    // The defaults derive from the legacy role names.
    let states = load_config(&repo).state_machines.implementation.states;
    assert!(states[0].is_rework_target() && states[0].is_resumable());
    assert!(states[1].is_merge_gate() && states[1].is_resumable());
    assert!(states[2].is_milestone_scope() && !states[2].is_resumable());
    assert!(states.iter().all(|s| s.step_kind() == StepKind::Agent));
    assert_eq!(states[1].effective_max_rounds(2), 2);
    assert_eq!(states[0].effective_max_rounds(2), 0);

    let qa_runs = AtomicUsize::new(0);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            let ticket = env_val(inv, "PRISM_TICKET_ID");
            if env_val(inv, "PRISM_STATE_ID") != "perform_qa" {
                return advance("done");
            }
            match ticket.as_str() {
                // T01: QA sends it back once, without naming a target.
                "T01" if qa_runs.fetch_add(1, Ordering::SeqCst) == 0 => regress("", "missing test"),
                // T02: QA never passes.
                "T02" => regress("implement", "still wrong"),
                _ => advance("approved"),
            }
        }),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();

    assert_eq!(
        strs(&visited(&state, "T01")),
        vec![
            "implement",
            "perform_qa",
            "implement",
            "perform_qa",
            "vision_e2e"
        ]
    );
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    assert_eq!(
        harness.states_for("T01"),
        vec!["implement", "perform_qa", "implement", "perform_qa"]
    );
    // Round limit of the legacy QA role: [runner].max_qa_rounds, escalating to the planner kind.
    assert_eq!(
        strs(&visited(&state, "T02")),
        vec![
            "implement",
            "perform_qa",
            "implement",
            "perform_qa",
            "implement"
        ]
    );
    assert_eq!(
        escalation_kind(&state, "T02").as_deref(),
        Some("rework_loop")
    );
    assert_eq!(state.tickets["T02"].qa_rounds, 2);
    assert_eq!(state.status, RunStatus::Blocked);
    // The milestone-scope state never ran per ticket, and (T02 being blocked) not at all.
    assert!(harness.dispatches().iter().all(|c| c.state != "vision_e2e"));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn prism_default_tdd_flow_is_unchanged() {
    let states = TDD_STATES.replace(
        "label = \"Make it red\"",
        "label = \"Make it red\"\nrequired_failing_commands = [\"run-tests\"]",
    );
    let repo = init_workspace(
        "tdd",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "make_it_red",
        &[("T01", &[])],
        Some("m1"),
    );
    assert_valid(&repo);
    let green_runs = AtomicUsize::new(0);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            // The implementer sends the ticket back to the test author once (no rework target
            // lies before it, so "one state back" applies, as before).
            if env_val(inv, "PRISM_STATE_ID") == "make_it_green"
                && green_runs.fetch_add(1, Ordering::SeqCst) == 0
            {
                return regress("", "the test asserts the wrong thing");
            }
            advance("done")
        }),
    );
    // The must-fail command fails (as required) every time.
    let commands = FakeCommands::new(Box::new(|cmd, _| i32::from(cmd == "run-tests")));
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(
        strs(&visited(&state, "T01")),
        vec![
            "make_it_red",
            "make_it_green",
            "make_it_red",
            "make_it_green",
            "perform_qa",
            "vision_e2e"
        ]
    );
    assert_eq!(commands.count("run-tests"), 2);
    assert_eq!(state.milestones_completed, vec!["m1".to_string()]);
    let milestone_calls: Vec<Call> = harness
        .dispatches()
        .into_iter()
        .filter(|c| c.milestone == "m1")
        .collect();
    assert_eq!(
        milestone_calls.len(),
        1,
        "the milestone state ran once, for the milestone"
    );
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// Stripe-shaped: implement -> lint -> ci -> fix_ci -> review
// ---------------------------------------------------------------------------------------------

const STRIPE_STATES: &str = r#"
[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement"
agent_spec = ".prism/agents/coder.md"

[[state_machines.implementation.states]]
id = "lint"
kind = "commands"
label = "Lint"
required_commands = ["lint"]
on_fail = "implement"

[[state_machines.implementation.states]]
id = "ci"
kind = "commands"
label = "CI"
required_commands = ["push", "ci"]
on_fail = "fix_ci"
max_rounds = 2
on_exhausted = "human"

[[state_machines.implementation.states]]
id = "fix_ci"
role = "ci_fixer"
label = "Fix CI"
agent_spec = ".prism/agents/ci-fixer.md"

[[state_machines.implementation.states]]
id = "review"
kind = "human_gate"
label = "Human review"
on_fail = "implement"
"#;

#[test]
fn stripe_shaped_flow_runs_commands_steps_repairs_ci_once_and_ends_at_a_human_review() {
    let repo = init_workspace(
        "stripe-ok",
        &Cfg {
            states: STRIPE_STATES,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    assert_valid(&repo);
    let harness = FakeHarness::always_advance("opencode");
    // Lint fails the first time, CI fails the first time; both pass afterwards.
    let commands = FakeCommands::new(Box::new(|cmd, seen| match cmd {
        "lint" | "ci" if seen == 0 => 1,
        _ => 0,
    }));

    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(
        strs(&visited(&state, "T01")),
        vec![
            "implement", "lint", "implement", "lint", "ci", "fix_ci", "ci", "review"
        ],
        "lint failure returns to implement; CI failure goes to the repair step and back; a passing CI skips the repair step"
    );
    // Only the two agent steps were ever dispatched; commands steps and the gate have no agent.
    assert_eq!(
        harness.states_for("T01"),
        vec!["implement", "implement", "fix_ci"]
    );
    assert_eq!(
        commands.log(),
        vec!["lint", "lint", "push", "ci", "push", "ci"]
    );
    // The failing output reached the step the failure was routed to.
    let calls = harness.dispatches();
    assert!(
        calls[1].prompt.contains("`lint` failed"),
        "{}",
        calls[1].prompt
    );
    assert!(calls[2].prompt.contains("required command `ci` failed"));
    assert_eq!(calls[2].role, "ci_fixer");
    assert_no_prism_names(&harness);

    // Parked at the human gate: waiting on a person, neither blocked nor done.
    assert_eq!(state.status, RunStatus::Paused);
    let t01 = &state.tickets["T01"];
    assert_eq!(t01.status, TicketStatus::AwaitingHuman);
    assert_eq!(t01.awaiting_approval.as_deref(), Some("review"));
    assert!(t01.escalation.is_none());
    let board = read_board(&repo).unwrap();
    let ask = board
        .iter()
        .find(|e| e.meta_str("outcome") == Some("awaiting_approval"))
        .expect("the board says what to approve");
    assert!(ask.body.contains("'Human review'") && ask.body.contains("prism ticket approve T01"));
    assert!(state
        .events
        .iter()
        .any(|e| e.message.contains("waiting for your approval on T01")));
    // `ticket submit` is for human-assigned work, not for approvals.
    assert!(matches!(
        submit_ticket(&repo, "T01", "done"),
        Err(RunnerError::TicketAction(msg)) if msg.contains("prism ticket approve")
    ));

    // Approval through the CLI advances it; the gate is the last state, so the slice merges.
    let out = run_cli(["ticket", "approve", "T01", "--note", "ship it"], &repo).unwrap();
    assert!(out.contains("approved"), "{out}");
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    assert!(state.tickets["T01"].awaiting_approval.is_none());
    assert_eq!(
        harness.dispatches().len(),
        3,
        "approval dispatches no agent"
    );
    let board = read_board(&repo).unwrap();
    assert!(board.iter().any(|e| e.kind == BoardKind::Decision
        && e.author_role == "human"
        && e.body.contains("approved 'Human review': ship it")));
    assert!(board.iter().any(|e| e.kind == BoardKind::Handoff));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn stripe_shaped_flow_stops_for_a_human_after_two_failed_ci_rounds_instead_of_looping() {
    let repo = init_workspace(
        "stripe-ci-red",
        &Cfg {
            states: STRIPE_STATES,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::always_advance("opencode");
    // CI is red no matter what.
    let commands = FakeCommands::new(Box::new(|cmd, _| i32::from(cmd == "ci")));
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();

    assert_eq!(
        strs(&visited(&state, "T01")),
        vec!["implement", "lint", "ci", "fix_ci", "ci", "fix_ci"]
    );
    assert_eq!(commands.count("ci"), 2, "at most two CI rounds");
    assert_eq!(
        harness.states_for("T01"),
        vec!["implement", "fix_ci"],
        "the second CI failure is not followed by another fix attempt"
    );
    let t01 = &state.tickets["T01"];
    assert_eq!(t01.status, TicketStatus::Blocked);
    assert_eq!(t01.fail_rounds["ci"], 2);
    let esc = t01.escalation.as_ref().unwrap();
    assert_eq!(
        esc.kind, "rounds_exhausted",
        "on_exhausted = human: a kind the autonomous planner does not take"
    );
    assert!(!prism_core::PLANNER_RESOLVABLE_KINDS.contains(&esc.kind.as_str()));
    assert!(
        esc.reason.contains("'CI' failed 2 time(s)"),
        "{}",
        esc.reason
    );
    assert_eq!(state.status, RunStatus::Blocked);
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// Planner / generator / evaluator
// ---------------------------------------------------------------------------------------------

const PGE_STATES: &str = r#"
[[state_machines.implementation.states]]
id = "sprint_contract"
role = "sprint_planner"
label = "Sprint contract"
agent_spec = ".prism/agents/sprint-planner.md"

[[state_machines.implementation.states]]
id = "generate"
role = "generator"
label = "Generate"
agent_spec = ".prism/agents/generator.md"
rework_target = true
resumable = true

[[state_machines.implementation.states]]
id = "evaluate"
role = "evaluator"
label = "Evaluate"
agent_spec = ".prism/agents/evaluator.md"
merge_gate = true
max_rounds = 3
required_commands = ["grade"]
"#;

#[test]
fn planner_generator_evaluator_flow_returns_evaluator_failures_to_the_generator() {
    let repo = init_workspace(
        "pge",
        &Cfg {
            states: PGE_STATES,
            ..Cfg::default()
        },
        "sprint_contract",
        &[("T01", &[]), ("T02", &["T01"])],
        None,
    );
    assert_valid(&repo);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|inv, index| {
            let ticket = env_val(inv, "PRISM_TICKET_ID");
            if env_val(inv, "PRISM_STATE_ID") != "evaluate" {
                return advance("done");
            }
            match (ticket.as_str(), index) {
                // T01: the evaluator fails it twice (once with a bogus target), then passes.
                ("T01", 2) => regress("", "criterion 2 is not met"),
                ("T01", 4) => regress("perform_qa", "criterion 3 is not met"),
                ("T01", _) => advance("all criteria met"),
                // T02: the evaluator never passes it.
                _ => regress("generate", "no"),
            }
        }),
    );
    let commands = FakeCommands::all_pass();
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();

    assert_eq!(
        strs(&visited(&state, "T01")),
        vec![
            "sprint_contract",
            "generate",
            "evaluate",
            "generate",
            "evaluate",
            "generate",
            "evaluate"
        ],
        "evaluator failures return to the generator, never to the sprint contract"
    );
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    // The evaluator is a ticket-scope agent with its own role: it was dispatched under that
    // role, its prompt offers the generator as the place to send work back to, and passing it
    // (the merge gate: its `grade` command once on advance, once as the merge gate) merged.
    let evaluator_calls: Vec<Call> = harness
        .dispatches()
        .into_iter()
        .filter(|c| c.ticket == "T01" && c.state == "evaluate")
        .collect();
    assert_eq!(evaluator_calls.len(), 3);
    assert!(evaluator_calls.iter().all(|c| c.role == "evaluator"));
    assert!(evaluator_calls[0]
        .prompt
        .contains("\"target_state\": \"generate\""));
    assert!(evaluator_calls[0].prompt.contains("role evaluator"));
    assert!(evaluator_calls[0]
        .prompt
        .contains("Valid signals for this step: `advance`, `regress`, `escalate_to_planning`"));
    let contract = &harness.dispatches()[0];
    assert!(
        contract.prompt.contains("there is nothing to `regress` to")
            && !contract.prompt.contains("\"signal\": \"regress\""),
        "the first step is told it cannot regress"
    );
    assert_no_prism_names(&harness);
    assert_eq!(state.usage_by_role["evaluator"].dispatches, 6);
    assert_eq!(state.usage_by_role["generator"].dispatches, 6);
    assert!(!state.usage_by_role.contains_key("qa"));
    let board = read_board(&repo).unwrap();
    let reviews: Vec<&str> = board
        .iter()
        .filter(|e| e.subject == "T01" && e.kind == BoardKind::Review)
        .map(|e| e.meta_str("outcome").unwrap())
        .collect();
    assert_eq!(
        reviews,
        vec!["changes_requested", "changes_requested", "approved"]
    );
    let handoff = board
        .iter()
        .find(|e| e.subject == "T01" && e.kind == BoardKind::Handoff)
        .unwrap();
    assert_eq!(handoff.author_role, "generator");

    // T02: the evaluator's own round limit (3) escalates to the planner kind by default.
    assert_eq!(state.tickets["T02"].fail_rounds["evaluate"], 3);
    assert_eq!(
        escalation_kind(&state, "T02").as_deref(),
        Some("rework_loop")
    );
    assert_eq!(
        harness
            .states_for("T02")
            .iter()
            .filter(|s| *s == "evaluate")
            .count(),
        3,
        "three evaluator rounds, then no fourth"
    );
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// Spec-driven with a human approval between phases
// ---------------------------------------------------------------------------------------------

const SPEC_STATES: &str = r#"
[[state_machines.implementation.states]]
id = "write_spec"
role = "spec_writer"
label = "Write the spec"
agent_spec = ".prism/agents/spec-writer.md"

[[state_machines.implementation.states]]
id = "approve_spec"
kind = "human_gate"
label = "Approve the spec"
on_fail = "write_spec"

[[state_machines.implementation.states]]
id = "build"
role = "builder"
label = "Build"
agent_spec = ".prism/agents/builder.md"
rework_target = true

[[state_machines.implementation.states]]
id = "verify"
kind = "commands"
label = "Verify"
required_commands = ["verify"]
merge_gate = true
"#;

#[test]
fn spec_flow_waits_at_the_human_gate_and_moves_on_approval_or_back_on_rejection() {
    let repo = init_workspace(
        "spec",
        &Cfg {
            states: SPEC_STATES,
            ..Cfg::default()
        },
        "write_spec",
        &[("T01", &[]), ("T02", &[])],
        None,
    );
    assert_valid(&repo);
    let harness = FakeHarness::always_advance("opencode");
    let commands = FakeCommands::all_pass();

    // Run 1: both specs are written, both tickets park at the gate; nothing is built.
    let state = run_orchestrator(&repo, &opts(2), &harness, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Paused);
    for id in ["T01", "T02"] {
        assert_eq!(
            strs(&visited(&state, id)),
            vec!["write_spec", "approve_spec"]
        );
        assert_eq!(state.tickets[id].status, TicketStatus::AwaitingHuman);
        assert_eq!(
            state.tickets[id].awaiting_approval.as_deref(),
            Some("approve_spec")
        );
    }
    assert_eq!(harness.dispatches().len(), 2);
    assert_eq!(commands.count("verify"), 0);

    // A run that has nothing new to do leaves the parked tickets alone.
    let state = run_orchestrator(&repo, &opts(2), &harness, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Paused);
    assert_eq!(harness.dispatches().len(), 2);

    // The API validates what it is given.
    assert!(matches!(
        decide_ticket_gate(&repo, "T01", false, "  "),
        Err(RunnerError::TicketAction(msg)) if msg.contains("needs a note")
    ));
    assert!(matches!(
        decide_ticket_gate(&repo, "nope", true, ""),
        Err(RunnerError::UnknownTicket(_))
    ));
    assert!(
        run_cli(["ticket", "reject", "T02"], &repo).is_err(),
        "reject needs --note"
    );

    // T01 is approved through the API; T02 is rejected with a note.
    assert!(decide_ticket_gate(&repo, "T01", true, "").unwrap());
    assert!(decide_ticket_gate(&repo, "T02", false, "cover the offline case").unwrap());
    // A decision is taken once.
    assert!(matches!(
        decide_ticket_gate(&repo, "T01", true, ""),
        Err(RunnerError::TicketAction(msg)) if msg.contains("not waiting for approval")
    ));
    let persisted = load_run_state(&repo).unwrap().unwrap();
    assert_eq!(persisted.tickets["T01"].status, TicketStatus::InProgress);

    // Run 2: T01 is built, verified by the commands step (the merge gate) and merged. T02 went
    // back to the spec writer with the note and is parked at the gate again.
    let state = run_orchestrator(&repo, &opts(2), &harness, &commands).unwrap();
    assert_eq!(
        strs(&visited(&state, "T01")),
        vec!["write_spec", "approve_spec", "build", "verify"]
    );
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    assert_eq!(
        strs(&visited(&state, "T02")),
        vec!["write_spec", "approve_spec", "write_spec", "approve_spec"]
    );
    assert_eq!(state.tickets["T02"].status, TicketStatus::AwaitingHuman);
    assert_eq!(state.tickets["T02"].fail_rounds["approve_spec"], 1);
    let rewrite = harness
        .dispatches()
        .into_iter()
        .filter(|c| c.ticket == "T02" && c.state == "write_spec")
        .nth(1)
        .expect("the spec writer was dispatched again for T02");
    assert!(
        rewrite.prompt.contains("cover the offline case")
            && rewrite.prompt.contains("rejected by a human"),
        "the rejection note reaches the earlier step:\n{}",
        rewrite.prompt
    );
    // The commands step is the merge gate: once as the step, once on the merged result.
    assert_eq!(commands.count("verify"), 2);
    assert_eq!(state.status, RunStatus::Paused);
    let board = read_board(&repo).unwrap();
    assert!(board.iter().any(|e| e.subject == "T02"
        && e.kind == BoardKind::Decision
        && e.meta_str("outcome") == Some("rejected")
        && e.body.contains("cover the offline case")));

    // Run 3: approving T02 finishes the project.
    assert!(decide_ticket_gate(&repo, "T02", true, "good now").unwrap());
    let state = run_orchestrator(&repo, &opts(2), &harness, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(
        strs(&visited(&state, "T02")),
        vec![
            "write_spec",
            "approve_spec",
            "write_spec",
            "approve_spec",
            "build",
            "verify"
        ]
    );
    assert_no_prism_names(&harness);
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// A deliberately odd flow
// ---------------------------------------------------------------------------------------------

const ODD_STATES: &str = r#"
[[state_machines.implementation.states]]
id = "warm_up"
kind = "commands"
label = "Warm up the toolchain"
required_commands = ["bootstrap"]

[[state_machines.implementation.states]]
id = "carve"
role = "sculptor"
label = "Carve"
agent_spec = ".prism/agents/sculptor.md"
rework_target = true

[[state_machines.implementation.states]]
id = "inspect"
role = "inspector"
label = "Inspect"
agent_spec = ".prism/agents/inspector.md"
max_rounds = 5
"#;

const ODD_ROLES: &str = r#"
[roles.sculptor]
harness = "claude"
model = "chisel"

[roles.inspector]
harness = "pi"
model = "loupe"
"#;

#[test]
fn odd_custom_flow_depends_on_none_of_prisms_names() {
    let repo = init_workspace(
        "odd",
        &Cfg {
            // The active harness is never used: both agent steps name their own pair.
            harness: "active = \"codex\"",
            extra: ODD_ROLES,
            states: ODD_STATES,
            ..Cfg::default()
        },
        "warm_up",
        &[("T01", &[]), ("T02", &["T01"])],
        None,
    );
    assert_valid(&repo);
    let inspections = AtomicUsize::new(0);
    let registry = FakeRegistry::default()
        .with(FakeHarness::always_advance("claude"))
        .with(FakeHarness::new(
            "pi",
            Box::new(move |_, _| {
                // The first inspection of all sends the work back.
                if inspections.fetch_add(1, Ordering::SeqCst) == 0 {
                    regress("", "rough edges")
                } else {
                    advance("smooth")
                }
            }),
        ));
    let commands = FakeCommands::all_pass();
    let state = run_orchestrator_with_registry(&repo, &opts(1), &registry, &commands).unwrap();

    assert_eq!(
        state.status,
        RunStatus::Completed,
        "no milestone step, no milestones"
    );
    assert_eq!(
        strs(&visited(&state, "T01")),
        vec!["warm_up", "carve", "inspect", "carve", "inspect"]
    );
    assert_eq!(
        strs(&visited(&state, "T02")),
        vec!["warm_up", "carve", "inspect"]
    );
    for id in ["T01", "T02"] {
        assert_eq!(state.tickets[id].status, TicketStatus::Verified);
    }
    // The commands-only first step ran once per ticket and dispatched no agent.
    assert_eq!(commands.count("bootstrap"), 2);
    // Two agent steps, two different harness + model pairs, in one run.
    let claude = registry.get("claude").dispatches();
    let pi = registry.get("pi").dispatches();
    assert!(claude
        .iter()
        .all(|c| c.state == "carve" && c.model == "chisel" && c.role == "sculptor"));
    assert!(pi
        .iter()
        .all(|c| c.state == "inspect" && c.model == "loupe" && c.role == "inspector"));
    assert_eq!((claude.len(), pi.len()), (3, 3));
    assert_eq!(state.usage_by_harness["claude"].dispatches, 3);
    assert_eq!(state.usage_by_harness["pi"].dispatches, 3);
    let mut roles: Vec<&String> = state.usage_by_role.keys().collect();
    roles.sort();
    assert_eq!(roles, vec!["inspector", "sculptor"]);
    assert_no_prism_names(registry.get("claude"));
    assert_no_prism_names(registry.get("pi"));
    // The last per-ticket state finishing is what merged the slices.
    let board = read_board(&repo).unwrap();
    assert_eq!(
        board
            .iter()
            .filter(|e| e.kind == BoardKind::Handoff)
            .count(),
        2
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_failing_first_commands_step_blocks_for_the_planner_instead_of_looping() {
    let repo = init_workspace(
        "odd-red",
        &Cfg {
            harness: "active = \"codex\"",
            extra: ODD_ROLES,
            states: ODD_STATES,
            ..Cfg::default()
        },
        "warm_up",
        &[("T01", &[])],
        None,
    );
    let registry = FakeRegistry::default()
        .with(FakeHarness::always_advance("claude"))
        .with(FakeHarness::always_advance("pi"));
    let commands = FakeCommands::new(Box::new(|_, _| 7));
    let state = run_orchestrator_with_registry(&repo, &opts(1), &registry, &commands).unwrap();
    assert_eq!(commands.count("bootstrap"), 1);
    assert_eq!(state.tickets["T01"].status, TicketStatus::Blocked);
    assert_eq!(
        escalation_kind(&state, "T01").as_deref(),
        Some("required_command_failed")
    );
    assert!(registry.get("claude").dispatches().is_empty());
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// Validation: exactly what the runner needs
// ---------------------------------------------------------------------------------------------

fn state(toml_body: &str) -> StateDefinition {
    toml::from_str(toml_body).expect("state definition")
}

#[test]
fn step_kinds_and_capabilities_default_from_legacy_names_and_can_be_set_freely() {
    // Legacy: an agent spec means an agent; none means a human gate.
    let agent = state("id = \"x\"\nlabel = \"X\"\nagent_spec = \"a.md\"");
    assert_eq!(agent.step_kind(), StepKind::Agent);
    let gate = state("id = \"x\"\nlabel = \"X\"");
    assert_eq!(gate.step_kind(), StepKind::HumanGate);
    let commands =
        state("id = \"x\"\nlabel = \"X\"\nkind = \"commands\"\nrequired_commands = [\"c\"]");
    assert_eq!(commands.step_kind(), StepKind::Commands);

    // Any string is a role; the four legacy names keep their meaning, by name or by legacy ID.
    let custom = state("id = \"x\"\nlabel = \"X\"\nrole = \"evaluator\"");
    assert_eq!(custom.role_key(), "evaluator");
    assert!(!custom.is_rework_target() && !custom.is_merge_gate() && !custom.is_resumable());
    assert!(!custom.is_milestone_scope());
    assert_eq!(custom.effective_max_rounds(3), 0);
    let legacy = state("id = \"perform_qa\"\nlabel = \"QA\"");
    assert_eq!(legacy.role_key(), "qa");
    assert!(legacy.is_merge_gate() && legacy.is_resumable());
    assert_eq!(legacy.effective_max_rounds(3), 3);
    // Flags override the defaults in both directions.
    let flagged = state(
        "id = \"x\"\nlabel = \"X\"\nrole = \"qa\"\nmerge_gate = false\nresumable = false\nmax_rounds = 7\nscope = \"milestone\"\nrework_target = true\non_exhausted = \"human\"",
    );
    assert!(!flagged.is_merge_gate() && !flagged.is_resumable());
    assert!(flagged.is_milestone_scope() && flagged.is_rework_target());
    assert_eq!(flagged.effective_max_rounds(3), 7);
    assert_eq!(
        flagged.effective_on_exhausted(),
        prism_core::OnExhausted::Human
    );
    // The new keys are optional: a state written by an older PRISM round-trips unchanged.
    let old = "id = \"make_it_green\"\nlabel = \"Make it green\"\nagent_spec = \"a.md\"\nrequired_commands = []\n";
    assert_eq!(toml::to_string(&state(old)).unwrap(), old);
    // An empty role is refused, not silently ignored.
    assert!(toml::from_str::<StateDefinition>("id = \"x\"\nlabel = \"X\"\nrole = \"\"").is_err());
}

#[test]
fn validation_checks_exactly_what_the_runner_needs() {
    let repo = init_workspace(
        "validation",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    let errors_for = |states: &str| -> Vec<ConfigValidationError> {
        fs::write(
            repo.join("prism.config.toml"),
            config_text(&Cfg {
                states,
                ..Cfg::default()
            }),
        )
        .unwrap();
        load_config(&repo).validate(&repo).err().unwrap_or_default()
    };
    let agent = |id: &str, extra: &str| {
        format!(
            "\n[[state_machines.implementation.states]]\nid = \"{id}\"\nlabel = \"{id}\"\nagent_spec = \".prism/agents/implementer.md\"\n{extra}\n"
        )
    };

    // Renamed roles are fine as long as something is the rework target.
    assert!(errors_for(&agent("a", "role = \"maker\"\nrework_target = true")).is_empty());
    // No rework target anywhere: merge conflicts would have nowhere to go.
    let errors = errors_for(&agent("a", "role = \"maker\""));
    assert!(
        errors.contains(&ConfigValidationError::MissingImplementRole {
            machine: "implementation".into()
        })
    );
    // Only human gates: no ticket could ever be worked on.
    let errors = errors_for(
        "\n[[state_machines.implementation.states]]\nid = \"g\"\nlabel = \"G\"\nrework_target = true\n",
    );
    assert!(errors.contains(&ConfigValidationError::NoWorkStep {
        machine: "implementation".into()
    }));
    // The milestone-scope state is a tail: at most one, last.
    let errors = errors_for(&format!(
        "{}{}",
        agent("m", "scope = \"milestone\""),
        agent("a", "rework_target = true")
    ));
    assert!(
        errors.contains(&ConfigValidationError::MisplacedMilestoneState {
            machine: "implementation".into(),
            state_id: "m".into()
        })
    );
    // on_fail must name another ticket-scope state of the machine.
    for (target, problem) in [
        ("nowhere", "not a state"),
        ("b", "the state itself"),
        ("m", "milestone-scope"),
    ] {
        let errors = errors_for(&format!(
            "{}{}{}",
            agent("a", "rework_target = true"),
            agent("b", &format!("on_fail = \"{target}\"")),
            agent("m", "scope = \"milestone\"")
        ));
        assert!(
            errors.iter().any(|e| matches!(
                e,
                ConfigValidationError::InvalidOnFail { state_id, problem: p, .. }
                    if state_id == "b" && p.contains(problem)
            )),
            "{target}: {errors:?}"
        );
    }
    // A commands step needs commands.
    let errors = errors_for(&format!(
        "{}\n[[state_machines.implementation.states]]\nid = \"c\"\nlabel = \"C\"\nkind = \"commands\"\n",
        agent("a", "rework_target = true")
    ));
    assert!(errors.contains(&ConfigValidationError::EmptyCommandsStep {
        machine: "implementation".into(),
        state_id: "c".into()
    }));
    // An on_fail target later in the list (a repair step) is allowed.
    assert!(errors_for(STRIPE_STATES)
        .iter()
        .all(|e| matches!(e, ConfigValidationError::MissingAgentSpec { .. })));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn signals_reported_by_agents_still_parse_with_free_form_roles() {
    // The signal contract itself is unchanged by free-form roles.
    let signal: AgentSignal =
        serde_json::from_str(r#"{"signal":"regress","target_state":"generate","reason":"r"}"#)
            .unwrap();
    assert_eq!(signal.kind(), "regress");
}

// ---------------------------------------------------------------------------------------------
// Gate decisions while a run is active go through the inbox
// ---------------------------------------------------------------------------------------------

#[test]
fn a_gate_decision_made_during_a_run_is_applied_by_that_run() {
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let repo = init_workspace(
        "gate-inbox",
        &Cfg {
            states: SPEC_STATES,
            ..Cfg::default()
        },
        "write_spec",
        &[("T01", &[]), ("T02", &[])],
        None,
    );
    // T02's spec writer keeps working until the test lets it finish.
    let release = Arc::new(AtomicBool::new(false));
    let release_in_script = release.clone();
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_TICKET_ID") == "T02"
                && env_val(inv, "PRISM_STATE_ID") == "write_spec"
            {
                let deadline = Instant::now() + Duration::from_secs(20);
                while !release_in_script.load(Ordering::SeqCst) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            advance("done")
        }),
    );
    let commands = FakeCommands::all_pass();
    let state = std::thread::scope(|scope| {
        let run = scope.spawn(|| run_orchestrator(&repo, &opts(2), &harness, &commands));
        let deadline = Instant::now() + Duration::from_secs(20);
        while !load_run_state(&repo)
            .ok()
            .flatten()
            .is_some_and(|s| s.tickets["T01"].awaiting_approval.is_some())
        {
            assert!(Instant::now() < deadline, "T01 never reached the gate");
            std::thread::sleep(Duration::from_millis(20));
        }
        // The run is active: the decision is queued, not written by this process.
        let applied = decide_ticket_gate(&repo, "T01", true, "go").unwrap();
        assert!(!applied, "an active run applies the decision itself");
        // So is a decision nobody can act on; the run reports the refusal on the ticket.
        assert!(!decide_ticket_gate(&repo, "T02", true, "").unwrap());
        release.store(true, Ordering::SeqCst);
        run.join().unwrap().unwrap()
    });

    // The same run carried T01 through to the merge.
    assert_eq!(
        strs(&visited(&state, "T01")),
        vec!["write_spec", "approve_spec", "build", "verify"]
    );
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    assert_eq!(state.tickets["T02"].status, TicketStatus::AwaitingHuman);
    assert_eq!(state.status, RunStatus::Paused);
    let board = read_board(&repo).unwrap();
    assert!(
        board.iter().any(|e| e.subject == "T02"
            && e.meta_str("outcome") == Some("rejected")
            && e.body.contains("Rejected approval for T02")),
        "a decision the run could not apply is reported on the ticket's thread"
    );
    let _ = fs::remove_dir_all(&repo);
}
