//! The scheduler is a worker pool, not a series of waves: a slot that frees up is refilled at
//! once, whatever the other workers are doing. The planner pass and the milestone checks run
//! beside the workers. Fake harnesses and a fake command runner only; the ordering is proven
//! with in-test barriers (a slow ticket waits for the event that a wave barrier would prevent),
//! never with wall-clock sleeps alone.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::run_control::run_control_status;
use prism_core::{load_run_state, run_orchestrator, RunStatus, TicketDag, TicketStatus};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Poll `cond` until it holds; false when `timeout` passes first.
fn wait_for(timeout: Duration, cond: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !cond() {
        if start.elapsed() > timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

const LONG: Duration = Duration::from_secs(20);

fn ticket(inv: &prism_core::HarnessInvocation) -> String {
    env_val(inv, "PRISM_TICKET_ID")
}

fn state(inv: &prism_core::HarnessInvocation) -> String {
    env_val(inv, "PRISM_STATE_ID")
}

/// Everything the fake agents saw, shared with the test.
#[derive(Clone, Default)]
struct Seen(Arc<Mutex<Vec<String>>>);

impl Seen {
    fn add(&self, entry: String) {
        self.0.lock().unwrap().push(entry);
    }
    fn has(&self, entry: &str) -> bool {
        self.0.lock().unwrap().iter().any(|e| e == entry)
    }
    fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

#[test]
fn a_free_slot_picks_the_next_ticket_while_a_slow_ticket_is_still_running() {
    let repo = init_workspace(
        "pool-refill",
        &Cfg::default(),
        "implement",
        &[("A", &[]), ("B", &[]), ("C", &[])],
        None,
    );
    let seen = Seen::default();
    let c_started_while_a_ran = Arc::new(AtomicBool::new(false));
    let (seen_c, flag_c) = (seen.clone(), Arc::clone(&c_started_while_a_ran));
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            let (t, s) = (ticket(inv), state(inv));
            seen_c.add(format!("{t}:{s}"));
            if t == "A" && s == "implement" {
                // The slow ticket: it ends only after C began. With a wave barrier C could not
                // begin before A ended, and this would time out.
                flag_c.store(
                    wait_for(LONG, || seen_c.has("C:implement")),
                    Ordering::SeqCst,
                );
            }
            advance("ok")
        }),
    );
    let done = run_orchestrator(&repo, &opts(2), &harness, &FakeCommands::all_pass()).unwrap();
    assert!(
        c_started_while_a_ran.load(Ordering::SeqCst),
        "C must start before A finishes: {:?}",
        seen.all()
    );
    assert_eq!(done.status, RunStatus::Completed);
    assert!(done
        .tickets
        .values()
        .all(|t| t.status == TicketStatus::Verified));
    assert!(done.in_flight.is_empty() && done.active_steps.is_empty());
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_dependent_starts_as_soon_as_its_dependency_is_verified_without_waiting_for_unrelated_tickets()
{
    let repo = init_workspace(
        "pool-dependents",
        &Cfg::default(),
        "implement",
        &[("A", &[]), ("B", &[]), ("D", &["B"])],
        None,
    );
    let seen = Seen::default();
    let d_started_while_a_ran = Arc::new(AtomicBool::new(false));
    let (seen_c, flag_c) = (seen.clone(), Arc::clone(&d_started_while_a_ran));
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            let (t, s) = (ticket(inv), state(inv));
            seen_c.add(format!("{t}:{s}"));
            if t == "A" && s == "implement" {
                flag_c.store(
                    wait_for(LONG, || seen_c.has("D:implement")),
                    Ordering::SeqCst,
                );
            }
            advance("ok")
        }),
    );
    let done = run_orchestrator(&repo, &opts(2), &harness, &FakeCommands::all_pass()).unwrap();
    assert!(
        d_started_while_a_ran.load(Ordering::SeqCst),
        "D (after B) must start while the unrelated A still runs: {:?}",
        seen.all()
    );
    let log = seen.all();
    let pos = |e: &str| log.iter().position(|x| x == e).unwrap();
    assert!(
        pos("B:perform_qa") < pos("D:implement"),
        "D never starts before B is through: {log:?}"
    );
    assert_eq!(done.status, RunStatus::Completed);
    let _ = std::fs::remove_dir_all(&repo);
}

/// A fenced plan the planner's reply carries.
fn fenced(plan: serde_json::Value) -> String {
    format!(
        "I looked at the thread.\n```json\n{}\n```\n",
        serde_json::to_string_pretty(&plan).unwrap()
    )
}

