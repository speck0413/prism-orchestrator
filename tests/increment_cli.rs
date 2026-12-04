//! `prism plan extend` with a stub planner: a dry run prints and writes nothing, an applied run
//! writes the plan, the specification and a commit, `--decide` reaches the record, and a bad
//! increment fails with the reason. No network, no real harness.
#![cfg(unix)]

mod phase4_support;

use phase4_support::{init_workspace, run_git, Cfg};
use prism_core::cli::{run_extend_with_adapter, CliError};
use prism_core::decisions::SpecRecord;
use prism_core::{
    AgentSignal, HarnessAdapter, HarnessCommandSpec, HarnessError, HarnessInvocation,
    HarnessOutput, TicketDag, TokenUsage,
};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Keep tests away from the user's real price cache and the network.
#[allow(dead_code)]
fn isolate_pricing() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = tempdir::registered(format!("prism-test-cache-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("PRISM_CACHE_DIR", &dir);
        std::env::set_var("PRISM_PRICING_OFFLINE", "1");
    });
}

#[allow(dead_code)]
fn temp_dir(tag: &str) -> PathBuf {
    isolate_pricing();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = tempdir::registered(format!(
        "prism-inccli-{tag}-{}-{nanos}-{}",
        std::process::id(),
        tempdir::seq()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

type Script = dyn Fn(&str, usize) -> String + Send + Sync;

struct FakePlanner {
    script: Box<Script>,
    calls: Mutex<Vec<(String, String)>>,
}

#[allow(dead_code)]
impl FakePlanner {
    fn new(script: impl Fn(&str, usize) -> String + Send + Sync + 'static) -> Self {
        Self {
            script: Box::new(script),
            calls: Mutex::new(Vec::new()),
        }
    }
    fn steps(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.0.clone())
            .collect()
    }
    fn prompt(&self, step: &str) -> String {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .find(|c| c.0 == step)
            .map(|c| c.1.clone())
            .unwrap_or_default()
    }
}

impl HarnessAdapter for FakePlanner {
    fn name(&self) -> &str {
        "fake-planner"
    }
    fn build_command(&self, invocation: &HarnessInvocation) -> HarnessCommandSpec {
        HarnessCommandSpec {
            program: PathBuf::from("fake-planner"),
            args: vec![],
            working_dir: invocation.working_dir.clone(),
            env: invocation.env.clone(),
        }
    }
    fn invoke(&self, invocation: &HarnessInvocation) -> Result<HarnessOutput, HarnessError> {
        let step = invocation
            .env
            .iter()
            .find(|(k, _)| k == "PRISM_PLAN_STEP")
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let nth = {
            let mut calls = self.calls.lock().unwrap();
            let nth = calls.iter().filter(|c| c.0 == step).count();
            calls.push((step.clone(), invocation.prompt.clone()));
            nth
        };
        let text = (self.script)(&step, nth);
        let signal = AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            same_failure_as_last: false,
            target_state: None,
            summary: "planned".into(),
            notes: None,
        };
        Ok(HarnessOutput {
            exit_code: Some(0),
            stdout: format!(
                "```json\n{text}\n```\n{}",
                serde_json::to_string(&signal).unwrap()
            ),
            stderr: String::new(),
            signal,
            usage: Some(TokenUsage {
                input_tokens: 10,
                output_tokens: 5,
                dispatches: 1,
                turns: 1,
                ..TokenUsage::default()
            }),
            session_id: None,
            permission_denials: vec![],
        })
    }
    fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
        Ok(vec![])
    }
}

