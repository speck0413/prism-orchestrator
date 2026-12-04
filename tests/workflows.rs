//! Workflow templates: every factory template parses, validates, renders its agent files, and
//! runs end to end against fake agents and commands; apply, save, export and import behave.

mod phase4_support;

use phase4_support::*;
use prism_core::cli::run_cli;
use prism_core::workflow::{self, Origin, Target};
use prism_core::{
    decide_ticket_gate, load_run_state, run_orchestrator, PrismConfig, RunLock, RunState,
    RunStatus, StateDefinition, StepKind, TicketStatus,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn load_config(repo: &Path) -> PrismConfig {
    PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap()
}

fn strs(items: &[String]) -> Vec<&str> {
    items.iter().map(String::as_str).collect()
}

fn params(pairs: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.iter().map(|s| s.to_string()).collect()))
        .collect()
}

fn commit_all(repo: &Path) {
    run_git(repo, &["add", "-A"]);
    run_git(
        repo,
        &["commit", "-q", "-m", "apply workflow", "--allow-empty"],
    );
}

fn escalation_kind(state: &RunState, ticket: &str) -> Option<String> {
    state.tickets[ticket]
        .escalation
        .as_ref()
        .filter(|e| !e.resolved)
        .map(|e| e.kind.clone())
}

/// Parameter values every template can be applied with in these tests.
fn test_params(id: &str) -> BTreeMap<String, Vec<String>> {
    match id {
        "stripe-minions" => params(&[
            ("lint_commands", &["lint"]),
            ("ci_commands", &["push", "ci"]),
        ]),
        "classic-code-review" => params(&[("check_commands", &["checks"])]),
        "prism-tdd" => params(&[
            ("gate_commands", &["gate"]),
            ("test_command", &["run-tests"]),
        ]),
        _ => params(&[("gate_commands", &["gate"])]),
    }
}

/// A workspace holding the e2e default flow, with `id` applied on top.
fn workspace_with(id: &str, milestone: bool) -> (PathBuf, PathBuf) {
    let factory = workflow::factory_registry();
    let first = factory.get(id).unwrap().spec.states()[0].id.clone();
    let repo = init_workspace(
        &format!("wf-{id}"),
        &Cfg::default(),
        &first,
        &[("T01", &[])],
        milestone.then_some("m1"),
    );
    let user_dir = temp_dir(&format!("wf-user-{id}"));
    workflow::apply(&repo, Some(&user_dir), id, &test_params(id)).unwrap();
    commit_all(&repo);
    (repo, user_dir)
}

/// Run to completion, approving every human gate the run parks at.
fn run_to_completion(repo: &Path, harness: &FakeHarness, commands: &FakeCommands) -> RunState {
    for _ in 0..8 {
        let state = run_orchestrator(repo, &opts(1), harness, commands).unwrap();
        if state.status == RunStatus::Completed {
            return state;
        }
        let waiting: Vec<String> = state
            .tickets
            .values()
            .filter(|t| t.awaiting_approval.is_some())
            .map(|t| t.ticket_id.clone())
            .collect();
        assert!(
            !waiting.is_empty(),
            "the run stopped without finishing: {:?}",
            state.status
        );
        for id in waiting {
            assert!(decide_ticket_gate(repo, &id, true, "").unwrap());
        }
    }
    panic!("the flow never completed");
}

const HAPPY_PATHS: &[(&str, &[&str], bool)] = &[
    (
        "prism-e2e",
        &["implement", "perform_qa", "vision_e2e"],
        true,
    ),
    (
        "prism-tdd",
        &["make_it_red", "make_it_green", "perform_qa", "vision_e2e"],
        true,
    ),
    (
        "stripe-minions",
        &["implement", "lint", "ci", "review"],
        false,
    ),
    (
        "anthropic-generator-evaluator",
        &["generate", "evaluate", "vision_e2e"],
        true,
    ),
    (
        "anthropic-feature-list",
        &["implement_feature", "perform_qa"],
        false,
    ),
    (
        "spec-driven",
        &[
            "plan",
            "approve_plan",
            "implement",
            "converge",
            "perform_qa",
        ],
        false,
    ),
    ("codex-review-loop", &["implement", "perform_qa"], false),
    (
        "classic-code-review",
        &["implement", "checks", "review", "approve"],
        false,
    ),
];

