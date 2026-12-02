//! Planner plans applied to a blocked ticket: amend + resume, colliding ids, ticket kinds.
//! No agent runs; the plans are applied to an in-memory copy of a run state.

mod phase4_support;

use phase4_support::*;
use prism_core::{
    apply_plan, init_run_state_from_workspace, EscalationRecord, PlanSubject, PlannerPlan,
    PrismConfig, RunState, TicketDag, TicketStatus,
};

fn plan(value: serde_json::Value) -> PlannerPlan {
    serde_json::from_value(value).expect("plan json")
}

/// T01 queued, T09 blocked at its step cap, T10 waiting on T09; all in milestone m1.
fn blocked_workspace(tag: &str) -> (PrismConfig, RunState, TicketDag) {
    let repo = init_workspace(
        tag,
        &Cfg::default(),
        "implement",
        &[("T01", &[]), ("T09", &["T01"]), ("T10", &["T09"])],
        Some("m1"),
    );
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let dag_path = repo.join(".prism/tickets-dag.json");
    let mut dag = TicketDag::load_from_file(&dag_path).unwrap();
    // A third layer, so a slice can span two layers without reaching the output layer (CLI).
    dag.architectural_layers.push("Data".into());
    let mut rs = init_run_state_from_workspace(&repo, &dag, &dag_path, &config, 2).unwrap();
    for ticket in dag.tickets.iter_mut().filter(|t| t.id == "T09") {
        ticket.status = TicketStatus::Blocked;
    }
    let ts = rs.tickets.get_mut("T09").unwrap();
    ts.status = TicketStatus::Blocked;
    ts.escalation = Some(EscalationRecord {
        ticket_id: "T09".into(),
        kind: "step_cap".into(),
        target_planning_state: None,
        reason: "too big".into(),
        resolved: false,
        resolution_note: None,
    });
    let _ = std::fs::remove_dir_all(&repo);
    (config, rs, dag)
}

fn models() -> Vec<String> {
    vec!["fast".into(), "inkling-2-mini".into()]
}

#[test]
fn amend_plus_resume_of_the_same_ticket_is_applied_and_the_resume_is_already_satisfied() {
    let (config, mut rs, mut dag) = blocked_workspace("amend-resume");
    let outcome = apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &plan(serde_json::json!({
            "rationale": "narrow it",
            "actions": [
                {"action": "amend", "ticket_id": "T09", "description": "Narrower: one command, one test."},
                {"action": "resume", "ticket_id": "T09", "note": "go on with the narrower scope"}
            ]
        })),
    )
    .expect("amend + resume is one sound plan, not a rejection");
    assert_eq!(rs.tickets["T09"].status, TicketStatus::Queued);
    assert_eq!(
        dag.tickets
            .iter()
            .find(|t| t.id == "T09")
            .unwrap()
            .description,
        "Narrower: one command, one test."
    );
    assert!(
        outcome
            .effects
            .iter()
            .any(|e| e.body.contains("already requeued")),
        "the board says the resume was already satisfied: {:?}",
        outcome.effects
    );
}

#[test]
fn a_resume_without_any_amend_of_a_queued_ticket_is_still_rejected() {
    let (config, mut rs, mut dag) = blocked_workspace("resume-queued");
    let err = apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &plan(serde_json::json!({"actions": [
            {"action": "resume", "ticket_id": "T01", "note": "x"}
        ]})),
    )
    .unwrap_err();
    assert!(err.contains("not blocked"), "{err}");
}

#[test]
fn amend_resume_and_a_split_that_reuses_an_existing_id_are_applied_with_the_id_renamed() {
    let (config, mut rs, mut dag) = blocked_workspace("collide");
    // T01 is amended + resumed (it is queued: the resume is satisfied), T09 is split and one
    // replacement is named T09 again, another one points at it.
    let outcome = apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &plan(serde_json::json!({
            "rationale": "split it",
            "actions": [
                {"action": "amend", "ticket_id": "T09", "description": "Narrower scope."},
                {"action": "resume", "ticket_id": "T09", "note": "continue"},
                {"action": "split", "ticket_id": "T09", "inherit_work": "T09", "into": [
                    {"id": "T09", "title": "First half", "description": "does half", "acceptance_criteria": ["it works end to end"]},
                    {"id": "T10", "title": "Second half", "description": "does the rest", "acceptance_criteria": ["it works end to end"], "depends_on": ["T09"]}
                ]}
            ]
        })),
    )
    .expect("colliding ids are renamed, the plan is applied");
    let ids: Vec<&str> = dag.tickets.iter().map(|t| t.id.as_str()).collect();
    assert!(ids.contains(&"T09a") && ids.contains(&"T09b"), "{ids:?}");
    // The original T09 and T10 are untouched; the replacements are new tickets.
    assert_eq!(
        dag.tickets.iter().find(|t| t.id == "T09").unwrap().status,
        TicketStatus::Superseded
    );
    let second = dag.tickets.iter().find(|t| t.id == "T09b").unwrap();
    assert_eq!(
        second.depends_on,
        vec!["T09a".to_string()],
        "the reference to the renamed ticket follows it"
    );
    let renames: Vec<&str> = outcome
        .effects
        .iter()
        .filter(|e| e.body.contains("named a new ticket"))
        .map(|e| e.body.as_str())
        .collect();
    assert_eq!(renames.len(), 2, "both renames are recorded: {renames:?}");
    assert_eq!(outcome.splits.len(), 1);
    assert_eq!(
        outcome.splits[0].inherit_into.as_deref(),
        Some("T09a"),
        "inherit_work follows the rename"
    );
}

