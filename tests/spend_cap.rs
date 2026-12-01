//! The run-level spend cap `[runner] max_run_usd`: once the cost the harnesses reported reaches
//! it, nothing new starts, what is in flight finishes, and the run pauses with one card. Raising
//! the cap and running again continues. Fakes only.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::cli::run_cli;
use prism_core::{load_run_state, read_board, run_orchestrator, RunStatus, TicketStatus};
use std::fs;
use std::path::Path;

/// Every fake dispatch reports this cost: $0.10.
const DISPATCH_MICRO_USD: u64 = 100_000;

fn set_cap(repo: &Path, cap: &str) {
    let path = repo.join("prism.config.toml");
    let text = fs::read_to_string(&path).unwrap();
    let text = text
        .lines()
        .filter(|l| !l.trim_start().starts_with("max_run_usd"))
        .collect::<Vec<_>>()
        .join("\n");
    let text = text.replacen("[runner]", &format!("[runner]\nmax_run_usd = {cap}"), 1);
    fs::write(&path, text).unwrap();
}

fn harness() -> FakeHarness {
    FakeHarness::always_advance("opencode").with_cost_micro_usd(DISPATCH_MICRO_USD)
}

fn cards(repo: &Path) -> Vec<prism_core::BoardEntry> {
    read_board(repo)
        .unwrap()
        .into_iter()
        .filter(|e| e.meta_str("outcome") == Some("spend_cap"))
        .collect()
}

#[test]
fn a_run_that_reaches_the_cap_stops_dispatching_pauses_with_one_card_and_continues_when_the_cap_is_raised(
) {
    let repo = init_workspace(
        "cap-chain",
        &Cfg {
            runner: "max_run_usd = 0.45",
            ..Cfg::default()
        },
        "implement",
        &[
            ("T1", &[]),
            ("T2", &["T1"]),
            ("T3", &["T2"]),
            ("T4", &["T3"]),
        ],
        Some("m1"),
    );
    let first = harness();
    let done = run_orchestrator(&repo, &opts(1), &first, &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Paused, "{:#?}", done.events);
    let dispatched = first.dispatches().len();
    // A ticket in flight runs all its steps (three dispatches); the cap is checked before a ticket
    // starts: T1 ends at $0.30 (under), T2 starts and ends at $0.60 (over), T3 never starts.
    assert_eq!(dispatched, 6, "{:?}", first.dispatches());
    let spent: u64 = done.usage_by_model.values().map(|u| u.cost_micro_usd).sum();
    assert_eq!(spent, 6 * DISPATCH_MICRO_USD);
    assert!(
        done.tickets
            .values()
            .any(|t| t.status != TicketStatus::Verified),
        "work is left"
    );
    let cards_now = cards(&repo);
    assert_eq!(cards_now.len(), 1, "{cards_now:#?}");
    let body = &cards_now[0].body;
    assert!(body.contains("0.60"), "what was spent: {body}");
    assert!(body.contains("0.45"), "the cap: {body}");
    assert!(body.contains("max_run_usd"), "how to continue: {body}");
    let pending_ids: Vec<_> = ["T1", "T2", "T3", "T4"]
        .into_iter()
        .filter(|id| {
            done.tickets
                .get(*id)
                .is_none_or(|t| t.status != TicketStatus::Verified)
        })
        .collect();
    assert!(!pending_ids.is_empty());
    for id in &pending_ids {
        assert!(body.contains(id), "pending {id}: {body}");
    }

    // `prism status` shows the cap and what was spent.
    let status = run_cli(["status"], &repo).unwrap();
    assert!(status.contains("Spend: $0.60 of $0.45"), "{status}");

    // Running again without raising the cap stops at once, with another card and no dispatch.
    let again = harness();
    let still = run_orchestrator(&repo, &opts(1), &again, &FakeCommands::all_pass()).unwrap();
    assert_eq!(still.status, RunStatus::Paused);
    assert!(again.dispatches().is_empty(), "{:?}", again.dispatches());

    // Raise the cap in the config and run again: the run continues to the end.
    set_cap(&repo, "100.0");
    let second = harness();
    let finished = run_orchestrator(&repo, &opts(1), &second, &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        finished.status,
        RunStatus::Completed,
        "{:#?}",
        finished.events
    );
    assert!(finished
        .tickets
        .values()
        .all(|t| t.status == TicketStatus::Verified));
    assert!(!second.dispatches().is_empty());
    let status = run_cli(["status"], &repo).unwrap();
    assert!(status.contains("of $100.00"), "{status}");
    assert!(load_run_state(&repo).unwrap().is_some());
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn work_already_running_when_the_cap_is_reached_finishes_and_nothing_new_starts() {
    let repo = init_workspace(
        "cap-parallel",
        &Cfg {
            runner: "max_run_usd = 0.05",
            ..Cfg::default()
        },
        "implement",
        &[("A", &[]), ("B", &[]), ("C", &["A", "B"])],
        Some("m1"),
    );
    let first = harness();
    let done = run_orchestrator(&repo, &opts(2), &first, &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Paused, "{:#?}", done.events);
    // C waits for both and was never started; A and B each ran their step in flight.
    assert!(first.dispatches().iter().all(|c| c.ticket != "C"));
    assert!(done
        .tickets
        .get("C")
        .is_none_or(|t| t.status != TicketStatus::Verified));
    assert_eq!(cards(&repo).len(), 1);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_run_with_no_cap_is_not_paused_and_a_cap_crossed_before_the_milestone_check_pauses_then_finishes(
) {
    let repo = init_workspace(
        "cap-none",
        &Cfg::default(),
        "implement",
        &[("T1", &[])],
        Some("m1"),
    );
    let done = run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert!(cards(&repo).is_empty());
    let status = run_cli(["status"], &repo).unwrap();
    assert!(
        status.contains("Spend: $") && status.contains("(no cap set)"),
        "{status}"
    );
    let _ = fs::remove_dir_all(&repo);

    // A cap crossed before the milestone check ran leaves that check to do: pause, and finish
    // it once the cap is raised.
    let repo = init_workspace(
        "cap-last",
        &Cfg {
            runner: "max_run_usd = 0.01",
            ..Cfg::default()
        },
        "implement",
        &[("T1", &[])],
        Some("m1"),
    );
    let done = run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Paused, "{:#?}", done.events);
    assert_eq!(cards(&repo).len(), 1);
    set_cap(&repo, "100.0");
    let done = run_orchestrator(&repo, &opts(1), &harness(), &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    let _ = fs::remove_dir_all(&repo);
}
