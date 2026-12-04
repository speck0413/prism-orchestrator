use prism_core::{DemoManifest, DemoSegment, PrismConfig, ReviewArtifactManifest, TicketDag};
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
        "prism-s5-{prefix}-{}-{nanos}-{}",
        std::process::id(),
        tempdir::seq()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn prism_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_prism"))
}

fn write_workspace(root: &Path, standup_enabled: bool, tts_engine: &str) {
    let agents_dir = root.join(".prism").join("agents");
    fs::create_dir_all(&agents_dir).expect("create agents dir");
    fs::write(agents_dir.join("discovery.md"), "# Discovery\n").unwrap();
    fs::write(agents_dir.join("implementer.md"), "# Implementer\n").unwrap();

    let config = format!(
        r#"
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

[git]
use_worktrees = true
worktree_root = ".prism/worktrees"
stable_tag_prefix = "prism-stable-"

[ui]
theme = "dark+"
chrome_budget_px = 122
command_palette_shortcuts = ["Ctrl+P", "Ctrl+K"]
orthogonal_gantt_connectors = true

[standup_review]
enabled = {standup_enabled}
tts_engine = "{tts_engine}"
tts_voice = "af_heart"
output_dir = ".prism/reviews"
require_all_milestone_slices = true

[state_machines.planning]
policy = "back_any_forward_one"

[[state_machines.planning.states]]
id = "discovery"
label = "Discovery"
agent_spec = ".prism/agents/discovery.md"

[state_machines.implementation]
policy = "back_any_forward_one"

[[state_machines.implementation.states]]
id = "make_it_green"
label = "Make it green"
agent_spec = ".prism/agents/implementer.md"
"#
    );
    fs::write(root.join("prism.config.toml"), config).expect("write config");

    let dag_json = r#"{
  "project_id": "standup-demo",
  "project_name": "Standup Demo",
  "architectural_layers": ["Core", "UI"],
  "output_layers": ["UI"],
  "tickets": [
    {
      "id": "T01",
      "title": "Shell bootstrap",
      "description": "Slice 1",
      "status": "verified",
      "depends_on": [],
      "layers_impacted": ["Core", "UI"],
      "implementation_state": "vision_e2e",
      "milestone_id": "m1-release",
      "model_assignment": { "model": "claude-haiku", "rationale": "Small slice" }
    },
    {
      "id": "T02",
      "title": "Document parser",
      "description": "Slice 2",
      "status": "verified",
      "depends_on": ["T01"],
      "layers_impacted": ["Core", "UI"],
      "implementation_state": "vision_e2e",
      "milestone_id": "m1-release",
      "model_assignment": { "model": "claude-haiku", "rationale": "Small slice" }
    }
  ],
  "milestones": [
    {
      "id": "m1-release",
      "version": "v0.1.0",
      "label": "Initial Release",
      "required_tickets": ["T01", "T02"],
      "vision_e2e_passed": true,
      "stable_git_tag": "prism-stable-v0.1.0",
      "standup_review_artifact": null
    }
  ]
}"#;
    fs::write(root.join(".prism").join("tickets-dag.json"), dag_json).expect("write dag");
}

#[test]
fn repo_prism_config_parses_standup_review_section_and_agent_spec_exists() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cfg = PrismConfig::load_from_file(repo_root.join("prism.config.toml"))
        .expect("load repo prism.config.toml");
    let standup = cfg
        .standup_review
        .expect("repo config should define [standup_review]");
    assert!(!standup.enabled, "standup_review must be opt-in by default");
    assert_eq!(standup.tts_engine, "kokoro");
    assert_eq!(standup.output_dir, ".prism/reviews");
    assert!(standup.require_all_milestone_slices);

    assert!(
        repo_root.join(".prism/agents/standup-demo.md").is_file(),
        ".prism/agents/standup-demo.md must exist"
    );
}

