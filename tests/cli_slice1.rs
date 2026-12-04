use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock after unix epoch")
        .as_nanos();
    let dir = tempdir::registered(format!(
        "prism-{prefix}-{}-{nanos}-{}",
        std::process::id(),
        tempdir::seq()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn prism_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_prism"))
}

fn write_minimal_valid_workspace(root: &Path) {
    let agents_dir = root.join(".prism").join("agents");
    fs::create_dir_all(&agents_dir).expect("create agents dir");
    fs::write(
        agents_dir.join("discovery.md"),
        "# Discovery\nEmit advance when scope is confirmed.\n",
    )
    .expect("write discovery agent");
    fs::write(
        agents_dir.join("implementer.md"),
        "# Implementer\nMake tests green.\n",
    )
    .expect("write implementer agent");

    let config = r#"
[harness]
active = "opencode"
skills = ["prism-orchestrator-cli"]
mcp_servers = []

[planning]
default_model = "claude-opus"
default_execution_model = "claude-haiku"
generic_prompt_due_diligence = true
ui_default_profile = "facet-mui-vscode-dense"

[context_limits]
default = 100000
claude-haiku = 100000
claude-opus = 150000

[git]
use_worktrees = true
worktree_root = ".prism/worktrees"
stable_tag_prefix = "prism-stable-"

[ui]
theme = "dark+"
chrome_budget_px = 122
command_palette_shortcuts = ["Ctrl+P", "Ctrl+K"]
orthogonal_gantt_connectors = true

[state_machines.planning]
policy = "back_any_forward_one"

[[state_machines.planning.states]]
id = "discovery"
label = "Discovery"
agent_spec = ".prism/agents/discovery.md"

[[state_machines.planning.states]]
id = "user_approval"
label = "User approval"

[state_machines.implementation]
policy = "back_any_forward_one"

[[state_machines.implementation.states]]
id = "make_it_red"
label = "Make it red"
agent_spec = ".prism/agents/implementer.md"

[[state_machines.implementation.states]]
id = "make_it_green"
label = "Make it green"
agent_spec = ".prism/agents/implementer.md"
"#;
    fs::write(root.join("prism.config.toml"), config).expect("write config");
}

const SAMPLE_VALID_DAG_JSON: &str = r#"{
  "project_id": "demo",
  "project_name": "Demo App",
  "domain_profile": "cli_script",
  "architectural_layers": ["Core", "CLI"],
  "output_layers": ["CLI"],
  "tickets": [
    {
      "id": "T01",
      "title": "Bootstrap",
      "description": "Init slice",
      "status": "verified",
      "depends_on": [],
      "layers_impacted": ["Core", "CLI"],
      "implementation_state": "vision_e2e",
      "model_assignment": { "model": "claude-haiku", "rationale": "Small slice" }
    },
    {
      "id": "T02",
      "title": "Feature A",
      "description": "Vertical slice A",
      "status": "queued",
      "depends_on": ["T01"],
      "layers_impacted": ["Core", "CLI"],
      "implementation_state": "make_it_red",
      "model_assignment": { "model": "claude-haiku", "rationale": "Small slice" }
    },
    {
      "id": "T03",
      "title": "Feature B",
      "description": "Vertical slice B",
      "status": "queued",
      "depends_on": ["T01"],
      "layers_impacted": ["Core", "CLI"],
      "implementation_state": "make_it_red",
      "model_assignment": { "model": "claude-haiku", "rationale": "Small slice" }
    },
    {
      "id": "T04",
      "title": "Combine",
      "description": "Final slice",
      "status": "queued",
      "depends_on": ["T02", "T03"],
      "layers_impacted": ["Core", "CLI"],
      "implementation_state": "make_it_red",
      "model_assignment": { "model": "claude-haiku", "rationale": "Small slice" }
    }
  ]
}"#;

const SAMPLE_HORIZONTAL_ONLY_DAG_JSON: &str = r#"{
  "project_id": "demo",
  "project_name": "Demo",
  "architectural_layers": ["Core", "CLI"],
  "output_layers": ["CLI"],
  "tickets": [
    {
      "id": "T01",
      "title": "Pure Core",
      "description": "No output layer",
      "status": "queued",
      "depends_on": [],
      "layers_impacted": ["Core"],
      "implementation_state": "make_it_red",
      "model_assignment": { "model": "claude-haiku", "rationale": "Small" }
    }
  ]
}"#;

