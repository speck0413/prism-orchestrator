//! The CLI (`prism plan extend`) and the desktop command (`plan_project_increment`) plan the same
//! increment for the same project and the same stub planner: both go through
//! `prism_core::increment::plan_workspace_increment`.

use prism_core::cli::run_extend_with_adapter;
use prism_core::increment::IncrementRequest;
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
        "prism-incparity-{tag}-{}-{nanos}",
        std::process::id()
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

/// A plan-only project (no repository needed: nothing is applied here).
fn project(tag: &str) -> PathBuf {
    let root = temp_dir(tag);
    prism_core::plan_gen::starter_config("claude", "planner-model", "exec-model")
        .save_to_file(root.join("prism.config.toml"))
        .unwrap();
    std::fs::create_dir_all(root.join(".prism")).unwrap();
    existing_dag()
        .save_to_file(root.join(".prism/tickets-dag.json"))
        .unwrap();
    root
}

#[test]
fn the_cli_and_the_desktop_command_plan_the_same_increment() {
    let ask = "Add a search command that finds a word in the files";
    let constraints = "Do not change the output format";
    let cli_root = project("cli");
    let app_root = project("app");

    let out = run_extend_with_adapter(
        &["--constraints", constraints, "--dry-run", "--json", ask],
        &cli_root,
        &FakePlanner::new(happy),
    )
    .unwrap();
    let mut cli: serde_json::Value = serde_json::from_str(&out).unwrap();
    let cli_plan = cli["plan"].take();

    let events = Mutex::new(0usize);
    let mut app_plan = prism_desktop_lib::plan_workspace_increment_with(
        &app_root,
        &IncrementRequest {
            description: ask.into(),
            constraints: constraints.into(),
            ..IncrementRequest::default()
        },
        &FakePlanner::new(happy),
        None,
        &|_| *events.lock().unwrap() += 1,
    )
    .unwrap();

    // With nothing decided, both record the planner's own proposals (the desktop does so on apply).
    app_plan.patch.decisions = app_plan.proposals.defaults().normalized();
    assert_eq!(cli_plan, serde_json::to_value(&app_plan).unwrap());
    assert_eq!(app_plan.patch.tickets.len(), 2);
    assert!(*events.lock().unwrap() > 0, "progress events are emitted");
    for root in [cli_root, app_root] {
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn the_request_as_the_ui_sends_it_defaults_to_the_projects_settings() {
    let req: IncrementRequest =
        serde_json::from_value(json!({"description": "Add search"})).unwrap();
    assert_eq!(req.harness, None);
    assert_eq!(req.planning_model, None);
    assert!(req.constraints.is_empty());
    let root = project("defaults");
    let project_cfg =
        prism_core::PrismConfig::load_from_file(root.join("prism.config.toml")).unwrap();
    let used = prism_core::increment::config_for_request(project_cfg.clone(), &req);
    assert_eq!(used.harness.active, project_cfg.harness.active);
    let named: IncrementRequest =
        serde_json::from_value(json!({"description": "x", "harness": "codex"})).unwrap();
    let used = prism_core::increment::config_for_request(project_cfg, &named);
    assert_eq!(used.harness.active, "codex");
    let _ = std::fs::remove_dir_all(root);
}

#[path = "../../tests/support/tempdir.rs"]
mod tempdir;
