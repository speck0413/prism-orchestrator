//! Opening a project that already has PRISM in it: the run status of a fresh copy comes from the
//! committed plan, and the plan file's format number is read, written and enforced.

mod phase4_support;

use phase4_support::*;
use prism_core::run_control::{run_control_status, RunPhase};
use prism_core::{
    check_project_format, init_run_state_from_workspace, FormatVersion, PrismConfig, RunStatus,
    TicketDag, TicketStatus, PRISM_FORMAT,
};
use std::path::Path;

fn project(prefix: &str) -> std::path::PathBuf {
    init_workspace(
        prefix,
        &Cfg::default(),
        "make_it_red",
        &[("T01", &[]), ("T02", &["T01"]), ("T03", &["T02"])],
        Some("M1"),
    )
}

fn set_plan(repo: &Path, verified: usize, milestone_passed: bool) {
    let path = repo.join(".prism/tickets-dag.json");
    let mut dag = TicketDag::load_from_file(&path).unwrap();
    for (i, t) in dag.tickets.iter_mut().enumerate() {
        if i < verified {
            t.status = TicketStatus::Verified;
        }
    }
    dag.milestones[0].vision_e2e_passed = milestone_passed;
    dag.save_to_file(&path).unwrap();
}

/// A copy of the project has no `.prism/state`; read the status the way the window does.
fn fresh_status(repo: &Path) -> (RunStatus, RunPhase) {
    assert!(!repo.join(".prism/state/run-state.json").exists());
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let dag_path = repo.join(".prism/tickets-dag.json");
    let dag = TicketDag::load_from_file(&dag_path).unwrap();
    let state = init_run_state_from_workspace(repo, &dag, &dag_path, &config, 2).unwrap();
    // The header reads the same rule when no state has been saved yet.
    let phase = run_control_status(repo).unwrap().phase;
    (state.status, phase)
}

#[test]
fn a_fresh_copy_of_a_finished_project_is_finished() {
    let repo = project("open-finished");
    set_plan(&repo, 3, true);
    assert_eq!(
        fresh_status(&repo),
        (RunStatus::Completed, RunPhase::Completed)
    );
}

#[test]
fn done_tickets_with_an_unpassed_milestone_are_paused_not_finished() {
    let repo = project("open-unpassed");
    set_plan(&repo, 3, false);
    assert_eq!(fresh_status(&repo), (RunStatus::Paused, RunPhase::Paused));
}

#[test]
fn a_fresh_copy_with_some_tickets_done_is_paused() {
    let repo = project("open-partial");
    set_plan(&repo, 1, false);
    assert_eq!(fresh_status(&repo), (RunStatus::Paused, RunPhase::Paused));
}

#[test]
fn a_fresh_copy_with_nothing_done_is_not_started() {
    let repo = project("open-none");
    assert_eq!(fresh_status(&repo), (RunStatus::Idle, RunPhase::NotStarted));
}

#[test]
fn mid_build_tickets_of_a_fresh_copy_start_again_as_queued_and_the_plan_keeps_its_history() {
    let repo = project("open-midbuild");
    let path = repo.join(".prism/tickets-dag.json");
    let mut dag = TicketDag::load_from_file(&path).unwrap();
    dag.tickets[0].status = TicketStatus::Verified;
    dag.tickets[1].status = TicketStatus::InProgress;
    dag.tickets[1].worktree_branch = Some("prism/T02".into());
    dag.tickets[2].status = TicketStatus::InQa;
    dag.save_to_file(&path).unwrap();
    let before = std::fs::read_to_string(&path).unwrap();

    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let dag = TicketDag::load_from_file(&path).unwrap();
    let state = init_run_state_from_workspace(&repo, &dag, &path, &config, 2).unwrap();

    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    for id in ["T02", "T03"] {
        assert_eq!(state.tickets[id].status, TicketStatus::Queued, "{id}");
        assert_eq!(state.tickets[id].worktree_branch, None, "{id}");
        assert_eq!(state.tickets[id].state_machine.current_index, 0, "{id}");
    }
    // One ticket is done, so Resume is what the header offers.
    assert_eq!(state.status, RunStatus::Paused);
    // The committed plan was not touched.
    assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
}

#[test]
fn saving_a_plan_writes_the_format_number_and_it_reads_back() {
    let repo = project("format-write");
    set_plan(&repo, 0, false);
    let path = repo.join(".prism/tickets-dag.json");
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(raw.starts_with(&format!("{{\n  \"prism_format\": {PRISM_FORMAT},\n")));
    assert_eq!(prism_core::plan_format_at(&path), FormatVersion::Current);
    // Still a valid plan, and saving again does not duplicate the number.
    let dag = TicketDag::load_from_file(&path).unwrap();
    dag.save_to_file(&path).unwrap();
    assert_eq!(
        std::fs::read_to_string(&path)
            .unwrap()
            .matches("prism_format")
            .count(),
        1
    );
}

#[test]
fn a_missing_or_older_format_number_opens() {
    let repo = project("format-missing");
    let path = repo.join(".prism/tickets-dag.json");
    assert_eq!(prism_core::plan_format_at(&path), FormatVersion::Missing);
    assert!(check_project_format(&repo).is_ok());
    let raw = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, raw.replacen('{', "{\"prism_format\": 0,", 1)).unwrap();
    assert_eq!(prism_core::plan_format_at(&path), FormatVersion::Older(0));
    assert!(check_project_format(&repo).is_ok());
}

fn tree_snapshot(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            if p.file_name().is_some_and(|n| n == ".git") {
                continue;
            }
            if p.is_dir() {
                walk(&p, root, out);
            } else {
                let rel = p.strip_prefix(root).unwrap().display().to_string();
                out.push((rel, std::fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out
}

#[test]
fn a_newer_format_is_refused_and_nothing_is_written() {
    let repo = project("format-newer");
    let path = repo.join(".prism/tickets-dag.json");
    let raw = std::fs::read_to_string(&path).unwrap();
    let next = PRISM_FORMAT + 98;
    std::fs::write(
        &path,
        raw.replacen('{', &format!("{{\"prism_format\": {next},"), 1),
    )
    .unwrap();
    let before = tree_snapshot(&repo);
    let err = check_project_format(&repo).unwrap_err();
    assert_eq!(
        err,
        format!("This project was made by a newer PRISM (format {next}). Update PRISM to open it.")
    );
    assert_eq!(tree_snapshot(&repo), before);
}