#[test]
fn prism_init_succeeds_on_valid_workspace() {
    let dir = temp_dir("init-ok");
    write_minimal_valid_workspace(&dir);

    let output = prism_bin()
        .arg("init")
        .current_dir(&dir)
        .output()
        .expect("run prism init");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "expected success, stderr: {stderr}"
    );
    assert!(stdout.contains("opencode"), "stdout: {stdout}");
    assert!(stdout.contains("discovery.md"), "stdout: {stdout}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prism_init_fails_when_referenced_agent_spec_missing() {
    let dir = temp_dir("init-missing-agent");
    write_minimal_valid_workspace(&dir);

    // Phase 5: a missing file that has a factory default is written again by `prism init` (and
    // reported); only a missing file PRISM has no default for still fails validation.
    fs::remove_file(dir.join(".prism/agents/implementer.md")).expect("remove agent file");
    let output = prism_bin()
        .arg("init")
        .current_dir(&dir)
        .output()
        .expect("run prism init");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "a built-in file is populated");
    assert!(
        stdout.contains("Written from factory defaults")
            && stdout.contains(".prism/agents/implementer.md"),
        "stdout should name the populated file: {stdout}"
    );
    assert!(dir.join(".prism/agents/implementer.md").is_file());

    fs::remove_file(dir.join(".prism/agents/discovery.md")).expect("remove custom agent file");
    let output = prism_bin()
        .arg("init")
        .current_dir(&dir)
        .output()
        .expect("run prism init");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "expected non-zero exit code");
    assert!(
        stderr.contains(".prism/agents/discovery.md"),
        "stderr should name missing agent spec: {stderr}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prism_init_succeeds_on_repo_workspace() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"));

    let output = prism_bin()
        .arg("init")
        .current_dir(repo_root)
        .output()
        .expect("run prism init on repo workspace");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "expected success on repo workspace, stderr: {stderr}"
    );
    assert!(
        stdout.contains("PRISM workspace validated."),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("discovery-grill-me.md"), "stdout: {stdout}");
    assert!(stdout.contains("vision-e2e.md"), "stdout: {stdout}");
}

