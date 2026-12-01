//! Factory files across PRISM upgrades: an untouched older default is upgraded, an edit is kept,
//! and the status says which is which. Files only; no agents.

mod phase4_support;

use phase4_support::*;
use prism_core::cli::run_cli;
use prism_core::factory_files::{self, Store};
use prism_core::{prompts, run_orchestrator, scaffold, workflow};
use std::fs;
use std::path::Path;

const FRAME: &str = ".prism/prompts/slice/frame.md";
const OLD_FRAME: &str = "OLD DEFAULT: ticket {{a0}} in {{state.id}}\n";

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A workspace whose files were written by "an older PRISM": the file holds `text` and the record
/// says PRISM wrote exactly that.
fn older_prism_wrote(root: &Path, rel: &str, text: &str) {
    write(root, rel, text);
    let mut store = Store::load(root);
    store.record(rel, text.as_bytes());
    store.save();
}

fn status_of(root: &Path, rel: &str) -> String {
    prompts::list_files(root)
        .into_iter()
        .find(|f| f.path == rel)
        .unwrap()
        .status
}

#[test]
fn writing_a_factory_file_records_the_hash_of_what_was_written() {
    let root = temp_dir("fu-record");
    prompts::ensure_files(&root);
    let record: std::collections::BTreeMap<String, String> = serde_json::from_str(
        &fs::read_to_string(root.join(".prism/state/factory-hashes.json")).unwrap(),
    )
    .unwrap();
    let def = prompts::template_def(FRAME).unwrap();
    assert_eq!(
        record.get(FRAME).map(String::as_str),
        Some(factory_files::hash_bytes(def.default.as_bytes()).as_str())
    );
    assert_eq!(status_of(&root, FRAME), "default");
    // Scaffold and workflow files are recorded too.
    scaffold::materialize(&root, "rust-cli").unwrap();
    workflow::materialize(&root, "prism-tdd").unwrap();
    let record: std::collections::BTreeMap<String, String> = serde_json::from_str(
        &fs::read_to_string(root.join(".prism/state/factory-hashes.json")).unwrap(),
    )
    .unwrap();
    assert!(record.keys().any(|k| k.starts_with(".prism/scaffolds/")));
    assert!(record.keys().any(|k| k.starts_with(".prism/workflows/")));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn an_untouched_older_default_is_reported_and_upgraded_on_open() {
    let root = temp_dir("fu-upgrade");
    prompts::ensure_files(&root);
    older_prism_wrote(&root, FRAME, OLD_FRAME);
    assert_eq!(status_of(&root, FRAME), "outdated");
    let listing = run_cli(["prompts", "list"], &root).unwrap();
    assert!(
        listing
            .lines()
            .any(|l| l.contains("outdated default (will upgrade)") && l.contains("slice/frame.md")),
        "{listing}"
    );

    let written = prompts::ensure_files(&root);
    assert!(written.is_empty(), "nothing was missing: {written:?}");
    let def = prompts::template_def(FRAME).unwrap();
    assert_eq!(fs::read_to_string(root.join(FRAME)).unwrap(), def.default);
    assert_eq!(factory_files::take_upgraded(&root), vec![FRAME.to_string()]);
    assert_eq!(status_of(&root, FRAME), "default");
    // The record follows the file, so the next upgrade works too.
    assert_eq!(
        Store::load(&root).recorded(FRAME),
        Some(factory_files::hash_bytes(def.default.as_bytes()).as_str())
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_file_that_differs_from_its_recorded_hash_is_a_real_edit_and_is_kept() {
    let root = temp_dir("fu-edit");
    prompts::ensure_files(&root);
    older_prism_wrote(&root, FRAME, OLD_FRAME);
    let edited = "MY OWN WORDS {{state.id}}\n";
    write(&root, FRAME, edited);
    assert_eq!(status_of(&root, FRAME), "modified");
    prompts::ensure_files(&root);
    assert_eq!(fs::read_to_string(root.join(FRAME)).unwrap(), edited);
    assert!(factory_files::take_upgraded(&root).is_empty());
    // A file with no factory default is custom.
    write(&root, ".prism/prompts/mine.md", "mine\n");
    assert_eq!(status_of(&root, ".prism/prompts/mine.md"), "custom");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn without_a_record_only_a_known_prior_factory_version_counts_as_untouched() {
    let root = temp_dir("fu-legacy");
    prompts::ensure_files(&root);
    let record = root.join(".prism/state/factory-hashes.json");
    fs::remove_file(&record).unwrap();

    // Unknown content and no record: an edit.
    write(&root, FRAME, OLD_FRAME);
    assert_eq!(status_of(&root, FRAME), "modified");
    prompts::ensure_files(&root);
    assert_eq!(fs::read_to_string(root.join(FRAME)).unwrap(), OLD_FRAME);

    // A prior factory version from this repository's git history.
    let current = prompts::template_def(FRAME).unwrap().default;
    let prior = factory_files::prior_hashes(FRAME);
    assert!(!prior.is_empty(), "the embedded history lists {FRAME}");
    let manifest = env!("CARGO_MANIFEST_DIR");
    let commits = std::process::Command::new("git")
        .args(["log", "--format=%H", "--", FRAME])
        .current_dir(manifest)
        .output();
    let Ok(commits) = commits else { return };
    let mut old_text = None;
    for sha in String::from_utf8_lossy(&commits.stdout).lines() {
        let shown = std::process::Command::new("git")
            .args(["show", &format!("{sha}:{FRAME}")])
            .current_dir(manifest)
            .output()
            .unwrap();
        if shown.status.success()
            && shown.stdout != current.as_bytes()
            && prior.contains(&factory_files::hash_bytes(&shown.stdout).as_str())
        {
            old_text = Some(String::from_utf8_lossy(&shown.stdout).into_owned());
            break;
        }
    }
    let Some(old_text) = old_text else {
        eprintln!("no older version of {FRAME} in this checkout's history; skipped");
        return;
    };
    write(&root, FRAME, &old_text);
    assert_eq!(status_of(&root, FRAME), "outdated");
    prompts::ensure_files(&root);
    assert_eq!(fs::read_to_string(root.join(FRAME)).unwrap(), current);
    assert_eq!(factory_files::take_upgraded(&root), vec![FRAME.to_string()]);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn scaffold_and_workflow_files_are_upgraded_the_same_way() {
    let root = temp_dir("fu-folders");
    scaffold::materialize(&root, "rust-cli").unwrap();
    workflow::materialize(&root, "prism-tdd").unwrap();
    let sc = ".prism/scaffolds/rust-cli/guide.md";
    let wf = ".prism/workflows/prism-tdd/README.md";
    assert_eq!(scaffold::status(&root, "rust-cli"), "default");
    assert_eq!(workflow::status(&root, None, "prism-tdd"), "default");
    older_prism_wrote(&root, sc, "old scaffold guide\n");
    older_prism_wrote(&root, wf, "old workflow readme\n");
    assert_eq!(scaffold::status(&root, "rust-cli"), "outdated");
    assert_eq!(workflow::status(&root, None, "prism-tdd"), "outdated");

    // Untouched folders are removed rather than upgraded; they are upgraded only once the user
    // keeps them by editing a file.
    write(&root, ".prism/scaffolds/rust-cli/extra-note.md", "mine\n");
    write(&root, ".prism/workflows/prism-tdd/extra-note.md", "mine\n");
    scaffold::ensure_files(&root);
    workflow::ensure_files(&root);
    assert_ne!(
        fs::read_to_string(root.join(sc)).unwrap(),
        "old scaffold guide\n"
    );
    assert_ne!(
        fs::read_to_string(root.join(wf)).unwrap(),
        "old workflow readme\n"
    );
    let mut upgraded = factory_files::take_upgraded(&root);
    upgraded.sort();
    assert_eq!(upgraded, vec![sc.to_string(), wf.to_string()]);

    // An edited scaffold file is kept and the folder reads as modified.
    older_prism_wrote(&root, sc, "old scaffold guide\n");
    write(&root, sc, "edited by me\n");
    let _ = fs::remove_file(root.join(".prism/scaffolds/rust-cli/extra-note.md"));
    scaffold::ensure_files(&root);
    assert_eq!(fs::read_to_string(root.join(sc)).unwrap(), "edited by me\n");
    assert_eq!(scaffold::status(&root, "rust-cli"), "modified");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn opening_a_workspace_for_a_run_upgrades_untouched_files_and_says_which() {
    let repo = init_workspace(
        "fu-run",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    prompts::ensure_files(&repo);
    older_prism_wrote(&repo, FRAME, OLD_FRAME);
    let edited = ".prism/prompts/shared/rules.md";
    older_prism_wrote(&repo, edited, "old rules\n");
    write(&repo, edited, "my rules\n");

    let harness = FakeHarness::always_advance("opencode");
    let done = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    let def = prompts::template_def(FRAME).unwrap();
    assert_eq!(fs::read_to_string(repo.join(FRAME)).unwrap(), def.default);
    assert_eq!(
        fs::read_to_string(repo.join(edited)).unwrap(),
        "my rules\n",
        "an edit is kept"
    );
    assert!(
        done.events
            .iter()
            .any(|e| e.message.contains("upgraded") && e.message.contains(FRAME)),
        "{:?}",
        done.events.iter().map(|e| &e.message).collect::<Vec<_>>()
    );
    let board = prism_core::read_board(&repo).unwrap();
    assert!(
        board
            .iter()
            .any(|e| e.body.contains(FRAME) && e.body.contains("upgraded")),
        "a board note lists the upgraded file"
    );
    // The agent saw no renamed placeholder.
    let first = harness.calls().remove(0).prompt;
    assert!(!first.contains("{{a0}}"), "{first}");
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn restoring_a_file_records_it_as_written_by_prism() {
    let root = temp_dir("fu-restore");
    prompts::ensure_files(&root);
    write(&root, FRAME, "edited\n");
    assert_eq!(status_of(&root, FRAME), "modified");
    prompts::restore_default(&root, prompts::template_def(FRAME).unwrap()).unwrap();
    assert_eq!(status_of(&root, FRAME), "default");
    let def = prompts::template_def(FRAME).unwrap();
    assert_eq!(
        Store::load(&root).recorded(FRAME),
        Some(factory_files::hash_bytes(def.default.as_bytes()).as_str())
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_run_writes_no_template_folders_and_removes_untouched_copies_but_keeps_edited_ones() {
    let repo = init_workspace(
        "fu-prune",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    // A fresh workspace gets no template folders.
    let harness = FakeHarness::always_advance("opencode");
    run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert!(!repo.join(".prism/scaffolds").exists());
    assert!(!repo.join(".prism/workflows").exists());

    // An older PRISM wrote every template (a spec file the project's test runner would collect).
    scaffold::materialize(&repo, "rust-cli").unwrap();
    scaffold::materialize(&repo, "typescript-web-app").unwrap();
    workflow::materialize(&repo, "prism-tdd").unwrap();
    workflow::materialize(&repo, "prism-e2e").unwrap();
    // The user edited one scaffold and kept an old untouched version of one workflow file.
    let edited = ".prism/scaffolds/rust-cli/guide.md";
    write(&repo, edited, "my guide\n");
    let old = ".prism/workflows/prism-tdd/README.md";
    older_prism_wrote(&repo, old, "old workflow readme\n");
    let spec_copy = repo.join(".prism/scaffolds/typescript-web-app");
    assert!(spec_copy.is_dir());

    let done = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert!(!spec_copy.exists(), "untouched factory copy removed");
    assert!(!repo.join(".prism/workflows/prism-tdd").exists());
    assert!(!repo.join(".prism/workflows/prism-e2e").exists());
    assert_eq!(
        fs::read_to_string(repo.join(edited)).unwrap(),
        "my guide\n",
        "an edited template is kept"
    );
    assert!(repo
        .join(".prism/scaffolds/rust-cli/scaffold.toml")
        .is_file());
    assert!(
        done.events
            .iter()
            .any(|e| e.message.contains("untouched copies")
                && e.message.contains(".prism/scaffolds/typescript-web-app")
                && e.message.contains(".prism/workflows/prism-tdd")
                && !e.message.contains(".prism/scaffolds/rust-cli")),
        "{:?}",
        done.events.iter().map(|e| &e.message).collect::<Vec<_>>()
    );
    // The factory templates are still used from the binary.
    assert_eq!(scaffold::status(&repo, "typescript-web-app"), "factory");
    assert!(scaffold::registry(&repo).get("typescript-web-app").is_ok());
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn init_reports_the_removed_template_copies() {
    let repo = init_workspace(
        "fu-init",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    scaffold::materialize(&repo, "rust-cli").unwrap();
    let out = run_cli(["init"], &repo).unwrap();
    assert!(
        out.contains("Removed untouched factory template copies"),
        "{out}"
    );
    assert!(out.contains(".prism/scaffolds/rust-cli"), "{out}");
    assert!(!repo.join(".prism/scaffolds").exists());
    let _ = fs::remove_dir_all(&repo);
}
