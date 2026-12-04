//! Honest verification: declared deviations escalate, environment problems go to a person, the
//! gate lint rejects fakes of the app, the milestone smoke check needs a real picture, and the
//! agent markdown says all of it. Agents and commands are fakes.

mod phase4_support;

use phase4_support::*;
use prism_core::cli::run_cli;
use prism_core::{
    read_board, run_orchestrator, AgentSignal, BoardKind, CommandExecutionLog, CommandRunner,
    RunState, RunStatus, TicketStatus, PLANNER_RESOLVABLE_KINDS,
};
use std::fs;
use std::path::Path;

fn escalation(state: &RunState, ticket: &str) -> (String, String) {
    let e = state.tickets[ticket]
        .escalation
        .as_ref()
        .expect("the ticket has an escalation");
    (e.kind.clone(), e.reason.clone())
}

fn advance_with_notes(summary: &str, notes: &str) -> Reply {
    Ok(AgentSignal::Advance {
        setup_commands_add: Vec::new(),
        same_failure_as_last: false,
        target_state: None,
        summary: summary.into(),
        notes: Some(notes.into()),
    })
}

fn blocked(reason: &str, kind: Option<&str>) -> Reply {
    Ok(AgentSignal::Blocked {
        reason: reason.into(),
        notes: None,
        kind: kind.map(str::to_string),
    })
}

fn workspace(prefix: &str, runner: &str, milestone: Option<&str>) -> std::path::PathBuf {
    init_workspace(
        prefix,
        &Cfg {
            runner,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        milestone,
    )
}

// ---------------------------------------------------------------------------------------------
// 1. Deviations escalate
// ---------------------------------------------------------------------------------------------

#[test]
fn an_advance_that_declares_a_deviation_becomes_an_escalation_with_the_original_text() {
    let repo = workspace("deviation", "", None);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|_, _| {
            advance_with_notes(
                "Built the slice.",
                "Deviation: ticket asked for tauri-driver/Xvfb, but I used headless Chrome instead of it.",
            )
        }),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    let (kind, reason) = escalation(&state, "T01");
    assert_eq!(kind, "declared_deviation");
    assert!(
        reason.contains("headless Chrome instead of it"),
        "the original text is kept: {reason}"
    );
    assert_eq!(state.tickets["T01"].status, TicketStatus::Blocked);
    assert_eq!(
        harness.states_for("T01"),
        vec!["implement"],
        "QA never saw the slice"
    );
    assert!(PLANNER_RESOLVABLE_KINDS.contains(&"declared_deviation"));
    // Recorded on the board with the original text.
    let board = read_board(&repo).unwrap();
    assert!(board.iter().any(|e| e.subject == "T01"
        && e.kind == BoardKind::Decision
        && e.body.contains("headless Chrome instead of it")
        && e.metadata.get("outcome").and_then(|v| v.as_str()) == Some("declared_deviation")));
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn a_clean_advance_and_a_negated_deviation_pass() {
    let repo = workspace("no-deviation", "", None);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|_, _| advance("Matches the ticket: no deviation from the criteria.")),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn the_marker_list_is_a_markdown_file_the_user_edits() {
    let repo = workspace("markers", "", None);
    let markers = repo.join(".prism/prompts/shared/deviation-markers.md");
    fs::create_dir_all(markers.parent().unwrap()).unwrap();
    // Only "zorp" counts now: the factory phrases are gone.
    fs::write(&markers, "deviation: zorp\n").unwrap();
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "implement" {
                advance("used a workaround instead of the real thing")
            } else {
                advance("ok")
            }
        }),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        state.status,
        RunStatus::Completed,
        "factory phrases are not hardcoded"
    );

    let repo = workspace("markers2", "", None);
    let markers = repo.join(".prism/prompts/shared/deviation-markers.md");
    fs::create_dir_all(markers.parent().unwrap()).unwrap();
    fs::write(&markers, "deviation: zorp\n").unwrap();
    let harness = FakeHarness::new("opencode", Box::new(|_, _| advance("did a zorp here")));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(escalation(&state, "T01").0, "declared_deviation");
}

// ---------------------------------------------------------------------------------------------
// 2. Environment blockers go to a person
// ---------------------------------------------------------------------------------------------

