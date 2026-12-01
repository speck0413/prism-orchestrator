//! An immediate stop (the shutdown path `prism stop` triggers with SIGTERM) requeues the
//! interrupted step and the next run resumes its agent session. Its own test binary with a single
//! test: the shutdown flag is process-wide.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::cli::run_cli;
use prism_core::run_control::{run_control_status, RunPhase};
use prism_core::{
    clear_shutdown_request, load_run_state, request_shutdown, run_orchestrator, RunStatus,
    TicketStatus,
};

#[test]
fn an_immediate_stop_requeues_the_step_and_the_next_run_resumes_its_session() {
    let repo = init_workspace(
        "stop-requeue",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    // The first dispatch is killed by the shutdown (as the SIGTERM handler does to the agent).
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|_, index| {
            if index == 0 {
                request_shutdown();
                return failure(143, "", "terminated");
            }
            advance("done")
        }),
    )
    .with_client_chosen_sessions();
    let commands = FakeCommands::all_pass();

    let stopped = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(stopped.status, RunStatus::Paused);
    assert!(
        stopped.stopped,
        "the run records that it was stopped, not paused"
    );
    assert!(stopped.active_steps.is_empty());
    let t01 = &stopped.tickets["T01"];
    assert_eq!(
        t01.status,
        TicketStatus::InProgress,
        "requeued, not blocked"
    );
    assert!(t01.escalation.is_none());
    assert_eq!(t01.attempts, 0, "the interrupted step does not count");
    let session = t01.sessions["implement"].session_id.clone();
    assert!(!session.is_empty());
    let event = stopped
        .events
        .iter()
        .find(|e| e.event_type == "interrupted")
        .expect("the interruption is an event");
    assert!(event.message.contains("T01") && event.message.contains("'implement'"));
    assert!(event.message.contains("redone"), "{}", event.message);

    let persisted = load_run_state(&repo).unwrap().unwrap();
    assert!(persisted.stopped);
    let status = run_control_status(&repo).unwrap();
    assert_eq!(status.phase, RunPhase::Stopped);
    assert_eq!(status.status_line(), "Stopped");
    assert!(run_cli(["status"], &repo).unwrap().contains("Run: Stopped"));

    // `prism resume`: the same ticket, the same session.
    clear_shutdown_request();
    let resumed = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert!(!resumed.stopped);
    let calls = harness.dispatches();
    assert_eq!(calls.len(), 3, "interrupted step, redo, review: {calls:?}");
    assert_eq!(
        calls[0].session.as_deref(),
        Some(session.as_str()),
        "the harness was given this session when the step first ran"
    );
    assert_eq!(
        calls[1].session.as_deref(),
        Some(session.as_str()),
        "the redone step continues the interrupted agent session"
    );
    assert_eq!(resumed.tickets["T01"].status, TicketStatus::Verified);
    let _ = std::fs::remove_dir_all(&repo);
}
