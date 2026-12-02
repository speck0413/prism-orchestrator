//! The high-stakes review class: the QA step of integration and skeleton slices and every
//! milestone check run as role `high_stakes_review` when it is configured, and a `regress` with
//! `"scope": "plan"` goes to the planner as ONE subject `review:<ticket or milestone:id>` instead
//! of back to one implementer. Fakes only.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::{
    load_run_state, read_board, run_orchestrator_with_registry, AgentSignal, RunState, RunStatus,
    TicketDag, TicketStatus,
};
use std::path::Path;
use std::sync::{Arc, Mutex};

const ROLE: &str = "[roles.high_stakes_review]\nharness = \"claude\"\nmodel = \"hs-model\"\n";

type Log = Arc<Mutex<Vec<String>>>;

/// A workspace whose tickets have the given kinds: `(id, kind, depends_on)`.
fn workspace(tag: &str, cfg: &Cfg<'_>, tickets: &[(&str, &str, &[&str])]) -> std::path::PathBuf {
    let plain: Vec<(&str, &[&str])> = tickets.iter().map(|(id, _, d)| (*id, *d)).collect();
    let repo = init_workspace(tag, cfg, "implement", &plain, Some("m1"));
    let path = repo.join(".prism/tickets-dag.json");
    let mut dag: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for ticket in dag["tickets"].as_array_mut().unwrap() {
        let kind = tickets
            .iter()
            .find(|(id, _, _)| Some(*id) == ticket["id"].as_str())
            .map(|(_, kind, _)| *kind)
            .unwrap();
        ticket["kind"] = kind.into();
    }
    std::fs::write(&path, serde_json::to_string_pretty(&dag).unwrap()).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "kinds"]);
    repo
}

fn fenced(plan: serde_json::Value) -> String {
    format!(
        "Reading the findings.\n```json\n{}\n```\n",
        serde_json::to_string_pretty(&plan).unwrap()
    )
}

fn fix_ticket(id: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id, "title": format!("Fix {id}"),
        "description": "Wire what the reviewer found missing",
        "acceptance_criteria": ["the component is reachable in the running app"],
        "owned_paths": ["src/"], "layers_impacted": ["Core", "CLI"]
    })
}

fn plan_signal(scope: Option<&str>, reason: &str) -> AgentSignal {
    AgentSignal::Regress {
        target_state: String::new(),
        reason: reason.into(),
        notes: None,
        scope: scope.map(str::to_string),
    }
}

/// The planner's reply: add FIX1 as a prerequisite of `wire`.
fn planner_adds(
    fix: &'static str,
    wire: Option<&'static str>,
) -> Box<dyn Fn(&prism_core::HarnessInvocation) -> String + Send + Sync> {
    Box::new(move |inv| {
        if env_val(inv, "PRISM_STATE_ID") != "planner" {
            return String::new();
        }
        let mut add = serde_json::json!({
            "action": "add_tickets", "milestone_id": "m1", "tickets": [fix_ticket(fix)]
        });
        if let Some(target) = wire {
            add["prerequisite_for"] = serde_json::json!([target]);
        }
        fenced(serde_json::json!({"rationale": "the findings need a fix", "actions": [add]}))
    })
}

fn dag_of(repo: &Path) -> TicketDag {
    TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap()
}

fn all_verified(state: &RunState) -> bool {
    state
        .tickets
        .values()
        .all(|t| t.status == TicketStatus::Verified)
}

fn claude_always_advances() -> FakeHarness {
    FakeHarness::always_advance("claude")
}

