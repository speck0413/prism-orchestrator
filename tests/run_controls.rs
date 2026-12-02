//! Run controls from the CLI (`prism pause|stop|resume|status`, `prism ticket resolve`) and the
//! run-control status the desktop app shows. Fake harnesses and a fake command runner only.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::cli::run_cli;
use prism_core::run_control::{run_control_status, RunPhase};
use prism_core::runner::ActiveStep;
use prism_core::{
    init_run_state_from_workspace, load_run_state, run_orchestrator, save_run_state,
    EscalationRecord, PrismConfig, RunStatus, TicketDag, TicketStatus,
};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn wait_until(what: &str, timeout: Duration, mut cond: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !cond() {
        assert!(start.elapsed() < timeout, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A long-running child standing in for another process that holds the run lock.
fn fake_lock_holder(repo: &Path, embedded: bool) -> (u32, std::thread::JoinHandle<Option<i32>>) {
    let mut child: Child = Command::new("sleep")
        .arg("60")
        .stdout(Stdio::null())
        .spawn()
        .expect("spawn sleep");
    let pid = child.id();
    let lock = repo.join(".prism/state/run.lock");
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    std::fs::write(
        &lock,
        if embedded {
            format!("{pid}\nembedded\n")
        } else {
            format!("{pid}\n")
        },
    )
    .unwrap();
    // Reap it as soon as it dies so the PID is really gone, not a zombie.
    let waiter = std::thread::spawn(move || {
        use std::os::unix::process::ExitStatusExt;
        child.wait().ok().and_then(|s| s.signal())
    });
    (pid, waiter)
}

fn seeded_state(repo: &Path) {
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let dag_path = repo.join(".prism/tickets-dag.json");
    let dag = TicketDag::load_from_file(&dag_path).unwrap();
    let mut state = init_run_state_from_workspace(repo, &dag, &dag_path, &config, 2).unwrap();
    state.status = RunStatus::Running;
    state
        .active_steps
        .push(ActiveStep::agent("T01", "implement", "opencode / fast", 0));
    save_run_state(repo, &state).unwrap();
}

#[test]
fn pause_waits_for_in_flight_steps_and_status_names_the_agents_working() {
    let repo = init_workspace(
        "ctl-pause",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    assert!(run_cli(["pause"], &repo)
        .unwrap()
        .contains("No run is active"));

    let waiting = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let (waiting_c, release_c) = (Arc::clone(&waiting), Arc::clone(&release));
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |_, index| {
            if index == 0 {
                waiting_c.store(true, Ordering::SeqCst);
                while !release_c.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            advance("ok")
        }),
    );
    let commands = FakeCommands::all_pass();

    let paused = std::thread::scope(|scope| {
        let _unblock = ReleaseGuard(Arc::clone(&release));
        let run = scope.spawn(|| run_orchestrator(&repo, &opts(1), &harness, &commands));
        wait_until("agent in flight", Duration::from_secs(20), || {
            waiting.load(Ordering::SeqCst)
        });

        let status = run_cli(["status"], &repo).unwrap();
        assert!(
            status.contains("Run: Running · 1 agent working"),
            "{status}"
        );
        assert!(status.contains("Working: T01 step 'implement'"), "{status}");
        assert_eq!(run_control_status(&repo).unwrap().phase, RunPhase::Running);

        let out = run_cli(["pause"], &repo).unwrap();
        assert!(out.contains("Pause requested"), "{out}");
        assert!(out.contains("T01"), "{out}");
        let status = run_cli(["status"], &repo).unwrap();
        assert!(
            status.contains("Run: Pausing — waiting for T01 to finish their step"),
            "{status}"
        );
        assert!(status.contains("pause pending"), "{status}");

        release.store(true, Ordering::SeqCst);
        run.join().unwrap().expect("run pauses cleanly")
    });
    assert_eq!(paused.status, RunStatus::Paused);
    assert!(paused.active_steps.is_empty());
    assert_eq!(harness.dispatches().len(), 1, "the in-flight step finished");
    assert_ne!(paused.tickets["T01"].status, TicketStatus::Verified);
    let status = run_cli(["status"], &repo).unwrap();
    assert!(status.contains("Run: Paused"), "{status}");
    let _ = std::fs::remove_dir_all(&repo);
}

struct ReleaseGuard(Arc<AtomicBool>);

impl Drop for ReleaseGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn resume_refuses_while_a_run_is_active_and_stop_signals_it_and_lists_interrupted_steps() {
    let repo = init_workspace(
        "ctl-stop",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    seeded_state(&repo);
    let (pid, waiter) = fake_lock_holder(&repo, false);

    let refused = run_cli(["resume"], &repo).unwrap_err().to_string();
    assert!(refused.contains("already active"), "{refused}");
    assert!(refused.contains(&pid.to_string()), "{refused}");
    let status = run_control_status(&repo).unwrap();
    assert_eq!(status.phase, RunPhase::Running);
    assert_eq!(status.pid, Some(pid));
    assert_eq!(status.status_line(), "Running · 1 agent working");

    let out = run_cli(["stop"], &repo).unwrap();
    assert!(out.contains(&format!("pid {pid}")), "{out}");
    assert!(out.contains("T01 step 'implement'"), "{out}");
    assert!(out.contains("The run has stopped"), "{out}");
    assert_eq!(
        waiter.join().unwrap(),
        Some(15),
        "SIGTERM reached the process"
    );
    assert!(
        prism_core::active_run_pid(&repo).is_none() || !prism_core::process_util::pid_is_alive(pid)
    );

    // Nothing is active any more.
    let _ = std::fs::remove_file(repo.join(".prism/state/run.lock"));
    assert!(run_cli(["stop"], &repo)
        .unwrap_err()
        .to_string()
        .contains("no run is active"));
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn stop_never_signals_a_run_that_lives_inside_the_desktop_app() {
    let repo = init_workspace(
        "ctl-embedded",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    seeded_state(&repo);
    let (pid, waiter) = fake_lock_holder(&repo, true);
    let err = run_cli(["stop"], &repo).unwrap_err().to_string();
    assert!(err.contains("desktop app"), "{err}");
    assert!(prism_core::process_util::pid_is_alive(pid), "not signalled");
    // Clean up the stand-in.
    // SAFETY: plain kill of the child this test started.
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
    waiter.join().unwrap();
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn ticket_resolve_unblocks_directly_without_a_run_and_through_the_inbox_during_one() {
    let repo = init_workspace(
        "ctl-resolve",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let dag_path = repo.join(".prism/tickets-dag.json");
    let mut dag = TicketDag::load_from_file(&dag_path).unwrap();
    let mut state = init_run_state_from_workspace(&repo, &dag, &dag_path, &config, 2).unwrap();
    dag.tickets[0].status = TicketStatus::Blocked;
    dag.save_to_file(&dag_path).unwrap();
    let ts = state.tickets.get_mut("T01").unwrap();
    ts.status = TicketStatus::Blocked;
    ts.escalation = Some(EscalationRecord {
        ticket_id: "T01".into(),
        kind: "blocked".into(),
        target_planning_state: None,
        reason: "stuck".into(),
        resolved: false,
        resolution_note: None,
    });
    save_run_state(&repo, &state).unwrap();

    assert!(run_cli(["ticket", "resolve", "T01"], &repo)
        .unwrap_err()
        .to_string()
        .contains("--note"));

    // A run is active (another process): the request goes through the inbox.
    let (_pid, waiter) = fake_lock_holder(&repo, false);
    let out = run_cli(
        [
            "ticket",
            "resolve",
            "T01",
            "--note",
            "fixed the config",
            "--state",
            "implement",
        ],
        &repo,
    )
    .unwrap();
    assert!(out.contains("sent to the active run"), "{out}");
    let inbox = std::fs::read_to_string(repo.join(".prism/state/inbox.jsonl")).unwrap();
    let line: serde_json::Value = serde_json::from_str(inbox.lines().next().unwrap()).unwrap();
    assert_eq!(line["request"], "resolve_escalation");
    assert_eq!(line["ticket_id"], "T01");
    assert_eq!(line["resolution_note"], "fixed the config");
    assert_eq!(line["resume_state"], "implement");
    assert_eq!(
        load_run_state(&repo).unwrap().unwrap().tickets["T01"].status,
        TicketStatus::Blocked,
        "only the runner applies it"
    );
    // SAFETY: plain kill of the child this test started.
    unsafe { libc::kill(_pid as libc::pid_t, libc::SIGKILL) };
    waiter.join().unwrap();
    let _ = std::fs::remove_file(repo.join(".prism/state/run.lock"));
    let _ = std::fs::remove_file(repo.join(".prism/state/inbox.jsonl"));

    // No run: applied at once.
    let out = run_cli(
        ["ticket", "resolve", "T01", "--note", "fixed the config"],
        &repo,
    )
    .unwrap();
    assert!(out.contains("unblocked"), "{out}");
    let after = load_run_state(&repo).unwrap().unwrap();
    assert_eq!(after.tickets["T01"].status, TicketStatus::Queued);
    let _ = std::fs::remove_dir_all(&repo);
}

fn set_assignee(repo: &Path, ticket: &str, assignee: &str) {
    let path = repo.join(".prism/tickets-dag.json");
    let mut value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for t in value["tickets"].as_array_mut().unwrap() {
        if t["id"] == ticket {
            t["assignee"] = assignee.into();
        }
    }
    std::fs::write(&path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    run_git(repo, &["commit", "-q", "-am", "assignee"]);
}

#[test]
fn the_run_stays_alive_while_everything_waits_for_a_person_and_continues_when_they_answer() {
    let repo = init_workspace(
        "human-wait",
        &Cfg {
            runner: "max_human_wait_secs = 120",
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    set_assignee(&repo, "T01", "human");
    let harness = FakeHarness::always_advance("opencode");
    let commands = FakeCommands::all_pass();
    let started = std::time::Instant::now();

    let state = std::thread::scope(|scope| {
        let run = scope.spawn(|| run_orchestrator(&repo, &opts(1), &harness, &commands));
        // The only ticket waits for a person; the run does not exit.
        wait_until("the run waits for you", Duration::from_secs(20), || {
            run_control_status(&repo)
                .map(|s| s.status_line() == "Waiting for you: T01")
                .unwrap_or(false)
        });
        std::thread::sleep(Duration::from_millis(700));
        assert!(!run.is_finished(), "the run is still alive");
        let status = run_cli(["status"], &repo).unwrap();
        assert!(status.contains("Run: Waiting for you: T01"), "{status}");
        assert!(status.contains("Waiting for a human: T01"), "{status}");

        // Their answer arrives through the inbox and the run carries on by itself.
        let out = run_cli(["ticket", "submit", "T01", "--summary", "I did it"], &repo).unwrap();
        assert!(out.contains("queued"), "{out}");
        run.join().unwrap().expect("run finishes")
    });
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    assert!(
        harness
            .states_for("T01")
            .contains(&"perform_qa".to_string()),
        "QA ran after the submission: {:?}",
        harness.states_for("T01")
    );
    assert!(state
        .events
        .iter()
        .any(|e| e.event_type == "human_wait" && e.message.contains("Waiting for you: T01")));
    // The notice is unmistakable: who, until when, how to answer and how to end the run.
    let notice = &state
        .events
        .iter()
        .find(|e| e.event_type == "human_wait")
        .unwrap()
        .message;
    for needle in [
        "Nothing else can move until you answer",
        "will wait until ",
        "from now",
        "prism ticket resolve",
        "prism stop",
        "prism resume",
    ] {
        assert!(notice.contains(needle), "notice lacks {needle:?}: {notice}");
    }
    assert!(started.elapsed() < Duration::from_secs(60));
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn the_wait_for_a_person_is_bounded_and_zero_ends_the_run_at_once() {
    // 1 second: the run waits, then ends as before, saying why.
    let repo = init_workspace(
        "human-wait-bound",
        &Cfg {
            runner: "max_human_wait_secs = 1",
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    set_assignee(&repo, "T01", "human");
    let harness = FakeHarness::always_advance("opencode");
    let started = std::time::Instant::now();
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(state.tickets["T01"].status, TicketStatus::AwaitingHuman);
    assert!(state.events.iter().any(|e| e
        .message
        .contains("Nobody answered within [runner].max_human_wait_secs")));
    let _ = std::fs::remove_dir_all(&repo);

    // 0: exits immediately, as the default fixtures do.
    let repo = init_workspace(
        "human-wait-zero",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    set_assignee(&repo, "T01", "human");
    let started = std::time::Instant::now();
    let state = run_orchestrator(
        &repo,
        &opts(1),
        &FakeHarness::always_advance("opencode"),
        &FakeCommands::all_pass(),
    )
    .unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(state.status, RunStatus::Paused);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn the_status_says_waiting_for_you_when_only_a_card_waits_and_no_agent_works() {
    use prism_core::run_control::{RunControlStatus, RunPhase};
    let status = RunControlStatus {
        phase: RunPhase::Running,
        pid: Some(1),
        pause_pending: false,
        working: vec![],
        awaiting_human: vec![],
        awaiting_approval: vec![],
        blocked: vec![],
        waiting_subjects: vec!["acceptance:round-1".to_string()],
        waiting_for_usage: vec![],
        waiting_for_base: vec![],
        acceptance: None,
    };
    let line = status.status_line();
    assert_eq!(line, "Waiting for you: acceptance:round-1");
    assert!(!line.contains("Running") && !line.contains("0 agents"));
}

#[test]
fn progress_lines_are_terse_and_only_for_notable_events() {
    use prism_core::runner::{progress_line, RunEvent};
    let event = |kind: &str, message: &str| RunEvent {
        timestamp_epoch_secs: 3_661,
        ticket_id: None,
        milestone_id: None,
        event_type: kind.to_string(),
        state: None,
        model: None,
        command: None,
        exit_code: None,
        tokens: None,
        usage: None,
        estimated: false,
        session: None,
        agent: None,
        config: None,
        message: message.to_string(),
    };
    assert_eq!(
        progress_line(&event(
            "info",
            "Dispatching T01 (implement) to haiku in /tmp/long/worktree/path (resuming session x, idle 3s)"
        ))
        .unwrap(),
        "[01:01:01] Dispatching T01 (implement) to haiku"
    );
    assert!(progress_line(&event(
        "merge",
        "Merged prism/wt-t01 and marked T01 Verified."
    ))
    .unwrap()
    .ends_with("Merged prism/wt-t01 and marked T01 Verified."));
    let wait = progress_line(&event(
        "human_wait",
        "Waiting for you: acceptance:round-1. Nothing else can move until you answer. Lots more text.",
    ))
    .unwrap();
    assert!(
        wait.contains("Waiting for you: acceptance:round-1."),
        "{wait}"
    );
    assert!(!wait.contains("Lots more text"), "{wait}");
    assert!(progress_line(&event("usage", "x used 10 tokens")).is_none());
    assert!(progress_line(&event("command_exit", "passed")).is_none());
    assert!(progress_line(&event("info", "Prepared isolated worktree /x")).is_none());
}
