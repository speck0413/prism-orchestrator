//! An immediate stop during a pool run interrupts every worker and requeues their steps, and no
//! further ticket is picked. Its own test binary with a single test: the shutdown flag is
//! process-wide.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::{
    clear_shutdown_request, request_shutdown, run_orchestrator, shutdown_requested, RunStatus,
    TicketStatus,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn a_stop_interrupts_all_workers_requeues_their_steps_and_picks_nothing_new() {
    let repo = init_workspace(
        "pool-stop",
        &Cfg::default(),
        "implement",
        &[("A", &[]), ("B", &[]), ("C", &[])],
        None,
    );
    let b_running = Arc::new(AtomicBool::new(false));
    let b_running_c = Arc::clone(&b_running);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            match env_val(inv, "PRISM_TICKET_ID").as_str() {
                "A" => {
                    // Stop once B is in flight too, as SIGTERM would, killing the agents.
                    let start = Instant::now();
                    while !b_running_c.load(Ordering::SeqCst)
                        && start.elapsed() < Duration::from_secs(20)
                    {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    request_shutdown();
                }
                _ => {
                    b_running_c.store(true, Ordering::SeqCst);
                    let start = Instant::now();
                    while !shutdown_requested() && start.elapsed() < Duration::from_secs(20) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            }
            failure(143, "", "terminated")
        }),
    );
    let stopped = run_orchestrator(&repo, &opts(2), &harness, &FakeCommands::all_pass()).unwrap();
    clear_shutdown_request();
    assert_eq!(stopped.status, RunStatus::Paused);
    assert!(stopped.stopped);
    assert!(stopped.active_steps.is_empty());
    for id in ["A", "B"] {
        let t = &stopped.tickets[id];
        assert_eq!(
            t.status,
            TicketStatus::InProgress,
            "{id} is requeued, not blocked"
        );
        assert!(t.escalation.is_none());
        assert_eq!(t.attempts, 0, "the interrupted step does not count");
    }
    assert!(
        harness.dispatches().iter().all(|c| c.ticket != "C"),
        "no new ticket after the stop"
    );
    let _ = std::fs::remove_dir_all(&repo);
}