#[test]
fn integration_and_skeleton_qa_and_milestone_checks_use_the_high_stakes_pair() {
    let repo = workspace(
        "hs-routing",
        &Cfg {
            extra: ROLE,
            ..Cfg::default()
        },
        &[
            ("C1", "component", &[]),
            ("S1", "skeleton", &[]),
            ("I1", "integration", &["C1"]),
        ],
    );
    let registry = FakeRegistry::default()
        .with(claude_always_advances())
        .with(FakeHarness::always_advance("opencode"));
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);

    let claude = registry.get("claude").dispatches();
    let mut hs: Vec<(String, String, String, String)> = claude
        .iter()
        .map(|c| {
            (
                c.ticket.clone(),
                c.state.clone(),
                c.role.clone(),
                c.model.clone(),
            )
        })
        .collect();
    hs.sort();
    // Integration and skeleton QA, then the milestone check (it has no ticket).
    assert_eq!(
        hs,
        vec![
            (
                "".into(),
                "".into(),
                "high_stakes_review".into(),
                "hs-model".into()
            ),
            (
                "I1".into(),
                "perform_qa".into(),
                "high_stakes_review".into(),
                "hs-model".into()
            ),
            (
                "S1".into(),
                "perform_qa".into(),
                "high_stakes_review".into(),
                "hs-model".into()
            ),
        ]
    );
    assert!(claude.iter().any(|c| c.milestone == "m1"));
    // Components, and every implement step, stay on the QA / implement pair.
    let opencode = registry.get("opencode");
    assert_eq!(opencode.states_for("C1"), vec!["implement", "perform_qa"]);
    assert_eq!(opencode.states_for("I1"), vec!["implement"]);
    assert_eq!(opencode.states_for("S1"), vec!["implement"]);
    assert!(opencode
        .dispatches()
        .iter()
        .filter(|c| c.state == "perform_qa")
        .all(|c| c.role == "qa"));
    // `prism usage` shows the role separately.
    assert!(state.usage_by_role.contains_key("high_stakes_review"));
    assert!(state.usage_by_role.contains_key("qa"));
    assert!(!state.usage_by_role.contains_key("milestone_e2e"));
    let usage_roles: Vec<&str> = state
        .events
        .iter()
        .filter(|e| e.event_type == "usage")
        .filter_map(|e| e.agent.as_ref())
        .map(|a| a.harness.as_str())
        .collect();
    assert!(usage_roles.contains(&"claude") && usage_roles.contains(&"opencode"));
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_config_without_the_role_is_unchanged() {
    let repo = workspace(
        "hs-unset",
        &Cfg::default(),
        &[("C1", "component", &[]), ("I1", "integration", &["C1"])],
    );
    let registry = FakeRegistry::default().with(FakeHarness::always_advance("opencode"));
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let calls = registry.get("opencode").dispatches();
    assert!(calls.iter().all(|c| c.role != "high_stakes_review"));
    assert!(calls
        .iter()
        .any(|c| c.ticket == "I1" && c.state == "perform_qa" && c.role == "qa"));
    assert!(calls
        .iter()
        .any(|c| c.milestone == "m1" && c.role == "milestone_e2e"));
    assert!(!state.usage_by_role.contains_key("high_stakes_review"));
    assert!(state.reviews.is_empty());
    // A `scope` on a regress is ignored without the role (and for non-integration QA).
    let _ = std::fs::remove_dir_all(&repo);
}

/// Runs I1 (integration, after C1) where its first review answers `first`; the planner adds FIX1
/// wired by `prerequisite_for`. Returns what happened in order.
struct PlanRun {
    state: RunState,
    repo: std::path::PathBuf,
    order: Vec<String>,
    planner_subjects: Vec<String>,
    planner_prompts: Vec<String>,
    registry: FakeRegistry,
}

