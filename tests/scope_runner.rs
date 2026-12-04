//! Scoped tickets in the runner: the changed-paths guard (tracked edit, new file, read-only tier,
//! sparse folder), the scope's checks with their placeholders, and a scope's milestone checks
//! standing in for the real-app walkthrough. Agents and commands are fakes.

mod phase4_support;

use phase4_support::*;
use prism_core::{run_orchestrator, RunStatus};
use std::fs;
use std::path::Path;

const SCOPE: &str = r#"id = "usb"
name = "USB drivers"
change = ["drivers/usb"]
read = ["include/usb"]
checkout = "sparse"
"#;

/// A repository with `drivers/usb` (may change), `include/usb` (read-only) and `fs/ext4` (not in
/// the scope), one ticket and one milestone of the scope `usb`.
fn workspace(tag: &str, scope_toml: &str, acceptance: bool) -> std::path::PathBuf {
    let repo = init_workspace(
        tag,
        &Cfg {
            extra: if acceptance {
                "[acceptance]\nenabled = true\n"
            } else {
                ""
            },
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        Some("M1"),
    );
    for (rel, text) in [
        ("drivers/usb/a.c", "int a;\n"),
        ("include/usb/a.h", "int a;\n"),
        ("fs/ext4/e.c", "int e;\n"),
        (".prism/scopes/usb.toml", scope_toml),
    ] {
        write(&repo, rel, text);
    }
    let dag_path = repo.join(".prism/tickets-dag.json");
    let mut dag: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&dag_path).unwrap()).unwrap();
    dag["tickets"][0]["scope"] = serde_json::json!("usb");
    dag["milestones"][0]["scope"] = serde_json::json!("usb");
    fs::write(&dag_path, serde_json::to_string_pretty(&dag).unwrap()).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "scope"]);
    repo
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A harness whose first implement dispatch writes `first` (path, text) and later ones `later`.
fn harness(
    first: &'static [(&'static str, &'static str)],
    later: &'static [(&'static str, &'static str)],
) -> FakeHarness {
    FakeHarness::new(
        "opencode",
        Box::new(move |inv, n| {
            if env_val(inv, "PRISM_STATE_ID") == "implement" {
                for (rel, text) in if n == 0 { first } else { later } {
                    write(&inv.working_dir, rel, text);
                }
            }
            advance("done")
        }),
    )
}

#[test]
fn strays_outside_the_change_tier_are_put_back_and_sent_back_as_a_finding() {
    let repo = workspace("sr-guard", SCOPE, false);
    let h = harness(
        &[
            ("drivers/usb/new.c", "int n;\n"),
            // A tracked file of the read-only tier, edited.
            ("include/usb/a.h", "int changed;\n"),
            // A new file in the part the sparse folder does not hold.
            ("fs/ext4/stray.c", "int s;\n"),
            // A new top-level file (read-only unless listed).
            ("NOTES.md", "notes\n"),
        ],
        &[("drivers/usb/new.c", "int n;\n")],
    );
    let state = run_orchestrator(&repo, &opts(1), &h, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(
        h.states_for("T01"),
        vec!["implement", "implement", "perform_qa"],
        "the first advance was sent back, not committed"
    );
    let second = h
        .dispatches()
        .into_iter()
        .filter(|c| c.state == "implement")
        .nth(1)
        .unwrap();
    for named in ["include/usb/a.h", "fs/ext4/stray.c", "NOTES.md"] {
        assert!(
            second.prompt.contains(named),
            "{named} in:\n{}",
            second.prompt
        );
    }
    let note = second
        .prompt
        .lines()
        .find(|l| l.contains("OUTSIDE YOUR SCOPE"))
        .expect("the finding is in the prompt");
    assert!(
        !note.contains("drivers/usb/new.c"),
        "files inside the scope are not named: {note}"
    );
    // Nothing outside the scope reached the integration branch; the read-only file is as it was.
    assert!(repo.join("drivers/usb/new.c").is_file());
    assert!(!repo.join("fs/ext4/stray.c").exists());
    assert!(!repo.join("NOTES.md").exists());
    assert_eq!(
        fs::read_to_string(repo.join("include/usb/a.h")).unwrap(),
        "int a;\n"
    );
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn work_inside_the_change_tier_merges_without_a_finding() {
    let repo = workspace("sr-clean", SCOPE, false);
    let h = harness(
        &[("drivers/usb/new.c", "int n;\n"), (".prism/n.md", "x\n")],
        &[],
    );
    let state = run_orchestrator(&repo, &opts(1), &h, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(h.states_for("T01"), vec!["implement", "perform_qa"]);
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn scope_checks_replace_the_step_commands_and_fill_their_placeholders() {
    let scope = format!(
        "{SCOPE}\n[checks]\nticket = [\"lint {{base}} {{changed_files}}\"]\nmilestone = [\"full-check\"]\nsetup = [\"prepare\"]\n"
    );
    let repo = workspace("sr-checks", &scope, false);
    let h = harness(&[("drivers/usb/new.c", "int n;\n")], &[]);
    let commands = FakeCommands::all_pass();
    let state = run_orchestrator(&repo, &opts(1), &h, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let log = commands.log();
    assert!(log.iter().any(|c| c == "prepare"), "{log:?}");
    let lint: Vec<&String> = log.iter().filter(|c| c.starts_with("lint ")).collect();
    assert!(!lint.is_empty(), "{log:?}");
    assert!(
        lint.iter().all(|c| !c.contains('{')),
        "placeholders expanded: {lint:?}"
    );
    assert!(
        lint.iter().any(|c| c.contains("'drivers/usb/new.c'")),
        "changed files quoted: {lint:?}"
    );
    assert!(log.iter().any(|c| c == "full-check"), "{log:?}");
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn a_failing_scope_check_stops_the_ticket() {
    let scope = format!("{SCOPE}\n[checks]\nticket = [\"lint\"]\n");
    let repo = workspace("sr-fail", &scope, false);
    let h = harness(&[("drivers/usb/new.c", "int n;\n")], &[]);
    let commands = FakeCommands::new(Box::new(|c, _| i32::from(c == "lint")));
    let state = run_orchestrator(&repo, &opts(1), &h, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Blocked);
    assert!(commands.count("lint") >= 1, "{:?}", commands.log());
    assert!(!repo.join("drivers/usb/new.c").exists(), "nothing merged");
    let _ = fs::remove_dir_all(repo);
}

#[test]
fn a_scope_without_an_app_uses_its_milestone_checks_instead_of_the_walkthrough() {
    let scope = format!("{SCOPE}\n[checks]\nmilestone = [\"full-check\"]\n");
    let repo = workspace("sr-accept", &scope, true);
    let h = harness(&[("drivers/usb/new.c", "int n;\n")], &[]);
    let commands = FakeCommands::all_pass();
    let state = run_orchestrator(&repo, &opts(1), &h, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let acceptance = state.acceptance.expect("the stage is recorded");
    assert_eq!(acceptance.outcome.as_deref(), Some("scope_checks"));
    assert!(
        h.calls().iter().all(|c| !c.phase.contains("acceptance")
            && !c.role.contains("acceptance")
            && !c.ticket.contains("acceptance")),
        "no walkthrough agent was dispatched"
    );
    assert!(commands.log().iter().any(|c| c == "full-check"));
    let events = state
        .events
        .iter()
        .filter(|e| e.event_type == "acceptance")
        .map(|e| e.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        events.contains("no application was run") && events.contains("full-check"),
        "honest evidence: {events}"
    );
    let _ = fs::remove_dir_all(repo);
}
