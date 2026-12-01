//! The scaffold step of a run: generated once before any agent works, committed, recorded,
//! skipped on resume, and a failure blocks the run (`scaffold_failed`) without leaving files.
//! Fake agents and a fake command runner; nothing touches the network.

mod phase4_support;

use phase4_support::*;
use prism_core::{read_board, run_orchestrator, RunState, RunStatus};
use std::fs;
use std::path::Path;

fn workspace(prefix: &str) -> std::path::PathBuf {
    let repo = init_workspace(prefix, &Cfg::default(), "implement", &[("T01", &[])], None);
    let path = repo.join(".prism/tickets-dag.json");
    let mut dag: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    dag["scaffold"] = serde_json::json!({
        "id": "rust-cli",
        "parameters": {"project_name": "Acme Notes"}
    });
    dag["ignore_patterns"] = serde_json::json!(["/target"]);
    fs::write(&path, serde_json::to_string_pretty(&dag).unwrap()).unwrap();
    run_git(&repo, &["add", "-A"]);
    run_git(&repo, &["commit", "-q", "-m", "plan with a scaffold"]);
    repo
}

fn subjects(repo: &Path) -> Vec<String> {
    run_git(repo, &["log", "--format=%s"])
        .lines()
        .map(String::from)
        .collect()
}

fn scaffold_commits(repo: &Path) -> usize {
    subjects(repo)
        .iter()
        .filter(|s| s.as_str() == "chore(scaffold): rust-cli")
        .count()
}

fn event_types(state: &RunState) -> Vec<&str> {
    state.events.iter().map(|e| e.event_type.as_str()).collect()
}