// ---------------------------------------------------------------------------------------------
// The factory templates as data
// ---------------------------------------------------------------------------------------------

#[test]
fn every_factory_template_parses_validates_and_renders_its_agent_files() {
    let registry = workflow::factory_registry();
    assert!(registry.problems.is_empty(), "{:?}", registry.problems);
    let mut ids = registry.ids();
    ids.sort();
    let mut expected: Vec<&str> = HAPPY_PATHS.iter().map(|(id, _, _)| *id).collect();
    expected.sort();
    assert_eq!(ids, expected);
    assert_eq!(workflow::DEFAULT_WORKFLOW, "prism-e2e");

    for w in &registry.workflows {
        let spec = &w.spec;
        // The documentation and the source are part of the template.
        assert!(!w.readme.trim().is_empty(), "{} has no README", spec.id);
        assert!(!spec.attribution_note.trim().is_empty(), "{}", spec.id);
        assert!(!spec.best_for.contains('\n') && !spec.description.contains('\n'));
        let source = spec
            .source
            .as_ref()
            .unwrap_or_else(|| panic!("{} has no source", spec.id));
        assert!(!source.title.is_empty());
        if !spec.id.starts_with("prism-") {
            assert!(
                source.url.starts_with("https://"),
                "{}: {}",
                spec.id,
                source.url
            );
            assert!(
                spec.attribution_note.contains("Adapted for PRISM")
                    || spec.attribution_note.contains("Adapted"),
                "{} says what PRISM adapted",
                spec.id
            );
        }
        // The flow validates (the same checks `prism init` runs), for any parameter values.
        let values = workflow::resolve_params(spec, &test_params(&spec.id), &[]).unwrap();
        let states = workflow::expand_states(spec.states(), &values);
        assert!(
            prism_core::config::flow_problems(&states).is_empty(),
            "{}: {:?}",
            spec.id,
            prism_core::config::flow_problems(&states)
        );
        // Every agent file renders without a placeholder PRISM does not fill in, follows the role
        // file convention (the role first, the reason for how the output is used) and is short.
        for (name, text) in &w.agents {
            let (_, unknown) = prism_core::prompts::render_text(
                text,
                &prism_core::prompts::Data::new(),
                &|_: &str| None,
            );
            assert!(unknown.is_empty(), "{}/{name}: {unknown:?}", spec.id);
            assert!(
                text.trim_start().starts_with("You are"),
                "{}/{name}",
                spec.id
            );
            assert!(
                text.contains("How your output is used"),
                "{}/{name}",
                spec.id
            );
            assert!(text.lines().count() <= 14, "{}/{name} is short", spec.id);
        }
        // Every agent step names a file the template ships or PRISM has built in.
        for state in spec.states() {
            if let Some(path) = &state.agent_spec {
                let file = path.rsplit('/').next().unwrap();
                assert!(
                    w.agents.iter().any(|(n, _)| n == file)
                        || prism_core::prompts::template_def(path).is_some(),
                    "{}: {path}",
                    spec.id
                );
            }
        }
        // Every shipped agent file is used.
        for (name, _) in &w.agents {
            assert!(
                spec.states().iter().any(|s| s
                    .agent_spec
                    .as_deref()
                    .is_some_and(|p| p.ends_with(name.as_str()))),
                "{}/{name} is not used",
                spec.id
            );
        }
        // Role defaults are the two aliases of the user's own models.
        assert!(spec.roles.values().all(|a| a == "planning" || a == "fast"));
    }
}

#[test]
fn the_guardrail_of_the_feature_list_template_says_why_tests_may_not_change() {
    let w = workflow::factory_registry();
    let coder = &w.get("anthropic-feature-list").unwrap().agents[0].1;
    assert!(coder.contains("Never remove or edit existing tests"));
    assert!(coder.contains("shared definition of \"works\""));
}

