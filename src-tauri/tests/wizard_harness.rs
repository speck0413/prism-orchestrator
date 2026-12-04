//! The new-project wizard plans with the tool and models the person chose in the wizard, for the
//! plan itself and for the calls after it (the answers written into the plan, sharper wording),
//! whatever project happens to be open. A stub planner program stands in for the tool and records
//! the model every call ran on.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))] // the tests that use these are unix-only

use prism_core::decisions::{CheckSource, EdgeDecision, PlanDecisions, SpecCheck, VagueAnswer};
use prism_core::plan_gen::{PlanProgress, PlanRequest};
use serde_json::json;
use std::path::{Path, PathBuf};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = tempdir::registered(format!("prism-wizard-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn outline() -> String {
    json!({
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
        "milestones": [{"id": "m1", "version": "v0.1.0", "label": "Demo"}],
        "epics": [{"id": "E1", "title": "Counting", "scope": "Count lines.", "milestone_id": "m1", "depends_on": []}],
    })
    .to_string()
}

fn slices() -> String {
    let slice = |key: &str, paths: &[&str], deps: &[&str]| {
        json!({
            "key": key,
            "title": format!("Do {key}"),
            "description": format!("Build {key}."),
            "acceptance_criteria": [format!("{key} check")],
            "owned_paths": paths,
            "layers_impacted": ["Core", "Command line"],
            "depends_on": deps,
        })
    };
    json!({"slices": [slice("skeleton", &["count.pl", "t/"], &[]), slice("report", &["lib/report.pl"], &["skeleton"])]})
        .to_string()
}

/// A program that answers each planner step from `<step>.json` in its folder and logs the step and
/// the model the call ran on.
#[cfg(unix)]
fn stub_planner(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("stub-planner.sh");
    std::fs::write(
        &script,
        format!(
            r#"#!/usr/bin/env bash
step="${{PRISM_PLAN_STEP:-}}"
file="{dir}/$(echo "$step" | tr ':' '_' | tr ' ()' '___').json"
echo "$step $PRISM_MODEL $PRISM_HARNESS" >> "{dir}/calls.log"
if [ ! -f "$file" ]; then echo "unexpected planner step: $step" >&2; exit 2; fi
echo '```json'; cat "$file"; echo; echo '```'
echo '{{"signal": "advance", "summary": "planned"}}'
"#,
            dir = dir.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(unix)]
#[test]
fn the_wizards_tool_and_model_write_the_plan_the_answers_and_the_wording() {
    let dir = temp_dir("harness");
    let stub = stub_planner(&dir);
    std::fs::write(dir.join("outline.json"), outline()).unwrap();
    std::fs::write(dir.join("epic_E1.json"), slices()).unwrap();
    std::fs::write(
        dir.join("decisions.json"),
        json!({"ticket_criteria": [{"ticket": "T01", "criteria": ["A password-protected file asks for the password"]}]}).to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.join("rewrite.json"),
        json!({"rewrites": [{"field": "core_workflows", "rewrites": ["Open a 50-page file in under 2 seconds"], "why": "measurable"}]}).to_string(),
    )
    .unwrap();
    // The program the wizard's "custom" tool runs (the test's stand-in for a real tool).
    std::env::set_var("PRISM_WIZARD_CUSTOM_BINARY", &stub);
    std::env::set_var("PRISM_PRICING_OFFLINE", "1");
    std::env::set_var("PRISM_CACHE_DIR", dir.join("cache"));
    let plan_home = dir.join("home");
    let calls = || std::fs::read_to_string(dir.join("calls.log")).unwrap_or_default();

    let request = PlanRequest {
        project_name: "Line Counter".into(),
        target_user: "Someone with a text file".into(),
        core_workflows: "Count the lines".into(),
        constraints: String::new(),
        harness: "custom".into(),
        planning_model: "wizard-planner-model".into(),
        execution_model: "wizard-builder-model".into(),
        discovery_summary: None,
        import_root: None,
        import_paths: Vec::new(),
        import_scope: None,
        clarifications: Vec::new(),
    };
    let plan = prism_desktop_lib::generate_wizard_project_plan(
        &plan_home,
        &request,
        false,
        &|_: PlanProgress| {},
        &prism_core::clone::CancelFlag::new(),
    )
    .expect("the wizard's plan");
    assert_eq!(plan.model, "wizard-planner-model");
    assert!(
        calls()
            .lines()
            .all(|l| l.ends_with("wizard-planner-model custom")),
        "{}",
        calls()
    );

    // The answers go into the plan with the wizard's tool, on the model that wrote the plan.
    let decisions = PlanDecisions {
        checks: vec![SpecCheck {
            text: "A password-protected file asks for the password".into(),
            source: CheckSource::UserConfirmed,
            user_will_verify: false,
        }],
        decisions: vec![EdgeDecision {
            question: "What if the file has a password?".into(),
            choice: "Ask for it".into(),
            user_decided: true,
            decided_by: String::new(),
        }],
    };
    let before = calls().lines().count();
    let updated =
        prism_desktop_lib::apply_wizard_plan_decisions(&plan_home, "custom", plan, &decisions)
            .expect("the answers are applied");
    let decision_calls: Vec<String> = calls().lines().skip(before).map(str::to_string).collect();
    assert_eq!(
        decision_calls,
        vec!["decisions wizard-planner-model custom"]
    );
    assert_eq!(
        updated.dag.tickets[0].acceptance_criteria,
        vec!["A password-protected file asks for the password"]
    );

    // Sharper wording is written on the wizard's planning model, not the open project's.
    let answers = [VagueAnswer {
        field: "core_workflows".into(),
        text: "A fast and easy way to count lines".into(),
    }];
    let before = calls().lines().count();
    let found = prism_desktop_lib::suggest_wizard_rewrites(
        &plan_home,
        "custom",
        "wizard-rewrite-model",
        "Line Counter",
        &answers,
        0,
    )
    .expect("rewrites");
    let rewrite_calls: Vec<String> = calls().lines().skip(before).map(str::to_string).collect();
    assert_eq!(rewrite_calls, vec!["rewrite wizard-rewrite-model custom"]);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].rewrites,
        vec!["Open a 50-page file in under 2 seconds"]
    );

    // A tool the wizard did not choose is never used: an unknown tool fails before any program runs.
    let before = calls().lines().count();
    let err = prism_desktop_lib::suggest_wizard_rewrites(
        &plan_home,
        "no-such-tool",
        "",
        "Line Counter",
        &answers,
        0,
    )
    .unwrap_err();
    assert!(err.to_lowercase().contains("no-such-tool"), "{err}");
    assert_eq!(calls().lines().count(), before);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_wizards_planner_settings_are_its_own() {
    let cfg = prism_desktop_lib::wizard_planner_config_with("opencode", Some("/some/stub"));
    assert_eq!(cfg.harness.active, "opencode");
    assert!(
        cfg.harness.binary_path.is_none(),
        "only a custom tool carries a program"
    );
    let cfg = prism_desktop_lib::wizard_planner_config_with("custom", Some("/some/stub"));
    assert_eq!(cfg.harness.binary_path.as_deref(), Some("/some/stub"));
    assert_eq!(prism_core::planner_agent(&cfg).pair.harness, "custom");
}

#[path = "../../tests/support/tempdir.rs"]
mod tempdir;