fn existing_dag() -> TicketDag {
    let ticket = |id: &str, deps: &[&str]| {
        json!({
            "id": id,
            "title": format!("Finished {id}"),
            "description": "done",
            "status": "verified",
            "depends_on": deps,
            "layers_impacted": ["Core", "CLI"],
            "implementation_state": "implement",
            "milestone_id": "M1",
            "worktree_branch": null,
            "model_assignment": { "model": "fast", "rationale": "small slice" },
            "acceptance_criteria": ["It works end to end"],
            "owned_paths": [format!("src/{}.rs", id.to_lowercase())]
        })
    };
    serde_json::from_value(json!({
        "project_id": "demo",
        "project_name": "Demo",
        "project_summary": "Counts words for developers.",
        "architectural_layers": ["Core", "CLI"],
        "output_layers": ["CLI"],
        "tickets": [ticket("T01", &[]), ticket("T02", &["T01"]), ticket("T03", &["T02"])],
        "milestones": [{
            "id": "M1", "version": "v0.1.0", "label": "First",
            "required_tickets": ["T01", "T02", "T03"]
        }],
        "conventions": {
            "source_roots": ["src", "tests"],
            "module_naming": "snake_case modules",
            "test_location": "tests/",
            "test_naming": "<module>_test.rs",
            "entry_points": ["src/main.rs"],
            "shared_files": ["src/main.rs"]
        }
    }))
    .unwrap()
}

fn outline() -> String {
    json!({
        "milestone_label": "Search",
        "verification_checks": [{"text": "Search for 'cat' and see 2 results", "why": "proves search"}],
        "edge_case_questions": [],
        "epics": [
            {"id": "N1", "title": "Search index", "scope": "Index the words.", "depends_on": []},
            {"id": "N2", "title": "Search command", "scope": "Expose search.", "depends_on": ["N1"]}
        ]
    })
    .to_string()
}

fn slice(key: &str, path: &str, deps: &[&str]) -> serde_json::Value {
    json!({
        "key": key,
        "title": format!("Build {key}"),
        "description": format!("Build {key} end to end"),
        "acceptance_criteria": [format!("{key} works through the CLI")],
        "owned_paths": [path],
        "layers_impacted": ["Core", "CLI"],
        "kind": "vertical",
        "integrates": [],
        "depends_on": deps
    })
}

fn slices(epic: &str, key: &str, path: &str, deps: &[&str]) -> String {
    json!({"epic_id": epic, "slices": [slice(key, path, deps)]}).to_string()
}

fn happy(step: &str, _nth: usize) -> String {
    match step {
        "outline" => outline(),
        "epic:N1" => slices("N1", "index", "src/search_index.rs", &["T02"]),
        "epic:N2" => slices("N2", "command", "src/search_cmd.rs", &["epic:N1"]),
        "spec" => json!({"spec_addendum": "Search finds words in files."}).to_string(),
        other => panic!("unexpected planner step {other}"),
    }
}

/// A workspace whose plan is the three finished tickets of `existing_dag`, committed.
fn project(tag: &str) -> PathBuf {
    let repo = init_workspace(
        tag,
        &Cfg::default(),
        "implement",
        &[("T01", &[])],
        Some("M1"),
    );
    existing_dag()
        .save_to_file(repo.join(".prism/tickets-dag.json"))
        .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "plan"]);
    repo
}

fn dag_text(repo: &Path) -> String {
    std::fs::read_to_string(repo.join(".prism/tickets-dag.json")).unwrap()
}

const ASK: &str = "Add a search command that finds a word in the files";

fn extend(repo: &Path, planner: &FakePlanner, extra: &[&str]) -> Result<String, CliError> {
    let mut args = vec![ASK, "--constraints", "Do not change the output format"];
    args.extend_from_slice(extra);
    run_extend_with_adapter(&args, repo, planner)
}

#[test]
fn a_dry_run_prints_the_increment_and_writes_nothing() {
    let repo = project("dry");
    let head = run_git(&repo, &["rev-parse", "HEAD"]);
    let before = dag_text(&repo);
    let out = extend(&repo, &FakePlanner::new(happy), &["--dry-run"]).unwrap();
    for needle in [
        "New release: M2 v0.2.0 (Search)",
        "T04: Build index (after T02)",
        "T05: Build command (after T04)",
        "Search finds words in files.",
        "Cost of the new work",
        "Dry run: nothing was written.",
    ] {
        assert!(out.contains(needle), "lacks {needle}: {out}");
    }
    assert_eq!(dag_text(&repo), before);
    assert_eq!(run_git(&repo, &["rev-parse", "HEAD"]), head);
    // Missing prompt templates may be populated; the plan, the specification and history stay as they were.
    assert!(!repo.join("docs/PRD.md").exists());
    assert!(run_git(&repo, &["status", "--porcelain", "-uno"])
        .trim()
        .is_empty());
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn applying_writes_the_plan_the_specification_and_a_commit() {
    let repo = project("apply");
    let out = extend(&repo, &FakePlanner::new(happy), &[]).unwrap();
    assert!(out.contains("Added to the plan and committed"), "{out}");
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    let ids: Vec<&str> = dag.tickets.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["T01", "T02", "T03", "T04", "T05"]);
    assert_eq!(dag.milestones.len(), 2);
    let spec = std::fs::read_to_string(repo.join("docs/PRD.md")).unwrap();
    assert!(spec.contains("## v0.2.0: Search"), "{spec}");
    assert!(spec.contains("Search finds words in files."), "{spec}");
    assert_eq!(
        run_git(&repo, &["log", "-1", "--format=%s"]).trim(),
        "plan: add increment \"Search\""
    );
    let _ = std::fs::remove_dir_all(&repo);
}