#[test]
fn state_keys_a_template_may_use_are_exactly_the_keys_of_a_state() {
    let full = StateDefinition {
        id: "x".into(),
        label: "x".into(),
        agent_spec: Some("x".into()),
        required_commands: vec!["x".into()],
        model: Some("x".into()),
        role: Some(prism_core::StateRole::from_name("x")),
        required_failing_commands: vec!["x".into()],
        kind: Some(StepKind::Agent),
        rework_target: Some(true),
        merge_gate: Some(true),
        scope: Some(prism_core::StateScope::Ticket),
        resumable: Some(true),
        on_fail: Some("x".into()),
        max_rounds: Some(1),
        on_exhausted: Some(prism_core::OnExhausted::Human),
        expert: Some("x.y".into()),
        timeout_secs: Some(1),
        digest: Some(prism_core::state_machine::DigestRef {
            pack: "x".into(),
            kind: "log".into(),
        }),
        brief: Some("x".into()),
        description: Some("x".into()),
    };
    let value = toml::Value::try_from(&full).unwrap();
    let mut keys: Vec<&str> = value
        .as_table()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort();
    let mut known: Vec<&str> = workflow::STATE_KEYS.to_vec();
    known.sort();
    assert_eq!(keys, known, "update workflow::STATE_KEYS");
}

// ---------------------------------------------------------------------------------------------
// End to end with fakes
// ---------------------------------------------------------------------------------------------

#[test]
fn every_factory_template_runs_end_to_end_to_completion() {
    for (id, path, milestone) in HAPPY_PATHS {
        let (repo, user_dir) = workspace_with(id, *milestone);
        let config = load_config(&repo);
        assert!(
            config.validate(&repo).is_ok(),
            "{id} validates in a workspace"
        );
        let harness = FakeHarness::always_advance("opencode");
        // The must-fail command of the test-first flow fails, as it should.
        let commands = FakeCommands::new(Box::new(|cmd, _| i32::from(cmd == "run-tests")));
        let state = run_to_completion(&repo, &harness, &commands);
        assert_eq!(state.status, RunStatus::Completed, "{id}");
        assert_eq!(state.tickets["T01"].status, TicketStatus::Verified, "{id}");
        assert_eq!(strs(&visited(&state, "T01")), path.to_vec(), "{id}");
        assert!(!harness.dispatches().is_empty(), "{id}");
        let _ = fs::remove_dir_all(&repo);
        let _ = fs::remove_dir_all(&user_dir);
    }
}

#[test]
fn stripe_minions_goes_to_a_person_after_two_failed_ci_rounds() {
    let (repo, user_dir) = workspace_with("stripe-minions", false);
    let harness = FakeHarness::always_advance("opencode");
    // CI is red whatever the fixer does.
    let commands = FakeCommands::new(Box::new(|cmd, _| i32::from(cmd == "ci")));
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();

    assert_eq!(commands.count("ci"), 2, "at most two CI rounds");
    assert_eq!(
        harness.states_for("T01"),
        vec!["implement", "fix_ci"],
        "no fix attempt after the second failure"
    );
    let t01 = &state.tickets["T01"];
    assert_eq!(t01.status, TicketStatus::Blocked);
    assert_eq!(t01.fail_rounds["ci"], 2);
    assert_eq!(
        escalation_kind(&state, "T01").as_deref(),
        Some("rounds_exhausted")
    );
    assert!(!prism_core::PLANNER_RESOLVABLE_KINDS.contains(&"rounds_exhausted"));
    // A lint failure returns to the implementing agent and the output reaches it.
    let (repo2, user2) = workspace_with("stripe-minions", false);
    let harness2 = FakeHarness::always_advance("opencode");
    let lint_red = FakeCommands::new(Box::new(|cmd, seen| i32::from(cmd == "lint" && seen == 0)));
    let state2 = run_to_completion(&repo2, &harness2, &lint_red);
    assert_eq!(
        strs(&visited(&state2, "T01")),
        vec!["implement", "lint", "implement", "lint", "ci", "review"]
    );
    assert!(harness2.dispatches()[1].prompt.contains("`lint` failed"));
    for dir in [repo, user_dir, repo2, user2] {
        let _ = fs::remove_dir_all(dir);
    }
}