#[test]
fn the_planner_resolves_a_blocked_ticket_while_other_workers_run_and_never_touches_a_running_one() {
    let repo = init_workspace(
        "pool-planner",
        &Cfg {
            runner: "max_replans_per_subject = 3",
            ..Cfg::default()
        },
        "implement",
        &[("X", &[]), ("S", &[]), ("Y", &[])],
        None,
    );
    let seen = Seen::default();
    let x_dispatches = Arc::new(AtomicUsize::new(0));
    let s_saw_the_planner_finish = Arc::new(AtomicBool::new(false));
    let planner_asked = Arc::new(AtomicUsize::new(0));
    let (seen_c, x_c, s_flag) = (
        seen.clone(),
        Arc::clone(&x_dispatches),
        Arc::clone(&s_saw_the_planner_finish),
    );
    let asked_c = Arc::clone(&planner_asked);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            let (t, s) = (ticket(inv), state(inv));
            seen_c.add(format!("{t}:{s}"));
            match (t.as_str(), s.as_str()) {
                ("X", "implement") => {
                    if x_c.fetch_add(1, Ordering::SeqCst) == 0 {
                        return Ok(prism_core::AgentSignal::EscalateToPlanning {
                            target_planning_state: "decomposition".into(),
                            reason: "too big for one slice".into(),
                            notes: None,
                        });
                    }
                }
                ("S", "implement") => {
                    // Still running while the planner works on X and X is dispatched again.
                    s_flag.store(
                        wait_for(LONG, || x_c.load(Ordering::SeqCst) >= 2),
                        Ordering::SeqCst,
                    );
                }
                _ => {}
            }
            advance("ok")
        }),
    )
    .with_stdout_prefix(Box::new(move |inv| {
        if state(inv) != "planner" {
            return String::new();
        }
        let attempt = asked_c.fetch_add(1, Ordering::SeqCst);
        if attempt == 0 {
            // S is being worked on right now: this plan must be turned down.
            fenced(serde_json::json!({
                "rationale": "rewrite S",
                "actions": [
                    {"action": "amend", "ticket_id": "X",
                     "description": "A narrower X: one command.", "note": "narrowed"},
                    {"action": "amend", "ticket_id": "S",
                     "description": "Rewritten while an agent works on it."}
                ]
            }))
        } else {
            fenced(serde_json::json!({
                "rationale": "narrow X",
                "actions": [{"action": "amend", "ticket_id": "X",
                             "description": "A narrower X: one command.",
                             "note": "narrowed"}]
            }))
        }
    }));
    let done = run_orchestrator(&repo, &opts(2), &harness, &FakeCommands::all_pass()).unwrap();
    assert!(
        s_saw_the_planner_finish.load(Ordering::SeqCst),
        "the planner pass must run while S is still running: {:?}",
        seen.all()
    );
    assert_eq!(
        done.status,
        RunStatus::Completed,
        "{:#?}",
        (&done.needs_human, seen.all())
    );
    assert!(done
        .tickets
        .values()
        .all(|t| t.status == TicketStatus::Verified));
    assert_eq!(planner_asked.load(Ordering::SeqCst), 2);
    assert!(
        done.events
            .iter()
            .any(|e| e.message.contains("is being worked on right now")),
        "the plan that touched the running ticket was rejected: {:#?}",
        done.events
            .iter()
            .map(|e| (&e.event_type, &e.message))
            .collect::<Vec<_>>()
    );
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    dag.validate().expect("the DAG stays valid");
    let description = |id: &str| {
        dag.tickets
            .iter()
            .find(|t| t.id == id)
            .unwrap()
            .description
            .clone()
    };
    assert_eq!(
        description("S"),
        "Work for S",
        "the running ticket is untouched"
    );
    assert_eq!(description("X"), "A narrower X: one command.");
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_milestone_check_runs_after_its_tickets_verify_even_while_an_unrelated_ticket_runs() {
    let repo = init_workspace(
        "pool-milestone",
        &Cfg::default(),
        "implement",
        &[("M1", &[]), ("M2", &["M1"]), ("S", &[])],
        Some("m1"),
    );
    // S is not part of the milestone.
    let dag_path = repo.join(".prism/tickets-dag.json");
    let mut json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&dag_path).unwrap()).unwrap();
    json["milestones"][0]["required_tickets"] = serde_json::json!(["M1", "M2"]);
    json["tickets"][2]["milestone_id"] = serde_json::Value::Null;
    std::fs::write(&dag_path, serde_json::to_string_pretty(&json).unwrap()).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "s is unrelated"]);

    let milestone_ran = Arc::new(AtomicBool::new(false));
    let s_still_running = Arc::new(AtomicBool::new(false));
    let milestone_saw_s_running = Arc::new(AtomicBool::new(false));
    let s_saw_milestone = Arc::new(AtomicBool::new(false));
    let (ran, s_run, m_saw, s_saw) = (
        Arc::clone(&milestone_ran),
        Arc::clone(&s_still_running),
        Arc::clone(&milestone_saw_s_running),
        Arc::clone(&s_saw_milestone),
    );
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            if !env_val(inv, "PRISM_MILESTONE_ID").is_empty() {
                m_saw.store(s_run.load(Ordering::SeqCst), Ordering::SeqCst);
                ran.store(true, Ordering::SeqCst);
                return advance("all flows verified");
            }
            if ticket(inv) == "S" && state(inv) == "implement" {
                s_run.store(true, Ordering::SeqCst);
                s_saw.store(
                    wait_for(LONG, || ran.load(Ordering::SeqCst)),
                    Ordering::SeqCst,
                );
                s_run.store(false, Ordering::SeqCst);
            }
            advance("ok")
        }),
    );
    let done = run_orchestrator(&repo, &opts(3), &harness, &FakeCommands::all_pass()).unwrap();
    assert!(
        s_saw_milestone.load(Ordering::SeqCst),
        "the milestone check must run while S is still running"
    );
    assert!(
        milestone_saw_s_running.load(Ordering::SeqCst),
        "S was running when the milestone check started"
    );
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.needs_human);
    assert_eq!(done.milestones_completed, vec!["m1".to_string()]);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_graceful_pause_during_a_pool_run_finishes_the_steps_in_flight_and_starts_nothing_new() {
    let repo = init_workspace(
        "pool-pause",
        &Cfg::default(),
        "implement",
        &[("A", &[]), ("B", &[]), ("C", &[]), ("D", &[])],
        None,
    );
    let seen = Seen::default();
    let release = Arc::new(AtomicBool::new(false));
    let (seen_c, release_c) = (seen.clone(), Arc::clone(&release));
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            let (t, s) = (ticket(inv), state(inv));
            seen_c.add(format!("{t}:{s}"));
            if (t == "A" || t == "C") && s == "implement" {
                wait_for(LONG, || release_c.load(Ordering::SeqCst));
            }
            advance("ok")
        }),
    );
    let pause = Arc::new(AtomicBool::new(false));
    let options = prism_core::RunnerOptions {
        max_parallel: 2,
        pause_flag: Some(Arc::clone(&pause)),
        ..Default::default()
    };
    let commands = FakeCommands::all_pass();
    let paused = std::thread::scope(|scope| {
        let run = scope.spawn(|| run_orchestrator(&repo, &options, &harness, &commands));
        // A holds one slot; B ran through; C took the slot B freed and holds it.
        assert!(
            wait_for(LONG, || seen.has("C:implement")),
            "{:?}",
            seen.all()
        );
        pause.store(true, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(100));
        release.store(true, Ordering::SeqCst);
        run.join().unwrap().unwrap()
    });
    assert_eq!(paused.status, RunStatus::Paused);
    assert!(paused.active_steps.is_empty());
    let log = seen.all();
    assert!(
        !log.iter().any(|e| e.starts_with("D:")),
        "nothing new starts after the pause: {log:?}"
    );
    // The steps in flight ran to their end (the harness answered), they were not cut off.
    assert!(log.contains(&"A:implement".to_string()) && log.contains(&"C:implement".to_string()));
    assert_ne!(paused.tickets["D"].status, TicketStatus::Verified);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn status_shows_the_command_a_check_is_running_and_waiting_for_you_only_when_nothing_is_active() {
    let states = E2E_ONLY_STATES.replace(
        "agent_spec = \".prism/agents/implementer.md\"",
        "agent_spec = \".prism/agents/implementer.md\"\nrequired_commands = [\"slow-check\"]",
    );
    let repo = init_workspace(
        "pool-status",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[]), ("T02", &[])],
        None,
    );
    let in_command = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    // T02 hands itself to a person at once; T01 is held in its required command.
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|inv, _| {
            if ticket(inv) == "T02" {
                Ok(prism_core::AgentSignal::Blocked {
                    reason: "needs a decision".into(),
                    notes: None,
                    kind: None,
                })
            } else {
                advance("ok")
            }
        }),
    );
    let (in_c, rel_c) = (Arc::clone(&in_command), Arc::clone(&release));
    let commands = FakeCommands::new(Box::new(move |command, _| {
        if command == "slow-check" {
            in_c.store(true, Ordering::SeqCst);
            wait_for(LONG, || rel_c.load(Ordering::SeqCst));
        }
        0
    }));
    let done = std::thread::scope(|scope| {
        let run = scope.spawn(|| run_orchestrator(&repo, &opts(2), &harness, &commands));
        assert!(wait_for(LONG, || in_command.load(Ordering::SeqCst)));
        // T02 is blocked (a person's) by now; T01's check is what runs.
        assert!(
            wait_for(LONG, || {
                load_run_state(&repo).ok().flatten().is_some_and(|s| {
                    s.tickets
                        .get("T02")
                        .is_some_and(|t| t.status == TicketStatus::Blocked)
                })
            }),
            "T02 never blocked"
        );
        let status = run_control_status(&repo).unwrap();
        let line = status.status_line();
        assert_eq!(
            line, "Running · 1 check running (T01 required command: slow-check)",
            "{status:?}"
        );
        assert!(status.blocked.contains(&"T02".to_string()));
        let cli = prism_core::cli::run_cli(["status"], &repo).unwrap();
        assert!(
            cli.contains("Run: Running · 1 check running (T01 required command: slow-check)"),
            "{cli}"
        );
        assert!(
            cli.contains("Running: T01 required command: slow-check"),
            "{cli}"
        );
        release.store(true, Ordering::SeqCst);
        run.join().unwrap().unwrap()
    });
    assert!(done.active_steps.is_empty(), "{:?}", done.active_steps);
    let _ = std::fs::remove_dir_all(&repo);
}