#[test]
fn add_tickets_with_an_existing_id_get_a_fresh_one() {
    let (config, mut rs, mut dag) = blocked_workspace("add-collide");
    apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &plan(serde_json::json!({"actions": [
            {"action": "amend", "ticket_id": "T09", "description": "Narrower scope."},
            {"action": "add_tickets", "milestone_id": "m1", "tickets": [
                {"id": "T01", "title": "Fix", "description": "fix it", "acceptance_criteria": ["it works end to end"]}
            ]}
        ]})),
    )
    .expect("applied");
    assert!(
        dag.tickets.iter().any(|t| t.id == "T11"),
        "{:?}",
        dag.tickets.iter().map(|t| &t.id).collect::<Vec<_>>()
    );
    assert_eq!(dag.tickets.iter().filter(|t| t.id == "T01").count(), 1);
}

#[test]
fn a_two_layer_ticket_without_an_output_layer_is_accepted_and_a_single_layer_one_rejected() {
    // The exact live failure: planner-created tickets that reach no output layer used to fail
    // the whole plan. Spanning two layers is the rule; reaching the user-facing layer is not.
    let (config, mut rs, mut dag) = blocked_workspace("kinds");
    apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &plan(serde_json::json!({"actions": [
            {"action": "split", "ticket_id": "T09", "inherit_work": "T09a", "into": [
                {"id": "T09a", "title": "Parser", "description": "parse", "acceptance_criteria": ["it works end to end"], "kind": "component",
                 "layers_impacted": ["Core", "Data"]},
                {"id": "T09b", "title": "Wire it", "description": "wire the parser into the CLI", "acceptance_criteria": ["it works end to end"],
                 "kind": "integration", "integrates": ["T09a"], "depends_on": ["T09a"]}
            ]}
        ]})),
    )
    .expect("two layers without an output layer is fine");
    let a = dag.tickets.iter().find(|t| t.id == "T09a").unwrap();
    assert_eq!(a.kind, prism_core::dag::TicketKind::Component);
    let b = dag.tickets.iter().find(|t| t.id == "T09b").unwrap();
    assert_eq!(b.kind, prism_core::dag::TicketKind::Integration);
    assert_eq!(b.integrates, vec!["T09a".to_string()]);
    assert!(dag.validate().is_ok());

    // A component that lives entirely in one layer is rejected, whatever its kind.
    let (config, mut rs, mut dag) = blocked_workspace("one-layer");
    let err = apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &plan(serde_json::json!({"actions": [
            {"action": "amend", "ticket_id": "T09", "description": "Narrower."},
            {"action": "add_tickets", "milestone_id": "m1", "tickets": [
                {"title": "Parser", "description": "x", "acceptance_criteria": ["it works end to end"], "kind": "component", "layers_impacted": ["Core"]}
            ]}
        ]})),
    )
    .unwrap_err();
    assert!(err.contains("lives entirely in one layer"), "{err}");
}

#[test]
fn a_split_must_keep_the_user_facing_behaviour() {
    let (config, mut rs, mut dag) = blocked_workspace("horizontal");
    let err = apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &plan(serde_json::json!({"actions": [
            {"action": "split", "ticket_id": "T09", "into": [
                {"id": "T09a", "title": "A", "description": "a", "acceptance_criteria": ["it works end to end"], "kind": "component", "layers_impacted": ["Core", "Data"]},
                {"id": "T09b", "title": "B", "description": "b", "acceptance_criteria": ["it works end to end"], "kind": "component", "layers_impacted": ["Core", "Data"]}
            ]}
        ]})),
    )
    .unwrap_err();
    assert!(err.contains("user-facing"), "{err}");
}