#[test]
fn generator_evaluator_returns_evaluator_failures_to_the_generator_with_feedback() {
    let (repo, user_dir) = workspace_with("anthropic-generator-evaluator", true);
    let evaluations = std::sync::atomic::AtomicUsize::new(0);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "evaluate"
                && evaluations.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0
            {
                return regress("generate", "criterion 2: the save button does nothing");
            }
            advance("done")
        }),
    );
    let state = run_to_completion(&repo, &harness, &FakeCommands::all_pass());
    assert_eq!(
        strs(&visited(&state, "T01")),
        vec!["generate", "evaluate", "generate", "evaluate", "vision_e2e"]
    );
    let calls = harness.dispatches();
    let regenerated = calls
        .iter()
        .filter(|c| c.state == "generate")
        .nth(1)
        .expect("the generator ran again");
    assert!(
        regenerated.prompt.contains("the save button does nothing"),
        "the feedback reaches the generator:\n{}",
        regenerated.prompt
    );
    // The evaluator is its own role, on the planning model; the generator on the fast one.
    assert!(calls.iter().any(|c| c.role == "evaluator"));
    let config = load_config(&repo);
    assert_eq!(
        config.roles["evaluator"].model.as_deref(),
        Some("plan-model")
    );
    assert_eq!(
        config.roles["generator"].model.as_deref(),
        Some("exec-model")
    );
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&user_dir);
}

#[test]
fn spec_driven_sends_a_rejected_plan_back_to_the_planning_step() {
    let (repo, user_dir) = workspace_with("spec-driven", false);
    let harness = FakeHarness::always_advance("opencode");
    let commands = FakeCommands::all_pass();
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Paused);
    assert_eq!(
        state.tickets["T01"].awaiting_approval.as_deref(),
        Some("approve_plan"),
        "nothing is built before a person approves the plan"
    );
    assert_eq!(harness.states_for("T01"), vec!["plan"]);

    assert!(decide_ticket_gate(&repo, "T01", false, "use the existing parser instead").unwrap());
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(
        strs(&visited(&state, "T01")),
        vec!["plan", "approve_plan", "plan", "approve_plan"]
    );
    assert_eq!(harness.states_for("T01"), vec!["plan", "plan"]);
    let replan = harness.dispatches().into_iter().nth(1).unwrap();
    assert!(
        replan.prompt.contains("use the existing parser instead"),
        "{}",
        replan.prompt
    );

    // Approval then builds, converges and gates it.
    let state = run_to_completion(&repo, &harness, &commands);
    assert_eq!(
        strs(&visited(&state, "T01")),
        vec![
            "plan",
            "approve_plan",
            "plan",
            "approve_plan",
            "implement",
            "converge",
            "perform_qa"
        ]
    );
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&user_dir);
}

#[test]
fn spec_driven_converge_gaps_go_back_to_implement() {
    let (repo, user_dir) = workspace_with("spec-driven", false);
    let seen = std::sync::atomic::AtomicUsize::new(0);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "converge"
                && seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0
            {
                return regress("", "criterion 3 has no code");
            }
            advance("ok")
        }),
    );
    let state = run_to_completion(&repo, &harness, &FakeCommands::all_pass());
    assert_eq!(
        strs(&visited(&state, "T01")),
        vec![
            "plan",
            "approve_plan",
            "implement",
            "converge",
            "implement",
            "converge",
            "perform_qa"
        ]
    );
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&user_dir);
}

#[test]
fn the_review_loop_template_hands_over_to_a_person_when_reviewers_never_approve() {
    let (repo, user_dir) = workspace_with("codex-review-loop", false);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "perform_qa" {
                regress("implement", "still wrong")
            } else {
                advance("ok")
            }
        }),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    // The QA role counts its rounds in `qa_rounds`; the state's own limit (5) applies.
    assert_eq!(state.tickets["T01"].qa_rounds, 5);
    assert_eq!(
        escalation_kind(&state, "T01").as_deref(),
        Some("rounds_exhausted")
    );
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&user_dir);
}

// ---------------------------------------------------------------------------------------------
// Apply
// ---------------------------------------------------------------------------------------------