fn plan_run(tag: &str, first: AgentSignal, wire: bool) -> PlanRun {
    let repo = workspace(
        tag,
        &Cfg {
            extra: ROLE,
            runner: "max_replans_per_subject = 3",
            ..Cfg::default()
        },
        &[("C1", "component", &[]), ("I1", "integration", &["C1"])],
    );
    let order: Log = Arc::default();
    let subjects: Log = Arc::default();
    let prompts: Log = Arc::default();
    let reviews = Arc::new(Mutex::new(0usize));
    let first = Arc::new(Mutex::new(Some(first)));
    let (order_c, reviews_c) = (Arc::clone(&order), Arc::clone(&reviews));
    let claude = FakeHarness::new(
        "claude",
        Box::new(move |inv, _| {
            let t = env_val(inv, "PRISM_TICKET_ID");
            if t.is_empty() {
                order_c.lock().unwrap().push("milestone".into());
                return advance("milestone ok");
            }
            let mut n = reviews_c.lock().unwrap();
            *n += 1;
            order_c.lock().unwrap().push(format!("{t}:review{}", *n));
            if t == "I1" {
                if let Some(signal) = first.lock().unwrap().take() {
                    return Ok(signal);
                }
            }
            advance("reviewed")
        }),
    );
    let (order_c, subjects_c, prompts_c) = (
        Arc::clone(&order),
        Arc::clone(&subjects),
        Arc::clone(&prompts),
    );
    let opencode = FakeHarness::new(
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
                order_c.lock().unwrap().push("planner".into());
            } else {
                order_c.lock().unwrap().push(format!("{t}:{s}"));
            }
            advance("ok")
        }),
    )
    .with_stdout_prefix(planner_adds("FIX1", wire.then_some("I1")));
    let registry = FakeRegistry::default().with(claude).with(opencode);
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    let order = order.lock().unwrap().clone();
    let planner_subjects = subjects.lock().unwrap().clone();
    let planner_prompts = prompts.lock().unwrap().clone();
    PlanRun {
        state,
        repo,
        order,
        planner_subjects,
        planner_prompts,
        registry,
    }
}

#[test]
fn scope_plan_from_an_integration_review_goes_to_the_planner_and_the_ticket_waits_uncharged() {
    for wire in [true, false] {
        let run = plan_run(
            if wire {
                "hs-plan-wired"
            } else {
                "hs-plan-auto"
            },
            plan_signal(
                Some("plan"),
                "C1 is never mounted in the app shell; the e2e fakes the backend",
            ),
            wire,
        );
        let state = &run.state;
        assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
        assert!(all_verified(state));
        // ONE planner subject, named after the reviewed ticket.
        assert_eq!(run.planner_subjects, vec!["review:I1".to_string()]);
        let prompt = &run.planner_prompts[0];
        assert!(
            prompt.contains("never mounted in the app shell"),
            "{prompt}"
        );
        assert!(prompt.contains("high-stakes reviewer"), "{prompt}");
        // The fix ticket is a prerequisite of the reviewed ticket (listed by the planner, or wired
        // by PRISM when the plan did not).
        let dag = dag_of(&run.repo);
        let i1 = dag.tickets.iter().find(|t| t.id == "I1").unwrap();
        assert!(
            i1.depends_on.contains(&"FIX1".to_string()),
            "{:?}",
            i1.depends_on
        );
        // Order: the first review, the planner, the fix built and reviewed, THEN the re-review.
        let pos = |what: &str| {
            run.order
                .iter()
                .position(|e| e == what)
                .unwrap_or_else(|| panic!("{what} in {:?}", run.order))
        };
        assert!(pos("I1:review1") < pos("planner"));
        assert!(pos("planner") < pos("FIX1:implement"));
        assert!(
            pos("FIX1:perform_qa") < pos("I1:review2"),
            "{:?}",
            run.order
        );
        // The reviewed ticket was not sent back to its implementer and was not charged.
        let i1_state = &state.tickets["I1"];
        assert_eq!(
            run.registry.get("opencode").states_for("I1"),
            vec!["implement"]
        );
        assert_eq!(i1_state.qa_rounds, 0);
        assert!(i1_state.fail_rounds.is_empty());
        assert!(i1_state.escalation.is_none());
        assert_eq!(i1_state.merge_gate_failures, 0);
        // The re-review is told what happened.
        let claude = run.registry.get("claude").dispatches();
        let reviews: Vec<_> = claude.iter().filter(|c| c.ticket == "I1").collect();
        assert_eq!(reviews.len(), 2);
        assert!(
            reviews[1].prompt.contains("REVIEW AGAIN"),
            "{}",
            reviews[1].prompt
        );
        assert!(reviews.iter().all(|c| c.role == "high_stakes_review"));
        // Nothing is held any more; the findings are on the board under the review subject.
        assert!(state.reviews.is_empty());
        let saved = load_run_state(&run.repo).unwrap().unwrap();
        assert!(saved.reviews.is_empty());
        let board = read_board(&run.repo).unwrap();
        assert!(board
            .iter()
            .any(|e| e.subject == "review:I1" && e.body.contains("never mounted")));
        assert!(board
            .iter()
            .any(|e| e.subject == "I1" && e.body.contains("outside this slice")));
        let _ = std::fs::remove_dir_all(&run.repo);
    }
}

