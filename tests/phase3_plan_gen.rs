//! Phase 3: generic, size-driven, hierarchical project plan generation (`src/plan_gen.rs`) and
//! `prism plan generate`, driven by a fake planner harness.

use prism_core::cli::{run_cli, run_plan_generate_with_adapter};
use prism_core::plan_gen::{
    apply_project_setup, generate_plan, generate_plan_with, starter_config,
    write_project_workspace, PlanGenError, PlanOptions, PlanProgress, PlanRequest, ProjectFiles,
    ProjectSetup,
};
use prism_core::{
    AgentSignal, HarnessAdapter, HarnessCommandSpec, HarnessError, HarnessInvocation,
    HarnessOutput, PrismConfig, StateRole, TestStrategy, TicketDag, TokenUsage,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

#[derive(Clone, Debug)]
struct Call {
    step: String,
    model: String,
    prompt: String,
}

type Script = dyn Fn(&str, &str, usize) -> Result<String, HarnessError> + Send + Sync;

/// A planner harness that answers from a script keyed by the plan step (`outline`, `epic:<id>`,
/// `epic:<id> (repair)`, `merge (repair)`), and records every call.
struct FakePlanner {
    script: Box<Script>,
    calls: Mutex<Vec<Call>>,
    active: AtomicUsize,
    max_active: AtomicUsize,
    delay_ms: u64,
    /// The planner's reply to the final `budget` step (none: it gives no budget).
    budget_reply: Mutex<Option<String>>,
    /// Prompts of the `budget` step, kept apart from `calls` (which is the plan's own steps).
    budget_prompts: Mutex<Vec<String>>,
}

impl FakePlanner {
    fn new(
        script: impl Fn(&str, &str, usize) -> Result<String, HarnessError> + Send + Sync + 'static,
    ) -> Self {
        Self {
            script: Box::new(script),
            calls: Mutex::new(Vec::new()),
            active: AtomicUsize::new(0),
            max_active: AtomicUsize::new(0),
            delay_ms: 0,
            budget_reply: Mutex::new(None),
            budget_prompts: Mutex::new(Vec::new()),
        }
    }

    fn with_budget(self, reply: &str) -> Self {
        *self.budget_reply.lock().unwrap() = Some(reply.to_string());
        self
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    fn steps(&self) -> Vec<String> {
        self.calls().into_iter().map(|c| c.step).collect()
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
        let nth = if step == "budget" {
            self.budget_prompts
                .lock()
                .unwrap()
                .push(invocation.prompt.clone());
            0
        } else {
            let mut calls = self.calls.lock().unwrap();
            let nth = calls.iter().filter(|c| c.step == step).count();
            calls.push(Call {
                step: step.clone(),
                model: invocation.model.clone().unwrap_or_default(),
                prompt: invocation.prompt.clone(),
            });
            nth
        };
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_active.fetch_max(now, Ordering::SeqCst);
        if self.delay_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(self.delay_ms));
        }
        let reply = if step == "budget" {
            Ok(self
                .budget_reply
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| "{\"note\": \"no estimate\"}".to_string()))
        } else {
            (self.script)(&step, &invocation.prompt, nth)
        };
        self.active.fetch_sub(1, Ordering::SeqCst);
        let text = reply?;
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
                "Here is the plan.\n```json\n{text}\n```\n{}",
                serde_json::to_string(&signal).unwrap()
            ),
            stderr: String::new(),
            signal,
            usage: Some(TokenUsage {
                input_tokens: 1000,
                output_tokens: 200,
                cost_micro_usd: 1500,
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

/// Keep tests away from the user's real price cache and the network: every test process uses
/// its own empty pricing cache and offline pricing.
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
        "prism-p3-{tag}-{}-{nanos}-{}",
        std::process::id(),
        tempdir::seq()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn config() -> PrismConfig {
    starter_config("custom", "big-model", "small-model")
}

fn request(name: &str, workflows: &str) -> PlanRequest {
    PlanRequest {
        project_name: name.into(),
        target_user: "Someone with a text file".into(),
        core_workflows: workflows.into(),
        constraints: "Runs offline".into(),
        harness: String::new(),
        planning_model: String::new(),
        execution_model: String::new(),
        discovery_summary: None,
        import_root: None,
        import_paths: Vec::new(),
        import_scope: None,
        clarifications: Vec::new(),
    }
}

/// Outline JSON with `epics` = (id, milestone, depends_on).
fn outline_json(epics: &[(&str, &str, &[&str])], milestones: &[&str]) -> String {
    let epics: Vec<serde_json::Value> = epics
        .iter()
        .map(|(id, milestone, deps)| {
            serde_json::json!({
                "id": id,
                "title": format!("Area {id}"),
                "scope": format!("Everything in area {id}."),
                "milestone_id": milestone,
                "depends_on": deps,
            })
        })
        .collect();
    let milestones: Vec<serde_json::Value> = milestones
        .iter()
        .enumerate()
        .map(|(i, id)| {
            serde_json::json!({"id": id, "version": format!("v0.{}.0", i + 1), "label": format!("Demo {id}")})
        })
        .collect();
    serde_json::json!({
        "spec_markdown": "# Spec\n\nIt counts lines.\n\n## Stack\nChosen stack, because it is the simplest that fits.\n",
        "stack": "the chosen stack",
        "stack_justification": "It is the simplest stack that satisfies the constraints.",
        "project_id": "line-counter",
        "project_summary": "A command-line tool that counts the lines of text files, for developers.",
        "domain_profile": "cli_script",
        "architectural_layers": ["Core", "Command line"],
        "output_layers": ["Command line"],
        "gate_commands": ["run-checks", "run-e2e"],
        "conventions": {"source_roots": ["."], "test_location": "t/", "shared_files": []},
        "launch_config": {
            "stable": {"command": "run-it", "args": ["--smoke"], "cwd": ".", "env": {}, "description": "smoke"},
            "experimental": {"command": "run-it", "args": ["--smoke"], "cwd": ".", "env": {}, "description": "smoke"}
        },
        "milestones": milestones,
        "epics": epics,
    })
    .to_string()
}

fn slice(key: &str, paths: &[&str], deps: &[&str], criteria: usize) -> serde_json::Value {
    serde_json::json!({
        "key": key,
        "title": format!("Do {key}"),
        "description": format!("Build {key}."),
        "acceptance_criteria": (0..criteria).map(|i| format!("{key} check {i}")).collect::<Vec<_>>(),
        "owned_paths": paths,
        "layers_impacted": ["Core", "Command line"],
        "depends_on": deps,
    })
}

fn slices_json(slices: Vec<serde_json::Value>) -> String {
    serde_json::json!({ "slices": slices }).to_string()
}

fn epic_id(step: &str) -> String {
    step.trim_start_matches("epic:")
        .trim_end_matches(" (repair)")
        .to_string()
}

fn no_progress(_: PlanProgress) {}

#[test]
fn tiny_brief_yields_a_one_to_three_slice_plan() {
    let planner = FakePlanner::new(|step, _prompt, _nth| {
        Ok(match step {
            "outline" => outline_json(&[("E1", "m1", &[])], &["m1"]),
            _ => slices_json(vec![
                slice("skeleton", &["count.pl", "t/"], &[], 2),
                slice("report", &["lib/report.pl"], &["skeleton"], 1),
            ]),
        })
    });
    let scratch = temp_dir("tiny");
    let plan = generate_plan(
        &config(),
        &planner,
        &request(
            "Line Counter",
            "Read a text file and print how many lines it has",
        ),
        &scratch,
        4,
        &no_progress,
    )
    .expect("plan");

    assert!(
        (1..=3).contains(&plan.dag.tickets.len()),
        "{:?}",
        plan.dag.tickets.len()
    );
    assert_eq!(plan.dag.tickets.len(), 2);
    assert_eq!(plan.dag.milestones.len(), 1);
    assert_eq!(plan.epics.len(), 1);
    assert_eq!(
        plan.dag
            .tickets
            .iter()
            .map(|t| t.id.as_str())
            .collect::<Vec<_>>(),
        vec!["T01", "T02"]
    );
    assert_eq!(plan.dag.tickets[1].depends_on, vec!["T01"]);
    assert_eq!(plan.dag.tickets[0].acceptance_criteria.len(), 2);
    assert_eq!(plan.dag.tickets[0].owned_paths, vec!["count.pl", "t/"]);
    assert_eq!(plan.dag.domain_profile.as_deref(), Some("cli_script"));
    assert_eq!(plan.dag.project_id, "line-counter");
    assert_eq!(
        plan.dag.summary_for_prompts(),
        "A command-line tool that counts the lines of text files, for developers."
    );
    assert_eq!(plan.qa_required_commands, vec!["run-checks", "run-e2e"]);
    assert!(plan.launch_config.is_some());
    assert!(plan.prd_markdown.contains("## Stack"));
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    plan.dag.validate().unwrap();

    // The planning role model plans; the fast model is assigned to the slices.
    assert_eq!(plan.model, "big-model");
    assert!(planner.calls().iter().all(|c| c.model == "big-model"));
    assert!(plan
        .dag
        .tickets
        .iter()
        .all(|t| t.model_assignment.model == "small-model"));
    // One outline call and one decomposition call: nothing more for a small project.
    assert_eq!(planner.steps(), vec!["outline", "epic:E1"]);
    assert_eq!(plan.planning_calls.len(), 3);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn large_outline_of_twelve_epics_merges_with_valid_cross_epic_dependencies() {
    // E01 skeleton; E02..E12 across three milestones; E05 builds on E02 and E03.
    let ids: Vec<String> = (1..=12).map(|i| format!("E{i:02}")).collect();
    let ids_for_script = ids.clone();
    let mut planner = FakePlanner::new(move |step, _prompt, _nth| {
        if step == "outline" {
            let epics: Vec<(&str, &str, Vec<&str>)> = ids_for_script
                .iter()
                .enumerate()
                .map(|(i, id)| {
                    let milestone = ["m1", "m2", "m3"][i / 4];
                    let deps: Vec<&str> = match id.as_str() {
                        "E01" => vec![],
                        "E05" => vec!["E02", "E03"],
                        // E08 names no dependency: Rust makes it build on the skeleton.
                        "E08" => vec![],
                        _ => vec!["E01"],
                    };
                    (id.as_str(), milestone, deps)
                })
                .collect();
            let borrowed: Vec<(&str, &str, &[&str])> = epics
                .iter()
                .map(|(a, b, c)| (*a, *b, c.as_slice()))
                .collect();
            return Ok(outline_json(&borrowed, &["m1", "m2", "m3"]));
        }
        let epic = epic_id(step);
        let dir = epic.to_lowercase();
        let p = |name: &str| format!("src/{dir}/{name}");
        // a -> b, d independent. Leaves of the epic: b, d.
        let (a, b, d) = (p("a"), p("b"), p("d"));
        let d_deps: Vec<&str> = if epic == "E05" {
            vec!["epic:E02"]
        } else {
            vec![]
        };
        Ok(slices_json(vec![
            slice("a", &[a.as_str()], &[], 2),
            slice("b", &[b.as_str()], &["a"], 3),
            slice("d", &[d.as_str()], &d_deps, 1),
        ]))
    });
    planner.delay_ms = 20;
    let scratch = temp_dir("large");
    let events: Mutex<Vec<PlanProgress>> = Mutex::new(Vec::new());
    let plan = generate_plan(
        &config(),
        &planner,
        &request(
            "Office Suite",
            "Documents, spreadsheets, slides, mail, calendar",
        ),
        &scratch,
        3,
        &|p| events.lock().unwrap().push(p),
    )
    .expect("plan");

    assert_eq!(plan.dag.tickets.len(), 36);
    assert_eq!(plan.epics.len(), 12);
    assert_eq!(plan.dag.milestones.len(), 3);
    plan.dag.validate().unwrap();
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);

    // Globally unique, ordered IDs assigned by Rust.
    let ticket_ids: Vec<&str> = plan.dag.tickets.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ticket_ids.first(), Some(&"T01"));
    assert_eq!(ticket_ids.last(), Some(&"T36"));
    let unique: std::collections::HashSet<&str> = ticket_ids.iter().copied().collect();
    assert_eq!(unique.len(), 36);
    for (i, epic) in plan.epics.iter().enumerate() {
        assert_eq!(epic.id, ids[i]);
        assert_eq!(epic.ticket_ids.len(), 3);
    }
    // Three milestones of four epics x three slices: exactly at the limit of 12.
    let deps_of = |id: &str| -> Vec<String> {
        plan.dag
            .tickets
            .iter()
            .find(|t| t.id == id)
            .unwrap()
            .depends_on
            .clone()
    };
    let epic = |id: &str| plan.epics.iter().find(|e| e.id == id).unwrap();
    let leaves = |id: &str| -> Vec<String> { epic(id).ticket_ids[1..].to_vec() };

    // E02's root slices build on the leaves of the skeleton epic (b, d of E01).
    let e02 = epic("E02");
    assert_eq!(deps_of(&e02.ticket_ids[0]), leaves("E01"));
    // In-epic dependency: b depends on a only.
    assert_eq!(deps_of(&e02.ticket_ids[1]), vec![e02.ticket_ids[0].clone()]);
    // E05: root `a` names nothing, so it inherits both epic dependencies; `d` named only E02.
    let e05 = epic("E05");
    let mut expected = leaves("E02");
    expected.extend(leaves("E03"));
    assert_eq!(deps_of(&e05.ticket_ids[0]), expected);
    assert_eq!(deps_of(&e05.ticket_ids[2]), leaves("E02"));
    // E08 named no dependency in the outline: it still builds on the walking skeleton.
    assert_eq!(epic("E08").depends_on, vec!["E01"]);
    assert_eq!(deps_of(&epic("E08").ticket_ids[0]), leaves("E01"));

    // Bounded parallelism and progress events.
    assert!(planner.max_active.load(Ordering::SeqCst) <= 3);
    assert!(
        planner.max_active.load(Ordering::SeqCst) >= 2,
        "epics run in parallel"
    );
    let events = events.into_inner().unwrap();
    assert!(events.contains(&PlanProgress::OutlineReady {
        epics: 12,
        milestones: 3
    }));
    let started: Vec<&PlanProgress> = events
        .iter()
        .filter(|e| matches!(e, PlanProgress::EpicStarted { total: 12, .. }))
        .collect();
    assert_eq!(started.len(), 12);
    assert!(events.iter().any(|e| matches!(
        e,
        PlanProgress::EpicStarted {
            index: 3,
            total: 12,
            ..
        }
    )));
    assert!(events
        .iter()
        .any(|e| e.describe().contains("decomposing area 3 of 12")));
    assert!(matches!(
        events.last(),
        Some(PlanProgress::Merged {
            slices: 36,
            milestones: 3,
            ..
        })
    ));
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn lint_findings_trigger_exactly_one_repair_round() {
    let planner = FakePlanner::new(|step, _prompt, _nth| {
        Ok(match step {
            "outline" => outline_json(&[("E1", "m1", &[])], &["m1"]),
            // Five criteria, no owned paths.
            "epic:E1" => slices_json(vec![slice("big", &[], &[], 5)]),
            "epic:E1 (repair)" => slices_json(vec![
                slice("first", &["a.txt"], &[], 3),
                slice("second", &["b.txt"], &["first"], 2),
            ]),
            other => panic!("unexpected step {other}"),
        })
    });
    let scratch = temp_dir("repair");
    let events: Mutex<Vec<PlanProgress>> = Mutex::new(Vec::new());
    let plan = generate_plan(
        &config(),
        &planner,
        &request("Tool", "Do one thing"),
        &scratch,
        2,
        &|p| events.lock().unwrap().push(p),
    )
    .expect("plan");

    assert_eq!(
        planner.steps(),
        vec!["outline", "epic:E1", "epic:E1 (repair)"]
    );
    assert_eq!(plan.dag.tickets.len(), 2);
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    let repair = planner
        .calls()
        .into_iter()
        .find(|c| c.step == "epic:E1 (repair)")
        .unwrap();
    assert!(repair.prompt.contains("previous_answer_problems:"));
    assert!(repair.prompt.contains("too_many_acceptance_criteria"));
    assert!(repair.prompt.contains("no_owned_paths"));
    assert!(
        repair.prompt.contains("\"big\""),
        "previous answer is shown"
    );
    assert!(events
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, PlanProgress::Repair { findings: 2, .. })));
    // The repair call's tokens are accounted for too.
    assert_eq!(plan.planning_calls.len(), 4);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn oversized_and_overlapping_plan_surfaces_warnings_after_the_repair_round() {
    let planner = FakePlanner::new(|step, _prompt, _nth| {
        Ok(match step {
            // No gate commands and no launch commands, even after the repair.
            "outline" | "outline (repair)" => {
                let mut value: serde_json::Value = serde_json::from_str(&outline_json(
                    &[
                        ("E1", "m1", &[]),
                        ("E2", "m1", &["E1"]),
                        ("E3", "m1", &["E1"]),
                    ],
                    &["m1"],
                ))
                .unwrap();
                value["gate_commands"] = serde_json::json!([]);
                value["launch_config"] = serde_json::Value::Null;
                value.to_string()
            }
            // E1: one slice with four criteria, also after the repair.
            "epic:E1" | "epic:E1 (repair)" => {
                slices_json(vec![slice("skeleton", &["app/"], &[], 4)])
            }
            // E2 and E3 run in parallel and both own `shared/config`; seven slices each makes the
            // single milestone hold 15.
            "merge (repair)" => {
                serde_json::json!({"add_dependencies": [], "milestones": []}).to_string()
            }
            other => {
                let epic = epic_id(other).to_lowercase();
                let mut slices = vec![slice("root", &["shared/config"], &[], 1)];
                for i in 0..6 {
                    let path = format!("src/{epic}/{i}");
                    slices.push(slice(&format!("s{i}"), &[path.as_str()], &["root"], 1));
                }
                slices_json(slices)
            }
        })
    });
    let scratch = temp_dir("warn");
    let plan = generate_plan(
        &config(),
        &planner,
        &request("Big", "Many things"),
        &scratch,
        2,
        &no_progress,
    )
    .expect("a plan with warnings is still returned");

    assert_eq!(plan.dag.tickets.len(), 15);
    let codes: Vec<&str> = plan.warnings.iter().map(|w| w.code.as_str()).collect();
    for expected in [
        "missing_gate_commands",
        "missing_launch_commands",
        "too_many_acceptance_criteria",
        "overlapping_owned_paths",
        "milestone_too_large",
    ] {
        assert!(codes.contains(&expected), "missing {expected} in {codes:?}");
    }
    let overlap = plan
        .warnings
        .iter()
        .find(|w| w.code == "overlapping_owned_paths")
        .unwrap();
    assert!(
        overlap.message.contains("shared/config"),
        "{}",
        overlap.message
    );
    let oversize = plan
        .warnings
        .iter()
        .find(|w| w.code == "milestone_too_large")
        .unwrap();
    assert_eq!(oversize.subject, "m1");
    assert!(oversize.message.contains("15"));

    let steps = planner.steps();
    assert_eq!(steps.iter().filter(|s| *s == "outline (repair)").count(), 1);
    assert_eq!(steps.iter().filter(|s| *s == "epic:E1 (repair)").count(), 1);
    assert_eq!(steps.iter().filter(|s| *s == "merge (repair)").count(), 1);
    let merge = planner
        .calls()
        .into_iter()
        .find(|c| c.step == "merge (repair)")
        .unwrap();
    assert!(merge.prompt.contains("overlapping_owned_paths"));
    assert!(merge.prompt.contains("milestone_too_large"));
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn merge_repair_can_serialize_overlaps_and_split_a_milestone() {
    let planner = FakePlanner::new(|step, _prompt, _nth| {
        Ok(match step {
            "outline" => outline_json(
                &[
                    ("E1", "m1", &[]),
                    ("E2", "m1", &["E1"]),
                    ("E3", "m1", &["E1"]),
                ],
                &["m1"],
            ),
            "epic:E1" => slices_json(vec![slice("skeleton", &["app/"], &[], 1)]),
            "merge (repair)" => {
                // T02 is E2's root, T09 is E3's root: serialize them and split the milestone.
                let first: Vec<String> = (1..=8).map(|i| format!("T{i:02}")).collect();
                let second: Vec<String> = (9..=15).map(|i| format!("T{i:02}")).collect();
                serde_json::json!({
                    "add_dependencies": [{"ticket": "T09", "depends_on": "T02"}],
                    "milestones": [
                        {"id": "m1", "version": "v0.1.0", "label": "First", "tickets": first},
                        {"id": "m2", "version": "v0.2.0", "label": "Second", "tickets": second},
                    ]
                })
                .to_string()
            }
            other => {
                let epic = epic_id(other).to_lowercase();
                let mut slices = vec![slice("root", &["shared/config"], &[], 1)];
                for i in 0..6 {
                    let path = format!("src/{epic}/{i}");
                    slices.push(slice(&format!("s{i}"), &[path.as_str()], &["root"], 1));
                }
                slices_json(slices)
            }
        })
    });
    let scratch = temp_dir("mergefix");
    let plan = generate_plan(
        &config(),
        &planner,
        &request("Big", "Many things"),
        &scratch,
        2,
        &no_progress,
    )
    .expect("plan");
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    assert_eq!(plan.dag.milestones.len(), 2);
    assert_eq!(plan.dag.milestones[0].required_tickets.len(), 8);
    assert_eq!(plan.dag.milestones[1].required_tickets.len(), 7);
    let t09 = plan.dag.tickets.iter().find(|t| t.id == "T09").unwrap();
    assert!(t09.depends_on.contains(&"T02".to_string()));
    assert_eq!(t09.milestone_id.as_deref(), Some("m2"));
    plan.dag.validate().unwrap();
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn a_failed_or_unparseable_call_is_retried_once_and_then_reported() {
    // First answer for E2 is not JSON; the retry works.
    let planner = FakePlanner::new(|step, _prompt, nth| match step {
        "outline" if nth == 0 => Err(HarnessError::MissingSignal {
            stdout: "provider hiccup".into(),
        }),
        "outline" => Ok(outline_json(
            &[("E1", "m1", &[]), ("E2", "m1", &["E1"])],
            &["m1"],
        )),
        "epic:E2" if nth == 0 => Ok("this is not the JSON you are looking for".into()),
        "epic:E1" => Ok(slices_json(vec![slice("a", &["a"], &[], 1)])),
        _ => Ok(slices_json(vec![slice("b", &["b"], &[], 1)])),
    });
    let scratch = temp_dir("retry");
    let events: Mutex<Vec<PlanProgress>> = Mutex::new(Vec::new());
    let plan = generate_plan(
        &config(),
        &planner,
        &request("Tool", "Two things"),
        &scratch,
        1,
        &|p| events.lock().unwrap().push(p),
    )
    .expect("plan after retries");
    assert_eq!(plan.dag.tickets.len(), 2);
    let steps = planner.steps();
    assert_eq!(steps.iter().filter(|s| *s == "outline").count(), 2);
    assert_eq!(steps.iter().filter(|s| *s == "epic:E2").count(), 2);
    assert_eq!(steps.iter().filter(|s| *s == "epic:E1").count(), 1);
    assert_eq!(
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, PlanProgress::Retry { .. }))
            .count(),
        2
    );

    // Two failures in a row for one epic: every epic is still attempted, then the failure is reported.
    let planner = FakePlanner::new(|step, _prompt, _nth| match step {
        "outline" => Ok(outline_json(
            &[
                ("E1", "m1", &[]),
                ("E2", "m1", &["E1"]),
                ("E3", "m1", &["E1"]),
            ],
            &["m1"],
        )),
        "epic:E2" => Ok("still not JSON".into()),
        _ => Ok(slices_json(vec![slice("a", &["a"], &[], 1)])),
    });
    let err = generate_plan(
        &config(),
        &planner,
        &request("Tool", "Three things"),
        &scratch,
        1,
        &no_progress,
    )
    .unwrap_err();
    match &err {
        PlanGenError::Epics(failed) => {
            assert_eq!(failed.len(), 1);
            assert!(failed[0].starts_with("E2"), "{failed:?}");
        }
        other => panic!("unexpected error {other}"),
    }
    assert!(err.to_string().contains("after one retry"));
    let steps = planner.steps();
    assert_eq!(steps.iter().filter(|s| *s == "epic:E2").count(), 2);
    assert_eq!(steps.iter().filter(|s| *s == "epic:E3").count(), 1);

    // The outline failing twice is an error too.
    let planner = FakePlanner::new(|_, _, _| Ok("{\"nothing\": true}".into()));
    let err = generate_plan(
        &config(),
        &planner,
        &request("Tool", "x"),
        &scratch,
        1,
        &no_progress,
    )
    .unwrap_err();
    assert!(matches!(err, PlanGenError::Outline(_)), "{err}");
    assert_eq!(planner.steps().len(), 2);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn prompts_carry_the_budget_and_no_fixed_slice_count_or_stack() {
    let planner = FakePlanner::new(|step, _prompt, _nth| {
        Ok(match step {
            "outline" | "outline (repair)" => {
                let mut value: serde_json::Value = serde_json::from_str(&outline_json(
                    &[("E1", "m1", &[]), ("E2", "m1", &["E1"])],
                    &["m1"],
                ))
                .unwrap();
                value["gate_commands"] = serde_json::json!([]);
                value.to_string()
            }
            "merge (repair)" => "{\"add_dependencies\": [], \"milestones\": []}".into(),
            // Overlapping paths and too many criteria: every kind of prompt gets rendered.
            _ => slices_json(vec![
                slice("a", &["same"], &[], 4),
                slice("b", &["same"], &[], 1),
            ]),
        })
    });
    let scratch = temp_dir("prompts");
    let mut req = request(
        "Recipe Box",
        "Save recipes, search them, print a shopping list",
    );
    req.discovery_summary = Some("The user cooks for a family of five.".into());
    generate_plan(&config(), &planner, &req, &scratch, 2, &no_progress).expect("plan");

    let calls = planner.calls();
    let kinds: std::collections::HashSet<&str> = calls
        .iter()
        .map(|c| {
            c.step
                .split(':')
                .next()
                .unwrap()
                .trim_end_matches(" (repair)")
        })
        .collect();
    assert!(kinds.contains("outline") && kinds.contains("epic") && kinds.contains("merge"));
    assert!(calls.iter().any(|c| c.step == "outline (repair)"));
    assert!(calls.iter().any(|c| c.step.ends_with("E1 (repair)")));

    // No technology, product kind or tool of any particular stack is suggested anywhere, with
    // one exception since phase 5: the owner's stack recommendation for graphical projects
    // (Rust with Tauri), which lives in the editable planner guidance, not in Rust.
    let stack_words = [
        "react",
        "vite",
        "typescript",
        "javascript",
        "npm",
        "node",
        "pdf",
        "pdf-lib",
        "pdfjs",
        "vitest",
        "playwright",
        "cargo",
        "python",
        "pytest",
        "perl",
        "java",
        "golang",
        "electron",
        "canvas",
        "acroform",
        "package.json",
        "src/features",
    ];
    for call in &calls {
        // The planner guidance's decision guide ("Choosing the structure") deliberately names
        // example projects and stacks; everything else stays free of them.
        let mut prompt = call.prompt.clone();
        // The list of available scaffolds is data read from the scaffold folders, not prompt text.
        prompt = prompt
            .lines()
            .filter(|l| !l.contains("(languages: "))
            .collect::<Vec<_>>()
            .join("\n");
        if let Some(start) = prompt.find("## Choosing the structure") {
            let end = prompt[start + 3..]
                .find("\n## ")
                .map(|e| start + 3 + e)
                .unwrap_or(prompt.len());
            prompt.replace_range(start..end, "");
        }
        let lower = prompt.to_lowercase();
        let words: std::collections::HashSet<&str> = lower
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '/'))
            .collect();
        for word in stack_words {
            assert!(
                !words.contains(word),
                "prompt of step `{}` names `{word}`",
                call.step
            );
        }
        // No fixed number of slices, epics or milestones.
        for n in 1..=200 {
            for phrase in [
                format!("into {n} "),
                format!("exactly {n} slices"),
                format!("exactly {n} epics"),
                format!("{n} well-scoped"),
                format!("in {n} milestones"),
                format!("into {n} milestones"),
            ] {
                assert!(
                    !lower.contains(&phrase),
                    "prompt of step `{}` fixes a count: `{phrase}`",
                    call.step
                );
            }
        }
        assert!(!lower.contains("make_it_red"));
    }

    let outline = &calls.iter().find(|c| c.step == "outline").unwrap().prompt;
    assert!(outline.contains("Recipe Box"));
    assert!(outline.contains("family of five"));
    assert!(outline.contains("recommend Rust with Tauri"));
    assert!(outline.contains("The brief wins"));
    assert!(outline.contains("conventions") && outline.contains("setup_commands"));
    assert!(outline.contains("prerequisites"));
    assert!(outline.contains("comes from the size of the project"));
    assert!(outline.contains("skeleton"));
    assert!(outline.contains("gate_commands"));
    assert!(outline.contains("launch_config"));
    assert!(outline.contains("domain_profile"));
    assert!(outline.contains("architectural_layers"));
    assert!(outline.contains("stack_justification"));
    assert!(outline.contains("roughly 4 to 10 slices"));

    let epic = &calls.iter().find(|c| c.step == "epic:E1").unwrap().prompt;
    for needle in [
        "ONE user-visible capability",
        "At most 3 acceptance criteria",
        "end-to-end test",
        "about 5 files",
        "about 400 new lines",
        "is two slices",
        "owned_paths",
        "Dependencies are the minimum needed",
        "skeleton",
        "comes from the scope of this capability area",
        "the chosen stack",
    ] {
        assert!(epic.contains(needle), "epic prompt lacks `{needle}`");
    }
    // Only the first capability area is told it holds the walking skeleton.
    let second = &calls.iter().find(|c| c.step == "epic:E2").unwrap().prompt;
    assert!(!second.contains("This is the FIRST capability area"));
    assert!(second.contains("epic:<id>"));
    let _ = std::fs::remove_dir_all(&scratch);
}