#[test]
fn a_blocked_environment_signal_goes_straight_to_a_person_and_shows_in_status() {
    let repo = workspace("env-kind", "", None);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|_, _| blocked("WebKitWebDriver is not available", Some("environment"))),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    let (kind, _) = escalation(&state, "T01");
    assert_eq!(kind, "environment_blocker");
    assert!(!PLANNER_RESOLVABLE_KINDS.contains(&"environment_blocker"));
    let shown = state.needs_human.get("T01").expect("left for a person");
    assert!(
        shown.starts_with("Needs you — environment: WebKitWebDriver is not available"),
        "{shown}"
    );
    let status = run_cli(["status"], &repo).unwrap();
    assert!(
        status.contains("Needs you — environment: WebKitWebDriver is not available"),
        "{status}"
    );
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn environment_markers_route_a_blocked_ticket_without_a_kind_to_a_person() {
    let repo = workspace("env-blocked", "", None);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|_, _| blocked("tauri-driver hangs on this machine", None)),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(escalation(&state, "T01").0, "environment_blocker");
    assert!(state.needs_human.contains_key("T01"));
    let _ = fs::remove_dir_all(repo);
}

/// T118: Haiku's explicit escalate_to_planning with a scope analysis said "on this machine"; it
/// stays an escalation to the planner. A `blocked` that names its own kind is routed by it too.
#[test]
fn an_explicit_escalation_or_a_blocked_with_a_kind_is_never_reclassified_from_its_words() {
    for (name, reply, kind) in [
        (
            "escalated",
            Ok(AgentSignal::EscalateToPlanning {
                target_planning_state: "spec_prd".into(),
                reason: "scope: createField needs lib.rs registration; permission denied writing the registry on this machine is just the symptom".into(),
                notes: None,
            }),
            "escalate_to_planning",
        ),
        (
            "blocked-kind",
            blocked("scope too narrow; hangs on this machine otherwise", Some("scope")),
            "blocked",
        ),
    ] {
        let repo = workspace(&format!("env-explicit-{name}"), "", None);
        let reply = std::sync::Mutex::new(Some(reply));
        let harness = FakeHarness::new(
            "opencode",
            Box::new(move |_, _| reply.lock().unwrap().take().expect("one dispatch")),
        );
        let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
        assert_eq!(escalation(&state, "T01").0, kind, "{name}");
        assert_ne!(escalation(&state, "T01").0, "environment_blocker", "{name}");
        let _ = fs::remove_dir_all(repo);
    }
}

/// T115/T117: QA approves and mentions the retained stand-in specs; that is not a deviation.
/// The implementer's own advance that mentions the same retained tests is not one either.
#[test]
fn an_approval_that_mentions_retained_stand_in_tests_is_not_a_declared_deviation() {
    let repo = workspace("qa-stand-in", "", None);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|inv, _| {
            match env_val(inv, "PRISM_STATE_ID").as_str() {
            "implement" => advance(
                "Added the field. The existing stand-in specs for other criteria are retained, untouched.",
            ),
            _ => advance(
                "Approved: the new behaviour is proven in the real app; old stand-in specs predate this ticket.",
            ),
        }
        }),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn an_advance_that_blames_the_machine_is_not_left_to_the_planner() {
    let repo = workspace("env-advance", "", None);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|_, _| advance("tauri-driver hangs on this machine, so I wrote a fake backend")),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(escalation(&state, "T01").0, "environment_blocker");
    assert!(state.needs_human["T01"].starts_with("Needs you — environment:"));
    let _ = fs::remove_dir_all(repo);
}

// ---------------------------------------------------------------------------------------------
// 3a. Gate lint
// ---------------------------------------------------------------------------------------------

const LINT_RUNNER: &str =
    "e2e_forbidden_patterns = [\"mockIPC\", \"__TAURI_INTERNALS__\"]\ne2e_test_globs = [\"e2e/app/**\"]\n";