#[test]
fn apply_writes_machine_roles_and_agents_backs_up_and_resets_unfinished_tickets() {
    let repo = init_workspace(
        "wf-apply",
        &Cfg::default(),
        "implement",
        &[("T01", &[]), ("T02", &[])],
        None,
    );
    let user_dir = temp_dir("wf-apply-user");
    let before = load_config(&repo)
        .state_machines
        .implementation
        .states
        .clone();

    let report = workflow::apply(
        &repo,
        Some(&user_dir),
        "stripe-minions",
        &params(&[
            ("lint_commands", &["cargo fmt --check"]),
            ("ci_commands", &["cargo test"]),
        ]),
    )
    .unwrap();
    assert_eq!(
        report.states,
        vec!["implement", "lint", "ci", "fix_ci", "review"]
    );
    let config = load_config(&repo);
    let states = &config.state_machines.implementation.states;
    assert_eq!(states[1].required_commands, vec!["cargo fmt --check"]);
    assert_eq!(states[2].required_commands, vec!["cargo test"]);
    assert_eq!(
        config.roles["ci_fixer"].model.as_deref(),
        Some("exec-model")
    );
    assert_eq!(
        config.roles["implement"].harness.as_deref(),
        Some("opencode")
    );
    assert!(repo.join(".prism/agents/minions-fix-ci.md").is_file());
    assert!(config.validate(&repo).is_ok());

    // The previous machine is in a backup file next to the templates.
    assert!(
        report.backup.starts_with(".prism/workflows/backup-") && report.backup.ends_with(".toml")
    );
    let backup: toml::Value =
        toml::from_str(&fs::read_to_string(repo.join(&report.backup)).unwrap()).unwrap();
    let saved = backup["state_machines"]["implementation"]["states"]
        .as_array()
        .unwrap();
    assert_eq!(saved.len(), before.len());
    assert_eq!(saved[0]["id"].as_str(), Some("implement"));

    // The record says which flow the project uses, and the plan starts at its first state.
    assert_eq!(workflow::read_applied(&repo).unwrap().id, "stripe-minions");
    let dag: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(repo.join(".prism/tickets-dag.json")).unwrap())
            .unwrap();
    assert!(dag["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["implementation_state"] == "implement"));

    // A missing required parameter says what to pass; an unknown one is refused.
    let err = workflow::apply(&repo, Some(&user_dir), "stripe-minions", &params(&[]));
    // (the project now has gate commands only through the recorded ones; none were recorded)
    let message = err.expect_err("lint_commands has no default").to_string();
    assert!(message.contains("--param lint_commands="), "{message}");
    let err = workflow::apply(
        &repo,
        Some(&user_dir),
        "prism-e2e",
        &params(&[("nope", &["x"])]),
    );
    assert!(err.unwrap_err().to_string().contains("not a parameter"));
    assert!(workflow::apply(&repo, Some(&user_dir), "no-such-flow", &params(&[])).is_err());
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&user_dir);
}

#[test]
fn apply_defaults_parameters_from_the_projects_gate_commands() {
    let repo = init_workspace(
        "wf-gate",
        &Cfg {
            states: &E2E_ONLY_STATES.replace(
                "agent_spec = \".prism/agents/qa.md\"",
                "agent_spec = \".prism/agents/qa.md\"\nrequired_commands = [\"cargo clippy\", \"cargo test\"]",
            ),
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let user_dir = temp_dir("wf-gate-user");
    workflow::apply(&repo, Some(&user_dir), "stripe-minions", &params(&[])).unwrap();
    let states = load_config(&repo).state_machines.implementation.states;
    assert_eq!(
        states[1].required_commands,
        vec!["cargo clippy", "cargo test"]
    );
    assert_eq!(
        states[2].required_commands,
        vec!["cargo clippy", "cargo test"]
    );
    // The gate commands survive a flow that has no QA step of its own...
    workflow::apply(&repo, Some(&user_dir), "prism-e2e", &params(&[])).unwrap();
    let qa = &load_config(&repo).state_machines.implementation.states[1];
    assert_eq!(qa.required_commands, vec!["cargo clippy", "cargo test"]);
    // ...and are used again from a flow whose gate is a commands step.
    workflow::apply(&repo, Some(&user_dir), "classic-code-review", &params(&[])).unwrap();
    workflow::apply(&repo, Some(&user_dir), "stripe-minions", &params(&[])).unwrap();
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&user_dir);
}

#[test]
fn apply_refuses_while_a_run_is_active() {
    let repo = init_workspace(
        "wf-active",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    let user_dir = temp_dir("wf-active-user");
    let before = fs::read_to_string(repo.join("prism.config.toml")).unwrap();
    let lock = RunLock::acquire(&repo).unwrap();
    let err = workflow::apply(&repo, Some(&user_dir), "prism-e2e", &params(&[])).unwrap_err();
    assert!(err.to_string().contains("a run is active"), "{err}");
    let cli = run_cli(["workflow", "apply", "prism-e2e"], &repo).unwrap_err();
    assert!(cli.to_string().contains("a run is active"), "{cli}");
    assert_eq!(
        fs::read_to_string(repo.join("prism.config.toml")).unwrap(),
        before
    );
    assert!(
        !repo.join(".prism/workflows").exists(),
        "nothing was written"
    );
    drop(lock);
    workflow::apply(&repo, Some(&user_dir), "prism-e2e", &params(&[])).unwrap();
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&user_dir);
}

#[test]
fn apply_resets_unfinished_tickets_in_the_persisted_run_state() {
    let (repo, user_dir) = workspace_with("prism-e2e", true);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "perform_qa" {
                regress("implement", "no")
            } else {
                advance("ok")
            }
        }),
    );
    run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    commit_all(&repo);
    workflow::apply(
        &repo,
        Some(&user_dir),
        "spec-driven",
        &params(&[("gate_commands", &["gate"])]),
    )
    .unwrap();
    let persisted = load_run_state(&repo).unwrap().unwrap();
    let ticket = &persisted.tickets["T01"];
    assert_eq!(ticket.state_machine.current_state().id, "plan");
    assert_eq!(ticket.status, TicketStatus::Queued);
    assert!(ticket.fail_rounds.is_empty());
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&user_dir);
}

