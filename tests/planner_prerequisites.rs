//! A planner plan that adds tickets a blocked subject needs must make the subject wait for them:
//! `prerequisite_for` on `add_tickets` (and `split`) adds the new ids to the subject's
//! `depends_on`, and a plan that resumes the subject without wiring them draws a warning.
//! Fakes only.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::{
    apply_plan, init_run_state_from_workspace, load_run_state, read_board, run_orchestrator,
    AgentSignal, BoardKind, EscalationRecord, PlanSubject, PlannerPlan, PrismConfig, RunStatus,
    TicketDag, TicketStatus,
};
use std::sync::{Arc, Mutex};

fn fenced(plan: serde_json::Value) -> String {
    format!(
        "```json\n{}\n```\n",
        serde_json::to_string_pretty(&plan).unwrap()
    )
}

fn new_ticket(id: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id, "title": format!("Prerequisite {id}"),
        "description": "What T094 is missing",
        "acceptance_criteria": ["it exists on the integration branch"],
        "owned_paths": ["src/"], "layers_impacted": ["Core", "CLI"]
    })
}

/// T094 escalates once; the planner adds T094a and T094b and resumes T094. `wire`: the plan names
/// T094 in `prerequisite_for`. Returns what the run state said about T094a and T094b at the
/// moment T094 was dispatched the second time, and the final state.
fn run_case(
    wire: bool,
    tag: &str,
) -> (
    Vec<String>,
    prism_core::RunState,
    std::path::PathBuf,
    Vec<String>,
) {
    let repo = init_workspace(
        tag,
        &Cfg {
            runner: "max_replans_per_subject = 3",
            ..Cfg::default()
        },
        "implement",
        &[("T094", &[])],
        Some("m1"),
    );
    let first = Arc::new(Mutex::new(true));
    let at_redispatch: Arc<Mutex<Vec<String>>> = Arc::default();
    let order: Arc<Mutex<Vec<String>>> = Arc::default();
    let (repo_c, seen_c, order_c) = (repo.clone(), Arc::clone(&at_redispatch), Arc::clone(&order));
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            let (t, s) = (
                env_val(inv, "PRISM_TICKET_ID"),
                env_val(inv, "PRISM_STATE_ID"),
            );
            if s == "implement" {
                order_c.lock().unwrap().push(t.clone());
            }
            if s == "planner" {
                let dir = std::path::PathBuf::from(env_val(inv, "PRISM_SCRATCH"));
                std::fs::create_dir_all(dir.join("target")).unwrap();
                std::fs::write(dir.join("target/big.bin"), vec![b'x'; 1_500_000]).unwrap();
                std::fs::write(dir.join("planner.log"), "thinking").unwrap();
            }
            if t == "T094" && s == "implement" {
                let mut first = first.lock().unwrap();
                if *first {
                    *first = false;
                    return Ok(AgentSignal::EscalateToPlanning {
                        target_planning_state: "decomposition".into(),
                        reason: "needs two pieces that do not exist yet".into(),
                        notes: None,
                    });
                }
                let rs = load_run_state(&repo_c).unwrap().unwrap();
                for id in ["T094a", "T094b"] {
                    seen_c
                        .lock()
                        .unwrap()
                        .push(format!("{id}={:?}", rs.tickets[id].status));
                }
            }
            advance("ok")
        }),
    )
    .with_stdout_prefix(Box::new(move |inv| {
        if env_val(inv, "PRISM_STATE_ID") != "planner" {
            return String::new();
        }
        let mut add = serde_json::json!({
            "action": "add_tickets", "milestone_id": "m1",
            "tickets": [new_ticket("T094a"), new_ticket("T094b")]
        });
        if wire {
            add["prerequisite_for"] = serde_json::json!(["T094"]);
        }
        fenced(serde_json::json!({
            "rationale": "T094 needs two prerequisites",
            "actions": [
                add,
                {"action": "resume", "ticket_id": "T094",
                 "note": "Use T094a and T094b once they are merged."}
            ]
        }))
    }));
    let done = run_orchestrator(&repo, &opts(2), &harness, &FakeCommands::all_pass()).unwrap();
    let seen = at_redispatch.lock().unwrap().clone();
    let order = order.lock().unwrap().clone();
    (seen, done, repo, order)
}