#[test]
fn the_gate_lint_rejects_a_fake_backend_in_the_app_tests_but_not_in_component_tests() {
    let repo = workspace("lint", LINT_RUNNER, None);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|inv, n| {
            if env_val(inv, "PRISM_STATE_ID") == "implement" {
                fs::create_dir_all(inv.working_dir.join("e2e/app")).unwrap();
                fs::create_dir_all(inv.working_dir.join("e2e/component")).unwrap();
                // Component tests may stand in for the backend.
                fs::write(
                    inv.working_dir.join("e2e/component/support.ts"),
                    "w.__TAURI_INTERNALS__ = {};\n",
                )
                .unwrap();
                let app_test = if n == 0 {
                    "import { mockIPC } from '@tauri-apps/api/mocks';\nmockIPC(() => 1);\n"
                } else {
                    "// drives the real window\n"
                };
                fs::write(inv.working_dir.join("e2e/app/shell.spec.ts"), app_test).unwrap();
            }
            advance("done")
        }),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(
        harness.states_for("T01"),
        vec!["implement", "perform_qa", "implement", "perform_qa"],
        "the first merge gate failed on the lint and sent the slice back"
    );
    let second = harness
        .dispatches()
        .into_iter()
        .filter(|c| c.state == "implement")
        .nth(1)
        .unwrap();
    assert!(
        second
            .prompt
            .contains("e2e/app/shell.spec.ts:1 matches `mockIPC`"),
        "the reason names file, line and pattern:\n{}",
        second.prompt
    );
    assert!(
        !second.prompt.contains("support.ts:1 matches"),
        "component tests are exempt"
    );
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn a_user_interface_project_with_no_e2e_globs_fails_the_gate_lint_and_says_what_to_set() {
    let repo = workspace("lint-noglobs", "", None);
    let path = repo.join(".prism/tickets-dag.json");
    let mut dag = prism_core::TicketDag::load_from_file(&path).unwrap();
    dag.domain_profile = Some("ui_ux_app".into());
    dag.save_to_file(&path).unwrap();
    run_git(&repo, &["commit", "-q", "-am", "an app"]);
    let harness = FakeHarness::new("opencode", Box::new(|_, _| advance("done")));
    run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    let second = harness
        .dispatches()
        .into_iter()
        .filter(|c| c.state == "implement")
        .nth(1)
        .expect("the gate sent the slice back");
    assert!(
        second.prompt.contains("`e2e_test_globs`"),
        "{}",
        second.prompt
    );
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn a_gate_lint_with_no_patterns_outside_a_tauri_project_says_it_looked_for_nothing() {
    let repo = workspace("lint-nopatterns", "e2e_test_globs = [\"e2e/**\"]\n", None);
    let path = repo.join(".prism/tickets-dag.json");
    let mut dag = prism_core::TicketDag::load_from_file(&path).unwrap();
    dag.domain_profile = Some("ui_ux_app".into());
    dag.save_to_file(&path).unwrap();
    run_git(&repo, &["commit", "-q", "-am", "an app"]);
    let harness = FakeHarness::always_advance("opencode");
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let board = read_board(&repo).unwrap();
    assert!(
        board.iter().any(|e| e
            .meta_str("output_tail")
            .is_some_and(|t| t.contains("looked for nothing"))),
        "{board:#?}"
    );
    let _ = fs::remove_dir_all(repo);
}

/// A workspace whose committed history already holds a stand-in spec; the one ticket then runs
/// `write` in its worktree (attempt number given) and the result is the dispatched states plus
/// the prompt of the second implement dispatch, if any.
fn lint_with_old_stand_in(
    tag: &str,
    write: fn(&Path, usize),
) -> (Vec<String>, Option<String>, RunStatus) {
    let repo = workspace(tag, LINT_RUNNER, None);
    fs::create_dir_all(repo.join("e2e/app")).unwrap();
    fs::write(
        repo.join("e2e/app/old.spec.ts"),
        "import { mockIPC } from '@tauri-apps/api/mocks';\nmockIPC(() => 1);\n",
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "an old stand-in spec"]);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, n| {
            if env_val(inv, "PRISM_STATE_ID") == "implement" {
                write(&inv.working_dir, n);
            }
            advance("done")
        }),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    let second = harness
        .dispatches()
        .into_iter()
        .filter(|c| c.state == "implement")
        .nth(1)
        .map(|c| c.prompt);
    let states = harness
        .states_for("T01")
        .into_iter()
        .map(|s| s.to_string())
        .collect();
    let _ = fs::remove_dir_all(repo);
    (states, second, state.status)
}

#[test]
fn the_merge_gate_lint_ignores_stand_in_specs_the_ticket_did_not_touch() {
    let (states, _, status) = lint_with_old_stand_in("lint-untouched", |dir, _| {
        fs::write(dir.join("notes.txt"), "unrelated\n").unwrap();
    });
    assert_eq!(status, RunStatus::Completed);
    assert_eq!(states, vec!["implement", "perform_qa"]);
}

