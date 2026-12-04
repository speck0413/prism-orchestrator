//! Flows: one state machine per flow chosen by the ticket, the `expert` key, per-state timeouts.

use prism_core::runner::new_ticket_run_state;
use prism_core::{PrismConfig, StateDefinition, Ticket, TicketDag};
use std::path::Path;

fn fixture() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/plan-without-scopes.json")
}

#[test]
fn a_plan_without_flows_loads_and_saves_byte_identical() {
    let original = std::fs::read_to_string(fixture()).unwrap();
    let dag = TicketDag::load_from_file(fixture()).unwrap();
    assert!(dag
        .tickets
        .iter()
        .all(|t| t.flow.is_none() && t.domain.is_none()));
    let out = std::env::temp_dir().join(format!("prism-flows-{}.json", std::process::id()));
    dag.save_to_file(&out).unwrap();
    let saved = std::fs::read_to_string(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    assert_eq!(saved, original);
    assert!(!saved.contains("\"flow\"") && !saved.contains("\"domain\""));
}

#[test]
fn flow_and_domain_round_trip_on_a_ticket() {
    let mut dag = TicketDag::load_from_file(fixture()).unwrap();
    dag.tickets[0].flow = Some("sv-block".into());
    dag.tickets[0].domain = Some("sv".into());
    let json = serde_json::to_string(&dag.tickets[0]).unwrap();
    let back: Ticket = serde_json::from_str(&json).unwrap();
    assert_eq!(back.flow.as_deref(), Some("sv-block"));
    assert_eq!(back.domain.as_deref(), Some("sv"));
}

const MACHINES: &str = r#"
[planning]
[[planning.states]]
id = "discovery"
label = "Discovery"

[implementation]
[[implementation.states]]
id = "build"
label = "Build"
role = "implement"
kind = "commands"
required_commands = ["true"]

[[implementation.states]]
id = "milestone"
label = "Milestone"
role = "milestone_e2e"
kind = "commands"
required_commands = ["true"]

[flows.sv-block]
[[flows.sv-block.states]]
id = "rtl"
label = "RTL"
role = "implement"
expert = "sv.rtl_author"
kind = "commands"
timeout_secs = 7200
required_commands = ["make sim"]

[[flows.sv-block.states]]
id = "lint"
label = "Lint"
role = "qa"
kind = "commands"
required_commands = [{ command = "verible", timeout_secs = 30 }]
"#;

fn config() -> PrismConfig {
    let mut config = prism_core::plan_gen::default_starter_config();
    config.state_machines = toml::from_str(MACHINES).unwrap();
    config
}

fn ticket(flow: Option<&str>) -> Ticket {
    let mut t: Ticket = serde_json::from_value(serde_json::json!({
        "id": "T1", "title": "t", "description": "d", "status": "queued",
        "layers_impacted": ["Core"], "implementation_state": "unknown-state",
        "model_assignment": { "model": "fast", "rationale": "" },
    }))
    .unwrap();
    t.flow = flow.map(str::to_string);
    t
}

#[test]
fn the_ticket_picks_its_state_machine() {
    let config = config();
    let default = new_ticket_run_state(&ticket(None), &config).unwrap();
    let ids = |s: &prism_core::runner::TicketRunState| -> Vec<String> {
        s.state_machine
            .states
            .iter()
            .map(|d| d.id.clone())
            .collect()
    };
    assert_eq!(ids(&default), ["build", "milestone"]);
    let sv = new_ticket_run_state(&ticket(Some("sv-block")), &config).unwrap();
    assert_eq!(ids(&sv), ["rtl", "lint"]);
    // An unknown flow runs the default one.
    let unknown = new_ticket_run_state(&ticket(Some("nope")), &config).unwrap();
    assert_eq!(ids(&unknown), ["build", "milestone"]);
}

#[test]
fn only_the_default_flow_may_hold_the_milestone_state() {
    let dir = std::env::temp_dir().join(format!("prism-flows-val-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ok = config();
    let mut bad = config();
    bad.state_machines
        .flows
        .get_mut("sv-block")
        .unwrap()
        .states
        .push(StateDefinition {
            id: "m".into(),
            label: "m".into(),
            role: Some(prism_core::StateRole::MilestoneE2e),
            kind: Some(prism_core::StepKind::Commands),
            required_commands: vec!["true".into()],
            ..Default::default()
        });
    let errs = bad.validate(&dir).err().unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        errs.iter()
            .any(|e| e.to_string().contains("only the default flow")),
        "{errs:?}"
    );
    // The default flow holding it is fine: the milestone state of `ok` raises no such error.
    let dir = std::env::temp_dir().join(format!("prism-flows-val2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let errs = ok.validate(&dir).err().unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!errs
        .iter()
        .any(|e| e.to_string().contains("only the default flow")));
}

#[test]
fn a_state_timeout_applies_to_commands_without_their_own_and_may_be_hours() {
    let config = config();
    let rtl = config.state_machines.flows["sv-block"].states[0].clone();
    let applied = rtl.with_state_timeout();
    assert_eq!(
        prism_core::cmdspec::parse(&applied.required_commands[0]),
        (Some(7200), "make sim")
    );
    // A command's own limit wins; a state without one changes nothing.
    let lint = config.state_machines.flows["sv-block"].states[1].clone();
    let mut with_state = lint.clone();
    with_state.timeout_secs = Some(5000);
    assert_eq!(
        prism_core::cmdspec::parse(&with_state.with_state_timeout().required_commands[0]).0,
        Some(30)
    );
    assert_eq!(lint.clone().with_state_timeout(), lint);
}