#[test]
fn planner_created_tickets_need_acceptance_criteria_at_most_three_and_may_set_owned_paths() {
    let split = |ticket: serde_json::Value| {
        plan(serde_json::json!({"actions": [
            {"action": "split", "ticket_id": "T09", "into": [ticket]}
        ]}))
    };
    // None at all: rejected through the normal feedback path, with the reason.
    let (config, mut rs, mut dag) = blocked_workspace("no-criteria");
    let err = apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &split(serde_json::json!({"id": "T09a", "title": "A", "description": "a"})),
    )
    .unwrap_err();
    assert!(err.contains("no `acceptance_criteria`"), "{err}");

    // Blank ones do not count.
    let (config, mut rs, mut dag) = blocked_workspace("blank-criteria");
    assert!(apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &split(
            serde_json::json!({"id": "T09a", "title": "A", "description": "a",
            "acceptance_criteria": ["  ", ""]})
        ),
    )
    .is_err());

    // More than three: rejected.
    let (config, mut rs, mut dag) = blocked_workspace("many-criteria");
    let err = apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &split(
            serde_json::json!({"id": "T09a", "title": "A", "description": "a",
            "acceptance_criteria": ["1", "2", "3", "4"]}),
        ),
    )
    .unwrap_err();
    assert!(err.contains("4 acceptance criteria"), "{err}");

    // Criteria and owned paths are stored on the new ticket.
    let (config, mut rs, mut dag) = blocked_workspace("with-criteria");
    apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &split(
            serde_json::json!({"id": "T09a", "title": "A", "description": "a",
            "acceptance_criteria": ["it parses a file", "it prints errors"],
            "owned_paths": ["src/parser.rs"]}),
        ),
    )
    .unwrap();
    let a = dag.tickets.iter().find(|t| t.id == "T09a").unwrap();
    assert_eq!(
        a.acceptance_criteria,
        vec!["it parses a file", "it prints errors"]
    );
    assert_eq!(a.owned_paths, vec!["src/parser.rs"]);
}

#[test]
fn replacements_get_a_fresh_smaller_allowance_and_the_lineage_is_tracked() {
    let (mut config, mut rs, mut dag) = blocked_workspace("allowance");
    // The planner is switched on (the fixture turns it off).
    config.runner.as_mut().unwrap().max_replans_per_subject = 3;
    // The parent used all three of its interventions.
    rs.replan_attempts.insert("T09".into(), 3);
    apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &plan(serde_json::json!({"actions": [
            {"action": "split", "ticket_id": "T09", "into": [
                {"id": "T09a", "title": "A", "description": "a", "acceptance_criteria": ["works"]},
                {"id": "T09b", "title": "B", "description": "b", "acceptance_criteria": ["works"]}
            ]},
            {"action": "add_tickets", "milestone_id": "m1", "tickets": [
                {"id": "T20", "title": "Fix", "description": "fix", "acceptance_criteria": ["works"]}
            ]}
        ]})),
    )
    .unwrap();
    let max = config.runner_config().max_replans_per_subject;
    let allowance = config.runner_config().max_replans_after_split;
    assert_eq!((max, allowance), (3, 2), "defaults");
    // Used so far = max - allowance, so each replacement may be helped `allowance` more times.
    for id in ["T09a", "T09b", "T20"] {
        assert_eq!(rs.replan_attempts[id], max - allowance, "{id}");
    }
    assert_eq!(rs.lineage_root["T09a"], "T09");
    assert_eq!(rs.lineage_root["T09b"], "T09");
    assert_eq!(rs.lineage_root["T20"], "milestone:m1");
}

fn base_fix_plan(test_change: Option<&str>) -> PlannerPlan {
    let mut ticket = serde_json::json!({
        "title": "Raise the OCR e2e timeout",
        "description": "The vitest testTimeout of 60 s is shorter than the cargo check the test runs under load.",
        "acceptance_criteria": ["`npm run test:e2e` passes on the integration branch"],
        "owned_paths": ["tests/e2e/ocr-module.e2e.ts"]
    });
    if let Some(kind) = test_change {
        ticket["test_change"] = serde_json::json!(kind);
    }
    plan(serde_json::json!({"rationale": "timeout", "actions": [
        {"action": "add_tickets", "tickets": [ticket]}
    ]}))
}

#[test]
fn a_base_fix_ticket_may_own_a_test_file_only_for_a_timeout_or_config_change() {
    let subject = PlanSubject::Base("npm run test:e2e".into());
    // Without the declaration a test file is still refused.
    let (config, mut rs, mut dag) = blocked_workspace("base-fix-test-file");
    let err = apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &subject,
        &base_fix_plan(None),
    )
    .unwrap_err();
    assert!(err.contains("must not own tests"), "{err}");
    // Declared as a timeout change: accepted, and the ticket tells its reviewers what may not change.
    let (config, mut rs, mut dag) = blocked_workspace("base-fix-timeout");
    apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &subject,
        &base_fix_plan(Some("timeout")),
    )
    .unwrap();
    let fix = dag.tickets.last().unwrap();
    assert!(fix
        .owned_paths
        .contains(&"tests/e2e/ocr-module.e2e.ts".to_string()));
    assert!(
        fix.description.starts_with("Test timeout change only"),
        "{}",
        fix.description
    );
    assert!(
        fix.acceptance_criteria
            .iter()
            .any(|c| c.contains("no assertion")),
        "{:?}",
        fix.acceptance_criteria
    );
    // A declaration that is not a timeout or config change (assertions) is rejected.
    let (config, mut rs, mut dag) = blocked_workspace("base-fix-assertions");
    let err = apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &subject,
        &base_fix_plan(Some("assertions")),
    )
    .unwrap_err();
    assert!(err.contains("`timeout` or `config`"), "{err}");
}