#[test]
fn the_scaffold_runs_once_commits_records_and_is_skipped_on_resume() {
    let repo = workspace("scaffold-once");
    let harness = FakeHarness::always_advance("opencode");
    let commands = FakeCommands::all_pass();
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_ne!(state.status, RunStatus::Blocked);

    // One commit, before anything the tickets did, holding the generated project.
    assert_eq!(scaffold_commits(&repo), 1);
    let subjects = subjects(&repo);
    let scaffold_at = subjects
        .iter()
        .position(|s| s.starts_with("chore(scaffold)"))
        .unwrap();
    let plan_at = subjects
        .iter()
        .position(|s| s == "plan with a scaffold")
        .unwrap();
    assert_eq!(scaffold_at + 1, plan_at, "{subjects:?}");
    let files = run_git(&repo, &["ls-files"]);
    for expected in [
        "Cargo.toml",
        "src/main.rs",
        "src/commands/mod.rs",
        "tests/cli.rs",
    ] {
        assert!(
            files.lines().any(|f| f == expected),
            "{expected} missing from {files}"
        );
    }
    assert!(run_git(&repo, &["show", "HEAD:.gitignore"]).contains("/target"));
    // The post command (lock file) ran once, through the command runner.
    assert_eq!(commands.count("cargo generate-lockfile"), 1);
    // Nothing of PRISM's own state was swept into the commit.
    assert!(!files
        .lines()
        .any(|f| f.starts_with(".prism/state") || f.starts_with(".prism/scaffolds")));

    // Recorded on the board and as a run event, with the content hash.
    let entry = read_board(&repo)
        .unwrap()
        .into_iter()
        .find(|e| e.meta_str("outcome") == Some("scaffold_applied"))
        .expect("board entry");
    let hash = entry.meta_str("hash").unwrap().to_string();
    assert_eq!(hash.len(), 16);
    assert_eq!(entry.meta_str("scaffold"), Some("rust-cli"));
    assert!(event_types(&state).contains(&"scaffold"));
    // The message of the commit carries the hash too.
    assert!(run_git(
        &repo,
        &[
            "log",
            "--grep=chore(scaffold)",
            "--fixed-strings",
            "--format=%B"
        ]
    )
    .contains(&format!("Scaffold-Hash: {hash}")));
    // The configuration fingerprint includes the scaffold.
    let run_config = state
        .events
        .iter()
        .filter_map(|e| e.config.as_ref())
        .find(|c| {
            c.files
                .iter()
                .any(|f| f.path == ".prism/scaffolds/rust-cli")
        })
        .expect("scaffold in the fingerprint");
    let file = run_config
        .files
        .iter()
        .find(|f| f.path == ".prism/scaffolds/rust-cli")
        .unwrap();
    assert_eq!(file.hash, hash);

    // Resume: the commit exists, so nothing is generated again.
    let commands = FakeCommands::all_pass();
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(scaffold_commits(&repo), 1);
    assert_eq!(commands.count("cargo generate-lockfile"), 0);
    assert!(state
        .events
        .iter()
        .any(|e| e.event_type == "scaffold" && e.message.contains("already committed")));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_failing_scaffold_command_blocks_the_run_and_keeps_nothing() {
    let repo = workspace("scaffold-fails");
    let harness = FakeHarness::always_advance("opencode");
    let commands = FakeCommands::new(Box::new(|c, _| {
        if c == "cargo generate-lockfile" {
            101
        } else {
            0
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();

    assert_eq!(state.status, RunStatus::Blocked);
    assert!(
        harness.dispatches().is_empty(),
        "no agent runs before the scaffold exists"
    );
    assert_eq!(scaffold_commits(&repo), 0);
    assert!(!repo.join("src/main.rs").exists() && !repo.join("Cargo.toml").exists());
    assert!(run_git(&repo, &["status", "--porcelain", "--", ".", ":!.prism"]).is_empty());
    let event = state
        .events
        .iter()
        .find(|e| e.event_type == "scaffold_failed")
        .expect("event");
    assert!(
        event.message.contains("cargo generate-lockfile"),
        "{}",
        event.message
    );
    assert!(
        event.message.contains("prism scaffold show rust-cli"),
        "{}",
        event.message
    );
    let entry = read_board(&repo)
        .unwrap()
        .into_iter()
        .find(|e| e.meta_str("kind") == Some("scaffold_failed"))
        .expect("board entry");
    assert_eq!(entry.meta_str("scaffold"), Some("rust-cli"));

    // Once the cause is fixed the next run generates it and goes on.
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_ne!(state.status, RunStatus::Blocked);
    assert_eq!(scaffold_commits(&repo), 1);
    assert!(repo.join("src/main.rs").is_file());
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn an_unknown_scaffold_or_bad_parameters_block_the_run_with_the_reason() {
    for (tweak, needle) in [
        (
            serde_json::json!({"id": "nope", "parameters": {}}),
            "no scaffold `nope`",
        ),
        (
            serde_json::json!({"id": "rust-cli", "parameters": {"project_name": "x", "surprise": 1}}),
            "unknown parameter `surprise`",
        ),
    ] {
        let repo = workspace("scaffold-bad");
        let path = repo.join(".prism/tickets-dag.json");
        let mut dag: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        dag["scaffold"] = tweak;
        fs::write(&path, dag.to_string()).unwrap();
        run_git(&repo, &["commit", "-qam", "bad scaffold"]);
        let harness = FakeHarness::always_advance("opencode");
        let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
        assert_eq!(state.status, RunStatus::Blocked);
        assert!(harness.dispatches().is_empty());
        let event = state
            .events
            .iter()
            .find(|e| e.event_type == "scaffold_failed")
            .unwrap();
        assert!(event.message.contains(needle), "{}", event.message);
        let _ = fs::remove_dir_all(&repo);
    }
}

#[test]
fn a_plan_without_a_scaffold_runs_exactly_as_before() {
    let repo = init_workspace(
        "scaffold-none",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::always_advance("opencode");
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_ne!(state.status, RunStatus::Blocked);
    assert_eq!(scaffold_commits(&repo), 0);
    assert!(!event_types(&state)
        .iter()
        .any(|t| t.starts_with("scaffold")));
    let _ = fs::remove_dir_all(&repo);
}