fn tiny_planner() -> FakePlanner {
    FakePlanner::new(|step, _prompt, _nth| {
        Ok(match step {
            "outline" => outline_json(&[("E1", "m1", &[])], &["m1"]),
            _ => slices_json(vec![
                slice("skeleton", &["count.pl", "t/"], &[], 2),
                slice("report", &["lib/report.pl"], &["skeleton"], 1),
            ]),
        })
    })
}

const PLAN_ARGS: [&str; 8] = [
    "--name",
    "Line Counter",
    "--user",
    "Someone with a text file",
    "--workflows",
    "Print how many lines a text file has",
    "--constraints",
    "Runs offline",
];

fn args_with<'a>(extra: &[&'a str]) -> Vec<&'a str> {
    let mut args: Vec<&str> = PLAN_ARGS.to_vec();
    args.extend_from_slice(extra);
    args
}

#[test]
fn cli_plan_generate_dry_run_prints_everything_and_writes_nothing() {
    let ws = temp_dir("cli-dry");
    let planner = tiny_planner();
    let out = run_plan_generate_with_adapter(
        &args_with(&["--dry-run", "--harness", "custom"]),
        &ws,
        &planner,
    )
    .expect("dry run");
    assert!(
        out.contains("Milestones: 1, slices: 2 (from 1 capability area(s))"),
        "{out}"
    );
    assert!(out.contains("Dry run: nothing was written."));
    assert!(out.contains("--- docs/PRD.md ---"));
    assert!(out.contains("--- .prism/tickets-dag.json ---"));
    assert!(out.contains("--- .prism/launch.json ---"));
    assert!(out.contains("--- prism.config.toml ---"));
    assert!(out.contains("\"implementation_state\": \"implement\""));
    assert!(
        out.contains("required_commands = [\n    \"run-checks\",\n    \"run-e2e\",\n]"),
        "{out}"
    );
    assert!(
        std::fs::read_dir(&ws).unwrap().next().is_none(),
        "workspace untouched"
    );
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn cli_plan_generate_writes_an_unattended_ready_workspace_and_records_planner_usage() {
    let base = temp_dir("cli-write");
    let ws = base.join("line-counter");
    let planner = tiny_planner();
    let workspace_arg = ws.display().to_string();
    let out = run_plan_generate_with_adapter(
        &args_with(&[
            "--workspace",
            &workspace_arg,
            "--harness",
            "custom",
            "--planning-model",
            "big-model",
            "--execution-model",
            "small-model",
            "--permission-mode",
            "bypassPermissions",
        ]),
        &base,
        &planner,
    )
    .expect("plan written");
    assert!(out.contains("Written to"), "{out}");
    assert!(out.contains("Warnings: none"), "{out}");

    // Configuration: e2e_only machine, QA on the planning model with the planner's gate commands.
    let cfg = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
    assert_eq!(cfg.harness.active, "custom");
    assert_eq!(cfg.harness.claude_permission_mode, None);
    assert_eq!(
        cfg.permissions_config().mode,
        prism_core::permissions::PermissionMode::AllowEverything
    );
    assert_eq!(cfg.planning.test_strategy, TestStrategy::E2eOnly);
    let states = &cfg.state_machines.implementation.states;
    assert_eq!(
        states.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        vec!["implement", "perform_qa", "vision_e2e"]
    );
    let qa = states.iter().find(|s| s.has_role(StateRole::Qa)).unwrap();
    assert_eq!(qa.model.as_deref(), Some("planning"));
    assert_eq!(qa.required_commands, vec!["run-checks", "run-e2e"]);
    let models = cfg.models_config();
    assert_eq!(
        models.aliases.get("planning").map(String::as_str),
        Some("big-model")
    );
    assert_eq!(
        models.aliases.get("fast").map(String::as_str),
        Some("small-model")
    );
    assert_eq!(
        models.aliases.get("e2e_vision").map(String::as_str),
        Some("big-model")
    );
    assert!(cfg.runner.is_some(), "[runner] defaults are written out");
    cfg.validate(&ws).expect("config and agent specs validate");

    // DAG: every ticket starts in the machine's first state.
    let dag = TicketDag::load_from_file(ws.join(".prism/tickets-dag.json")).unwrap();
    dag.validate().unwrap();
    assert_eq!(dag.tickets.len(), 2);
    assert!(dag
        .tickets
        .iter()
        .all(|t| t.implementation_state == "implement"));
    assert!(dag
        .tickets
        .iter()
        .all(|t| t.model_assignment.model == "small-model"));
    assert_eq!(dag.tickets[0].owned_paths, vec!["count.pl", "t/"]);

    assert!(std::fs::read_to_string(ws.join("docs/PRD.md"))
        .unwrap()
        .contains("## Stack"));
    assert!(ws.join(".prism/launch.json").is_file());
    for spec in ["e2e-implementer.md", "e2e-qa-reviewer.md", "vision-e2e.md"] {
        assert!(ws.join(".prism/agents").join(spec).is_file(), "{spec}");
    }
    assert!(ws.join(".git").exists(), "a git repository is initialised");
    let verifier = std::fs::read_to_string(ws.join(".prism/agents/vision-e2e.md")).unwrap();
    assert!(verifier.contains("release verifier"));
    assert!(verifier.contains("every acceptance criterion"));
    assert!(verifier.contains("`ui_ux_app` or `tui_app`"));
    assert!(!verifier.contains("make_it_green") && !verifier.contains("make_it_red"));
    assert!(!verifier.contains("120") && !verifier.contains("Gantt"));

    // `prism usage` includes the planning calls under role `planner`.
    let usage = run_cli(["usage"], &ws).expect("usage");
    assert!(usage.contains("planner"), "{usage}");
    assert!(usage.contains("big-model"), "{usage}");
    assert!(usage.contains("Dispatches: 3 (planner 3)"), "{usage}");
    assert!(
        usage.contains("Total: 3600 tokens, $0.0045 reported cost"),
        "{usage}"
    );
    let events = std::fs::read_to_string(ws.join(".prism/state/events.jsonl")).unwrap();
    assert_eq!(
        events.lines().filter(|l| l.contains("\"usage\"")).count(),
        3
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn project_setup_tdd_uses_the_tdd_machine_first_state_and_accept_edits_when_not_allowed() {
    let ws = temp_dir("setup-tdd");
    let planner = tiny_planner();
    let scratch = temp_dir("setup-tdd-scratch");
    let mut cfg = config();
    let plan = generate_plan(
        &cfg,
        &planner,
        &request("Line Counter", "Count lines"),
        &scratch,
        1,
        &no_progress,
    )
    .unwrap();
    apply_project_setup(
        &mut cfg,
        &ProjectSetup {
            harness: "claude".into(),
            planning_model: "big-model".into(),
            execution_model: "small-model".into(),
            e2e_vision_model: Some("eyes-model".into()),
            advisor_model: Some("wise-model".into()),
            test_strategy: TestStrategy::Tdd,
            run_without_asking: false,
        },
        &plan.qa_required_commands,
    );
    assert_eq!(
        cfg.permissions_config().mode,
        prism_core::permissions::PermissionMode::ProjectCommands
    );
    let models = cfg.models_config();
    assert_eq!(
        models.aliases.get("e2e_vision").map(String::as_str),
        Some("eyes-model")
    );
    assert_eq!(
        models.aliases.get("advisor").map(String::as_str),
        Some("wise-model")
    );

    let dag = write_project_workspace(
        &ws,
        &cfg,
        &ProjectFiles {
            spec_markdown: &plan.prd_markdown,
            dag: &plan.dag,
            launch_config: plan.launch_config.as_ref(),
            planning_calls: &[],
            agent_template_root: None,
            spec_record: None,
            approved_by: None,
            defer_initial_commit: false,
        },
    )
    .unwrap();
    assert!(dag
        .tickets
        .iter()
        .all(|t| t.implementation_state == "make_it_red"));
    let saved = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
    assert_eq!(
        saved.state_machines.implementation.states[0].id,
        "make_it_red"
    );
    let qa = saved
        .state_machines
        .implementation
        .states
        .iter()
        .find(|s| s.has_role(StateRole::Qa))
        .unwrap();
    assert_eq!(qa.required_commands, vec!["run-checks", "run-e2e"]);
    saved.validate(&ws).expect("tdd agent specs are present");
    assert!(!Path::new(&ws).join(".prism/state/run-state.json").exists());
    let _ = std::fs::remove_dir_all(&ws);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn cli_plan_generate_requires_the_brief() {
    let ws = temp_dir("cli-args");
    let err = run_cli(["plan", "generate", "--name", "X"], &ws).unwrap_err();
    assert!(
        err.to_string().contains("requires `--user <text>`"),
        "{err}"
    );
    let err = run_cli(["plan", "nope"], &ws).unwrap_err();
    assert!(err.to_string().contains("unknown `prism plan` subcommand"));
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn planner_ignore_patterns_reach_the_projects_gitignore() {
    for (patterns, expect, absent) in [
        (
            Some(serde_json::json!([
                "__pycache__/",
                "*.pyc",
                ".pytest_cache/"
            ])),
            vec!["__pycache__/", "*.pyc", ".pytest_cache/"],
            vec!["node_modules/"],
        ),
        (None, vec!["__pycache__/", "*.pyc", "node_modules/"], vec![]),
    ] {
        let patterns2 = patterns.clone();
        let planner = FakePlanner::new(move |step, _prompt, _nth| {
            Ok(match step {
                "outline" => {
                    let mut v: serde_json::Value =
                        serde_json::from_str(&outline_json(&[("E1", "m1", &[])], &["m1"])).unwrap();
                    if let Some(p) = &patterns2 {
                        v["ignore_patterns"] = p.clone();
                    }
                    v.to_string()
                }
                _ => slices_json(vec![slice("skeleton", &["count.py", "t/"], &[], 2)]),
            })
        });
        let scratch = temp_dir("ignore-scratch");
        let ws = temp_dir("ignore-ws");
        let cfg = config();
        let plan = generate_plan(
            &cfg,
            &planner,
            &request("Line Counter", "Count lines in a file"),
            &scratch,
            1,
            &no_progress,
        )
        .unwrap();
        write_project_workspace(
            &ws,
            &cfg,
            &ProjectFiles {
                spec_markdown: &plan.prd_markdown,
                dag: &plan.dag,
                launch_config: plan.launch_config.as_ref(),
                planning_calls: &[],
                agent_template_root: None,
                spec_record: None,
                approved_by: None,
                defer_initial_commit: false,
            },
        )
        .unwrap();
        let ignore = std::fs::read_to_string(ws.join(".gitignore")).unwrap();
        assert!(ignore.contains(".prism/worktrees/"), "{ignore}");
        for e in expect {
            assert!(ignore.lines().any(|l| l == e), "{e} missing in {ignore}");
        }
        for a in absent {
            assert!(!ignore.lines().any(|l| l == a), "{a} present in {ignore}");
        }
        let _ = std::fs::remove_dir_all(&scratch);
        let _ = std::fs::remove_dir_all(&ws);
    }
}

// ---------------------------------------------------------------------------------------------
// Structure: skeleton, components and integration slices; parallelism lints
// ---------------------------------------------------------------------------------------------

const LIB: &str = "src-tauri/src/lib.rs";
const MAIN_TS: &str = "src/main.ts";

fn kinded(mut value: serde_json::Value, kind: &str, integrates: &[&str]) -> serde_json::Value {
    value["kind"] = serde_json::json!(kind);
    value["integrates"] = serde_json::json!(integrates);
    value
}

/// A large outline: E1 is the skeleton, E2..E5 are feature areas; `chained` makes every area
/// wait for the previous one (the bad plan), otherwise each only needs the skeleton.
fn large_outline(chained: bool) -> String {
    let mut value: serde_json::Value = serde_json::from_str(&outline_json(
        &[
            ("E1", "m1", &[]),
            ("E2", "m1", &["E1"]),
            ("E3", "m2", if chained { &["E2"] } else { &["E1", "E2"] }),
            ("E4", "m3", if chained { &["E3"] } else { &["E1", "E3"] }),
            ("E5", "m4", if chained { &["E4"] } else { &["E1", "E4"] }),
        ],
        &["m1", "m2", "m3", "m4"],
    ))
    .unwrap();
    value["conventions"]["shared_files"] = serde_json::json!([LIB, MAIN_TS]);
    value.to_string()
}

/// The bad plan: every slice of every area owns lib.rs and main.ts, so they form one chain.
fn bad_area(epic: &str) -> String {
    if epic == "E1" {
        return slices_json(vec![kinded(
            slice("skeleton", &[LIB, MAIN_TS], &[], 1),
            "skeleton",
            &[],
        )]);
    }
    let mut slices = Vec::new();
    for i in 0..6 {
        let deps: Vec<String> = if i == 0 {
            Vec::new()
        } else {
            vec![format!("s{}", i - 1)]
        };
        let deps: Vec<&str> = deps.iter().map(String::as_str).collect();
        slices.push(slice(&format!("s{i}"), &[LIB, MAIN_TS], &deps, 1));
    }
    slices_json(slices)
}

/// The good plan: five components per area in their own files, then one integration slice.
fn good_area(epic: &str) -> String {
    if epic == "E1" {
        return bad_area("E1");
    }
    let lower = epic.to_lowercase();
    let mut slices = Vec::new();
    let mut keys = Vec::new();
    for i in 0..5 {
        let path = format!("crates/{lower}-{i}/");
        let mut c = kinded(
            slice(&format!("c{i}"), &[path.as_str()], &[], 1),
            "component",
            &[],
        );
        c["depends_on"] = serde_json::json!(["epic:E1"]);
        keys.push(format!("c{i}"));
        slices.push(c);
    }
    let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    let mut integration = kinded(
        slice("wire", &[LIB, MAIN_TS], &key_refs, 1),
        "integration",
        &key_refs,
    );
    if epic != "E2" {
        let previous = format!("E{}", epic[1..].parse::<u32>().unwrap() - 1);
        let mut deps = key_refs.iter().map(|k| k.to_string()).collect::<Vec<_>>();
        deps.push(format!("epic:{previous}"));
        integration["depends_on"] = serde_json::json!(deps);
    }
    slices.push(integration);
    slices_json(slices)
}

#[test]
fn a_plan_where_every_slice_owns_the_shell_files_is_flagged_and_a_restructuring_repair_passes() {
    let planner = FakePlanner::new(|step, _prompt, _nth| {
        Ok(match step {
            "outline" => large_outline(true),
            "merge (repair)" => {
                // T01 skeleton; T02..T07 = E2, T08..T13 = E3, T14..T19 = E4, T20..T25 = E5.
                let mut edits = Vec::new();
                let mut previous_integration: Option<String> = None;
                for area in 0..4 {
                    let first = 2 + area * 6;
                    let comps: Vec<String> =
                        (first..first + 5).map(|n| format!("T{n:02}")).collect();
                    for (i, id) in comps.iter().enumerate() {
                        edits.push(serde_json::json!({
                            "ticket": id, "kind": "component",
                            "owned_paths": [format!("crates/a{area}-{i}/")],
                            "depends_on": ["T01"],
                        }));
                    }
                    let wire = format!("T{:02}", first + 5);
                    let mut deps = comps.clone();
                    deps.extend(previous_integration.clone());
                    edits.push(serde_json::json!({
                        "ticket": wire, "kind": "integration",
                        "owned_paths": [LIB, MAIN_TS],
                        "depends_on": deps, "integrates": comps,
                    }));
                    previous_integration = Some(wire);
                }
                serde_json::json!({ "slices": edits, "add_dependencies": [], "milestones": [] })
                    .to_string()
            }
            other => bad_area(&epic_id(other)),
        })
    });
    let scratch = temp_dir("structure-bad");
    let plan = generate_plan(
        &config(),
        &planner,
        &request("PDF Editor", "Edit PDFs"),
        &scratch,
        2,
        &no_progress,
    )
    .expect("plan");

    // The repair prompt carried the new findings.
    let repair = planner
        .calls()
        .into_iter()
        .find(|c| c.step == "merge (repair)")
        .expect("a merge repair round");
    for code in ["shared_file_hot_spot", "critical_path_too_long"] {
        assert!(repair.prompt.contains(code), "repair prompt lacks {code}");
    }
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    let stats = plan.stats.as_ref().expect("stats");
    assert_eq!(stats.slices, 25);
    assert_eq!(
        (stats.skeleton, stats.component, stats.integration),
        (1, 20, 4)
    );
    assert!(stats.critical_path <= 8, "{stats:?}");
    assert!(stats.max_wave_width >= 20, "{stats:?}");
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn an_unrepaired_hot_spot_plan_keeps_its_findings_as_warnings() {
    let planner = FakePlanner::new(|step, _prompt, _nth| {
        Ok(match step {
            "outline" => large_outline(true),
            "merge (repair)" => "{\"add_dependencies\": [], \"milestones\": []}".into(),
            other => bad_area(&epic_id(other)),
        })
    });
    let scratch = temp_dir("structure-bad-unrepaired");
    let plan = generate_plan(
        &config(),
        &planner,
        &request("PDF Editor", "Edit PDFs"),
        &scratch,
        2,
        &no_progress,
    )
    .expect("plan");
    let codes: std::collections::HashSet<&str> =
        plan.warnings.iter().map(|w| w.code.as_str()).collect();
    assert!(codes.contains("shared_file_hot_spot"), "{codes:?}");
    assert!(codes.contains("critical_path_too_long"), "{codes:?}");
    let stats = plan.stats.as_ref().unwrap();
    assert_eq!(stats.critical_path, 25);
    assert_eq!(stats.max_wave_width, 1);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn a_good_large_plan_runs_components_in_parallel_with_batched_integration() {
    let planner = FakePlanner::new(|step, _prompt, _nth| {
        Ok(match step {
            "outline" => large_outline(false),
            other => good_area(&epic_id(other)),
        })
    });
    let scratch = temp_dir("structure-good");
    let plan = generate_plan(
        &config(),
        &planner,
        &request("PDF Editor", "Edit PDFs"),
        &scratch,
        2,
        &no_progress,
    )
    .expect("plan");
    assert!(
        !planner.steps().iter().any(|s| s.contains("repair")),
        "{:?}",
        planner.steps()
    );
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    let stats = plan.stats.as_ref().expect("stats");
    assert_eq!(stats.slices, 25);
    assert_eq!(
        (stats.skeleton, stats.component, stats.integration),
        (1, 20, 4)
    );
    // skeleton -> component -> integration x4 at most; far under 40% of 25 slices.
    assert!(stats.critical_path as f64 <= 0.4 * 25.0, "{stats:?}");
    assert_eq!(stats.critical_path, 6, "{stats:?}");
    assert!(stats.max_wave_width >= 20, "{stats:?}");
    assert!(stats.average_wave_width > 4.0, "{stats:?}");
    // Integration slices list the components they wire and depend on every one of them.
    let wire = plan
        .dag
        .tickets
        .iter()
        .find(|t| t.kind == prism_core::TicketKind::Integration)
        .unwrap();
    assert_eq!(wire.integrates.len(), 5);
    assert!(wire.integrates.iter().all(|c| wire.depends_on.contains(c)));
    // Only the skeleton and integration slices own the shell files.
    for t in &plan.dag.tickets {
        let owns_shell = t.owned_paths.iter().any(|p| p == LIB || p == MAIN_TS);
        assert_eq!(
            owns_shell,
            matches!(
                t.kind,
                prism_core::TicketKind::Skeleton | prism_core::TicketKind::Integration
            ),
            "{}",
            t.id
        );
    }
    // The plan serializes the kind, and the CLI-facing summary line exists.
    let json = serde_json::to_value(&plan.dag).unwrap();
    assert_eq!(json["tickets"][1]["kind"], "component");
    assert!(stats.describe().contains("critical path 6"));
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn integration_must_depend_on_its_components_and_parallelism_extremes_are_flagged() {
    let ticket = |id: &str, kind: &str, paths: &[&str], deps: &[&str], integrates: &[&str]| {
        serde_json::json!({
            "id": id, "title": id, "description": format!("work of {id}"), "status": "queued",
            "layers_impacted": ["Core"], "implementation_state": "implement",
            "model_assignment": {"model": "m", "rationale": ""},
            "worktree_branch": null, "milestone_id": null, "acceptance_criteria": ["x"],
            "owned_paths": paths, "depends_on": deps, "kind": kind, "integrates": integrates,
        })
    };
    let dag = |tickets: Vec<serde_json::Value>| -> TicketDag {
        serde_json::from_value(serde_json::json!({
            "project_id": "p", "project_name": "P", "architectural_layers": ["Core"],
            "output_layers": ["Core"], "tickets": tickets,
            "conventions": {"shared_files": [LIB]},
        }))
        .unwrap()
    };
    let codes = |d: &TicketDag| -> Vec<(String, String)> {
        prism_core::lint_plan(d, &["gate".to_string()], &Default::default())
            .into_iter()
            .map(|f| (f.code, f.subject))
            .collect()
    };
    // An integration slice that does not depend on a component it lists.
    let d = dag(vec![
        ticket("S", "skeleton", &[LIB], &[], &[]),
        ticket("A", "component", &["crates/a/"], &["S"], &[]),
        ticket("B", "component", &["crates/b/"], &["S"], &[]),
        ticket("I", "integration", &[LIB], &["A"], &["A", "B"]),
    ]);
    let found = codes(&d);
    assert!(
        found.contains(&("integration_missing_component".into(), "I+B".into())),
        "{found:?}"
    );
    assert!(!found.iter().any(|(c, _)| c == "shared_file_hot_spot"));
    // Without `integrates`, components named by path in the description count too.
    let mut named = d.clone();
    named.tickets[3].integrates.clear();
    named.tickets[3].description = "wire crates/b/ into the shell".into();
    assert!(codes(&named).contains(&("integration_missing_component".into(), "I+B".into())));
    // A component owning the shell file is a hot spot.
    let mut hot = d.clone();
    hot.tickets[1].owned_paths.push(LIB.into());
    assert!(codes(&hot).contains(&("shared_file_hot_spot".into(), "A".into())));
    // Fixed: the integration depends on both.
    let mut fixed = d.clone();
    fixed.tickets[3].depends_on = vec!["A".into(), "B".into()];
    assert!(!codes(&fixed)
        .iter()
        .any(|(c, _)| c == "integration_missing_component"));

    // 24 slices that depend on nothing but the skeleton and all overlap.
    let mut tickets = vec![ticket("S", "skeleton", &["core/"], &[], &[])];
    for i in 0..23 {
        tickets.push(ticket(
            &format!("V{i:02}"),
            "vertical",
            &["app/shared.ts"],
            &["S"],
            &[],
        ));
    }
    let extreme = dag(tickets);
    assert!(codes(&extreme)
        .iter()
        .any(|(c, _)| c == "no_dependencies_overlapping"));
    // The threshold is configurable.
    let mut chain = vec![ticket("T00", "vertical", &["a0"], &[], &[])];
    for i in 1..20 {
        let prev = format!("T{:02}", i - 1);
        chain.push(ticket(
            &format!("T{i:02}"),
            "vertical",
            &[&format!("a{i}")],
            &[prev.as_str()],
            &[],
        ));
    }
    let chain = dag(chain);
    let strict = prism_core::lint_plan_with(&chain, &["g".to_string()], &Default::default(), 0.4);
    assert!(strict.iter().any(|f| f.code == "critical_path_too_long"));
    let lax = prism_core::lint_plan_with(&chain, &["g".to_string()], &Default::default(), 1.0);
    assert!(!lax.iter().any(|f| f.code == "critical_path_too_long"));
    // Small plans are never flagged for their chain.
    let small = dag(vec![
        ticket("A", "vertical", &["a"], &[], &[]),
        ticket("B", "vertical", &["b"], &["A"], &[]),
    ]);
    assert!(!codes(&small)
        .iter()
        .any(|(c, _)| c == "critical_path_too_long"));
}

// ---------------------------------------------------------------------------------------------
// Scaffolds
// ---------------------------------------------------------------------------------------------

fn outline_with(extra: serde_json::Value) -> String {
    let mut value: serde_json::Value =
        serde_json::from_str(&outline_json(&[("E1", "m1", &[])], &["m1"])).unwrap();
    for (k, v) in extra.as_object().unwrap() {
        value[k] = v.clone();
    }
    value.to_string()
}

fn skeleton_slices() -> String {
    slices_json(vec![
        slice("skeleton", &["src/main.rs"], &[], 2),
        slice("report", &["src/commands/report.rs"], &["skeleton"], 1),
    ])
}

#[test]
fn a_plan_inherits_the_scaffolds_real_app_checks() {
    let planner = FakePlanner::new(|step, _prompt, _nth| {
        Ok(match step {
            "outline" => outline_with(serde_json::json!({
                "scaffold": {"id": "rust-tauri-app", "reason": "a desktop app", "parameters": {"areas": ["Search"]}},
                "gate_commands": ["run-checks"],
                "launch_config": null,
                "conventions": {"e2e_forbidden_patterns": ["extra-fake"]},
            })),
            _ => skeleton_slices(),
        })
    });
    let scratch = temp_dir("scaffold-real-app");
    let plan = generate_plan(
        &config(),
        &planner,
        &request("Desk App", "A desktop app that searches notes"),
        &scratch,
        4,
        &no_progress,
    )
    .expect("plan");
    let conv = &plan.dag.conventions;
    assert_eq!(conv.e2e_test_globs, vec!["e2e/app/**"]);
    assert!(conv
        .e2e_forbidden_patterns
        .contains(&"__TAURI_INTERNALS__".to_string()));
    assert!(
        conv.e2e_forbidden_patterns
            .contains(&"extra-fake".to_string()),
        "the planner's own additions are kept"
    );
    assert!(conv.app_smoke.starts_with("sh scripts/app-smoke.sh"));
}

#[test]
fn the_planner_picks_a_scaffold_and_the_plan_inherits_its_defaults() {
    let planner = FakePlanner::new(|step, _prompt, _nth| {
        Ok(match step {
            "outline" => outline_with(serde_json::json!({
                "scaffold": {"id": "rust-cli", "reason": "one small binary", "parameters": {}},
                "gate_commands": ["run-checks", "run-extra-check"],
                "launch_config": null,
                "conventions": {"source_roots": ["docs"], "test_location": "tests/", "shared_files": ["docs/index.md"]},
            })),
            _ => skeleton_slices(),
        })
    });
    let scratch = temp_dir("scaffold-pick");
    let plan = generate_plan(
        &config(),
        &planner,
        &request(
            "Line Counter",
            "Read a text file and print how many lines it has",
        ),
        &scratch,
        4,
        &no_progress,
    )
    .expect("plan");

    // The outline prompt lists every factory scaffold with its parameters.
    let outline_prompt = &planner.calls()[0].prompt;
    for id in [
        "rust-cli",
        "rust-tauri-app",
        "python-library",
        "typescript-web-app",
    ] {
        assert!(
            outline_prompt.contains(&format!("`{id}`")),
            "{id} not listed"
        );
    }
    assert!(outline_prompt.contains("scaffold.overrides"));

    let choice = plan.dag.scaffold.as_ref().expect("scaffold recorded");
    assert_eq!(choice.id, "rust-cli");
    assert_eq!(choice.parameters["project_name"], "Line Counter");
    assert_eq!(plan.scaffold.as_ref(), Some(choice));

    // Conventions: the scaffold's, extended by the planner's additions.
    let conv = &plan.dag.conventions;
    assert_eq!(conv.source_roots, vec!["src", "tests", "docs"]);
    assert!(conv.module_naming.contains("src/commands/<name>.rs"));
    assert_eq!(conv.registration_points, vec!["src/commands/mod.rs"]);
    assert!(conv
        .shared_files
        .contains(&"src/commands/mod.rs".to_string()));
    assert!(conv.shared_files.contains(&"docs/index.md".to_string()));
    // Gates: the scaffold's first, then the planner's.
    assert_eq!(plan.qa_required_commands[0], "cargo fmt --all -- --check");
    assert!(plan
        .qa_required_commands
        .contains(&"cargo test".to_string()));
    assert!(plan
        .qa_required_commands
        .contains(&"run-checks".to_string()));
    assert!(plan
        .qa_required_commands
        .contains(&"run-extra-check".to_string()));
    // Prerequisites, ignore patterns and launch config come from the scaffold too.
    assert!(plan.dag.prerequisites.iter().any(|p| p.name == "cargo"));
    assert!(plan.dag.ignore_patterns.iter().any(|p| p == "/target"));
    let launch = plan.launch_config.as_ref().unwrap();
    assert_eq!(launch.stable.command, "cargo");
    // The spec carries the scaffold's guide.
    assert!(plan.prd_markdown.contains("## Scaffold"));
    assert!(plan.prd_markdown.contains("line-counter"));
    // The area prompt re-scopes the skeleton.
    let area_prompt = planner
        .calls()
        .into_iter()
        .find(|c| c.step == "epic:E1")
        .unwrap()
        .prompt;
    assert!(area_prompt.contains("ADAPT and EXTEND"));
    assert!(area_prompt.contains("`rust-cli`"));
    assert!(area_prompt.contains("src/commands/mod.rs"));
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn no_scaffold_leaves_the_prompts_and_the_plan_as_they_were() {
    let planner = FakePlanner::new(|step, _prompt, _nth| {
        Ok(match step {
            "outline" => outline_with(serde_json::json!({
                "scaffold": {"id": "none", "reason": "a single script file is enough"},
            })),
            _ => skeleton_slices(),
        })
    });
    let scratch = temp_dir("scaffold-none");
    let plan = generate_plan(
        &config(),
        &planner,
        &request("Line Counter", "Count lines"),
        &scratch,
        4,
        &no_progress,
    )
    .unwrap();
    assert!(plan.dag.scaffold.is_none());
    assert_eq!(plan.qa_required_commands, vec!["run-checks", "run-e2e"]);
    assert!(!plan.prd_markdown.contains("## Scaffold"));
    let area_prompt = planner
        .calls()
        .into_iter()
        .find(|c| c.step == "epic:E1")
        .unwrap()
        .prompt;
    assert!(!area_prompt.contains("ADAPT and EXTEND"));
    assert!(area_prompt.contains("the module/crate layout"));
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn an_unknown_scaffold_or_bad_parameters_are_linted_and_repaired_once() {
    let planner = FakePlanner::new(|step, prompt, _nth| {
        Ok(match step {
            "outline" => outline_with(serde_json::json!({
                "scaffold": {"id": "does-not-exist", "reason": "x"},
            })),
            "outline (repair)" => {
                assert!(prompt.contains("no scaffold `does-not-exist`"), "{prompt}");
                outline_with(serde_json::json!({
                    "scaffold": {"id": "rust-tui", "reason": "terminal app", "parameters": {"areas": "Search, Notes"}},
                }))
            }
            _ => skeleton_slices(),
        })
    });
    let scratch = temp_dir("scaffold-unknown");
    let plan = generate_plan(
        &config(),
        &planner,
        &request("Line Counter", "Count lines"),
        &scratch,
        4,
        &no_progress,
    )
    .unwrap();
    assert_eq!(
        planner.steps(),
        vec!["outline", "outline (repair)", "epic:E1"]
    );
    let choice = plan.dag.scaffold.unwrap();
    assert_eq!(choice.id, "rust-tui");
    assert_eq!(
        choice.parameters["areas"],
        serde_json::json!(["Search", "Notes"])
    );
    let _ = std::fs::remove_dir_all(&scratch);

    // Parameters that fail their type are reported by the lint, and a scaffold that stays
    // unusable after the repair is dropped with a warning instead of failing the plan.
    let planner = FakePlanner::new(|step, prompt, _| {
        Ok(match step {
            "outline" | "outline (repair)" => {
                if step == "outline (repair)" {
                    assert!(prompt.contains("`flavour`") || prompt.contains("unknown parameter"));
                }
                outline_with(serde_json::json!({
                    "scaffold": {"id": "rust-cli", "reason": "x", "parameters": {"flavour": "x"}},
                }))
            }
            _ => skeleton_slices(),
        })
    });
    let scratch = temp_dir("scaffold-bad");
    let plan = generate_plan(
        &config(),
        &planner,
        &request("Line Counter", "Count lines"),
        &scratch,
        4,
        &no_progress,
    )
    .unwrap();
    assert!(plan.dag.scaffold.is_none());
    assert!(
        plan.warnings.iter().any(|w| w.code == "scaffold_dropped"),
        "{:?}",
        plan.warnings
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn a_convention_that_contradicts_the_scaffold_needs_a_justification() {
    let contradicting = |overrides: serde_json::Value| {
        FakePlanner::new(move |step, _prompt, _| {
            Ok(match step {
                "outline" | "outline (repair)" => outline_with(serde_json::json!({
                    "scaffold": {"id": "rust-library", "reason": "x", "overrides": overrides.clone()},
                    "conventions": {"source_roots": ["src"], "module_naming": "PascalCase files", "test_location": "tests/"},
                })),
                _ => skeleton_slices(),
            })
        })
    };
    // Unjustified: linted, repaired once, and the scaffold's value wins with a warning.
    let planner = contradicting(serde_json::json!({}));
    let scratch = temp_dir("scaffold-conflict");
    let plan = generate_plan(
        &config(),
        &planner,
        &request("Lib", "Count lines"),
        &scratch,
        4,
        &no_progress,
    )
    .unwrap();
    assert!(planner.steps().contains(&"outline (repair)".to_string()));
    assert!(plan.dag.conventions.module_naming.contains("snake_case"));
    assert!(plan.warnings.iter().any(|w| w.code == "scaffold_conflict"));
    let _ = std::fs::remove_dir_all(&scratch);

    // Justified: the planner's value stays and nothing is repaired.
    let planner = contradicting(
        serde_json::json!({"conventions.module_naming": "the brief demands PascalCase file names", "launch_config": "the brief names its own launcher"}),
    );
    let scratch = temp_dir("scaffold-justified");
    let plan = generate_plan(
        &config(),
        &planner,
        &request("Lib", "Count lines"),
        &scratch,
        4,
        &no_progress,
    )
    .unwrap();
    assert_eq!(planner.steps(), vec!["outline", "epic:E1"]);
    assert_eq!(plan.dag.conventions.module_naming, "PascalCase files");
    assert!(!plan.warnings.iter().any(|w| w.code == "scaffold_conflict"));
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn a_written_project_workspace_holds_the_factory_scaffolds() {
    let planner = FakePlanner::new(|step, _prompt, _nth| {
        Ok(match step {
            "outline" => {
                outline_with(serde_json::json!({"scaffold": {"id": "rust-cli", "reason": "x"}}))
            }
            _ => skeleton_slices(),
        })
    });
    let scratch = temp_dir("scaffold-ws-plan");
    let plan = generate_plan(
        &config(),
        &planner,
        &request("Line Counter", "Count lines"),
        &scratch,
        4,
        &no_progress,
    )
    .unwrap();
    let ws = temp_dir("scaffold-ws");
    let dag = write_project_workspace(
        &ws,
        &config(),
        &ProjectFiles {
            spec_markdown: &plan.prd_markdown,
            dag: &plan.dag,
            launch_config: plan.launch_config.as_ref(),
            planning_calls: &[],
            agent_template_root: None,
            spec_record: None,
            approved_by: None,
            defer_initial_commit: false,
        },
    )
    .unwrap();
    assert_eq!(dag.scaffold.unwrap().id, "rust-cli");
    // Templates are read from the binary: none is written into the project (a project's test
    // runner would collect their files).
    assert!(!ws.join(".prism/scaffolds").exists());
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(ws.join(".prism/tickets-dag.json")).unwrap())
            .unwrap();
    assert_eq!(saved["scaffold"]["id"], "rust-cli");
    let _ = std::fs::remove_dir_all(&ws);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn cli_plan_generate_with_a_workflow_writes_its_machine_agent_files_and_gate_defaults() {
    let base = temp_dir("cli-workflow");
    let ws = base.join("line-counter");
    let workspace_arg = ws.display().to_string();
    let planner = tiny_planner();
    // An unknown template is refused before anything is written.
    let err = run_plan_generate_with_adapter(
        &args_with(&[
            "--workspace",
            &workspace_arg,
            "--harness",
            "custom",
            "--workflow",
            "nope",
        ]),
        &base,
        &planner,
    )
    .unwrap_err();
    assert!(err.to_string().contains("no workflow `nope`"), "{err}");
    assert!(!ws.exists());

    let out = run_plan_generate_with_adapter(
        &args_with(&[
            "--workspace",
            &workspace_arg,
            "--harness",
            "custom",
            "--workflow",
            "stripe-minions",
        ]),
        &base,
        &planner,
    )
    .expect("plan written");
    assert!(out.contains("Workflow: Stripe Minions"), "{out}");
    let cfg = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
    let states = &cfg.state_machines.implementation.states;
    assert_eq!(
        states.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        vec!["implement", "lint", "ci", "fix_ci", "review"]
    );
    // The commands steps default to the gate commands the planner found.
    assert_eq!(states[1].required_commands, vec!["run-checks", "run-e2e"]);
    assert!(ws.join(".prism/agents/minions-implement.md").is_file());
    assert!(cfg.validate(&ws).is_ok());
    let dag: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(ws.join(".prism/tickets-dag.json")).unwrap())
            .unwrap();
    assert!(dag["tickets"]
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["implementation_state"] == "implement"));
    assert_eq!(
        prism_core::workflow::read_applied(&ws).unwrap().id,
        "stripe-minions"
    );
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_planner_proposes_a_spending_cap_with_confidence_that_is_shown_stored_and_never_applied() {
    let base = temp_dir("budget-proposal");
    let ws = base.join("line-counter");
    let planner = tiny_planner().with_budget(
        r#"{"budget": {"proposed_usd": 12.0, "low_usd": 8.0, "high_usd": 20.0, "confidence": 0.62, "rationale": "Small CLI, but the OCR runtime is unproven."}}"#,
    );
    let workspace_arg = ws.display().to_string();
    let out = run_plan_generate_with_adapter(
        &args_with(&[
            "--workspace",
            &workspace_arg,
            "--harness",
            "custom",
            "--planning-model",
            "big-model",
            "--execution-model",
            "small-model",
        ]),
        &base,
        &planner,
    )
    .expect("plan written");
    assert!(
        out.contains("Proposed spending cap: $12.00 (range $8.00 to $20.00, confidence 62%): Small CLI, but the OCR runtime is unproven."),
        "{out}"
    );
    // The planner was given the deterministic baseline to judge.
    let prompt = planner.budget_prompts.lock().unwrap()[0].clone();
    assert!(
        prompt.contains("Baseline estimate: $") && prompt.contains("vertical: 2 x $0.41"),
        "{prompt}"
    );
    // Kept for approval; the config has no cap until a person approves it.
    let view = prism_core::budget::view(&ws);
    assert_eq!(view.proposal.as_ref().unwrap().proposed_usd, 12.0);
    assert_eq!(view.proposal.as_ref().unwrap().source, "planner");
    assert_eq!(view.mode, "unset");
    assert!(
        ws.join(".prism/budget/defaults.toml").is_file(),
        "the editable averages are written"
    );
    // The generated config carries the proposal as a commented line with a hint.
    let text = std::fs::read_to_string(ws.join("prism.config.toml")).unwrap();
    let line = text
        .lines()
        .find(|l| l.starts_with("# max_run_usd = 12.0"))
        .unwrap_or_else(|| panic!("no commented cap line:\n{text}"));
    assert!(line.contains("prism budget approve"), "{line}");
    run_cli(["budget", "approve"], &ws).unwrap();
    assert_eq!(prism_core::budget::view(&ws).cap_usd, Some(12.0));
    let text = std::fs::read_to_string(ws.join("prism.config.toml")).unwrap();
    assert!(
        text.lines().any(|l| l.trim() == "max_run_usd = 12.0"),
        "{text}"
    );
    assert!(!text.contains("# max_run_usd"), "{text}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn with_cost_tracking_off_plan_generation_skips_the_budget_step_entirely() {
    let planner = tiny_planner().with_budget(
        r#"{"budget": {"proposed_usd": 12.0, "low_usd": 8.0, "high_usd": 20.0, "confidence": 0.62, "rationale": "x"}}"#,
    );
    let mut cfg = config();
    cfg.budget = Some(prism_core::config::BudgetConfig { enabled: false });
    let scratch = temp_dir("budget-off");
    let plan = generate_plan(
        &cfg,
        &planner,
        &request(
            "Line Counter",
            "Read a text file and print how many lines it has",
        ),
        &scratch,
        4,
        &no_progress,
    )
    .expect("plan");
    assert!(plan.budget.is_none() && plan.budget_estimate.is_none());
    assert!(
        planner.budget_prompts.lock().unwrap().is_empty(),
        "the planner was never asked for a cap"
    );
    // With it on, the same plan gets a proposal (and the planner was asked once).
    cfg.budget = None;
    let plan = generate_plan(
        &cfg,
        &planner,
        &request(
            "Line Counter",
            "Read a text file and print how many lines it has",
        ),
        &scratch,
        4,
        &no_progress,
    )
    .expect("plan");
    assert!(plan.budget.is_some() && plan.budget_estimate.is_some());
    assert_eq!(planner.budget_prompts.lock().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn a_planner_that_gives_no_usable_budget_leaves_the_baseline_proposal() {
    let scratch = temp_dir("budget-fallback");
    // No reply at all, and a reply that breaks low <= proposed <= high.
    for reply in [
        None,
        Some(
            r#"{"budget": {"proposed_usd": 9.0, "low_usd": 12.0, "high_usd": 20.0, "confidence": 0.5}}"#,
        ),
    ] {
        let planner = match reply {
            Some(r) => tiny_planner().with_budget(r),
            None => tiny_planner(),
        };
        let plan = generate_plan(
            &config(),
            &planner,
            &request("Line Counter", "Count lines"),
            &scratch,
            4,
            &no_progress,
        )
        .expect("plan");
        let budget = plan.budget.expect("a proposal is always made");
        let estimate = plan.budget_estimate.expect("the baseline is kept");
        assert_eq!(budget.source, "baseline");
        assert_eq!(budget.proposed_usd, estimate.proposed_usd);
        assert_eq!(
            budget.confidence, 0.35,
            "no history: the default confidence"
        );
        assert!(budget.low_usd <= budget.proposed_usd && budget.proposed_usd <= budget.high_usd);
    }
    let _ = std::fs::remove_dir_all(&scratch);
}

fn git_in(dir: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn init_repo(dir: &std::path::Path) {
    git_in(dir, &["init", "-q"]);
    git_in(dir, &["config", "user.name", "Someone Else"]);
    git_in(dir, &["config", "user.email", "someone@example.com"]);
    std::fs::write(dir.join("README.md"), "# scaffold\n").unwrap();
    git_in(dir, &["add", "."]);
    git_in(dir, &["commit", "-q", "-m", "scaffold"]);
}

fn assert_project_committed(ws: &std::path::Path) {
    // Nothing of PRISM's is left uncommitted, and the runtime state was never committed.
    assert_eq!(
        git_in(ws, &["status", "--porcelain", "--untracked-files=all"]),
        ""
    );
    let tracked = git_in(ws, &["ls-files"]);
    for f in [
        "prism.config.toml",
        "docs/PRD.md",
        ".gitignore",
        ".prism/tickets-dag.json",
    ] {
        assert!(
            tracked.lines().any(|l| l == f),
            "{f} not committed:\n{tracked}"
        );
    }
    assert!(
        !tracked
            .lines()
            .any(|l| l.starts_with(".prism/state") || l.starts_with(".prism/worktrees")),
        "{tracked}"
    );
    // A ticket's worktree is branched from HEAD and holds the specification.
    let info = prism_core::WorktreeManager::with_default_root(ws)
        .prepare("T01")
        .unwrap();
    for f in [
        "docs/PRD.md",
        "prism.config.toml",
        ".prism/tickets-dag.json",
    ] {
        assert!(
            info.path.join(f).is_file(),
            "{f} missing from the ticket worktree"
        );
    }
}

#[test]
fn plan_generate_in_an_existing_repository_ends_with_one_commit_and_tickets_see_the_spec() {
    let ws = temp_dir("create-commit");
    init_repo(&ws);
    let before = git_in(&ws, &["rev-list", "--count", "HEAD"]);
    let out = run_plan_generate_with_adapter(
        &args_with(&["--harness", "custom", "--planning-model", "big-model"]),
        &ws,
        &tiny_planner(),
    )
    .expect("plan written");
    assert!(
        out.contains("PRISM: create project (spec, config)"),
        "{out}"
    );
    assert_eq!(
        git_in(&ws, &["rev-list", "--count", "HEAD"]),
        (before.parse::<u32>().unwrap() + 1).to_string(),
        "exactly one commit was added"
    );
    // The user's git identity, not PRISM's.
    assert_eq!(git_in(&ws, &["log", "-1", "--format=%an"]), "Someone Else");
    assert_project_committed(&ws);
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn plan_generate_refuses_an_existing_repository_with_uncommitted_work() {
    let ws = temp_dir("create-dirty");
    init_repo(&ws);
    std::fs::write(ws.join("notes.txt"), "mine\n").unwrap();
    let err =
        run_plan_generate_with_adapter(&args_with(&["--harness", "custom"]), &ws, &tiny_planner())
            .unwrap_err()
            .to_string();
    assert!(err.contains("uncommitted changes"), "{err}");
    assert!(
        !ws.join("prism.config.toml").exists(),
        "nothing was written"
    );
    let _ = std::fs::remove_dir_all(&ws);
}

#[test]
fn plan_generate_in_a_new_folder_commits_everything_too() {
    let base = temp_dir("create-new");
    let ws = base.join("fresh");
    let workspace_arg = ws.display().to_string();
    run_plan_generate_with_adapter(
        &args_with(&["--harness", "custom", "--workspace", &workspace_arg]),
        &base,
        &tiny_planner(),
    )
    .expect("plan written");
    assert_project_committed(&ws);
    let _ = std::fs::remove_dir_all(&base);
}

// ---- Cancel and resume (the new-project wizard's Planning step) ----

fn count_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(Result::ok).count())
        .unwrap_or(0)
}

#[test]
fn cancelling_before_the_first_stage_calls_no_planner_and_writes_nothing() {
    let planner = FakePlanner::new(|_, _, _| panic!("no planner call after a cancel"));
    let scratch = temp_dir("cancel-first");
    let stages = scratch.join("stages");
    let flag = prism_core::clone::CancelFlag::new();
    flag.cancel();
    let err = generate_plan_with(
        &config(),
        &planner,
        &request("Tool", "Two things"),
        &scratch,
        2,
        &no_progress,
        &PlanOptions {
            prompt_root: &scratch,
            stage_dir: Some(&stages),
            resume: false,
            registry: None,
            cancel: Some(&flag),
        },
    )
    .unwrap_err();
    assert!(matches!(err, PlanGenError::Cancelled), "{err}");
    assert!(planner.steps().is_empty());
    assert!(!stages.join("outline.json").exists());
    assert!(!scratch.join("docs").exists());
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn cancelling_between_areas_stops_before_the_next_area_and_writes_no_plan() {
    let flag = std::sync::Arc::new(prism_core::clone::CancelFlag::new());
    let inner = flag.clone();
    let planner = FakePlanner::new(move |step, _prompt, _nth| match step {
        "outline" => Ok(outline_json(
            &[
                ("E1", "m1", &[]),
                ("E2", "m1", &["E1"]),
                ("E3", "m1", &["E1"]),
            ],
            &["m1"],
        )),
        // The person cancels while the first area is being broken down.
        "epic:E1" => {
            inner.cancel();
            Ok(slices_json(vec![slice("a", &["a"], &[], 1)]))
        }
        other => panic!("{other} ran after the cancel"),
    });
    let scratch = temp_dir("cancel-mid");
    let stages = scratch.join("stages");
    let err = generate_plan_with(
        &config(),
        &planner,
        &request("Tool", "Three things"),
        &scratch,
        1,
        &no_progress,
        &PlanOptions {
            prompt_root: &scratch,
            stage_dir: Some(&stages),
            resume: false,
            registry: None,
            cancel: Some(&flag),
        },
    )
    .unwrap_err();
    assert!(matches!(err, PlanGenError::Cancelled), "{err}");
    assert_eq!(planner.steps(), vec!["outline", "epic:E1"]);
    // No project files exist; only the planner's own stage notes are in its stage folder.
    assert!(!scratch.join("prism.config.toml").exists());
    assert!(!scratch.join("docs").exists());
    assert_eq!(count_files(&stages), 3, "request, outline, area E1");
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn a_failed_area_keeps_the_outline_and_finished_areas_and_resume_redoes_only_the_rest() {
    let outline = || {
        outline_json(
            &[
                ("E1", "m1", &[]),
                ("E2", "m1", &["E1"]),
                ("E3", "m1", &["E1"]),
            ],
            &["m1"],
        )
    };
    let planner = FakePlanner::new(move |step, _prompt, _nth| match step {
        "outline" => Ok(outline()),
        "epic:E2" => Err(HarnessError::MissingSignal {
            stdout: "provider hiccup".into(),
        }),
        _ => Ok(slices_json(vec![slice("a", &["a"], &[], 1)])),
    });
    let scratch = temp_dir("resume");
    let stages = scratch.join("stages");
    let req = request("Tool", "Three things");
    let options = |resume: bool| PlanOptions {
        prompt_root: &scratch,
        stage_dir: Some(&stages),
        resume,
        registry: None,
        cancel: None,
    };
    let err = generate_plan_with(
        &config(),
        &planner,
        &req,
        &scratch,
        1,
        &no_progress,
        &options(false),
    )
    .unwrap_err();
    assert!(matches!(err, PlanGenError::Epics(_)), "{err}");
    assert!(stages.join("outline.json").exists());
    assert!(stages.join("area-E1.json").exists());
    assert!(stages.join("area-E3.json").exists());
    assert!(!stages.join("area-E2.json").exists());

    // The usage is back: only the area that failed is asked again.
    let planner = FakePlanner::new(move |step, _prompt, _nth| match step {
        "epic:E2" => Ok(slices_json(vec![slice("b", &["b"], &[], 1)])),
        other => panic!("{other} was asked again on resume"),
    });
    let events: Mutex<Vec<PlanProgress>> = Mutex::new(Vec::new());
    let plan = generate_plan_with(
        &config(),
        &planner,
        &req,
        &scratch,
        1,
        &|p| events.lock().unwrap().push(p),
        &options(true),
    )
    .expect("resumed plan");
    assert_eq!(plan.dag.tickets.len(), 3);
    assert_eq!(planner.steps(), vec!["epic:E2"]);
    assert!(events
        .lock()
        .unwrap()
        .iter()
        .any(|e| matches!(e, PlanProgress::Resumed { .. })));
    let _ = std::fs::remove_dir_all(&scratch);
}

// ---------------------------------------------------------------------------------------------
// The UI guide
// ---------------------------------------------------------------------------------------------

fn ui_plan(
    tag: &str,
    config: &PrismConfig,
    profile: &str,
    spec: Option<&str>,
) -> (prism_core::plan_gen::GeneratedPlan, Vec<String>, PathBuf) {
    let mut extra = serde_json::json!({"domain_profile": profile});
    if let Some(spec) = spec {
        extra["spec_markdown"] = serde_json::json!(spec);
    }
    let planner = FakePlanner::new(move |step, _prompt, _nth| {
        Ok(match step {
            "outline" => outline_with(extra.clone()),
            _ => skeleton_slices(),
        })
    });
    let scratch = temp_dir(tag);
    let plan = generate_plan(
        config,
        &planner,
        &request("Folio", "View and annotate a PDF"),
        &scratch,
        4,
        &no_progress,
    )
    .expect("plan");
    let prompts = planner.calls().into_iter().map(|c| c.prompt).collect();
    (plan, prompts, scratch)
}

#[test]
fn a_graphical_apps_plan_prompts_and_specification_carry_the_ui_guide() {
    let (plan, prompts, scratch) = ui_plan("ui-guide", &config(), "ui_ux_app", None);
    let guide = ".prism/design/prism/ui-guide.md";
    // The kit was written into the workspace before planning.
    assert!(scratch.join(guide).is_file());
    // The outline and the area prompt cite it; the area prompt cites rules by id.
    assert!(prompts[0].contains(guide), "{}", prompts[0]);
    assert!(prompts[0].contains("glossary"));
    let area = prompts
        .iter()
        .find(|p| p.contains("Decompose capability area"))
        .unwrap();
    assert!(area.contains(guide) && area.contains("UI-48") && area.contains("390 x 844"));
    // The specification ends with a Design section that names the guide.
    let design = plan
        .prd_markdown
        .split("## Design")
        .nth(1)
        .expect("## Design section");
    assert!(design.contains(guide) && design.contains("`UI-01` to `UI-99`"));
    assert!(design.contains("phone width"));
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn a_specification_with_its_own_design_section_is_left_alone() {
    let own = "# Spec\n\n## Design\nOur own words.\n\n## Stack\nS\n";
    let (plan, _prompts, scratch) = ui_plan("ui-own-design", &config(), "ui_ux_app", Some(own));
    assert_eq!(plan.prd_markdown.matches("## Design").count(), 1);
    assert!(!plan.prd_markdown.contains("`UI-01` to `UI-99`"));
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn a_project_that_is_not_a_graphical_app_or_has_no_design_system_gets_no_design_section() {
    let (cli, _, scratch) = ui_plan("ui-cli", &config(), "cli_script", None);
    assert!(!cli.prd_markdown.contains("## Design"));
    let _ = std::fs::remove_dir_all(&scratch);

    let mut none = config();
    none.design = Some(prism_core::config::DesignConfig {
        system: "none".into(),
        phone: true,
    });
    let (plan, prompts, scratch) = ui_plan("ui-none", &none, "ui_ux_app", None);
    assert!(!plan.prd_markdown.contains("## Design"));
    for prompt in &prompts {
        assert!(!prompt.contains("ui-guide.md"), "{prompt}");
        assert!(!prompt.contains("UI-48"), "{prompt}");
    }
    let _ = std::fs::remove_dir_all(&scratch);

    let mut custom = config();
    custom.design = Some(prism_core::config::DesignConfig {
        system: "docs/design-system.md".into(),
        phone: false,
    });
    // The file does not exist in the workspace yet: no guidance, no section.
    let (plan, _prompts, scratch) = ui_plan("ui-custom-missing", &custom, "ui_ux_app", None);
    assert!(!plan.prd_markdown.contains("## Design"));
    let _ = std::fs::remove_dir_all(&scratch);
}

#[path = "support/tempdir.rs"]
mod tempdir;
