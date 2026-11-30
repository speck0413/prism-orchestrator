//! Configuration fingerprints on run events. Fake harnesses only.

mod phase4_support;

use phase4_support::*;
use prism_core::fingerprint::{hash_hex, ConfigRecord};
use prism_core::{events_log_path, run_orchestrator, RunEvent, RunStatus};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const FRAME: &str = ".prism/prompts/slice/frame.md";

fn events(repo: &Path) -> Vec<RunEvent> {
    fs::read_to_string(events_log_path(repo))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn usage_configs(events: &[RunEvent]) -> Vec<ConfigRecord> {
    events
        .iter()
        .filter(|e| e.event_type == "usage")
        .map(|e| e.config.clone().expect("usage event carries a config"))
        .collect()
}

/// Run one ticket to completion in a fresh workspace; `edit` runs before the run starts.
fn run_once(label: &str, harness_body: &str, edit: impl FnOnce(&Path)) -> Vec<RunEvent> {
    let repo = init_workspace(
        label,
        &Cfg {
            harness: harness_body,
            ..Cfg::default()
        },
        "implement",
        &[("T01", &[])],
        None,
    );
    prism_core::prompts::ensure_files(&repo);
    edit(&repo);
    let harness = FakeHarness::always_advance("opencode");
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let out = events(&repo);
    let _ = fs::remove_dir_all(&repo);
    out
}

const PLAIN: &str = "active = \"opencode\"";

#[test]
fn the_same_files_give_the_same_fingerprint() {
    let a = usage_configs(&run_once("fp-same-a", PLAIN, |_| {}));
    let b = usage_configs(&run_once("fp-same-b", PLAIN, |_| {}));
    assert!(!a.is_empty());
    assert_eq!(a, b);
    assert_eq!(a[0].fingerprint.len(), 16);
}

#[test]
fn editing_one_template_changes_prompts_and_fingerprint_only() {
    let base = usage_configs(&run_once("fp-edit-a", PLAIN, |_| {}));
    let edited = usage_configs(&run_once("fp-edit-b", PLAIN, |repo| {
        let text = fs::read_to_string(repo.join(FRAME)).unwrap();
        fs::write(repo.join(FRAME), format!("{text}\nextra line\n")).unwrap();
    }));
    assert_ne!(base[0].prompts, edited[0].prompts);
    assert_ne!(base[0].fingerprint, edited[0].fingerprint);
    assert_eq!(base[0].mcp, edited[0].mcp);
    assert_eq!(base[0].state_machine, edited[0].state_machine);
}

#[test]
fn reordering_the_mcp_list_changes_nothing() {
    let one = usage_configs(&run_once(
        "fp-mcp-a",
        "active = \"opencode\"\nmcp_servers = [\"alpha\", \"beta\"]",
        |_| {},
    ));
    let two = usage_configs(&run_once(
        "fp-mcp-b",
        "active = \"opencode\"\nmcp_servers = [\"beta\", \"alpha\"]",
        |_| {},
    ));
    assert_eq!(one, two);
    // A different set does change the mcp part.
    let other = usage_configs(&run_once(
        "fp-mcp-c",
        "active = \"opencode\"\nmcp_servers = [\"alpha\"]",
        |_| {},
    ));
    assert_ne!(one[0].mcp, other[0].mcp);
    assert_eq!(one[0].prompts, other[0].prompts);
}

#[test]
fn an_old_event_line_without_the_field_still_parses() {
    let line = r#"{"timestamp_epoch_secs":1,"ticket_id":"T01","milestone_id":null,"event_type":"usage","state":"implement","model":"m","command":null,"exit_code":null,"tokens":5,"message":"old"}"#;
    let event: RunEvent = serde_json::from_str(line).unwrap();
    assert!(event.config.is_none());
    assert!(!serde_json::to_string(&event)
        .unwrap()
        .contains("\"config\""));
}

#[test]
fn an_edit_made_mid_run_gives_a_second_run_config_and_a_new_fingerprint() {
    let repo = init_workspace(
        "fp-midrun",
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        None,
    );
    prism_core::prompts::ensure_files(&repo);
    let frame = repo.join(FRAME);
    let edited = AtomicBool::new(false);
    let qa_runs = AtomicUsize::new(0);
    let harness = FakeHarness::new(
        "opencode",
        Box::new(move |inv, _| {
            let state = env_val(inv, "PRISM_STATE_ID");
            if state == "implement" && !edited.swap(true, Ordering::SeqCst) {
                let text = fs::read_to_string(&frame).unwrap();
                fs::write(&frame, format!("MID-RUN EDIT\n{text}")).unwrap();
            }
            if state == "perform_qa" && qa_runs.fetch_add(1, Ordering::SeqCst) == 0 {
                return regress("implement", "again");
            }
            advance("ok")
        }),
    );
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let all = events(&repo);

    let run_configs: Vec<&RunEvent> = all
        .iter()
        .filter(|e| e.event_type == "run_config")
        .collect();
    assert!(run_configs.len() >= 2, "{run_configs:?}");
    // Every run_config carries the full per-file map with a status.
    let first = run_configs[0].config.as_ref().unwrap();
    assert!(first
        .files
        .iter()
        .any(|f| f.path == FRAME && f.status == "default"));
    assert!(run_configs.iter().any(|e| e
        .config
        .as_ref()
        .unwrap()
        .files
        .iter()
        .any(|f| f.path == FRAME && f.status == "modified")));

    // The two implement dispatches straddle the edit.
    let implement: Vec<&RunEvent> = all
        .iter()
        .filter(|e| e.event_type == "usage" && e.state.as_deref() == Some("implement"))
        .collect();
    assert_eq!(implement.len(), 2);
    let (before, after) = (
        implement[0].config.as_ref().unwrap(),
        implement[1].config.as_ref().unwrap(),
    );
    assert_ne!(before.fingerprint, after.fingerprint);
    assert_ne!(before.prompts, after.prompts);

    // Each usage event's configuration was described by an earlier run_config, and each distinct
    // configuration is described exactly once (roles that alternate do not repeat the file map).
    let mut described: Vec<String> = Vec::new();
    for e in &all {
        match e.event_type.as_str() {
            "run_config" => {
                let fp = e.config.as_ref().unwrap().fingerprint.clone();
                assert!(!described.contains(&fp), "run_config repeated for {fp}");
                described.push(fp);
            }
            "usage" => assert!(
                described.contains(&e.config.as_ref().unwrap().fingerprint),
                "usage event before its run_config"
            ),
            _ => {}
        }
    }
    let last_usage = all.iter().rev().find(|e| e.event_type == "usage").unwrap();
    assert_eq!(
        state.last_config_fingerprint.as_deref(),
        last_usage.config.as_ref().map(|c| c.fingerprint.as_str())
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn fnv1a_known_answer_vectors() {
    assert_eq!(hash_hex(""), "cbf29ce484222325");
    assert_eq!(hash_hex("a"), "af63dc4c8601ec8c");
    assert_eq!(hash_hex("foobar"), "85944171f73967e8");
}