// ---------------------------------------------------------------------------------------------
// Where templates live
// ---------------------------------------------------------------------------------------------

#[test]
fn user_templates_win_over_workspace_and_factory_and_workspace_over_factory() {
    let repo = init_workspace(
        "wf-order",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    let user_dir = temp_dir("wf-order-user");
    let id = |r: &workflow::Registry| r.get("prism-e2e").unwrap().origin;
    assert_eq!(
        id(&workflow::registry(&repo, Some(&user_dir))),
        Origin::Factory
    );

    // Nothing is written into the workspace; an untouched copy (an older PRISM wrote them) is
    // removed, an edit is kept.
    assert!(workflow::ensure_files(&repo).is_empty());
    assert!(!repo.join(".prism/workflows").exists());
    workflow::materialize(&repo, "prism-e2e").unwrap();
    assert_eq!(
        workflow::status(&repo, Some(&user_dir), "prism-e2e"),
        "default"
    );
    assert!(workflow::ensure_files(&repo).is_empty());
    assert!(!repo.join(".prism/workflows").exists());
    workflow::materialize(&repo, "prism-e2e").unwrap();
    let toml_path = repo.join(".prism/workflows/prism-e2e/workflow.toml");
    let text = fs::read_to_string(&toml_path).unwrap();
    fs::write(
        &toml_path,
        text.replace("name = \"PRISM end-to-end\"", "name = \"Mine\""),
    )
    .unwrap();
    assert_eq!(
        workflow::status(&repo, Some(&user_dir), "prism-e2e"),
        "modified"
    );
    let registry = workflow::registry(&repo, Some(&user_dir));
    assert_eq!(registry.get("prism-e2e").unwrap().spec.name, "Mine");
    assert_eq!(id(&registry), Origin::Workspace);
    assert!(
        workflow::ensure_files(&repo).is_empty(),
        "an edit is never overwritten"
    );

    // A user-level folder wins over both.
    let user_copy = user_dir.join("prism-e2e");
    fs::create_dir_all(&user_copy).unwrap();
    fs::write(
        user_copy.join("workflow.toml"),
        text.replace("name = \"PRISM end-to-end\"", "name = \"Theirs\""),
    )
    .unwrap();
    let registry = workflow::registry(&repo, Some(&user_dir));
    assert_eq!(registry.get("prism-e2e").unwrap().spec.name, "Theirs");
    assert_eq!(id(&registry), Origin::User);

    // Restore gives the folder back to the binary.
    assert!(workflow::restore(&repo, "prism-e2e").unwrap());
    assert_eq!(workflow::status(&repo, None, "prism-e2e"), "factory");
    assert!(!workflow::restore(&repo, "not-factory").unwrap());
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&user_dir);
}

// ---------------------------------------------------------------------------------------------
// Save, export, import
// ---------------------------------------------------------------------------------------------