#[test]
fn scope_slice_or_no_scope_sends_the_ticket_back_to_its_implementer_as_before() {
    for scope in [Some("slice"), None] {
        let run = plan_run(
            "hs-slice",
            plan_signal(scope, "the handler ignores empty input"),
            true,
        );
        let state = &run.state;
        assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
        assert!(run.planner_subjects.is_empty(), "no planner dispatch");
        assert_eq!(
            run.registry.get("opencode").states_for("I1"),
            vec!["implement", "implement"],
            "back to the implementer"
        );
        assert_eq!(state.tickets["I1"].qa_rounds, 1, "the failure is charged");
        assert!(state.reviews.is_empty());
        let dag = dag_of(&run.repo);
        assert!(dag.tickets.iter().all(|t| t.id != "FIX1"));
        let _ = std::fs::remove_dir_all(&run.repo);
    }
}

#[test]
fn scope_plan_from_an_ordinary_qa_is_a_plain_regress() {
    let repo = workspace(
        "hs-component-scope",
        &Cfg {
            extra: ROLE,
            runner: "max_replans_per_subject = 3",
            ..Cfg::default()
        },
        &[("C1", "component", &[])],
    );
    let first = Mutex::new(true);
    let opencode = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "perform_qa"
                && first
                    .lock()
                    .map(|mut f| std::mem::replace(&mut *f, false))
                    .unwrap()
            {
                return Ok(plan_signal(Some("plan"), "not mine"));
            }
            advance("ok")
        }),
    );
    let registry = FakeRegistry::default()
        .with(claude_always_advances())
        .with(opencode);
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(
        registry.get("opencode").states_for("C1"),
        vec!["implement", "perform_qa", "implement", "perform_qa"]
    );
    assert!(state.reviews.is_empty());
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_milestone_regress_with_scope_plan_replaces_the_milestone_replan_with_a_review_subject() {
    for scope in [Some("plan"), None] {
        let repo = workspace(
            "hs-milestone",
            &Cfg {
                extra: ROLE,
                runner: "max_replans_per_subject = 3",
                ..Cfg::default()
            },
            &[("C1", "component", &[])],
        );
        let checks = Arc::new(Mutex::new(0usize));
        let (checks_c, scope_c) = (Arc::clone(&checks), scope);
        let claude = FakeHarness::new(
            "claude",
            Box::new(move |inv, _| {
                if env_val(inv, "PRISM_MILESTONE_ID").is_empty() {
                    return advance("reviewed");
                }
                let mut n = checks_c.lock().unwrap();
                *n += 1;
                if *n == 1 {
                    return Ok(plan_signal(scope_c, "the exported file is never produced"));
                }
                advance("milestone ok")
            }),
        );
        let subjects: Log = Arc::default();
        let subjects_c = Arc::clone(&subjects);
        let opencode = FakeHarness::new(
            "opencode",
            Box::new(move |inv, _| {
                if env_val(inv, "PRISM_STATE_ID") == "planner" {
                    subjects_c
                        .lock()
                        .unwrap()
                        .push(env_val(inv, "PRISM_PLANNER_SUBJECT"));
                }
                advance("ok")
            }),
        )
        .with_stdout_prefix(Box::new(|inv| {
            if env_val(inv, "PRISM_STATE_ID") != "planner" {
                return String::new();
            }
            fenced(serde_json::json!({"rationale": "fix", "actions": [
                {"action": "add_tickets", "milestone_id": "m1", "tickets": [fix_ticket("FIX2")]}
            ]}))
        }));
        let registry = FakeRegistry::default().with(claude).with(opencode);
        let state =
            run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
                .unwrap();
        assert_eq!(state.status, RunStatus::Completed, "{:#?}", state.events);
        assert_eq!(*checks.lock().unwrap(), 2, "checked again after the fix");
        let expected = if scope.is_some() {
            "review:milestone:m1"
        } else {
            "milestone:m1"
        };
        assert_eq!(subjects.lock().unwrap().clone(), vec![expected.to_string()]);
        assert!(state.pending_milestone_replans.is_empty());
        assert!(state.reviews.is_empty());
        let dag = dag_of(&repo);
        assert!(dag.milestones[0].vision_e2e_passed);
        assert!(dag.milestones[0]
            .required_tickets
            .contains(&"FIX2".to_string()));
        assert!(state.usage_by_role.contains_key("high_stakes_review"));
        let _ = std::fs::remove_dir_all(&repo);
    }
}