#[test]
fn the_merge_gate_lint_fails_a_ticket_that_adds_a_stand_in_spec() {
    let (states, second, _) = lint_with_old_stand_in("lint-added", |dir, n| {
        let text = if n == 0 {
            "mockIPC(() => 1);\n"
        } else {
            "real\n"
        };
        fs::write(dir.join("e2e/app/new.spec.ts"), text).unwrap();
    });
    assert_eq!(
        states,
        vec!["implement", "perform_qa", "implement", "perform_qa"]
    );
    let second = second.unwrap();
    assert!(
        second.contains("e2e/app/new.spec.ts:1 matches `mockIPC`"),
        "{second}"
    );
    assert!(!second.contains("old.spec.ts:"), "{second}");
}

#[test]
fn the_merge_gate_lint_fails_an_edit_of_an_old_stand_in_that_keeps_it_and_passes_a_conversion() {
    let (states, second, _) = lint_with_old_stand_in("lint-edited", |dir, n| {
        let text = if n == 0 {
            "import { mockIPC } from '@tauri-apps/api/mocks';\nmockIPC(() => 2);\n"
        } else {
            "// drives the real window\n"
        };
        fs::write(dir.join("e2e/app/old.spec.ts"), text).unwrap();
    });
    assert_eq!(
        states,
        vec!["implement", "perform_qa", "implement", "perform_qa"]
    );
    assert!(second
        .unwrap()
        .contains("e2e/app/old.spec.ts:1 matches `mockIPC`"));
    let (states, _, status) = lint_with_old_stand_in("lint-converted", |dir, _| {
        fs::write(
            dir.join("e2e/app/old.spec.ts"),
            "// drives the real window\n",
        )
        .unwrap();
    });
    assert_eq!(status, RunStatus::Completed);
    assert_eq!(states, vec!["implement", "perform_qa"]);
}

// ---------------------------------------------------------------------------------------------
// 3b. Milestone app smoke
// ---------------------------------------------------------------------------------------------

/// Writes the "screenshot" the smoke command is asked for: `shot-busy`, `shot-blank` or
/// `shot-none` (no file).
struct SmokeCommands;

fn ppm(busy: bool) -> Vec<u8> {
    let mut data = b"P6\n80 60\n255\n".to_vec();
    for i in 0..80 * 60u32 {
        if busy {
            data.extend([(i % 251) as u8, (i % 13 * 19) as u8, (i % 7 * 31) as u8]);
        } else {
            data.extend([240, 240, 240]);
        }
    }
    data
}

impl CommandRunner for SmokeCommands {
    fn run_command(&self, command: &str, _dir: &Path) -> CommandExecutionLog {
        let mut parts = command.splitn(2, ' ');
        let program = parts.next().unwrap_or_default();
        let target = parts.next().unwrap_or_default();
        match program {
            "shot-busy" => fs::write(target, ppm(true)).unwrap(),
            "shot-blank" => fs::write(target, ppm(false)).unwrap(),
            _ => {}
        }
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

fn smoke_run(program: &str) -> (RunState, std::path::PathBuf) {
    let repo = workspace(
        &format!("smoke-{program}"),
        &format!("app_smoke = \"{program} {{screenshot}}\"\n"),
        Some("m1"),
    );
    let harness = FakeHarness::always_advance("opencode");
    let state = run_orchestrator(&repo, &opts(1), &harness, &SmokeCommands).unwrap();
    (state, repo)
}

#[test]
fn a_milestone_passes_with_a_real_screenshot_and_references_its_path() {
    let (state, repo) = smoke_run("shot-busy");
    assert_eq!(state.milestones_completed, vec!["m1".to_string()]);
    let rel = ".prism/state/milestones/m1/app.png";
    assert!(repo.join(rel).is_file());
    assert!(state
        .events
        .iter()
        .any(|e| e.event_type == "milestone_e2e" && e.message.contains(rel)));
    let board = read_board(&repo).unwrap();
    assert!(board.iter().any(|e| e.subject == "milestone:m1"
        && e.metadata.get("screenshot").and_then(|v| v.as_str()) == Some(rel)));
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn a_blank_or_missing_screenshot_fails_the_milestone() {
    for (program, word) in [("shot-blank", "blank"), ("shot-none", "does not exist")] {
        let (state, repo) = smoke_run(program);
        assert!(state.milestones_completed.is_empty(), "{program}");
        let replan = state
            .pending_milestone_replans
            .iter()
            .find(|r| r.milestone_id == "m1")
            .unwrap_or_else(|| panic!("{program}: the milestone failed"));
        assert!(replan.reason.contains(word), "{program}: {}", replan.reason);
        assert!(replan.reason.contains(".prism/state/milestones/m1/app.png"));
        let _ = fs::remove_dir_all(repo);
    }
}

#[test]
fn the_smoke_command_comes_from_the_plan_conventions_when_not_configured() {
    let repo = workspace("smoke-plan", "", Some("m1"));
    let dag_path = repo.join(".prism/tickets-dag.json");
    let mut dag: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&dag_path).unwrap()).unwrap();
    dag["conventions"] = serde_json::json!({ "app_smoke": "shot-blank {screenshot}" });
    fs::write(&dag_path, serde_json::to_string_pretty(&dag).unwrap()).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "conventions"]);
    let harness = FakeHarness::always_advance("opencode");
    let state = run_orchestrator(&repo, &opts(1), &harness, &SmokeCommands).unwrap();
    assert!(state.milestones_completed.is_empty());
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn a_milestone_verifier_that_declares_a_deviation_does_not_tag_the_release() {
    let repo = workspace("milestone-deviation", "", Some("m1"));
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|inv, _| {
            if !env_val(inv, "PRISM_MILESTONE_ID").is_empty() {
                advance("verified in headless Chrome instead of the real window")
            } else {
                advance("ok")
            }
        }),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert!(state.milestones_completed.is_empty());
    let replan = &state.pending_milestone_replans[0];
    assert!(replan.reason.contains("instead of the real window"));
    let _ = fs::remove_dir_all(repo);
}

