//! The write boundary at the merge: a ticket with `owned_paths` whose diff leaves them goes back
//! to its implementer with the files named; tickets without `owned_paths` and runs with the
//! switch off are not checked. Agents and commands are fakes.

mod phase4_support;

use phase4_support::*;
use prism_core::{run_orchestrator, RunStatus};
use std::fs;
use std::path::Path;

fn workspace(tag: &str, owned: &[&str], runner: &str) -> std::path::PathBuf {
    let repo = init_workspace(
        tag,
        &Cfg {
            runner,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    let dag_path = repo.join(".prism/tickets-dag.json");
    let mut dag: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&dag_path).unwrap()).unwrap();
    let tickets = dag["tickets"].as_array_mut().unwrap();
    tickets[0]["owned_paths"] = serde_json::json!(owned);
    fs::write(&dag_path, serde_json::to_string_pretty(&dag).unwrap()).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "owned paths"]);
    repo
}

fn write(dir: &Path, rel: &str) {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "x\n").unwrap();
}

/// A harness whose first implement dispatch writes `first` and later ones write `later`.
fn harness(first: &'static [&'static str], later: &'static [&'static str]) -> FakeHarness {
    FakeHarness::new(
        "opencode",
        Box::new(move |inv, n| {
            if env_val(inv, "PRISM_STATE_ID") == "implement" {
                if n > 0 {
                    // The agent reverts what it changed outside its paths.
                    for rel in first.iter().filter(|r| !later.contains(r)) {
                        let _ = fs::remove_file(inv.working_dir.join(rel));
                    }
                }
                for rel in if n == 0 { first } else { later } {
                    write(&inv.working_dir, rel);
                }
            }
            advance("done")
        }),
    )
}

#[test]
fn a_diff_inside_the_owned_paths_and_the_allowed_files_merges() {
    let repo = workspace("wb-ok", &["src/a/"], "");
    let h = harness(&["src/a/one.rs", "Cargo.lock", ".prism/notes.md"], &[]);
    let state = run_orchestrator(&repo, &opts(1), &h, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(h.states_for("T01"), vec!["implement", "perform_qa"]);
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn a_diff_outside_the_owned_paths_goes_back_with_the_files_named_and_then_merges() {
    let repo = workspace("wb-reject", &["src/a/"], "");
    let h = harness(
        &["src/a/one.rs", "src/b/two.rs", "lib/three.rs"],
        &["src/a/one.rs"],
    );
    let state = run_orchestrator(&repo, &opts(1), &h, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(
        h.states_for("T01"),
        vec!["implement", "perform_qa", "implement", "perform_qa"],
        "the first merge was rejected and the slice went back"
    );
    let second = h
        .dispatches()
        .into_iter()
        .filter(|c| c.state == "implement")
        .nth(1)
        .unwrap();
    assert!(
        second.prompt.contains("src/b/two.rs") && second.prompt.contains("lib/three.rs"),
        "the finding names the files:\n{}",
        second.prompt
    );
    assert!(
        !second.prompt.contains("src/a/one.rs:"),
        "owned files are not named"
    );
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn a_ticket_without_owned_paths_is_not_checked() {
    let repo = workspace("wb-empty", &[], "");
    let h = harness(&["anywhere/at/all.rs"], &[]);
    let state = run_orchestrator(&repo, &opts(1), &h, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(h.states_for("T01"), vec!["implement", "perform_qa"]);
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn the_switch_turns_the_check_off() {
    let repo = workspace("wb-off", &["src/a/"], "enforce_owned_paths = false\n");
    let h = harness(&["src/b/two.rs"], &[]);
    let state = run_orchestrator(&repo, &opts(1), &h, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(h.states_for("T01"), vec!["implement", "perform_qa"]);
    let _ = fs::remove_dir_all(repo);
}
