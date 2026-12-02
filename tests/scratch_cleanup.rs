//! Scratch folders (`$PRISM_SCRATCH`) are cleaned up: at the end of a ticket, milestone check and
//! planner subject, at run start for leftovers, and on demand with `prism clean`. Fakes only.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::cli::run_cli;
use prism_core::{read_board, run_orchestrator, AgentSignal, RunStatus, TicketStatus};
use std::fs;
use std::path::Path;

fn big(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; bytes]).unwrap();
}

fn scratch(repo: &Path, name: &str) -> std::path::PathBuf {
    repo.join(".prism/state/scratch").join(name)
}

fn archive(repo: &Path, name: &str) -> std::path::PathBuf {
    repo.join(".prism/state/scratch-archive").join(name)
}

#[test]
fn a_verified_tickets_scratch_is_deleted_keeping_a_small_log_residue_and_a_big_one_is_noted() {
    let repo = init_workspace(
        "sc-ticket",
        &Cfg {
            runner: "scratch_keep_bytes = 2000\nscratch_warn_bytes = 4000",
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[]), ("T02", &[])],
        None,
    );
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|inv, _| {
            let dir = std::path::PathBuf::from(env_val(inv, "PRISM_SCRATCH"));
            let ticket = env_val(inv, "PRISM_TICKET_ID");
            fs::write(dir.join("agent.log"), format!("log of {ticket}")).unwrap();
            if ticket == "T01" {
                // A whole build directory in scratch.
                big(&dir.join("target/debug/huge.bin"), 6000);
            }
            advance("ok")
        }),
    );
    let done = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert!(done
        .tickets
        .values()
        .all(|t| t.status == TicketStatus::Verified));
    for id in ["T01", "T02"] {
        assert!(!scratch(&repo, id).exists(), "{id} scratch deleted");
        let log = archive(&repo, id).join("agent.log");
        assert_eq!(fs::read_to_string(log).unwrap(), format!("log of {id}"));
    }
    assert!(
        !archive(&repo, "T01").join("target").exists(),
        "the build directory is not kept"
    );
    // Only the oversized folder raised a note, on its own ticket.
    let board = read_board(&repo).unwrap();
    let notes: Vec<_> = board
        .iter()
        .filter(|e| e.meta_str("outcome") == Some("scratch_oversized"))
        .collect();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].subject, "T01");
    assert!(notes[0].body.contains("worktree"), "{}", notes[0].body);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn archive_keeps_logs_first_newest_first_within_the_limit() {
    let root = temp_dir("sc-archive");
    let dir = root.join(".prism/state/scratch/T9");
    big(&dir.join("build/out.o"), 300);
    big(&dir.join("old.log"), 400);
    big(&dir.join("new.log"), 400);
    // Make old.log older.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(dir.join("old.log"))
        .unwrap()
        .set_modified(old)
        .unwrap();
    let done = prism_core::scratch::finish(&root, "T9", 800, false);
    assert!(!dir.exists());
    assert_eq!(done.archived, 800);
    assert_eq!(done.freed(), 300);
    let kept = root.join(".prism/state/scratch-archive/T9");
    assert!(kept.join("new.log").is_file() && kept.join("old.log").is_file());
    assert!(!kept.join("build").exists());
    // Limit 500: only the newest log fits.
    big(&dir.join("old.log"), 400);
    big(&dir.join("new.log"), 400);
    fs::File::options()
        .write(true)
        .open(dir.join("old.log"))
        .unwrap()
        .set_modified(old)
        .unwrap();
    prism_core::scratch::finish(&root, "T9", 500, false);
    assert!(kept.join("new.log").is_file() && !kept.join("old.log").exists());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn run_start_sweeps_leftover_scratch_and_crashed_checkouts_and_records_the_bytes_freed() {
    let repo = init_workspace(
        "sc-sweep",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    big(
        &scratch(&repo, "T-OLD").join("target/debug/x.bin"),
        1_500_000,
    );
    fs::write(scratch(&repo, "T-OLD").join("run.log"), "old log").unwrap();
    // A detached checkout a crash left behind.
    let leftover = repo.join(".prism/worktrees/basecheck-deadbeef");
    fs::create_dir_all(leftover.parent().unwrap()).unwrap();
    run_git(
        &repo,
        &[
            "worktree",
            "add",
            "--detach",
            leftover.to_str().unwrap(),
            "HEAD",
        ],
    );
    let harness = FakeHarness::always_advance("opencode");
    let done = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert!(!scratch(&repo, "T-OLD").exists());
    assert_eq!(
        fs::read_to_string(archive(&repo, "T-OLD").join("run.log")).unwrap(),
        "old log"
    );
    assert!(!leftover.exists(), "crashed checkout removed");
    let events: Vec<_> = done
        .events
        .iter()
        .filter(|e| e.message.contains("Scratch cleanup at run start"))
        .collect();
    assert_eq!(events.len(), 1, "one event");
    assert!(
        events[0].message.contains("1500000 bytes"),
        "{}",
        events[0].message
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn run_start_sweep_keeps_the_scratch_of_an_unfinished_ticket_that_may_resume() {
    let repo = init_workspace(
        "sc-keep",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    // Logs an earlier, paused run left for T01, which is still unfinished.
    fs::create_dir_all(scratch(&repo, "T01")).unwrap();
    fs::write(scratch(&repo, "T01").join("notes.log"), "where I stopped").unwrap();
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|_, _| {
            Ok(AgentSignal::Blocked {
                reason: "needs a decision".into(),
                notes: None,
                kind: None,
            })
        }),
    );
    let done = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_ne!(done.tickets["T01"].status, TicketStatus::Verified);
    assert_eq!(
        fs::read_to_string(scratch(&repo, "T01").join("notes.log")).unwrap(),
        "where I stopped",
        "the run-start sweep must not delete an unfinished ticket's scratch"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn prism_clean_dry_run_changes_nothing_and_clean_frees_it() {
    let repo = init_workspace(
        "sc-cli",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    big(&scratch(&repo, "T1").join("target/big.bin"), 1_500_000);
    fs::write(scratch(&repo, "T1").join("a.log"), "log").unwrap();
    let dry = run_cli(["clean", "--dry-run"], &repo).unwrap();
    assert!(dry.contains("Would remove 1 scratch folder"), "{dry}");
    assert!(scratch(&repo, "T1").join("target/big.bin").exists());
    let out = run_cli(["clean"], &repo).unwrap();
    assert!(out.contains("Removed 1 scratch folder"), "{out}");
    assert!(out.contains("MiB freed"), "{out}");
    assert!(!scratch(&repo, "T1").exists());
    assert!(archive(&repo, "T1").join("a.log").is_file());
    assert!(run_cli(["clean", "--nope"], &repo).is_err());
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn prism_clean_leaves_the_folders_of_unfinished_tickets_alone_while_a_run_is_active() {
    let repo = init_workspace(
        "sc-active",
        &Cfg {
            runner: "max_replans_per_subject = 0\nmax_human_wait_secs = 0",
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[]), ("T02", &[])],
        None,
    );
    let harness = FakeHarness::new(
        "opencode",
        Box::new(|inv, _| {
            if env_val(inv, "PRISM_TICKET_ID") == "T02" {
                Ok(AgentSignal::Blocked {
                    reason: "needs a decision".into(),
                    notes: None,
                    kind: None,
                })
            } else {
                advance("ok")
            }
        }),
    );
    let done = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.tickets["T01"].status, TicketStatus::Verified);
    assert_ne!(done.tickets["T02"].status, TicketStatus::Verified);
    // Put scratch back for a finished ticket, an unfinished one and an orphan.
    for name in ["T01", "T02", "ORPHAN", "milestone-m1"] {
        big(&scratch(&repo, name).join("target/big.bin"), 10_000);
        fs::write(scratch(&repo, name).join("a.log"), "x").unwrap();
    }
    // Another process holds the run lock.
    fs::write(
        repo.join(".prism/state/run.lock"),
        format!("{}\n", std::process::id()),
    )
    .unwrap();
    let out = run_cli(["clean"], &repo).unwrap();
    assert!(out.contains("A run is active"), "{out}");
    assert!(!scratch(&repo, "T01").exists(), "finished ticket cleaned");
    assert!(!scratch(&repo, "ORPHAN").exists(), "orphan cleaned");
    assert!(scratch(&repo, "T02").exists(), "unfinished ticket kept");
    assert!(scratch(&repo, "milestone-m1").exists(), "milestone kept");
    fs::remove_file(repo.join(".prism/state/run.lock")).unwrap();
    run_cli(["clean"], &repo).unwrap();
    assert!(!scratch(&repo, "T02").exists());
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn the_scratch_rule_tells_agents_where_builds_belong() {
    let text = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join(".prism/prompts/shared/rules.md"),
    )
    .unwrap();
    assert!(text.contains("PRISM_SCRATCH") && text.contains("{{scratch}}"));
    assert!(text.contains("Build output") && text.contains("worktree"));
    assert!(text.contains("outlives the worktree"));
}

#[test]
fn a_milestone_checks_scratch_is_cleaned_when_the_check_ends() {
    let repo = init_workspace(
        "sc-milestone",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        Some("m1"),
    );
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen_c = std::sync::Arc::clone(&seen);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            let milestone = env_val(inv, "PRISM_MILESTONE_ID");
            if !milestone.is_empty() {
                let dir = std::path::PathBuf::from(env_val(inv, "PRISM_SCRATCH"));
                seen_c.lock().unwrap().push(dir.display().to_string());
                big(&dir.join("target/e2e.bin"), 1_500_000);
                fs::write(dir.join("e2e.log"), "e2e log").unwrap();
            }
            advance("ok")
        }),
    );
    let done = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(done.status, RunStatus::Completed);
    assert_eq!(seen.lock().unwrap().len(), 1, "the milestone was checked");
    assert!(!scratch(&repo, "milestone-m1").exists());
    assert_eq!(
        fs::read_to_string(archive(&repo, "milestone-m1").join("e2e.log")).unwrap(),
        "e2e log"
    );
    assert!(!archive(&repo, "milestone-m1").join("target").exists());
    let _ = fs::remove_dir_all(&repo);
}