#[test]
fn a_planner_that_escalates_a_review_leaves_the_ticket_waiting_for_a_person() {
    let repo = workspace(
        "hs-escalate",
        &Cfg {
            extra: ROLE,
            runner: "max_replans_per_subject = 3",
            ..Cfg::default()
        },
        &[("C1", "component", &[]), ("I1", "integration", &["C1"])],
    );
    let claude = FakeHarness::new(
        "claude",
        Box::new(|_, _| {
            Ok(plan_signal(
                Some("plan"),
                "the criterion cannot be met as written",
            ))
        }),
    );
    let opencode = FakeHarness::always_advance("opencode").with_stdout_prefix(Box::new(|inv| {
        if env_val(inv, "PRISM_STATE_ID") != "planner" {
            return String::new();
        }
        fenced(
            serde_json::json!({"rationale": "needs a decision", "actions": [
                {"action": "escalate_human", "reason": "decide which criterion to drop"}
            ]}),
        )
    }));
    let registry = FakeRegistry::default().with(claude).with(opencode);
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    assert_eq!(state.status, RunStatus::Blocked);
    assert!(state.needs_human.contains_key("review:I1"));
    assert!(state.reviews.contains_key("review:I1"));
    assert_eq!(state.tickets["I1"].qa_rounds, 0);
    assert_eq!(
        registry.get("claude").dispatches().len(),
        1,
        "not reviewed again"
    );
    // A human resolving the ticket releases it.
    prism_core::resolve_ticket_escalation(&repo, "I1", "dropped the criterion", None, None)
        .unwrap();
    let after = load_run_state(&repo).unwrap().unwrap();
    assert!(after.reviews.is_empty() && after.needs_human.is_empty());
    let _ = std::fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// Review rounds: every round of findings gets its own planner pass; a reviewer that never
// converges ends with a person after `[runner].max_review_rounds_per_milestone` rounds.
// ---------------------------------------------------------------------------------------------

struct RoundsRun {
    repo: std::path::PathBuf,
    state: RunState,
    planner_subjects: Vec<String>,
}

/// The milestone reviewer finds a new problem on its first `failing_checks` checks. Each planner
/// pass adds a fresh fix ticket (or replies with `planner_reply` when given, adding nothing).
fn run_rounds(
    tag: &str,
    runner: &str,
    failing_checks: usize,
    planner_reply: Option<&'static str>,
) -> RoundsRun {
    let repo = workspace(
        tag,
        &Cfg {
            extra: ROLE,
            runner,
            ..Cfg::default()
        },
        &[("C1", "component", &[])],
    );
    let checks = Arc::new(Mutex::new(0usize));
    let checks_c = Arc::clone(&checks);
    let claude = FakeHarness::new(
        "claude",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_MILESTONE_ID").is_empty() {
                return advance("reviewed");
            }
            let mut n = checks_c.lock().unwrap();
            *n += 1;
            if *n <= failing_checks {
                return Ok(plan_signal(
                    Some("plan"),
                    &format!("problem number {n}: stand-in {n} never wired\nmore detail"),
                ));
            }
            advance("milestone ok")
        }),
    );
    let subjects: Log = Arc::default();
    let subjects_c = Arc::clone(&subjects);
    let counter = Arc::new(Mutex::new(0usize));
    let opencode = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_STATE_ID") == "planner" {
                subjects_c
                    .lock()
                    .unwrap()
                    .push(env_val(inv, "PRISM_PLANNER_SUBJECT"));
            }
            advance("ok")
        }),
    )
    .with_stdout_prefix(Box::new(move |inv| {
        if env_val(inv, "PRISM_STATE_ID") != "planner" {
            return String::new();
        }
        if let Some(reply) = planner_reply {
            return reply.to_string();
        }
        let mut n = counter.lock().unwrap();
        *n += 1;
        fenced(serde_json::json!({"rationale": "fix", "actions": [
            {"action": "add_tickets", "milestone_id": "m1",
             "tickets": [fix_ticket(&format!("FIX{n}"))]}
        ]}))
    }));
    let registry = FakeRegistry::default().with(claude).with(opencode);
    let state =
        run_orchestrator_with_registry(&repo, &opts(1), &registry, &FakeCommands::all_pass())
            .unwrap();
    let planner_subjects = subjects.lock().unwrap().clone();
    RoundsRun {
        repo,
        state,
        planner_subjects,
    }
}

