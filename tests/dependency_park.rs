//! A ticket that reports `blocked` with kind `dependency` naming another ticket is parked on it:
//! the dependency is wired into `depends_on`, no card is raised, and the ticket runs again after
//! the other ticket is verified. A named ticket that would close a cycle is not wired.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::{read_board, run_orchestrator, AgentSignal, TicketDag, TicketStatus};
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn run_case(
    tag: &str,
    deps: &[(&str, &[&str])],
) -> (std::path::PathBuf, prism_core::RunState, usize) {
    let repo = init_workspace(
        tag,
        &Cfg {
            runner: "max_human_wait_secs = 0\nmax_replans_per_subject = 0",
            ..Cfg::default()
        },
        "implement",
        deps,
        Some("m1"),
    );
    let blocks = Arc::new(AtomicUsize::new(0));
    let blocks_c = Arc::clone(&blocks);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if env_val(inv, "PRISM_TICKET_ID") == "A"
                && blocks_c.fetch_add(1, Ordering::SeqCst) == 0
            {
                return Ok(AgentSignal::Blocked {
                    reason: "I need the store module from ticket B, which is not in my folder yet."
                        .into(),
                    notes: None,
                    kind: Some("dependency".into()),
                });
            }
            advance("ok")
        }),
    );
    let done = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    (repo, done, blocks.load(Ordering::SeqCst))
}

#[test]
fn a_dependency_block_wires_the_dependency_parks_the_ticket_and_needs_no_card() {
    let (repo, done, dispatches) = run_case("dep-park", &[("A", &[]), ("B", &[])]);
    assert_eq!(done.tickets["B"].status, TicketStatus::Verified);
    assert_eq!(done.tickets["A"].status, TicketStatus::Verified);
    assert!(dispatches >= 2, "A runs again after B: {dispatches}");
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    let a = dag.tickets.iter().find(|t| t.id == "A").unwrap();
    assert_eq!(a.depends_on, vec!["B".to_string()]);
    let board = read_board(&repo).unwrap();
    assert!(
        board
            .iter()
            .all(|e| e.meta_str("outcome") != Some("human_request")),
        "no card: {board:?}"
    );
    assert!(
        board
            .iter()
            .any(|e| e.meta_str("outcome") == Some("parked_on_dependency")),
        "the park is noted on A's thread"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_dependency_that_would_close_a_cycle_is_not_wired_and_the_block_stands() {
    let (repo, done, _) = run_case("dep-cycle", &[("A", &[]), ("B", &["A"])]);
    assert_eq!(done.tickets["A"].status, TicketStatus::Blocked);
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    assert!(dag
        .tickets
        .iter()
        .find(|t| t.id == "A")
        .unwrap()
        .depends_on
        .is_empty());
    let _ = fs::remove_dir_all(&repo);
}