#[test]
fn prism_dag_validate_prints_parallel_waves_for_valid_dag() {
    let dir = temp_dir("dag-ok");
    let dag_path = dir.join("tickets-dag.json");
    fs::write(&dag_path, SAMPLE_VALID_DAG_JSON).expect("write dag json");

    let output = prism_bin()
        .args(["dag", "validate"])
        .arg(&dag_path)
        .output()
        .expect("run prism dag validate");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "expected success, stderr: {stderr}"
    );
    assert!(stdout.contains("Wave 0: T01"), "stdout: {stdout}");
    assert!(stdout.contains("Wave 1: T02, T03"), "stdout: {stdout}");
    assert!(stdout.contains("Wave 2: T04"), "stdout: {stdout}");
    assert!(
        stdout.contains("Ready tickets: T02, T03"),
        "stdout: {stdout}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prism_dag_validate_rejects_cycle_and_horizontal_ticket() {
    let dir = temp_dir("dag-invalid");

    // 1. Cycle
    let cycle_path = dir.join("cycle.json");
    let cycle_json = r#"{
      "project_id": "demo",
      "project_name": "Demo",
      "architectural_layers": ["Core", "CLI"],
      "output_layers": ["CLI"],
      "tickets": [
        {
          "id": "T01",
          "title": "A",
          "description": "A",
          "status": "queued",
          "depends_on": ["T02"],
          "layers_impacted": ["Core", "CLI"],
          "implementation_state": "make_it_red",
          "model_assignment": { "model": "claude-haiku", "rationale": "Small" }
        },
        {
          "id": "T02",
          "title": "B",
          "description": "B",
          "status": "queued",
          "depends_on": ["T01"],
          "layers_impacted": ["Core", "CLI"],
          "implementation_state": "make_it_red",
          "model_assignment": { "model": "claude-haiku", "rationale": "Small" }
        }
      ]
    }"#;
    fs::write(&cycle_path, cycle_json).expect("write cycle json");

    let out = prism_bin()
        .args(["dag", "validate"])
        .arg(&cycle_path)
        .output()
        .expect("run prism dag validate");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("cycle detected"),
        "expected cycle error in stderr: {stderr}"
    );

    // 2. Horizontal-only ticket
    let horiz_path = dir.join("horiz.json");
    fs::write(&horiz_path, SAMPLE_HORIZONTAL_ONLY_DAG_JSON).expect("write horiz json");

    let out = prism_bin()
        .args(["dag", "validate"])
        .arg(&horiz_path)
        .output()
        .expect("run prism dag validate");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("lives entirely in one layer"),
        "expected horizontal error in stderr: {stderr}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prism_status_prints_states_ready_tickets_and_context_limits() {
    let dir = temp_dir("status-valid-dag");
    write_minimal_valid_workspace(&dir);
    let dag_path = dir.join(".prism").join("tickets-dag.json");
    fs::write(&dag_path, SAMPLE_VALID_DAG_JSON).expect("write dag json");

    let output = prism_bin()
        .arg("status")
        .current_dir(&dir)
        .output()
        .expect("run prism status");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "expected success, stderr: {stderr}"
    );
    assert!(
        stdout.contains("Planning state: discovery (Discovery)"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("Implementation state: make_it_red (Make it red)"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("Ready tickets (2):"), "stdout: {stdout}");
    assert!(stdout.contains("- T02: Feature A"), "stdout: {stdout}");
    assert!(stdout.contains("- T03: Feature B"), "stdout: {stdout}");
    assert!(
        stdout.contains("- claude-haiku: 100000 tokens"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("- claude-opus: 150000 tokens"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("- default: 100000 tokens"),
        "stdout: {stdout}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prism_status_reflects_active_in_progress_ticket_and_handles_no_dag() {
    let dir = temp_dir("status-active-and-none");
    write_minimal_valid_workspace(&dir);

    // Without any DAG file
    let output_no_dag = prism_bin()
        .arg("status")
        .current_dir(&dir)
        .output()
        .expect("run prism status without dag");
    let stdout_no_dag = String::from_utf8_lossy(&output_no_dag.stdout);
    assert!(output_no_dag.status.success());
    assert!(
        stdout_no_dag.contains("no ticket DAG found"),
        "stdout: {stdout_no_dag}"
    );
    assert!(
        stdout_no_dag.contains("default: 100000 tokens"),
        "stdout: {stdout_no_dag}"
    );

    // With an explicit --dag containing an in_progress ticket in make_it_green
    let active_dag_path = dir.join("active-dag.json");
    let active_dag_json = r#"{
      "project_id": "demo",
      "project_name": "Demo App",
      "architectural_layers": ["Core", "CLI"],
      "output_layers": ["CLI"],
      "tickets": [
        {
          "id": "T01",
          "title": "Active Slice",
          "description": "In progress",
          "status": "in_progress",
          "depends_on": [],
          "layers_impacted": ["Core", "CLI"],
          "implementation_state": "make_it_green",
          "model_assignment": { "model": "claude-haiku", "rationale": "Small slice" }
        },
        {
          "id": "T02",
          "title": "Ready Slice",
          "description": "Queued and ready",
          "status": "queued",
          "depends_on": [],
          "layers_impacted": ["Core", "CLI"],
          "implementation_state": "make_it_red",
          "model_assignment": { "model": "claude-haiku", "rationale": "Small slice" }
        }
      ]
    }"#;
    fs::write(&active_dag_path, active_dag_json).expect("write active dag");

    let output = prism_bin()
        .args(["status", "--dag"])
        .arg(&active_dag_path)
        .current_dir(&dir)
        .output()
        .expect("run prism status --dag");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "expected success, stderr: {stderr}"
    );
    assert!(
        stdout.contains("Implementation state: make_it_green (Make it green) [active ticket: T01"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("Ready tickets (1):"), "stdout: {stdout}");
    assert!(stdout.contains("- T02: Ready Slice"), "stdout: {stdout}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prism_status_rejects_horizontal_only_dag() {
    let dir = temp_dir("status-invalid-dag");
    write_minimal_valid_workspace(&dir);
    let horiz_path = dir.join("horiz.json");
    fs::write(&horiz_path, SAMPLE_HORIZONTAL_ONLY_DAG_JSON).expect("write horiz json");

    let output = prism_bin()
        .args(["status", "--dag"])
        .arg(&horiz_path)
        .current_dir(&dir)
        .output()
        .expect("run prism status --dag with horizontal dag");

    assert!(!output.status.success(), "expected failure for invalid DAG");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("lives entirely in one layer"),
        "expected horizontal error in stderr: {stderr}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prism_run_says_to_use_max_parallel_when_given_j() {
    let dir = temp_dir("run-j");
    let err = prism_core::cli::run_cli(["run", "-j", "4"], &dir).unwrap_err();
    assert!(err.to_string().contains("--max-parallel"), "{err}");
    let _ = fs::remove_dir_all(&dir);
}

#[path = "support/tempdir.rs"]
mod tempdir;
