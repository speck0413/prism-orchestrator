//! "Add to this project": planning an increment with a stub planner harness (`plan_increment_with`).
//! The planner sees the existing plan, writes new areas and slices, and the result merges into
//! the plan. No network, no real harness.

use prism_core::increment::{merge_increment, plan_increment_with, IncrementRequest};
use prism_core::plan_gen::{starter_config, PlanGenError, PlanOptions, PlanProgress};
use prism_core::{
    AgentSignal, HarnessAdapter, HarnessCommandSpec, HarnessError, HarnessInvocation,
    HarnessOutput, TicketDag, TokenUsage,
};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Mutex;

/// Keep tests away from the user's real price cache and the network.
fn isolate_pricing() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = tempdir::registered(format!("prism-test-cache-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("PRISM_CACHE_DIR", &dir);
        std::env::set_var("PRISM_PRICING_OFFLINE", "1");
    });
}

fn temp_dir(tag: &str) -> PathBuf {
    isolate_pricing();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = tempdir::registered(format!(
        "prism-incplan-{tag}-{}-{nanos}-{}",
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

struct Outcome {
    result: Result<prism_core::increment::IncrementPlan, PlanGenError>,
    events: Vec<PlanProgress>,
    root: PathBuf,
}

fn plan(planner: &FakePlanner) -> Outcome {
    let root = temp_dir("root");
    let scratch = temp_dir("scratch");
    let config = starter_config("claude", "planner-model", "exec-model");
    let dag = existing_dag();
    let req = IncrementRequest {
        description: "Add a search command that finds a word in the files".into(),
        constraints: "Do not change the output format".into(),
        ..IncrementRequest::default()
    };
    let events = Mutex::new(Vec::new());
    let result = plan_increment_with(
        &config,
        planner,
        &root,
        &dag,
        &req,
        &scratch,
        &|p| events.lock().unwrap().push(p),
        &PlanOptions {
            prompt_root: &root,
            stage_dir: None,
            resume: false,
            registry: None,
            cancel: None,
        },
    );
    let _ = std::fs::remove_dir_all(&scratch);
    Outcome {
        result,
        events: events.into_inner().unwrap(),
        root,
    }
}

#[test]
fn a_two_area_increment_is_mergeable_and_carries_a_budget_estimate() {
    let planner = FakePlanner::new(happy);
    let out = plan(&planner);
    let plan = out.result.unwrap();
    let ids: Vec<&str> = plan.patch.tickets.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["T04", "T05"]);
    assert!(plan.patch.tickets[0]
        .depends_on
        .contains(&"T02".to_string()));
    assert_eq!(plan.patch.tickets[1].depends_on, ["T04"]);
    assert_eq!(plan.patch.milestone_label, "Search");
    assert_eq!(plan.patch.spec_addendum, "Search finds words in files.");
    assert_eq!(plan.proposals.checks.len(), 1);
    let estimate = plan.budget_estimate.as_ref().expect("a budget estimate");
    assert!(estimate.total_usd > 0.0, "{estimate:?}");
    assert!(!plan.planning_calls.is_empty());
    let merged = merge_increment(&existing_dag(), &plan.patch).unwrap();
    assert_eq!(merged.tickets.len(), 5);
    assert_eq!(merged.milestones.len(), 2);
    let mut steps = planner.steps();
    steps.sort();
    assert_eq!(steps, ["epic:N1", "epic:N2", "outline", "spec"]);
    let _ = std::fs::remove_dir_all(&out.root);
}

#[test]
fn progress_events_cover_every_stage() {
    let planner = FakePlanner::new(happy);
    let out = plan(&planner);
    out.result.unwrap();
    let events = &out.events;
    assert!(matches!(events[0], PlanProgress::OutlineStarted { .. }));
    assert!(events
        .iter()
        .any(|e| matches!(e, PlanProgress::OutlineReady { epics: 2, .. })));
    let done = events
        .iter()
        .filter(|e| matches!(e, PlanProgress::EpicDone { total: 2, .. }))
        .count();
    assert_eq!(done, 2);
    assert!(matches!(
        events.last(),
        Some(PlanProgress::Merged { slices: 2, .. })
    ));
    let _ = std::fs::remove_dir_all(&out.root);
}

#[test]
fn a_malformed_response_is_retried() {
    let planner = FakePlanner::new(|step, nth| match (step, nth) {
        ("outline", 0) | ("epic:N2", 0) | ("spec", 0) => "{ this is not json".to_string(),
        (other, n) => happy(other, n),
    });
    let out = plan(&planner);
    out.result.unwrap();
    let retries = out
        .events
        .iter()
        .filter(|e| matches!(e, PlanProgress::Retry { .. }))
        .count();
    assert_eq!(retries, 3, "{:?}", out.events);
    assert_eq!(
        planner.steps().iter().filter(|s| *s == "outline").count(),
        2
    );
    let _ = std::fs::remove_dir_all(&out.root);
}

#[test]
fn a_dependency_on_an_unknown_ticket_is_repaired() {
    let planner = FakePlanner::new(|step, nth| match (step, nth) {
        ("epic:N1", 0) => slices("N1", "index", "src/search_index.rs", &["T99"]),
        ("epic:N1 (repair)", _) => happy("epic:N1", 0),
        (other, n) => happy(other, n),
    });
    let out = plan(&planner);
    let plan = out.result.unwrap();
    assert!(out
        .events
        .iter()
        .any(|e| matches!(e, PlanProgress::Repair { subject, .. } if subject == "area N1")));
    let repair = planner.prompt("epic:N1 (repair)");
    assert!(repair.contains("T99"), "{repair}");
    assert!(repair.contains("existing ticket"), "{repair}");
    assert!(plan.patch.tickets[0]
        .depends_on
        .contains(&"T02".to_string()));
    let _ = std::fs::remove_dir_all(&out.root);
}

#[test]
fn an_unrepaired_dependency_on_an_unknown_ticket_is_rejected_with_the_reason() {
    let planner = FakePlanner::new(|step, nth| match step {
        "epic:N1" | "epic:N1 (repair)" => slices("N1", "index", "src/search_index.rs", &["T99"]),
        other => happy(other, nth),
    });
    let out = plan(&planner);
    let err = out.result.unwrap_err().to_string();
    assert!(err.contains("N1") && err.contains("T99"), "{err}");
    let _ = std::fs::remove_dir_all(&out.root);
}

#[test]
fn the_prompts_show_the_existing_plan_and_leave_no_placeholder_unfilled() {
    let planner = FakePlanner::new(happy);
    let out = plan(&planner);
    out.result.unwrap();
    for step in ["outline", "epic:N1", "epic:N2", "spec"] {
        let prompt = planner.prompt(step);
        assert!(!prompt.contains("{{"), "{step}: {prompt}");
        assert!(prompt.contains("Add a search command"), "{step}");
        assert!(prompt.contains("Do not change the output format"), "{step}");
    }
    let outline = planner.prompt("outline");
    for needle in [
        "Finished T02",
        "Core | CLI",
        "snake_case modules",
        "src/main.rs",
        "v0.2.0",
        "Counts words for developers.",
    ] {
        assert!(
            outline.contains(needle),
            "outline lacks {needle}: {outline}"
        );
    }
    assert!(planner.prompt("epic:N2").contains("N1"));
    assert!(planner.prompt("spec").contains("Build index"));
    let _ = std::fs::remove_dir_all(&out.root);
}

#[test]
fn cancelling_between_stages_stops_planning_and_writes_nothing() {
    let planner = FakePlanner::new(happy);
    let root = temp_dir("cancel-root");
    let scratch = temp_dir("cancel-scratch");
    let config = starter_config("claude", "planner-model", "exec-model");
    let dag = existing_dag();
    let req = IncrementRequest {
        description: "Add a search command".into(),
        ..IncrementRequest::default()
    };
    let cancel = prism_core::clone::CancelFlag::new();
    let result = prism_core::increment::plan_increment_cancellable(
        &config,
        &planner,
        &root,
        &dag,
        &req,
        &scratch,
        &|p| {
            // The person presses Cancel as soon as the outline is in.
            if matches!(p, PlanProgress::OutlineReady { .. }) {
                cancel.cancel();
            }
        },
        &PlanOptions {
            prompt_root: &root,
            stage_dir: None,
            resume: false,
            registry: None,
            cancel: None,
        },
        &cancel,
    );
    assert!(matches!(result, Err(PlanGenError::Cancelled)), "{result:?}");
    // Only the outline call was made; no area or specification call, and no plan files.
    assert_eq!(planner.steps(), ["outline"]);
    assert!(!root.join(".prism/plan").exists());
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&scratch);
}

// ---- planning inside a scope -------------------------------------------------------------------

fn scoped_plan(planner: &FakePlanner) -> Outcome {
    let root = temp_dir("scoped-root");
    let scratch = temp_dir("scoped-scratch");
    std::fs::create_dir_all(root.join(".prism/scopes")).unwrap();
    std::fs::write(
        root.join(".prism/scopes/core.toml"),
        "id = \"core\"\nname = \"Core words\"\nchange = [\"src\"]\nread = [\"include\"]\n\n[checks]\nticket = [\"make check\"]\nmilestone = [\"make full\"]\n",
    )
    .unwrap();
    let config = starter_config("claude", "planner-model", "exec-model");
    let mut dag = existing_dag();
    // Two finished tickets belong to another scope; T03 is this scope's.
    for t in dag.tickets.iter_mut().take(2) {
        t.scope = Some("ext4".into());
    }
    dag.tickets[2].scope = Some("core".into());
    let req = IncrementRequest {
        description: "Add a search command that finds a word in the files".into(),
        scope: Some("core".into()),
        ..IncrementRequest::default()
    };
    let result = plan_increment_with(
        &config,
        planner,
        &root,
        &dag,
        &req,
        &scratch,
        &|_| {},
        &PlanOptions {
            prompt_root: &root,
            stage_dir: None,
            resume: false,
            registry: None,
            cancel: None,
        },
    );
    let _ = std::fs::remove_dir_all(&scratch);
    Outcome {
        result,
        events: Vec::new(),
        root,
    }
}

#[test]
fn the_scope_card_reaches_the_prompts_and_other_scopes_are_one_line() {
    let planner = FakePlanner::new(happy);
    let out = scoped_plan(&planner);
    let plan = out.result.unwrap();
    assert_eq!(plan.patch.scope.as_deref(), Some("core"));
    for step in ["outline", "epic:N1"] {
        let prompt = planner.prompt(step);
        assert!(!prompt.contains("{{"), "{step}: {prompt}");
        for needle in [
            "Core words",
            "PRISM may change: src",
            "Can read, not change: include",
            "Checks for each slice: make check",
            "Checks for the whole release: make full",
            "owned_paths` must lie under the may-change paths",
        ] {
            assert!(prompt.contains(needle), "{step} lacks {needle}:\n{prompt}");
        }
        assert!(
            prompt.contains("Scope ext4: 2 tickets, all done"),
            "{step}:\n{prompt}"
        );
        assert!(
            !prompt.contains("Finished T01"),
            "the other scope's tickets are not listed in full"
        );
        assert!(prompt.contains("T03"), "the scope's own ticket is");
    }
    let _ = std::fs::remove_dir_all(&out.root);
}

#[test]
fn an_unscoped_plan_has_no_scope_card() {
    let planner = FakePlanner::new(happy);
    let out = plan(&planner);
    out.result.unwrap();
    assert!(!planner.prompt("outline").contains("PRISM may change"));
    let _ = std::fs::remove_dir_all(&out.root);
}

#[path = "support/tempdir.rs"]
mod tempdir;