fn asking(step: &str, nth: usize) -> String {
    if step == "outline" {
        json!({
            "milestone_label": "Search",
            "verification_checks": [{"text": "Search for 'cat' and see 2 results", "why": "proves search"}],
            "edge_case_questions": [{
                "question": "Is search case sensitive?",
                "why": "people type either",
                "options": ["Yes", "No"]
            }],
            "epics": [
                {"id": "N1", "title": "Search index", "scope": "Index the words.", "depends_on": []},
                {"id": "N2", "title": "Search command", "scope": "Expose search.", "depends_on": ["N1"]}
            ]
        })
        .to_string()
    } else {
        happy(step, nth)
    }
}

#[test]
fn decide_answers_reach_the_specification_record() {
    let repo = project("decide");
    let out = extend(
        &repo,
        &FakePlanner::new(asking),
        &["--dry-run", "--decide", "1=No"],
    )
    .unwrap();
    assert!(
        out.contains("Is search case sensitive? -> No [decided by you]"),
        "{out}"
    );
    let out = extend(&repo, &FakePlanner::new(asking), &["--decide", "1=No"]).unwrap();
    assert!(out.contains("-> No [decided by you]"), "{out}");
    let record = SpecRecord::load(&repo);
    let decision = record
        .decisions
        .iter()
        .find(|d| d.question == "Is search case sensitive?")
        .expect("the answer is recorded");
    assert_eq!(decision.choice, "No");
    assert!(decision.user_decided);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn json_output_carries_the_plan_and_what_was_applied() {
    let repo = project("json");
    let out = extend(&repo, &FakePlanner::new(happy), &["--json"]).unwrap();
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["plan"]["milestone_label"], "Search");
    assert_eq!(value["plan"]["tickets"].as_array().unwrap().len(), 2);
    assert_eq!(value["applied"]["mode"], "written");
    assert_eq!(value["dry_run"], false);
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn a_bad_increment_fails_with_the_reason_and_writes_nothing() {
    let repo = project("bad");
    let before = dag_text(&repo);
    let planner = FakePlanner::new(|step, nth| match step {
        "epic:N1" | "epic:N1 (repair)" => slices("N1", "index", "src/search_index.rs", &["T99"]),
        other => happy(other, nth),
    });
    let err = extend(&repo, &planner, &[]).unwrap_err().to_string();
    assert!(err.contains("N1") && err.contains("T99"), "{err}");
    assert_eq!(dag_text(&repo), before);
    assert!(!repo.join("docs/PRD.md").exists());
    let _ = std::fs::remove_dir_all(&repo);
}

#[test]
fn missing_text_and_a_missing_plan_are_reported() {
    let repo = project("usage");
    let planner = FakePlanner::new(happy);
    let err = run_extend_with_adapter(&["--dry-run"], &repo, &planner)
        .unwrap_err()
        .to_string();
    assert!(err.contains("needs what to add"), "{err}");
    let empty = tempdir::registered(format!("prism-inccli-empty-{}", std::process::id()));
    std::fs::create_dir_all(&empty).unwrap();
    let err = run_extend_with_adapter(&[ASK], &empty, &planner)
        .unwrap_err()
        .to_string();
    assert!(err.contains("not a PRISM project"), "{err}");
    let _ = std::fs::remove_dir_all(&empty);
    let _ = std::fs::remove_dir_all(&repo);
}

use phase4_support::tempdir;