#[test]
fn four_successive_review_rounds_each_get_a_planner_pass() {
    // One intervention per subject: without a fresh allowance per round, round 2 would already
    // go to a person.
    let run = run_rounds("hs-rounds-ok", "max_replans_per_subject = 1", 4, None);
    assert_eq!(
        run.state.status,
        RunStatus::Completed,
        "{:#?}",
        run.state.events
    );
    assert_eq!(run.planner_subjects, vec!["review:milestone:m1"; 4]);
    assert!(run.state.needs_human.is_empty());
    assert_eq!(run.state.review_rounds["review:milestone:m1"].len(), 4);
    assert!(dag_of(&run.repo).milestones[0].vision_e2e_passed);
    let _ = std::fs::remove_dir_all(&run.repo);
}

#[test]
fn round_six_goes_to_a_person_with_a_card_summarising_all_rounds() {
    let run = run_rounds("hs-rounds-cap", "max_replans_per_subject = 1", 99, None);
    assert_eq!(run.state.status, RunStatus::Blocked);
    assert_eq!(
        run.planner_subjects.len(),
        5,
        "five rounds reached the planner (the default cap)"
    );
    assert!(run.state.needs_human.contains_key("review:milestone:m1"));
    let reason = &run.state.needs_human["review:milestone:m1"];
    for n in 1..=5 {
        assert!(
            reason.contains(&format!("round {n}: 1 fix ticket(s) - problem number {n}")),
            "{reason}"
        );
    }
    assert!(
        reason.contains("5 times") && reason.contains("problem number 6"),
        "{reason}"
    );
    let card = read_board(&run.repo)
        .unwrap()
        .into_iter()
        .find(|e| e.subject == "review:milestone:m1" && e.body.contains("Left for a human"))
        .expect("a card for the person");
    assert!(card.body.contains("round 3:"), "{}", card.body);
    assert!(
        card.body.contains("prism milestone resolve m1 --note"),
        "{}",
        card.body
    );
    let _ = std::fs::remove_dir_all(&run.repo);
}

