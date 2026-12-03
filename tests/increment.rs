//! "Add to this project": merging an increment into an existing plan, reopening the run state,
//! and the runner applying one that arrives while it works. Fake harnesses only.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::decisions::{CheckSource, EdgeDecision, PlanDecisions, SpecCheck, SpecRecord};
use prism_core::increment::{
    apply_increment, merge_increment, ApplyMode, IncrementError, IncrementPatch, IncrementPlan,
    IncrementPrerequisite,
};
use prism_core::run_control::{drain_inbox, ControlRequest};
use prism_core::{
    init_run_state_from_workspace, load_run_state, run_orchestrator, save_run_state, PrismConfig,
    RunStatus, Ticket, TicketDag, TicketStatus,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn ticket(id: &str, deps: &[&str]) -> Ticket {
    serde_json::from_value(serde_json::json!({
        "id": id,
        "title": format!("New {id}"),
        "description": format!("Work for {id}"),
        "status": "queued",
        "depends_on": deps,
        "layers_impacted": ["Core", "CLI"],
        "implementation_state": "implement",
        "milestone_id": null,
        "worktree_branch": null,
        "model_assignment": { "model": "fast", "rationale": "small slice" },
        "acceptance_criteria": ["It works end to end"]
    }))
    .unwrap()
}

fn patch(tickets: Vec<Ticket>) -> IncrementPatch {
    IncrementPatch {
        milestone_label: "Search".into(),
        tickets,
        spec_addendum: "Search lets people find things.".into(),
        ..IncrementPatch::default()
    }
}

fn dag_of(repo: &Path) -> TicketDag {
    TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap()
}

fn workspace(tag: &str, tickets: &[(&str, &[&str])]) -> PathBuf {
    init_workspace(tag, &Cfg::default(), "implement", tickets, Some("M1"))
}

fn mark(repo: &Path, id: &str, status: &str) {
    let path = repo.join(".prism/tickets-dag.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for t in value["tickets"].as_array_mut().unwrap() {
        if t["id"] == id {
            t["status"] = status.into();
        }
    }
    std::fs::write(path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
}

#[test]
fn ids_continue_after_the_existing_maximum_and_dependencies_on_verified_tickets_are_kept() {
    let repo = workspace("inc-ids", &[("T01", &[]), ("T07", &["T01"])]);
    mark(&repo, "T01", "verified");
    let dag = dag_of(&repo);
    let merged = merge_increment(
        &dag,
        &patch(vec![ticket("A", &["T01"]), ticket("B", &["A"])]),
    )
    .unwrap();
    assert_eq!(merged.tickets[2].id, "T08");
    assert_eq!(
        merged.tickets[2].depends_on,
        ["T01"],
        "verified dependency kept"
    );
    assert_eq!(
        merged.tickets[3].depends_on,
        ["T08"],
        "new-to-new dependency remapped"
    );
    assert!(merged
        .tickets
        .iter()
        .skip(2)
        .all(|t| t.status == TicketStatus::Queued && t.milestone_id.as_deref() == Some("M2")));
    // The finished work is untouched.
    assert_eq!(merged.tickets[0], dag.tickets[0]);
    assert_eq!(merged.tickets[1], dag.tickets[1]);
    assert_eq!(merged.architectural_layers, dag.architectural_layers);
    assert_eq!(merged.output_layers, dag.output_layers);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn the_milestone_gets_the_next_version_and_the_new_tickets() {
    let repo = workspace("inc-ms", &[("T01", &[])]);
    let merged = merge_increment(&dag_of(&repo), &patch(vec![ticket("A", &[])])).unwrap();
    assert_eq!(merged.milestones.len(), 2);
    let new = &merged.milestones[1];
    assert_eq!(new.id, "M2");
    assert_eq!(new.version, "v0.2.0");
    assert_eq!(new.label, "Search");
    assert_eq!(new.required_tickets, ["T02"]);
    assert!(!new.vision_e2e_passed);
    assert_eq!(merged.milestones[0], dag_of(&repo).milestones[0]);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn unknown_layers_and_unknown_dependencies_are_rejected() {
    let repo = workspace("inc-bad", &[("T01", &[])]);
    let dag = dag_of(&repo);
    let mut bad_layer = ticket("A", &[]);
    bad_layer.layers_impacted = vec!["Core".into(), "Mars".into()];
    assert_eq!(
        merge_increment(&dag, &patch(vec![bad_layer])).unwrap_err(),
        IncrementError::UnknownLayer {
            ticket: "T02".into(),
            layer: "Mars".into()
        }
    );
    assert_eq!(
        merge_increment(&dag, &patch(vec![ticket("A", &["T99"])])).unwrap_err(),
        IncrementError::UnknownDependency {
            ticket: "T02".into(),
            dependency: "T99".into()
        }
    );
    assert_eq!(
        merge_increment(&dag, &patch(vec![])).unwrap_err(),
        IncrementError::NoTickets
    );
    let mut no_criteria = ticket("A", &[]);
    no_criteria.acceptance_criteria.clear();
    assert!(matches!(
        merge_increment(&dag, &patch(vec![no_criteria])).unwrap_err(),
        IncrementError::NoCriteria(_)
    ));
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn superseded_dependencies_are_redirected_to_the_replacements_or_rejected() {
    let repo = workspace(
        "inc-sup",
        &[("T01", &[]), ("T02", &[]), ("T02a", &[]), ("T02b", &[])],
    );
    mark(&repo, "T02", "superseded");
    mark(&repo, "T01", "superseded");
    let dag = dag_of(&repo);
    let merged = merge_increment(&dag, &patch(vec![ticket("A", &["T02"])])).unwrap();
    assert_eq!(merged.tickets.last().unwrap().depends_on, ["T02a", "T02b"]);
    assert!(matches!(
        merge_increment(&dag, &patch(vec![ticket("A", &["T01"])])).unwrap_err(),
        IncrementError::SupersededDependency { dependency, .. } if dependency == "T01"
    ));
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_prerequisite_may_only_touch_a_queued_ticket() {
    let repo = workspace("inc-pre", &[("T01", &[]), ("T02", &[])]);
    mark(&repo, "T01", "verified");
    let dag = dag_of(&repo);
    let link = |target: &str| IncrementPrerequisite {
        new_ticket: "A".into(),
        target: target.into(),
    };
    let mut p = patch(vec![ticket("A", &[])]);
    p.prerequisite_for = vec![link("T02")];
    let merged = merge_increment(&dag, &p).unwrap();
    assert_eq!(merged.tickets[1].depends_on, ["T03"]);
    p.prerequisite_for = vec![link("T01")];
    assert!(matches!(
        merge_increment(&dag, &p).unwrap_err(),
        IncrementError::PrerequisiteNotQueued { target, .. } if target == "T01"
    ));
    let _ = std::fs::remove_dir_all(&repo);
}

fn seed_state(repo: &Path, status: RunStatus) {
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let dag_path = repo.join(".prism/tickets-dag.json");
    let dag = dag_of(repo);
    let mut state = init_run_state_from_workspace(repo, &dag, &dag_path, &config, 2).unwrap();
    state.status = status;
    save_run_state(repo, &state).unwrap();
}

fn plan_for(p: IncrementPatch) -> IncrementPlan {
    IncrementPlan::new(p)
}

#[test]
fn a_completed_run_reopens_with_acceptance_reset_and_the_spec_and_record_grow() {
    let repo = workspace("inc-done", &[("T01", &[])]);
    mark(&repo, "T01", "verified");
    // Earlier record and spec.
    std::fs::create_dir_all(repo.join("docs")).unwrap();
    std::fs::write(repo.join("docs/PRD.md"), "# Product\n\nIt does things.\n").unwrap();
    SpecRecord {
        checks: vec![SpecCheck {
            text: "Earlier check".into(),
            source: CheckSource::UserConfirmed,
            user_will_verify: false,
        }],
        decisions: vec![EdgeDecision {
            question: "Earlier question?".into(),
            choice: "Earlier answer".into(),
            user_decided: true,
            decided_by: String::new(),
        }],
        clarifications: Vec::new(),
    }
    .save(&repo)
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "earlier"]);
    seed_state(&repo, RunStatus::Completed);
    let mut rs = load_run_state(&repo).unwrap().unwrap();
    rs.milestones_completed = vec!["M1".into()];
    rs.acceptance = Some(prism_core::runner::AcceptanceState {
        phase: prism_core::runner::AcceptancePhase::Finished,
        outcome: Some("released".into()),
        ..Default::default()
    });
    save_run_state(&repo, &rs).unwrap();
    let mut dag = dag_of(&repo);
    dag.milestones[0].vision_e2e_passed = true;
    dag.save_to_file(repo.join(".prism/tickets-dag.json"))
        .unwrap();

    let mut p = patch(vec![ticket("A", &["T01"])]);
    p.decisions = PlanDecisions {
        checks: vec![SpecCheck {
            text: "Search finds a word".into(),
            source: CheckSource::AgentProposed,
            user_will_verify: true,
        }],
        decisions: Vec::new(),
    };
    let mode = apply_increment(&repo, &plan_for(p)).unwrap();
    assert!(
        matches!(mode, ApplyMode::Written { commit: Some(_) }),
        "{mode:?}"
    );

    let rs = load_run_state(&repo).unwrap().unwrap();
    assert_eq!(rs.status, RunStatus::Paused, "reopened");
    assert!(rs.acceptance.is_none(), "release acceptance runs again");
    assert_eq!(
        rs.milestones_completed,
        ["M1"],
        "earlier milestone stays passed"
    );
    assert_eq!(rs.tickets["T02"].status, TicketStatus::Queued);
    let dag = dag_of(&repo);
    assert!(dag.milestones[0].vision_e2e_passed);
    assert_eq!(dag.milestones.len(), 2);
    assert_eq!(dag.tickets[1].depends_on, ["T01"]);

    let spec = std::fs::read_to_string(repo.join("docs/PRD.md")).unwrap();
    assert!(spec.starts_with("# Product\n\nIt does things."), "{spec}");
    assert!(
        spec.contains("## Increment 1: Search\n\nSearch lets people find things."),
        "{spec}"
    );
    let record = SpecRecord::load(&repo);
    let checks: Vec<&str> = record.checks.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(checks, ["Earlier check", "Search finds a word"]);
    assert_eq!(record.decisions.len(), 1, "earlier decisions survive");
    assert_eq!(
        run_git(&repo, &["log", "-1", "--format=%s"]).trim(),
        "plan: add increment \"Search\""
    );

    // A second increment numbers itself on.
    apply_increment(&repo, &plan_for(patch(vec![ticket("B", &[])]))).unwrap();
    let spec = std::fs::read_to_string(repo.join("docs/PRD.md")).unwrap();
    assert!(spec.contains("## Increment 2: Search"), "{spec}");
    assert_eq!(dag_of(&repo).milestones[2].version, "v0.3.0");
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_blocked_run_keeps_its_blockers() {
    let repo = workspace("inc-blocked", &[("T01", &[])]);
    seed_state(&repo, RunStatus::Blocked);
    let mut rs = load_run_state(&repo).unwrap().unwrap();
    rs.tickets.get_mut("T01").unwrap().status = TicketStatus::Blocked;
    rs.needs_human.insert("T01".into(), "needs a person".into());
    save_run_state(&repo, &rs).unwrap();
    apply_increment(&repo, &plan_for(patch(vec![ticket("A", &[])]))).unwrap();
    let rs = load_run_state(&repo).unwrap().unwrap();
    assert_eq!(rs.status, RunStatus::Blocked);
    assert!(rs.needs_human.contains_key("T01"));
    assert_eq!(rs.tickets["T01"].status, TicketStatus::Blocked);
    assert_eq!(rs.tickets["T02"].status, TicketStatus::Queued);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_bad_increment_writes_and_queues_nothing() {
    let repo = workspace("inc-nothing", &[("T01", &[])]);
    let err = apply_increment(&repo, &plan_for(patch(vec![ticket("A", &["nope"])]))).unwrap_err();
    assert!(err.contains("unknown ticket"), "{err}");
    assert_eq!(dag_of(&repo).milestones.len(), 1);
    assert!(!repo.join("docs/PRD.md").exists());
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn an_active_run_gets_the_increment_in_its_inbox_and_the_runner_applies_it() {
    let repo = workspace("inc-live", &[("A", &[])]);
    let applied = Arc::new(AtomicBool::new(false));
    let applied_c = Arc::clone(&applied);
    let repo_c = repo.clone();
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |_, index| {
            if index == 0 && !applied_c.swap(true, Ordering::SeqCst) {
                // The run lock names this process, so the run counts as active.
                let mode =
                    apply_increment(&repo_c, &plan_for(patch(vec![ticket("N", &["A"])]))).unwrap();
                assert_eq!(mode, ApplyMode::Queued);
                let raw = std::fs::read_to_string(repo_c.join(".prism/state/inbox.jsonl")).unwrap();
                assert!(raw.contains("append_increment"), "{raw}");
                let queued: ControlRequest =
                    serde_json::from_str(raw.lines().next().unwrap()).unwrap();
                assert!(matches!(queued, ControlRequest::AppendIncrement { .. }));
                assert_eq!(
                    dag_of(&repo_c).milestones.len(),
                    1,
                    "the runner owns the DAG"
                );
            }
            advance("ok")
        }),
    );
    let commands = FakeCommands::all_pass();
    let done = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert!(applied.load(Ordering::SeqCst));
    assert_eq!(
        done.tickets["T01"].status,
        TicketStatus::Verified,
        "new ticket ran"
    );
    assert_eq!(done.status, RunStatus::Completed);
    assert!(drain_inbox(&repo).unwrap().is_empty());
    let dag = dag_of(&repo);
    assert_eq!(dag.milestones.len(), 2);
    assert!(dag.milestones.iter().all(|m| m.vision_e2e_passed));
    assert_eq!(dag.tickets[1].depends_on, ["A"]);
    let spec = std::fs::read_to_string(repo.join("docs/PRD.md")).unwrap();
    assert!(spec.contains("## Increment 1: Search"), "{spec}");
    let _ = std::fs::remove_dir_all(&repo);
}