#[test]
fn a_resumed_subject_is_not_dispatched_until_its_new_prerequisites_are_verified() {
    let (seen, done, repo, order) = run_case(true, "pq-wired");
    assert_eq!(
        done.status,
        RunStatus::Completed,
        "{:?} {:#?}",
        done.needs_human,
        done.events.iter().map(|e| &e.message).collect::<Vec<_>>()
    );
    assert!(done
        .tickets
        .values()
        .all(|t| t.status == TicketStatus::Verified));
    assert_eq!(
        seen,
        vec!["T094a=Verified".to_string(), "T094b=Verified".to_string()],
        "T094 waited for both"
    );
    let last = order.iter().rposition(|t| t == "T094").unwrap();
    assert!(
        order.iter().position(|t| t == "T094a").unwrap() < last
            && order.iter().position(|t| t == "T094b").unwrap() < last,
        "{order:?}"
    );
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    let t094 = dag.tickets.iter().find(|t| t.id == "T094").unwrap();
    assert!(t094.depends_on.contains(&"T094a".to_string()));
    assert!(t094.depends_on.contains(&"T094b".to_string()));
    // The planner subject is resolved: its scratch is gone, a small log residue is archived.
    assert!(!repo.join(".prism/state/scratch/planner-T094").exists());
    assert!(repo
        .join(".prism/state/scratch-archive/planner-T094/planner.log")
        .is_file());
    assert!(!repo
        .join(".prism/state/scratch-archive/planner-T094/target")
        .exists());
    let board = read_board(&repo).unwrap();
    assert!(board.iter().any(|e| e.subject == "T094"
        && e.kind == BoardKind::Decision
        && e.body.contains("prerequisites of T094")));
    assert!(
        !board.iter().any(|e| e.body.contains("WARNING")),
        "a wired plan draws no warning"
    );
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn without_prerequisite_for_the_subject_is_dispatched_early_and_the_board_warns() {
    let (seen, _done, repo, _order) = run_case(false, "pq-unwired");
    // The unwired plan is the bug: T094 does not wait for the new tickets...
    assert!(
        seen.iter().any(|s| !s.ends_with("=Verified")),
        "T094 was dispatched before its prerequisites merged: {seen:?}"
    );
    // ...and the decision says so.
    let board = read_board(&repo).unwrap();
    let warning = board
        .iter()
        .find(|e| {
            e.subject == "T094" && e.kind == BoardKind::Decision && e.body.contains("WARNING")
        })
        .expect("a warning on T094's thread");
    assert!(warning.body.contains("T094a, T094b"), "{}", warning.body);
    assert!(
        warning.body.contains("prerequisite_for"),
        "{}",
        warning.body
    );
    let _ = std::fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// apply_plan on its own
// ---------------------------------------------------------------------------------------------

fn blocked_workspace(tag: &str) -> (PrismConfig, prism_core::RunState, TicketDag) {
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

fn plan(value: serde_json::Value) -> PlannerPlan {
    serde_json::from_value(value).expect("plan json")
}

fn models() -> Vec<String> {
    vec!["fast".into(), "inkling-2-mini".into()]
}

#[test]
fn prerequisite_for_adds_the_new_ids_to_depends_on_and_split_accepts_it_too() {
    let (config, mut rs, mut dag) = blocked_workspace("pq-unit");
    apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &plan(serde_json::json!({
            "rationale": "prerequisite",
            "actions": [
                {"action": "add_tickets", "prerequisite_for": ["T09"], "tickets": [new_ticket("T09x")]},
                {"action": "resume", "ticket_id": "T09", "note": "after T09x"}
            ]
        })),
    )
    .unwrap();
    let t09 = dag.tickets.iter().find(|t| t.id == "T09").unwrap();
    assert_eq!(t09.depends_on, vec!["T01".to_string(), "T09x".to_string()]);
    assert_eq!(rs.tickets["T09"].status, TicketStatus::Queued);
    assert!(dag.ready_tickets().iter().all(|t| t.id != "T09"));

    // `split` of another ticket whose replacements are also prerequisites of T09.
    let (config, mut rs, mut dag) = blocked_workspace("pq-split");
    apply_plan(
        &mut rs,
        &mut dag,
        &config,
        &models(),
        &PlanSubject::Ticket("T09".into()),
        &plan(serde_json::json!({
            "rationale": "split T01 and wait for it",
            "actions": [
                {"action": "split", "ticket_id": "T01", "prerequisite_for": ["T09"],
                 "into": [new_ticket("T01a"), new_ticket("T01b")]},
                {"action": "resume", "ticket_id": "T09", "note": "go"}
            ]
        })),
    )
    .unwrap();
    let t09 = dag.tickets.iter().find(|t| t.id == "T09").unwrap();
    assert!(t09.depends_on.contains(&"T01a".to_string()));
    assert!(t09.depends_on.contains(&"T01b".to_string()));
}

#[test]
fn prerequisite_for_rejects_unknown_finished_and_cyclic_targets() {
    let reject = |tag: &str, action: serde_json::Value| -> String {
        let (config, mut rs, mut dag) = blocked_workspace(tag);
        apply_plan(
            &mut rs,
            &mut dag,
            &config,
            &models(),
            &PlanSubject::Ticket("T09".into()),
            &plan(serde_json::json!({"rationale": "x", "actions": [
                action,
                {"action": "resume", "ticket_id": "T09", "note": "go"}
            ]})),
        )
        .unwrap_err()
    };
    let unknown = reject(
        "pq-unknown",
        serde_json::json!({"action": "add_tickets", "prerequisite_for": ["T99"], "tickets": [new_ticket("N1")]}),
    );
    assert!(unknown.contains("unknown ticket 'T99'"), "{unknown}");
    // T10 waits on T09, so a prerequisite of T09 that depends on T10 is a cycle.
    let mut cyclic = new_ticket("N2");
    cyclic["depends_on"] = serde_json::json!(["T10"]);
    let cycle = reject(
        "pq-cycle",
        serde_json::json!({"action": "add_tickets", "prerequisite_for": ["T09"], "tickets": [cyclic]}),
    );
    assert!(cycle.contains("cycle"), "{cycle}");
}