#[test]
fn a_rejected_plan_within_one_round_still_counts_toward_that_rounds_cap() {
    // The planner answers with nothing usable: both interventions of round 1 are spent on
    // retries, then a person is asked, long before the round cap.
    let run = run_rounds(
        "hs-rounds-retry",
        "max_replans_per_subject = 2",
        99,
        Some("I could not decide."),
    );
    assert_eq!(run.state.status, RunStatus::Blocked);
    assert_eq!(run.planner_subjects, vec!["review:milestone:m1"; 2]);
    assert_eq!(run.state.review_rounds["review:milestone:m1"].len(), 1);
    assert!(run.state.needs_human.contains_key("review:milestone:m1"));
    let _ = std::fs::remove_dir_all(&run.repo);
}

fn prism(args: &[&str]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_prism"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn prism_milestone_resolve_answers_a_milestone_card_directly_and_through_a_live_runs_inbox() {
    let run = run_rounds("hs-cli", "max_replans_per_subject = 1", 99, None);
    let repo = run.repo.clone();
    let root = repo.to_str().unwrap();
    assert!(run.state.needs_human.contains_key("review:milestone:m1"));

    // The ticket command points at the milestone command instead of "unknown ticket".
    for subject in ["review:milestone:m1", "milestone:m1"] {
        let out = prism(&[
            "ticket",
            "resolve",
            subject,
            "--note",
            "x",
            "--workspace",
            root,
        ]);
        assert!(!out.status.success());
        let text = String::from_utf8_lossy(&out.stderr).to_string()
            + &String::from_utf8_lossy(&out.stdout);
        assert!(
            text.contains("prism milestone resolve m1 --note"),
            "{subject}: {text}"
        );
        assert!(!text.contains("unknown ticket"), "{text}");
    }
    // `prism status` names the command.
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_prism"))
        .arg("status")
        .current_dir(&repo)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&status.stdout).to_string()
        + &String::from_utf8_lossy(&status.stderr);
    assert!(
        text.contains("Waiting for you: milestone m1")
            && text.contains("prism milestone resolve m1"),
        "{text}"
    );

    // A live run (this process holds the lock): the answer is queued in the inbox.
    let lock = prism_core::RunLock::acquire(&repo).unwrap();
    let out = prism(&[
        "milestone",
        "resolve",
        "m1",
        "--note",
        "dropped the criterion",
        "--workspace",
        root,
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let inbox = std::fs::read_to_string(repo.join(".prism/state/inbox.jsonl")).unwrap();
    assert!(
        inbox.contains("\"resolve_milestone\"")
            && inbox.contains("\"m1\"")
            && inbox.contains("dropped the criterion"),
        "{inbox}"
    );
    assert!(load_run_state(&repo)
        .unwrap()
        .unwrap()
        .needs_human
        .contains_key("review:milestone:m1"));
    drop(lock);
    std::fs::remove_file(repo.join(".prism/state/inbox.jsonl")).unwrap();

    // No run: applied directly; the milestone is released and everything of its rounds is gone.
    let out = prism(&[
        "milestone",
        "resolve",
        "review:milestone:m1",
        "--note",
        "decided",
        "--workspace",
        root,
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let after = load_run_state(&repo).unwrap().unwrap();
    assert!(after.needs_human.is_empty() && after.reviews.is_empty());
    assert!(after.review_rounds.is_empty());
    // A missing note is refused.
    let out = prism(&["milestone", "resolve", "m1", "--workspace", root]);
    assert!(!out.status.success());
    let _ = std::fs::remove_dir_all(&repo);
}