// ---------------------------------------------------------------------------------------------
// Markdown: what the agents are told
// ---------------------------------------------------------------------------------------------

fn md(rel: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel))
        .unwrap_or_else(|e| panic!("{rel}: {e}"))
}

#[test]
fn every_implementer_role_says_to_escalate_instead_of_substituting() {
    // PRISM's own roles get it once, from `shared/rules.md` in every ticket prompt.
    for rel in [
        ".prism/workflows/anthropic-feature-list/agents/feature-coder.md",
        ".prism/workflows/anthropic-generator-evaluator/agents/ge-generator.md",
        ".prism/workflows/classic-code-review/agents/classic-implement.md",
        ".prism/workflows/codex-review-loop/agents/codex-implement.md",
        ".prism/workflows/spec-driven/agents/spec-implement.md",
        ".prism/workflows/stripe-minions/agents/minions-implement.md",
        ".prism/workflows/stripe-minions/agents/minions-fix-ci.md",
        ".prism/prompts/shared/rules.md",
    ] {
        let text = md(rel);
        assert!(
            text.contains("escalate_to_planning") && text.to_lowercase().contains("substitut"),
            "{rel} must tell the agent to escalate instead of substituting"
        );
    }
    assert!(md(".prism/prompts/shared/rules.md").contains("\"kind\": \"environment\""));
}

#[test]
fn every_reviewer_role_regresses_deviations_and_checks_for_wrong_results() {
    for rel in [
        ".prism/agents/qa-style-reviewer.md",
        ".prism/agents/e2e-qa-reviewer.md",
        ".prism/workflows/anthropic-generator-evaluator/agents/ge-evaluator.md",
        ".prism/workflows/classic-code-review/agents/classic-reviewer.md",
        ".prism/workflows/codex-review-loop/agents/codex-reviewer.md",
        ".prism/workflows/spec-driven/agents/spec-converge.md",
    ] {
        let text = md(rel);
        assert!(
            text.contains("never `advance`") && text.contains("declare a deviation"),
            "{rel} must forbid advancing a declared deviation"
        );
        assert!(
            text.contains("WRONG result") && text.contains("missing assertion"),
            "{rel} must ask for assertions that fail on a wrong result"
        );
    }
}

#[test]
fn the_milestone_prompt_and_the_planner_prompt_say_what_the_incident_taught() {
    let verify = md(".prism/prompts/milestone/verify.md");
    // The real-app rule lives once, in the role file; the frame only says to use the product.
    assert!(verify.contains("launch it and use it"));
    let role = md(".prism/agents/vision-e2e.md");
    assert!(role.contains("fake of its backend") && role.contains("declared deviation"));
    let planner = md(".prism/prompts/planner/intervention.md");
    assert!(
        planner.contains("environment_blocker") && planner.contains("changing the test strategy")
    );
}
