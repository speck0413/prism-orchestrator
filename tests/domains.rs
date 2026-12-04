//! Domain-aware planning and the flows a pack brings: glob rules, flow validation, ticket
//! variables in commands, placeholders in extra flows, and a default flow with no milestone state.
#![cfg(unix)]

mod phase4_support;

use phase4_support::*;
use prism_core::config::{DomainRule, SingleStateMachineConfig};
use prism_core::domains::{Classified, DomainMap};
use prism_core::workflow::{self, Origin};
use prism_core::{
    run_orchestrator, CommandExecutionLog, CommandRunner, PrismConfig, RunStatus, RunnerError,
    ShellCommandRunner, TicketDag, TicketStatus,
};
use prism_pack_sdk::{Describe, FlowDecl};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// A default flow with no milestone-scope state: a pure-RTL project has none.
const ONE_STATE: &str = r#"
[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement"
agent_spec = ".prism/agents/implementer.md"
"#;

fn pack_describe() -> Describe {
    Describe {
        id: "sv".into(),
        flows: vec![
            FlowDecl {
                id: "sv-block".into(),
                domain: String::new(),
                globs: vec!["rtl/**".into()],
                workflow: String::new(),
                ..Default::default()
            },
            FlowDecl {
                id: "sv-spec".into(),
                domain: String::new(),
                globs: vec!["rtl/**/spec/**".into(), "spec/**".into()],
                workflow: String::new(),
                ..Default::default()
            },
        ],
        ..Default::default()
    }
}

fn config_with_flows(ids: &[&str]) -> PrismConfig {
    let mut config = prism_core::plan_gen::default_starter_config();
    for id in ids {
        config
            .state_machines
            .flows
            .insert((*id).to_string(), SingleStateMachineConfig::default());
    }
    config
}

#[test]
fn the_most_specific_glob_wins_and_a_domains_rule_overrides_the_pack() {
    let config = config_with_flows(&["sv-block", "sv-spec"]);
    let map = DomainMap::from_parts(&config, &[pack_describe()]);
    let one =
        |paths: &[&str]| map.classify(&paths.iter().map(|p| p.to_string()).collect::<Vec<_>>());
    assert_eq!(
        one(&["rtl/core/a.sv"]),
        Classified::One {
            domain: "sv".into(),
            flow: Some("sv-block".into())
        }
    );
    assert_eq!(
        one(&["rtl/core/spec/a.md"]),
        Classified::One {
            domain: "sv".into(),
            flow: Some("sv-spec".into())
        }
    );
    assert_eq!(one(&["README.md", "docs/x.md"]), Classified::None);
    // A project's own rule beats every pack rule for the paths it matches.
    let mut config = config.clone();
    config.domains.insert(
        "rtl/legacy/**".into(),
        DomainRule {
            domain: "legacy".into(),
            flow: None,
        },
    );
    let map = DomainMap::from_parts(&config, &[pack_describe()]);
    assert_eq!(
        map.classify(&["rtl/legacy/old.sv".to_string()]),
        Classified::One {
            domain: "legacy".into(),
            flow: None
        }
    );
    assert_eq!(
        map.classify(&["rtl/legacy/old.sv".to_string(), "rtl/core/a.sv".to_string()]),
        Classified::Spans(vec!["legacy".into(), "sv".into()])
    );
}

fn dag_with(owned: &[&str], flow: Option<&str>) -> TicketDag {
    let mut dag: TicketDag = serde_json::from_value(serde_json::json!({
        "project_id": "p", "project_name": "P", "architectural_layers": ["Core", "CLI"],
        "output_layers": ["CLI"],
        "tickets": [{"id": "T1", "title": "t", "description": "d", "status": "queued",
            "layers_impacted": ["Core", "CLI"], "implementation_state": "x",
            "model_assignment": {"model": "m", "rationale": ""}}],
    }))
    .unwrap();
    dag.tickets[0].owned_paths = owned.iter().map(|p| p.to_string()).collect();
    dag.tickets[0].flow = flow.map(str::to_string);
    dag
}

#[test]
fn assignment_sets_domain_and_flow_rejects_spans_and_unknown_flows() {
    let config = config_with_flows(&["sv-block", "sv-spec"]);
    let map = DomainMap::from_parts(&config, &[pack_describe()]);
    let mut dag = dag_with(&["rtl/core"], Some("wrong"));
    // The glob decides: the planner's guess is replaced, so it is not an error.
    map.assign(&mut dag).unwrap();
    assert_eq!(dag.tickets[0].domain.as_deref(), Some("sv"));
    assert_eq!(dag.tickets[0].flow.as_deref(), Some("sv-block"));
    // A ticket outside every domain keeps the flow it named when that flow exists.
    let mut dag = dag_with(&["src/x.rs"], Some("sv-spec"));
    map.assign(&mut dag).unwrap();
    assert_eq!(dag.tickets[0].flow.as_deref(), Some("sv-spec"));
    assert_eq!(dag.tickets[0].domain, None);
    // An unknown flow is refused in plain words.
    let mut dag = dag_with(&["src/x.rs"], Some("sv-blok"));
    let problems = map.assign(&mut dag).unwrap_err();
    assert!(problems[0].contains("sv-blok") && problems[0].contains("not configured"));
    // Two domains in one ticket.
    let mut config = config.clone();
    config.domains.insert(
        "docs/**".into(),
        DomainRule {
            domain: "docs".into(),
            flow: None,
        },
    );
    let map = DomainMap::from_parts(&config, &[pack_describe()]);
    let mut dag = dag_with(&["rtl/a.sv", "docs/a.md"], None);
    let problems = map.assign(&mut dag).unwrap_err();
    assert!(problems[0].contains("spans the domains"), "{problems:?}");
}

#[test]
fn app_gates_apply_to_the_default_flow_and_only_to_other_flows_that_declare_them() {
    let mut config = config_with_flows(&["rtl", "app"]);
    config
        .state_machines
        .flows
        .get_mut("app")
        .unwrap()
        .app_gates = Some(true);
    let sm = &config.state_machines;
    assert!(sm.has_app_gates(None));
    assert!(!sm.has_app_gates(Some("rtl")));
    assert!(sm.has_app_gates(Some("app")));
    config.state_machines.implementation.app_gates = Some(false);
    assert!(!config.state_machines.has_app_gates(None));
}

#[test]
fn extra_flows_of_a_template_get_their_placeholders_expanded_too() {
    let text = r#"
id = "w"
name = "W"
description = "d"
best_for = "b"

[[parameters]]
name = "lint"
type = "command"
default = "make lint"

[state_machines.implementation]
[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement"
agent_spec = ".prism/agents/implementer.md"

[state_machines.flows.rtl]
[[state_machines.flows.rtl.states]]
id = "lint"
kind = "commands"
label = "Lint"
required_commands = ["{{lint}}", "echo {{lint}}"]
expert = "x.y"

[[state_machines.flows.rtl.states]]
id = "rtl"
role = "implement"
label = "RTL"
agent_spec = ".prism/agents/implementer.md"
"#;
    let wf = workflow::parse_workflow("w", text, String::new(), Vec::new(), Origin::Workspace)
        .unwrap_or_else(|p| panic!("{p:?}"));
    let mut config = prism_core::plan_gen::default_starter_config();
    let values: BTreeMap<String, Vec<String>> =
        [("lint".to_string(), vec!["make lint".to_string()])].into();
    workflow::apply_to_config(&mut config, &wf, &values).unwrap();
    let flow = &config.state_machines.flows["rtl"];
    assert_eq!(
        flow.states[0].required_commands,
        vec!["make lint", "echo make lint"]
    );
    // A placeholder nobody declared in an extra flow is a template problem, not a silent blank.
    let bad = text.replace("echo {{lint}}", "echo {{nope}}");
    assert!(
        workflow::parse_workflow("w", &bad, String::new(), Vec::new(), Origin::Workspace).is_err()
    );
    // And an extra flow may not hold the milestone state.
    let milestone = text.replace(
        "id = \"rtl\"\nrole = \"implement\"",
        "id = \"rtl\"\nrole = \"milestone_e2e\"",
    );
    assert!(workflow::parse_workflow(
        "w",
        &milestone,
        String::new(),
        Vec::new(),
        Origin::Workspace
    )
    .is_err());
}

#[test]
fn a_ticket_that_names_an_unknown_flow_stops_the_run_start_with_a_plain_message() {
    let repo = init_workspace(
        "dom-unknown-flow",
        &Cfg {
            states: ONE_STATE,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        None,
    );
    let dag_path = repo.join(".prism/tickets-dag.json");
    let mut dag = TicketDag::load_from_file(&dag_path).unwrap();
    dag.tickets[0].flow = Some("sv-block-mc".into());
    dag.save_to_file(&dag_path).unwrap();
    let err = run_orchestrator(
        &repo,
        &opts(1),
        &FakeHarness::always_advance("opencode"),
        &Pass,
    )
    .unwrap_err();
    match err {
        RunnerError::TicketAction(m) => {
            assert!(
                m.contains("sv-block-mc") && m.contains("not configured"),
                "{m}"
            )
        }
        other => panic!("{other:?}"),
    }
    let _ = fs::remove_dir_all(&repo);
}

struct Pass;
impl CommandRunner for Pass {
    fn run_command(&self, command: &str, _dir: &Path) -> CommandExecutionLog {
        CommandExecutionLog {
            command: command.to_string(),
            exit_code: Some(0),
            success: true,
            stdout: String::new(),
            stderr: String::new(),
            timed_out_after_secs: None,
            log_file: None,
            tool_logs: Vec::new(),
        }
    }
}

#[test]
fn a_default_flow_without_a_milestone_state_runs_to_completion() {
    let repo = init_workspace(
        "dom-no-milestone",
        &Cfg {
            states: ONE_STATE,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[]), ("B", &["A"])],
        Some("m1"),
    );
    let done = run_orchestrator(
        &repo,
        &opts(1),
        &FakeHarness::always_advance("opencode"),
        &Pass,
    )
    .unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    assert_eq!(done.tickets["B"].status, TicketStatus::Verified);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn gate_and_step_commands_get_the_ticket_variables() {
    let repo = init_workspace(
        "dom-env",
        &Cfg {
            states: ONE_STATE,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        None,
    );
    let out = repo.join("seen-env.txt");
    let cfg_path = repo.join("prism.config.toml");
    let text = fs::read_to_string(&cfg_path).unwrap().replace(
        "agent_spec = \".prism/agents/implementer.md\"",
        &format!(
            "agent_spec = \".prism/agents/implementer.md\"\nrequired_commands = [\"printf '%s|%s|%s|%s' \\\"$PRISM_TICKET_ID\\\" \\\"$PRISM_FLOW\\\" \\\"$PRISM_DOMAIN\\\" \\\"$PRISM_OWNED_PATHS\\\" > {}\"]",
            out.display()
        ),
    );
    fs::write(&cfg_path, text).unwrap();
    let dag_path = repo.join(".prism/tickets-dag.json");
    let mut dag = TicketDag::load_from_file(&dag_path).unwrap();
    dag.tickets[0].owned_paths = vec!["rtl/a.sv".into(), "rtl/b.sv".into()];
    dag.tickets[0].domain = Some("sv".into());
    dag.save_to_file(&dag_path).unwrap();
    // The implement step is an agent step with gate commands: they run at the merge gate too.
    let cfg = fs::read_to_string(&cfg_path).unwrap();
    assert!(cfg.contains("PRISM_TICKET_ID"));
    let _ = run_orchestrator(
        &repo,
        &opts(1),
        &FakeHarness::always_advance("opencode"),
        &ShellCommandRunner,
    );
    let seen = fs::read_to_string(&out).unwrap_or_default();
    assert_eq!(seen, "A||sv|rtl/a.sv\nrtl/b.sv", "variables seen: {seen:?}");
    let _ = fs::remove_dir_all(&repo);
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn a_used_approved_pack_adds_its_fragments_and_layers_to_the_prompts() {
    std::env::set_var("PRISM_PACKS_DIR", temp_dir("dom-user"));
    let repo = init_workspace(
        "dom-fragments",
        &Cfg::default(),
        "implement",
        &[("A", &[])],
        None,
    );
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/example-pack"),
        &repo.join(".prism/packs/example"),
    );
    let mut config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    config.packs = Some(prism_core::config::PacksConfig {
        active: vec!["example".into()],
    });
    // Not approved: the pack is not run, so nothing is added.
    assert_eq!(prism_core::domains::planner_extra(&repo, &config), "");
    let found = prism_core::packs::discover_standard(Some(&repo));
    prism_core::packs::TrustStore::standard()
        .unwrap()
        .approve(found.get("example").unwrap())
        .unwrap();
    let planner = prism_core::domains::planner_extra(&repo, &config);
    assert!(planner.contains("example-block"), "{planner}");
    assert!(planner.contains("Spec, Rtl, Check"), "{planner}");
    let interview = prism_core::domains::interview_extra(&repo, &config);
    assert!(
        interview.contains("which blocks are in `rtl/`"),
        "{interview}"
    );
    // The rules the pack declares assign its glob.
    let map = DomainMap::build(&repo, &config);
    assert_eq!(
        map.classify(&["rtl/x.sv".to_string()]),
        Classified::One {
            domain: "example".into(),
            flow: Some("example-block".into())
        }
    );
    let _ = fs::remove_dir_all(&repo);
}

/// The sv pack's flows (`tests/fixtures/sv-flows.toml`), rendered with each parameter's default,
/// validate, and a ticket on `sv-block` runs through every step with fakes.
#[test]
fn the_sv_flows_validate_and_a_block_ticket_runs_through_sv_block() {
    let repo = init_workspace(
        "dom-sv",
        &Cfg {
            states: ONE_STATE,
            ..Cfg::default()
        },
        "implement",
        &[("A", &[])],
        None,
    );
    let source = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sv-flows.toml"),
    )
    .unwrap();
    let doc: toml::Value = toml::from_str(&source).unwrap();
    let mut values: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in doc["parameters"].as_array().unwrap() {
        let name = p["name"].as_str().unwrap().to_string();
        let items = match p.get("default") {
            Some(toml::Value::String(s)) => vec![s.clone()],
            Some(toml::Value::Array(a)) => a
                .iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
            _ => Vec::new(),
        };
        values.insert(name, items);
    }
    let cfg_path = repo.join("prism.config.toml");
    let mut config = PrismConfig::load_from_file(&cfg_path).unwrap();
    let flows = doc["state_machines"]["flows"].as_table().unwrap();
    let mut specs: Vec<String> = Vec::new();
    for (id, flow) in flows {
        let machine: SingleStateMachineConfig = flow.clone().try_into().unwrap();
        let states = workflow::expand_states(&machine.states, &values);
        specs.extend(states.iter().filter_map(|s| s.agent_spec.clone()));
        config
            .state_machines
            .flows
            .insert(id.clone(), SingleStateMachineConfig { states, ..machine });
    }
    for (role, entry) in doc["roles"].as_table().unwrap() {
        let model = entry["model"].as_str().unwrap();
        let alias = if model == "fast" {
            "exec-model"
        } else {
            "plan-model"
        };
        config.roles.insert(
            role.clone(),
            prism_core::config::RoleConfig {
                model: Some(alias.into()),
                ..Default::default()
            },
        );
    }
    config.save_to_file(&cfg_path).unwrap();
    for spec in specs {
        let path = repo.join(&spec);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "# stub agent\n").unwrap();
    }
    let loaded = PrismConfig::load_from_file(&cfg_path).unwrap();
    if let Err(errors) = loaded.validate(&repo) {
        panic!("the sv flows must validate: {errors:?}");
    }
    assert_eq!(loaded.state_machines.flows.len(), 9);

    let dag_path = repo.join(".prism/tickets-dag.json");
    let mut dag = TicketDag::load_from_file(&dag_path).unwrap();
    dag.tickets[0].flow = Some("sv-block".into());
    dag.tickets[0].domain = Some("sv".into());
    dag.tickets[0].implementation_state = "bench".into();
    dag.save_to_file(&dag_path).unwrap();

    // Commands pass, except the ones that must fail: the empty stub and the seeded bugs.
    struct Sv;
    impl CommandRunner for Sv {
        fn run_command(&self, command: &str, _dir: &Path) -> CommandExecutionLog {
            let must_fail = command.contains("SV_STUB_F")
                || (command.contains("mutants/") && command.contains("need simulator"));
            CommandExecutionLog {
                command: command.to_string(),
                exit_code: Some(i32::from(must_fail)),
                success: !must_fail,
                stdout: String::new(),
                stderr: String::new(),
                timed_out_after_secs: None,
                log_file: None,
                tool_logs: Vec::new(),
            }
        }
    }
    let harness = FakeHarness::always_advance("opencode");
    let done = run_orchestrator(&repo, &opts(1), &harness, &Sv).unwrap();
    assert_eq!(done.status, RunStatus::Completed, "{:#?}", done.events);
    assert_eq!(done.tickets["A"].status, TicketStatus::Verified);
    let seen = visited(&done, "A");
    for step in [
        "bench",
        "rtl",
        "lint",
        "elaborate",
        "synth_check",
        "cdc",
        "bringup",
        "formal",
        "seed_bugs",
        "qualify_bench",
        "review",
    ] {
        assert!(seen.iter().any(|s| s == step), "{step} missing in {seen:?}");
    }
    let _ = fs::remove_dir_all(&repo);
}