#[test]
fn cli_review_generate_fails_when_disabled() {
    let dir = temp_dir("disabled");
    write_workspace(&dir, false, "mock");

    let output = prism_bin()
        .args(["review", "generate", "m1-release"])
        .current_dir(&dir)
        .output()
        .expect("run prism review generate");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("disabled"),
        "expected disabled error in stderr: {stderr}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_review_generate_rejects_missing_milestone_slice() {
    let dir = temp_dir("missing-slice");
    write_workspace(&dir, true, "mock");

    let script_path = dir.join("e2e").join("standup-m1-release.spec.ts");
    fs::create_dir_all(script_path.parent().unwrap()).unwrap();
    fs::write(&script_path, "test('demo T01 and T02', async () => {});\n").unwrap();

    // Manifest omits T02
    let manifest_dir = dir.join(".prism").join("reviews").join("m1-release");
    fs::create_dir_all(&manifest_dir).unwrap();
    let manifest = DemoManifest {
        milestone_id: "m1-release".into(),
        playwright_script: "e2e/standup-m1-release.spec.ts".into(),
        title: Some("Incomplete Demo".into()),
        segments: vec![DemoSegment {
            ticket_id: "T01".into(),
            title: "Shell bootstrap".into(),
            narration: "Walkthrough of T01.".into(),
            playwright_step: Some("demo:T01".into()),
        }],
    };
    fs::write(
        manifest_dir.join("demo-manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let output = prism_bin()
        .args(["review", "generate", "m1-release"])
        .current_dir(&dir)
        .output()
        .expect("run prism review generate");

    assert!(!output.status.success(), "expected coverage gate failure");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("T02"),
        "stderr should report missing ticket T02: {stderr}"
    );
    assert!(
        !manifest_dir.join("standup-review.webm").exists(),
        "must not write review artifact when coverage gate fails"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_review_generate_runs_mock_pipeline_and_updates_dag_artifact() {
    let dir = temp_dir("mock-ok");
    write_workspace(&dir, true, "mock");

    let script_path = dir.join("e2e").join("standup-m1-release.spec.ts");
    fs::create_dir_all(script_path.parent().unwrap()).unwrap();
    fs::write(
        &script_path,
        "test('demo:T01 and demo:T02', async () => {});\n",
    )
    .unwrap();

    let manifest_dir = dir.join(".prism").join("reviews").join("m1-release");
    fs::create_dir_all(&manifest_dir).unwrap();
    let manifest = DemoManifest {
        milestone_id: "m1-release".into(),
        playwright_script: "e2e/standup-m1-release.spec.ts".into(),
        title: Some("Complete Release Demo".into()),
        segments: vec![
            DemoSegment {
                ticket_id: "T01".into(),
                title: "Shell bootstrap".into(),
                narration: "First we show T01 shell bootstrap.".into(),
                playwright_step: Some("demo:T01".into()),
            },
            DemoSegment {
                ticket_id: "T02".into(),
                title: "Document parser".into(),
                narration: "Next we show T02 document parser.".into(),
                playwright_step: Some("demo:T02".into()),
            },
        ],
    };
    fs::write(
        manifest_dir.join("demo-manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();

    let output = prism_bin()
        .args(["review", "generate", "m1-release"])
        .current_dir(&dir)
        .output()
        .expect("run prism review generate");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "expected success, stderr: {stderr}"
    );
    assert!(stdout.contains("m1-release"), "stdout: {stdout}");
    assert!(stdout.contains("T01, T02"), "stdout: {stdout}");

    let review_video = manifest_dir.join("standup-review.webm");
    let review_manifest_path = manifest_dir.join("review-manifest.json");
    assert!(review_video.is_file(), "standup-review.webm should exist");
    assert!(
        review_manifest_path.is_file(),
        "review-manifest.json should exist"
    );

    let artifact_manifest: ReviewArtifactManifest =
        serde_json::from_str(&fs::read_to_string(&review_manifest_path).unwrap()).unwrap();
    assert_eq!(artifact_manifest.tts_engine, "mock");
    assert_eq!(artifact_manifest.covered_tickets, vec!["T01", "T02"]);
    assert_eq!(artifact_manifest.narration_tracks.len(), 2);

    // Verify DAG milestone was updated with standup_review_artifact
    let updated_dag =
        TicketDag::load_from_file(dir.join(".prism").join("tickets-dag.json")).unwrap();
    let m1 = updated_dag
        .milestones
        .iter()
        .find(|m| m.id == "m1-release")
        .unwrap();
    assert_eq!(
        m1.standup_review_artifact.as_deref(),
        Some(".prism/reviews/m1-release/standup-review.webm")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[path = "support/tempdir.rs"]
mod tempdir;
