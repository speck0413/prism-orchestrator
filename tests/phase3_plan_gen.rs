//! Phase 3: generic, size-driven, hierarchical project plan generation (`src/plan_gen.rs`) and
//! `prism plan generate`, driven by a fake planner harness.

use prism_core::cli::{run_cli, run_plan_generate_with_adapter};
use prism_core::plan_gen::{
    apply_project_setup, generate_plan, starter_config, write_project_workspace, PlanGenError,
    PlanProgress, PlanRequest, ProjectFiles, ProjectSetup,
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
        }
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
        let nth = {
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
        let reply = (self.script)(&step, &invocation.prompt, nth);
        self.active.fetch_sub(1, Ordering::SeqCst);
        let text = reply?;
        let signal = AgentSignal::Advance {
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
        })
    }

    fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
        Ok(vec![])
    }
}

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("prism-p3-{tag}-{}-{nanos}", std::process::id()));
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
        planning_model: String::new(),
        execution_model: String::new(),
        discovery_summary: None,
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
    assert_eq!(plan.planning_calls.len(), 2);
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
    assert_eq!(plan.planning_calls.len(), 3);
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
        let lower = call.prompt.to_lowercase();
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
    assert!(outline.contains("walking skeleton"));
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
        "walking skeleton",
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
    assert_eq!(
        cfg.harness.claude_permission_mode.as_deref(),
        Some("bypassPermissions")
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
    assert!(usage.contains("Dispatches: 2 (planner 2)"), "{usage}");
    assert!(
        usage.contains("Total: 2400 tokens, $0.0030 reported cost"),
        "{usage}"
    );
    let events = std::fs::read_to_string(ws.join(".prism/state/events.jsonl")).unwrap();
    assert_eq!(
        events.lines().filter(|l| l.contains("\"usage\"")).count(),
        2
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
        cfg.harness.claude_permission_mode.as_deref(),
        Some("acceptEdits")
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