#[test]
fn save_export_and_import_round_trip_a_flow_through_a_zip_and_a_folder() {
    let (repo, user_dir) = workspace_with("stripe-minions", false);
    let original = load_config(&repo).state_machines.implementation.states;

    let dir = workflow::save(
        &repo,
        Some(&user_dir),
        "my-minions",
        "My minions",
        "Our flow",
        Target::User,
    )
    .unwrap();
    assert!(dir.join("workflow.toml").is_file());
    assert!(dir.join("agents/minions-implement.md").is_file());
    // Saving twice under one id is refused.
    assert!(workflow::save(&repo, Some(&user_dir), "my-minions", "x", "", Target::User).is_err());
    let saved = workflow::load(&repo, Some(&user_dir), "my-minions").unwrap();
    assert_eq!(saved.origin, Origin::User);
    assert_eq!(saved.spec.states(), original.as_slice());
    assert_eq!(saved.spec.roles["implement"], "fast");

    let out = temp_dir("wf-export");
    let zip = out.join("my-minions.zip");
    workflow::export(&repo, Some(&user_dir), "my-minions", &zip).unwrap();
    let folder = out.join("as-folder");
    workflow::export(&repo, Some(&user_dir), "my-minions", &folder).unwrap();
    assert!(folder.join("workflow.toml").is_file());
    assert!(workflow::export(&repo, Some(&user_dir), "my-minions", &folder).is_err());

    // Into another user folder and into another project.
    for source in [zip.as_path(), folder.as_path()] {
        let other_user = temp_dir("wf-import-user");
        let id = workflow::import(&repo, Some(&other_user), source, Target::User, false).unwrap();
        assert_eq!(id, "my-minions");
        let again = workflow::load(&repo, Some(&other_user), "my-minions").unwrap();
        assert_eq!(again.spec.states(), original.as_slice());
        assert_eq!(again.agents, saved.agents);
        assert!(
            workflow::import(&repo, Some(&other_user), source, Target::User, false).is_err(),
            "an existing template is not replaced silently"
        );
        assert!(workflow::import(&repo, Some(&other_user), source, Target::User, true).is_ok());
        let _ = fs::remove_dir_all(other_user);
    }
    let project = init_workspace(
        "wf-import-project",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    workflow::import(&project, None, &zip, Target::Workspace, false).unwrap();
    assert!(project
        .join(".prism/workflows/my-minions/workflow.toml")
        .is_file());
    workflow::apply(&project, None, "my-minions", &params(&[])).unwrap();
    assert_eq!(
        load_config(&project).state_machines.implementation.states,
        original
    );
    // `unzip` (when installed) agrees the archive is well formed.
    if let Ok(status) = std::process::Command::new("unzip")
        .arg("-tq")
        .arg(&zip)
        .status()
    {
        assert!(status.success());
    }
    for dir in [repo, user_dir, out, project] {
        let _ = fs::remove_dir_all(dir);
    }
}

fn template_dir(extra_toml: &str, state_extra: &str, extra_file: Option<&str>) -> PathBuf {
    let dir = temp_dir("wf-bad");
    let text = format!(
        r#"{extra_toml}
id = "bad-flow"
name = "Bad"
description = "d"
best_for = "b"

[state_machines.implementation]
policy = "back_any_forward_one"

[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement"
agent_spec = ".prism/agents/e2e-implementer.md"
{state_extra}
"#
    );
    fs::write(dir.join("workflow.toml"), text).unwrap();
    if let Some(name) = extra_file {
        fs::write(dir.join(name), "x").unwrap();
    }
    dir
}

#[test]
fn import_rejects_unknown_keys_bad_flows_and_stray_files_with_a_clear_message() {
    let repo = init_workspace(
        "wf-bad-ws",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    let user_dir = temp_dir("wf-bad-user");
    let try_import = |dir: &Path| {
        workflow::import(&repo, Some(&user_dir), dir, Target::User, false)
            .unwrap_err()
            .to_string()
    };

    // A good one imports (the template builder itself is sound).
    let good = template_dir("", "", None);
    assert_eq!(
        workflow::import(&repo, Some(&user_dir), &good, Target::User, false).unwrap(),
        "bad-flow"
    );
    fs::remove_dir_all(user_dir.join("bad-flow")).unwrap();

    let message = try_import(&template_dir("bogus = 1", "", None));
    assert!(message.contains("unknown field `bogus`"), "{message}");
    let message = try_import(&template_dir("", "wat = true", None));
    assert!(
        message.contains("unknown key `wat`") && message.contains("allowed:"),
        "{message}"
    );
    let message = try_import(&template_dir("", "on_fail = \"nowhere\"", None));
    assert!(message.contains("not a state of this machine"), "{message}");
    let message = try_import(&template_dir(
        "",
        "model = \"{{x}}\"\nrequired_commands = [\"{{undeclared}}\"]",
        None,
    ));
    assert!(message.contains("not a declared parameter"), "{message}");
    let message = try_import(&template_dir("", "", Some("evil.sh")));
    assert!(message.contains("unexpected file `evil.sh`"), "{message}");
    // An agent file the machine names but nothing provides.
    let missing = template_dir("", "", None);
    let text = fs::read_to_string(missing.join("workflow.toml"))
        .unwrap()
        .replace("e2e-implementer.md", "nowhere.md");
    fs::write(missing.join("workflow.toml"), text).unwrap();
    assert!(try_import(&missing).contains("neither in the template's agents/ folder"));
    // Not a template at all.
    assert!(try_import(&temp_dir("wf-empty")).contains("no workflow.toml"));
    assert!(
        user_dir.read_dir().unwrap().next().is_none(),
        "nothing was imported"
    );
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&user_dir);
}

// ---------------------------------------------------------------------------------------------
// The command line
// ---------------------------------------------------------------------------------------------

#[test]
fn the_cli_lists_shows_applies_saves_exports_and_imports() {
    let repo = init_workspace(
        "wf-cli",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    let user_dir = temp_dir("wf-cli-user");
    let user = user_dir.display().to_string();
    let out = run_cli(["workflow", "list", "--user-dir", &user], &repo).unwrap();
    for (id, _, _) in HAPPY_PATHS {
        assert!(out.contains(id), "{out}");
    }
    let out = run_cli(
        ["workflow", "show", "stripe-minions", "--user-dir", &user],
        &repo,
    )
    .unwrap();
    assert!(out.contains("fix_ci") && out.contains("Repair step") && out.contains("lint_commands"));
    assert!(out.contains("https://stripe.dev/blog/minions"));

    let out = run_cli(
        [
            "workflow",
            "apply",
            "stripe-minions",
            "--param",
            "lint_commands=fmt",
            "--param",
            "ci_commands=build",
            "--param",
            "ci_commands=test",
            "--user-dir",
            &user,
        ],
        &repo,
    )
    .unwrap();
    assert!(
        out.contains("implement -> lint -> ci -> fix_ci -> review"),
        "{out}"
    );
    assert_eq!(
        load_config(&repo).state_machines.implementation.states[2].required_commands,
        vec!["build", "test"]
    );
    let out = run_cli(["workflow", "list", "--user-dir", &user], &repo).unwrap();
    assert!(
        out.contains("Applied to this project: stripe-minions"),
        "{out}"
    );

    // `--workspace` without a path keeps a saved template in the project.
    let out = run_cli(
        [
            "workflow",
            "save",
            "ours",
            "--name",
            "Ours",
            "--workspace",
            "--user-dir",
            &user,
        ],
        &repo,
    )
    .unwrap();
    assert!(out.contains(".prism/workflows/ours"), "{out}");
    let out = run_cli(
        [
            "workflow",
            "save",
            "mine",
            "--name",
            "Mine",
            "--user-dir",
            &user,
        ],
        &repo,
    )
    .unwrap();
    assert!(out.contains(&user), "{out}");

    let zip = repo.join("mine.zip").display().to_string();
    run_cli(
        ["workflow", "export", "mine", &zip, "--user-dir", &user],
        &repo,
    )
    .unwrap();
    let other = temp_dir("wf-cli-other");
    let other_user = other.display().to_string();
    let out = run_cli(
        ["workflow", "import", &zip, "--user-dir", &other_user],
        &repo,
    )
    .unwrap();
    assert!(out.contains("Imported workflow `mine`"), "{out}");
    assert!(run_cli(
        ["workflow", "import", &zip, "--user-dir", &other_user],
        &repo
    )
    .is_err());
    assert!(run_cli(
        [
            "workflow",
            "import",
            &zip,
            "--force",
            "--user-dir",
            &other_user
        ],
        &repo
    )
    .is_ok());

    assert!(run_cli(["workflow", "restore", "ours"], &repo).is_err());
    assert!(run_cli(
        ["workflow", "restore", "prism-e2e", "--user-dir", &user],
        &repo
    )
    .is_ok());
    assert!(run_cli(["workflow", "apply"], &repo).is_err());
    assert!(run_cli(["workflow", "apply", "prism-e2e", "--bogus"], &repo).is_err());
    for dir in [repo, user_dir, other] {
        let _ = fs::remove_dir_all(dir);
    }
}
