#![cfg_attr(not(unix), allow(unused_imports, dead_code))] // the tests that use these are unix-only
use prism_core::{
    launch_workspace_app, load_run_state, parse_claude_models_from_help_and_settings,
    resolve_antigravity_binary_in_path, resolve_ticket_escalation, run_orchestrator,
    run_state_path, save_run_state, AgentSignal, CommandExecutionLog, CommandRunner, DemoManifest,
    DemoSegment, HarnessAdapter, HarnessCommandSpec, HarnessError, HarnessInvocation,
    HarnessOutput, LaunchMode, PrismConfig, RunStatus, RunnerOptions, ShellCommandRunner,
    TicketDag, TicketStatus, WorktreeManager,
};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    let dir = tempdir::registered(format!(
        "prism-s7-{prefix}-{}-{nanos}-{}",
        std::process::id(),
        tempdir::seq()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn init_temp_git_repo(prefix: &str) -> PathBuf {
    let dir = temp_dir(prefix);
    run_git(&dir, &["init"]);
    run_git(&dir, &["config", "user.name", "PRISM Slice 7 Test"]);
    run_git(&dir, &["config", "user.email", "prism-s7@example.com"]);
    fs::write(dir.join("README.md"), "# Slice 7 Test Repo\n").unwrap();
    run_git(&dir, &["add", "README.md"]);
    run_git(&dir, &["commit", "-m", "initial commit"]);
    dir
}

fn write_agent_specs(repo: &Path) {
    let agents = repo.join(".prism").join("agents");
    fs::create_dir_all(&agents).unwrap();
    for (name, body) in [
        ("discovery-grill-me.md", "# Discovery\n"),
        ("spec-architect.md", "# Spec\n"),
        ("slice-planner.md", "# Planner\n"),
        ("tdd-author.md", "# TDD Author\nWrite failing tests.\n"),
        ("implementer.md", "# Implementer\nMake tests green.\n"),
        ("qa-style-reviewer.md", "# QA\nVerify linters and tests.\n"),
        (
            "vision-e2e.md",
            "# Vision E2E\nVerify milestone end-to-end.\n",
        ),
    ] {
        fs::write(agents.join(name), body).unwrap();
    }
}

fn write_config(repo: &Path, qa_required_cmds: &[&str], standup_enabled: bool) {
    let cmds_toml = qa_required_cmds
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let cfg = format!(
        r#"
[harness]
active = "opencode"
skills = ["prism-orchestrator-cli"]
mcp_servers = []

[runner]
max_human_wait_secs = 0
# This file tests QA blocking on its own required commands (cargo test is heavy).
dedupe_gate_commands = false

[planning]
default_model = "claude-agent/claude-sonnet-5"
default_execution_model = "inkling-2-mini"
generic_prompt_due_diligence = true
ui_default_profile = "facet-mui-vscode-dense"

[context_limits]
default = 100000
"claude-agent/claude-sonnet-5" = 150000
inkling-2-mini = 90000

[models]
allowed = []
denied = []

[models.aliases]
planning = "claude-agent/claude-sonnet-5"
fast = "inkling-2-mini"
e2e_vision = "claude-agent/claude-sonnet-5"

[git]
use_worktrees = true
worktree_root = ".prism/worktrees"
stable_tag_prefix = "prism-stable-"

[acceptance]
enabled = false

[ui]
theme = "dark+"
chrome_budget_px = 122
command_palette_shortcuts = ["Ctrl+P", "Ctrl+K"]
orthogonal_gantt_connectors = true

[standup_review]
enabled = {standup_enabled}
tts_engine = "mock"
tts_voice = "af_heart"
output_dir = ".prism/reviews"
require_all_milestone_slices = true

[state_machines.planning]
policy = "back_any_forward_one"

[[state_machines.planning.states]]
id = "discovery"
label = "Discovery"
agent_spec = ".prism/agents/discovery-grill-me.md"

[state_machines.implementation]
policy = "back_any_forward_one"

[[state_machines.implementation.states]]
id = "make_it_red"
label = "Make it red"
agent_spec = ".prism/agents/tdd-author.md"

[[state_machines.implementation.states]]
id = "make_it_green"
label = "Make it green"
agent_spec = ".prism/agents/implementer.md"

[[state_machines.implementation.states]]
id = "perform_qa"
label = "Perform QA"
agent_spec = ".prism/agents/qa-style-reviewer.md"
required_commands = [{cmds_toml}]

[[state_machines.implementation.states]]
id = "vision_e2e"
label = "Vision E2E"
agent_spec = ".prism/agents/vision-e2e.md"
"#
    );
    fs::write(repo.join("prism.config.toml"), cfg).unwrap();
}

#[derive(Debug, Clone)]
struct RecordedCall {
    ticket_id: Option<String>,
    milestone_id: Option<String>,
    state_id: Option<String>,
    model: Option<String>,
    visual_tier: Option<String>,
    domain_profile: Option<String>,
    prompt: String,
}

type SignalFn = Box<dyn Fn(&HarnessInvocation, usize) -> AgentSignal + Send + Sync>;

struct ScriptedMockHarness {
    calls: Arc<Mutex<Vec<RecordedCall>>>,
    write_slice_file: bool,
    signal_fn: SignalFn,
}

impl ScriptedMockHarness {
    fn new(write_slice_file: bool, signal_fn: SignalFn) -> Self {
        Self {
            calls: Arc::new(Mutex::new(Vec::new())),
            write_slice_file,
            signal_fn,
        }
    }

    fn recorded_calls(&self) -> Vec<RecordedCall> {
        self.calls.lock().unwrap().clone()
    }
}

fn env_val(inv: &HarnessInvocation, key: &str) -> Option<String> {
    inv.env
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
}

impl HarnessAdapter for ScriptedMockHarness {
    fn name(&self) -> &str {
        "mock-harness"
    }

    fn build_command(&self, invocation: &HarnessInvocation) -> HarnessCommandSpec {
        HarnessCommandSpec {
            program: PathBuf::from("mock-harness"),
            args: vec![invocation.prompt.clone()],
            working_dir: invocation.working_dir.clone(),
            env: invocation.env.clone(),
        }
    }

    fn invoke(&self, invocation: &HarnessInvocation) -> Result<HarnessOutput, HarnessError> {
        let ticket_id = env_val(invocation, "PRISM_TICKET_ID");
        let milestone_id = env_val(invocation, "PRISM_MILESTONE_ID");
        let state_id = env_val(invocation, "PRISM_STATE_ID");
        let visual_tier = env_val(invocation, "PRISM_VISUAL_TIER");
        let domain_profile = env_val(invocation, "PRISM_DOMAIN_PROFILE");

        if self.write_slice_file {
            if let (Some(ref tid), Some(ref sid)) = (&ticket_id, &state_id) {
                if sid == "make_it_green" {
                    fs::write(
                        invocation.working_dir.join(format!("slice-{tid}.txt")),
                        format!("implemented {tid}\n"),
                    )
                    .expect("write slice file in isolated worktree");
                }
            }
        }

        let call_index = {
            let mut guard = self.calls.lock().unwrap();
            let idx = guard.len();
            guard.push(RecordedCall {
                ticket_id,
                milestone_id,
                state_id,
                model: invocation.model.clone(),
                visual_tier,
                domain_profile,
                prompt: invocation.prompt.clone(),
            });
            idx
        };

        let signal = (self.signal_fn)(invocation, call_index);
        let stdout = serde_json::to_string(&signal).unwrap();
        Ok(HarnessOutput {
            exit_code: Some(0),
            stdout,
            stderr: String::new(),
            signal,
            usage: None,
            session_id: None,
            permission_denials: vec![],
        })
    }

    fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
        Ok(vec![
            "claude-agent/claude-sonnet-5".into(),
            "inkling-2-mini".into(),
        ])
    }
}

struct MockCommandRunner {
    results: HashMap<String, i32>,
}

impl CommandRunner for MockCommandRunner {
    fn run_command(&self, command: &str, working_dir: &Path) -> CommandExecutionLog {
        // The clean integration checkout PRISM makes to tell a broken base from a broken slice.
        let base_check = working_dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("basecheck-"));
        let code = if base_check {
            0
        } else {
            self.results.get(command).copied().unwrap_or(0)
        };
        CommandExecutionLog {
            timed_out_after_secs: None,
            command: command.to_string(),
            exit_code: Some(code),
            success: code == 0,
            stdout: if code == 0 {
                "ok".into()
            } else {
                String::new()
            },
            stderr: if code == 0 {
                String::new()
            } else {
                format!("command `{command}` failed with exit {code}")
            },
        }
    }
}

#[test]
fn multi_wave_parallel_execution_merges_worktrees_and_runs_milestone_only_vision_e2e_with_standup()
{
    let repo = init_temp_git_repo("parallel-waves-milestone");
    write_agent_specs(&repo);
    write_config(&repo, &["true"], true);

    let dag_json = r#"{
      "project_id": "s7-parallel",
      "project_name": "Slice 7 Parallel Demo",
      "domain_profile": "cli_script",
      "architectural_layers": ["Core", "CLI"],
      "output_layers": ["CLI"],
      "tickets": [
        {
          "id": "T01",
          "title": "Wave 0 Slice A",
          "description": "First parallel slice",
          "status": "queued",
          "depends_on": [],
          "layers_impacted": ["Core", "CLI"],
          "implementation_state": "make_it_red",
          "milestone_id": "m1-cli",
          "model_assignment": { "model": "fast", "rationale": "Fast tier slice" }
        },
        {
          "id": "T02",
          "title": "Wave 0 Slice B",
          "description": "Second parallel slice",
          "status": "queued",
          "depends_on": [],
          "layers_impacted": ["Core", "CLI"],
          "implementation_state": "make_it_red",
          "milestone_id": "m1-cli",
          "model_assignment": { "model": "fast", "rationale": "Fast tier slice" }
        },
        {
          "id": "T03",
          "title": "Wave 1 Integration Slice",
          "description": "Depends on T01 and T02",
          "status": "queued",
          "depends_on": ["T01", "T02"],
          "layers_impacted": ["Core", "CLI"],
          "implementation_state": "make_it_red",
          "milestone_id": "m1-cli",
          "model_assignment": { "model": "fast", "rationale": "Combines T01 and T02" }
        }
      ],
      "milestones": [
        {
          "id": "m1-cli",
          "version": "v0.2.0",
          "label": "CLI MVP",
          "required_tickets": ["T01", "T02", "T03"],
          "vision_e2e_passed": false,
          "stable_git_tag": null,
          "standup_review_artifact": null
        }
      ]
    }"#;
    fs::write(repo.join(".prism/tickets-dag.json"), dag_json).unwrap();

    // Provide Slice 5 stand-up demo manifest covering all milestone tickets
    let script_path = repo.join("e2e/standup-m1-cli.spec.ts");
    fs::create_dir_all(script_path.parent().unwrap()).unwrap();
    fs::write(&script_path, "test('demo T01 T02 T03', async () => {});\n").unwrap();
    let manifest_dir = repo.join(".prism/reviews/m1-cli");
    fs::create_dir_all(&manifest_dir).unwrap();
    let manifest = DemoManifest {
        milestone_id: "m1-cli".into(),
        playwright_script: "e2e/standup-m1-cli.spec.ts".into(),
        title: Some("CLI MVP Demo".into()),
        segments: vec![
            DemoSegment {
                ticket_id: "T01".into(),
                title: "Slice A".into(),
                narration: "Demo T01".into(),
                playwright_step: Some("demo:T01".into()),
            },
            DemoSegment {
                ticket_id: "T02".into(),
                title: "Slice B".into(),
                narration: "Demo T02".into(),
                playwright_step: Some("demo:T02".into()),
            },
            DemoSegment {
                ticket_id: "T03".into(),
                title: "Integration".into(),
                narration: "Demo T03".into(),
                playwright_step: Some("demo:T03".into()),
            },
        ],
    };
    fs::write(
        manifest_dir.join("demo-manifest.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();

    // Commit workspace config so integration branch is clean for worktree merges
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "setup workspace"]);

    let harness = ScriptedMockHarness::new(
        true,
        Box::new(|_inv, _| AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            target_state: None,
            summary: "step complete".into(),
            notes: None,
        }),
    );

    let opts = RunnerOptions {
        max_parallel: 2,
        ..RunnerOptions::default()
    };
    let final_state = run_orchestrator(&repo, &opts, &harness, &ShellCommandRunner)
        .expect("parallel orchestrator run succeeds");

    assert_eq!(final_state.status, RunStatus::Completed);
    assert_eq!(final_state.domain_profile, "cli_script");
    assert!(run_state_path(&repo).is_file());

    // All 3 slices merged cleanly into integration branch & worktrees cleaned
    for tid in ["T01", "T02", "T03"] {
        assert!(
            repo.join(format!("slice-{tid}.txt")).is_file(),
            "merged file slice-{tid}.txt missing from integration branch"
        );
        assert!(
            !repo
                .join(format!(".prism/worktrees/{}", tid.to_lowercase()))
                .exists(),
            "worktree for {tid} should be cleaned after merge"
        );
    }

    // Verify two-tier visual verification and domain_profile propagation
    let calls = harness.recorded_calls();
    let slice_calls: Vec<&RecordedCall> = calls.iter().filter(|c| c.ticket_id.is_some()).collect();
    let milestone_calls: Vec<&RecordedCall> =
        calls.iter().filter(|c| c.milestone_id.is_some()).collect();

    // Every per-slice call used resolved `fast` -> `inkling-2-mini` and forwarded `cli_script`
    assert_eq!(slice_calls.len(), 9, "3 slices x 3 states = 9 calls");
    for call in &slice_calls {
        assert_eq!(call.model.as_deref(), Some("inkling-2-mini"));
        assert_eq!(call.domain_profile.as_deref(), Some("cli_script"));
        assert!(call.prompt.contains("Domain profile: cli_script"));
        assert_ne!(
            call.state_id.as_deref(),
            Some("vision_e2e"),
            "vision_e2e must NEVER run per individual slice"
        );
        if call.state_id.as_deref() == Some("make_it_green") {
            assert_eq!(call.visual_tier.as_deref(), Some("slice_mini_visual_check"));
        }
    }

    // Milestone-only Vision E2E ran STRICTLY ONCE on `e2e_vision` -> `claude-agent/claude-sonnet-5`
    assert_eq!(milestone_calls.len(), 1);
    assert_eq!(milestone_calls[0].milestone_id.as_deref(), Some("m1-cli"));
    assert_eq!(
        milestone_calls[0].model.as_deref(),
        Some("claude-agent/claude-sonnet-5")
    );
    assert_eq!(
        milestone_calls[0].visual_tier.as_deref(),
        Some("milestone_vision_e2e")
    );
    assert_eq!(
        milestone_calls[0].domain_profile.as_deref(),
        Some("cli_script")
    );

    // Verify git tag `<stable_tag_prefix><version>` and Stand-Up Review artifact updated in DAG
    let tags = run_git(&repo, &["tag", "--list", "prism-stable-*"]);
    assert!(
        tags.lines().any(|t| t == "prism-stable-v0.2.0"),
        "expected prism-stable-v0.2.0 tag, got: {tags}"
    );
    let updated_dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    let m1 = updated_dag
        .milestones
        .iter()
        .find(|m| m.id == "m1-cli")
        .unwrap();
    assert!(m1.vision_e2e_passed);
    assert_eq!(m1.stable_git_tag.as_deref(), Some("prism-stable-v0.2.0"));
    assert_eq!(
        m1.standup_review_artifact.as_deref(),
        Some(".prism/reviews/m1-cli/standup-review.webm")
    );

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn required_commands_block_forward_transition_on_nonzero_exit() {
    let repo = init_temp_git_repo("req-cmd-block");
    write_agent_specs(&repo);
    write_config(&repo, &["cargo clippy -- -D warnings", "cargo test"], false);

    let dag_json = r#"{
      "project_id": "s7-cmd-gate",
      "project_name": "Command Gate Test",
      "domain_profile": "library_full_repo",
      "architectural_layers": ["Core", "API"],
      "output_layers": ["API"],
      "tickets": [
        {
          "id": "T01",
          "title": "Strict QA Gate",
          "description": "Must fail when required_command exits non-zero",
          "status": "queued",
          "depends_on": [],
          "layers_impacted": ["Core", "API"],
          "implementation_state": "make_it_red",
          "milestone_id": null,
          "model_assignment": { "model": "fast", "rationale": "Small slice" }
        }
      ],
      "milestones": []
    }"#;
    fs::write(repo.join(".prism/tickets-dag.json"), dag_json).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "setup"]);

    let harness = ScriptedMockHarness::new(
        true,
        Box::new(|_inv, _| AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            target_state: None,
            summary: "agent claims done".into(),
            notes: None,
        }),
    );

    let mut cmd_results = HashMap::new();
    cmd_results.insert("cargo clippy -- -D warnings".to_string(), 0);
    cmd_results.insert("cargo test".to_string(), 101); // non-zero exit must block advance!
    let cmd_runner = MockCommandRunner {
        results: cmd_results,
    };

    let state = run_orchestrator(&repo, &RunnerOptions::default(), &harness, &cmd_runner)
        .expect("run completes with blocked ticket");

    assert_eq!(state.status, RunStatus::Blocked);
    let t01 = state.tickets.get("T01").expect("T01 in state");
    assert_eq!(t01.status, TicketStatus::Blocked);
    assert_eq!(
        t01.state_machine.current_state().id,
        "perform_qa",
        "must NOT advance past perform_qa when required_command fails"
    );
    let esc = t01.escalation.as_ref().expect("escalation recorded");
    assert_eq!(esc.kind, "required_command_failed");
    assert!(esc.reason.contains("cargo test"));
    assert!(
        !repo.join("slice-T01.txt").exists(),
        "failed QA slice must NOT merge into integration branch"
    );
    assert!(state
        .events
        .iter()
        .any(|e| e.event_type == "command_exit" && e.exit_code == Some(101)));

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn escalate_to_planning_pauses_and_resumes_cleanly_after_resolution() {
    let repo = init_temp_git_repo("escalation-resume");
    write_agent_specs(&repo);
    write_config(&repo, &[], false);

    let dag_json = r#"{
      "project_id": "s7-esc",
      "project_name": "Escalation Test",
      "domain_profile": "library_spec_only",
      "architectural_layers": ["Core", "Contract"],
      "output_layers": ["Contract"],
      "tickets": [
        {
          "id": "T01",
          "title": "Ambiguous contract slice",
          "description": "Triggers escalation on make_it_green",
          "status": "queued",
          "depends_on": [],
          "layers_impacted": ["Core", "Contract"],
          "implementation_state": "make_it_red",
          "milestone_id": null,
          "model_assignment": { "model": "fast", "rationale": "Small slice" }
        }
      ],
      "milestones": []
    }"#;
    fs::write(repo.join(".prism/tickets-dag.json"), dag_json).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "setup"]);

    let escalated_once = Arc::new(Mutex::new(false));
    let esc_flag = Arc::clone(&escalated_once);
    let harness = ScriptedMockHarness::new(
        true,
        Box::new(move |inv, _| {
            let state_id = env_val(inv, "PRISM_STATE_ID").unwrap_or_default();
            if state_id == "make_it_green" {
                let mut done = esc_flag.lock().unwrap();
                if !*done {
                    *done = true;
                    return AgentSignal::EscalateToPlanning {
                        target_planning_state: "spec_prd".into(),
                        reason: "Missing retry backoff spec".into(),
                        notes: None,
                    };
                }
            }
            AgentSignal::Advance {
                setup_commands_add: Vec::new(),
                target_state: None,
                summary: "completed after resolution".into(),
                notes: None,
            }
        }),
    );

    // 1. Initial run pauses on EscalateToPlanning
    let paused = run_orchestrator(
        &repo,
        &RunnerOptions::default(),
        &harness,
        &ShellCommandRunner,
    )
    .expect("first run pauses cleanly");
    assert_eq!(paused.status, RunStatus::Blocked);
    let t01 = paused.tickets.get("T01").unwrap();
    assert_eq!(t01.status, TicketStatus::Blocked);
    assert_eq!(t01.state_machine.current_state().id, "make_it_green");
    let esc = t01.escalation.as_ref().expect("escalation persisted");
    assert_eq!(esc.kind, "escalate_to_planning");
    assert_eq!(esc.target_planning_state.as_deref(), Some("spec_prd"));
    assert!(
        repo.join(".prism/worktrees/t01").is_dir(),
        "worktree preserved while paused"
    );

    // 2. User approves/updates plan via resolve_ticket_escalation
    let resolved_state = resolve_ticket_escalation(
        &repo,
        "T01",
        "Use exponential backoff capped at 30s.",
        None,
        None,
    )
    .expect("resolve escalation");
    assert!(
        resolved_state.tickets["T01"]
            .escalation
            .as_ref()
            .unwrap()
            .resolved
    );
    assert_eq!(resolved_state.tickets["T01"].status, TicketStatus::Queued);

    // 3. Resume run: delivers resolution note into harness prompt, finishes QA, merges & cleans
    let resumed = run_orchestrator(
        &repo,
        &RunnerOptions::default(),
        &harness,
        &ShellCommandRunner,
    )
    .expect("resumed run completes");
    assert_eq!(resumed.status, RunStatus::Completed);
    assert_eq!(resumed.tickets["T01"].status, TicketStatus::Verified);
    assert!(repo.join("slice-T01.txt").is_file());
    assert!(
        harness
            .recorded_calls()
            .iter()
            .any(|c| c.prompt.contains("Use exponential backoff capped at 30s.")),
        "resumed harness invocation must receive user escalation resolution note"
    );

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn crash_recovery_resumes_from_persisted_run_state_without_reexecuting_verified_slices() {
    let repo = init_temp_git_repo("crash-recovery");
    write_agent_specs(&repo);
    write_config(&repo, &[], false);

    let dag_json = r#"{
      "project_id": "s7-crash",
      "project_name": "Crash Recovery Test",
      "domain_profile": "ui_ux_app",
      "architectural_layers": ["Core", "UI"],
      "output_layers": ["UI"],
      "tickets": [
        {
          "id": "T01",
          "title": "Already Verified Slice",
          "description": "Completed before crash",
          "status": "verified",
          "depends_on": [],
          "layers_impacted": ["Core", "UI"],
          "implementation_state": "vision_e2e",
          "milestone_id": null,
          "model_assignment": { "model": "fast", "rationale": "Fast" }
        },
        {
          "id": "T02",
          "title": "In-Flight Interrupted Slice",
          "description": "Interrupted during make_it_green",
          "status": "in_progress",
          "depends_on": ["T01"],
          "layers_impacted": ["Core", "UI"],
          "implementation_state": "make_it_green",
          "milestone_id": null,
          "model_assignment": { "model": "fast", "rationale": "Fast" }
        }
      ],
      "milestones": []
    }"#;
    fs::write(repo.join(".prism/tickets-dag.json"), dag_json).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "setup"]);

    // Pre-create worktree for T02 and persist an interrupted Running state in run-state.json
    let wt_mgr = WorktreeManager::with_default_root(&repo);
    let wt = wt_mgr.prepare("T02").unwrap();
    let cfg = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    let mut crashed_state = prism_core::init_run_state_from_workspace(
        &repo,
        &dag,
        &repo.join(".prism/tickets-dag.json"),
        &cfg,
        2,
    )
    .unwrap();
    crashed_state.status = RunStatus::Running;
    crashed_state
        .tickets
        .get_mut("T02")
        .unwrap()
        .worktree_branch = Some(wt.branch);
    crashed_state.tickets.get_mut("T02").unwrap().worktree_path =
        Some(wt.path.display().to_string());
    save_run_state(&repo, &crashed_state).unwrap();

    let harness = ScriptedMockHarness::new(
        true,
        Box::new(|_inv, _| AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            target_state: None,
            summary: "resumed cleanly".into(),
            notes: None,
        }),
    );

    let recovered = run_orchestrator(
        &repo,
        &RunnerOptions::default(),
        &harness,
        &ShellCommandRunner,
    )
    .expect("crash recovery completes");
    assert_eq!(recovered.status, RunStatus::Completed);
    assert_eq!(recovered.tickets["T02"].status, TicketStatus::Verified);

    let calls = harness.recorded_calls();
    // T01 must NOT be re-run; T02 must resume at make_it_green -> perform_qa (never make_it_red!)
    assert!(calls.iter().all(|c| c.ticket_id.as_deref() == Some("T02")));
    let states: Vec<&str> = calls.iter().filter_map(|c| c.state_id.as_deref()).collect();
    assert_eq!(states, vec!["make_it_green", "perform_qa"]);
    assert!(repo.join("slice-T02.txt").is_file());

    // Persisted run-state.json reflects Completed state cleanly
    let reloaded = load_run_state(&repo).unwrap().expect("run-state persisted");
    assert_eq!(reloaded.status, RunStatus::Completed);

    let _ = fs::remove_dir_all(&repo);
}

#[cfg(unix)]
#[test]
fn launch_json_executes_stable_tag_in_isolated_checkout_and_experimental_on_head() {
    let repo = init_temp_git_repo("launch-runner");
    write_agent_specs(&repo);
    write_config(&repo, &[], false);

    let launch_json = r#"{
      "stable": {
        "command": "sh",
        "args": ["-c", "cat version.txt"],
        "cwd": "."
      },
      "experimental": {
        "command": "sh",
        "args": ["-c", "cat version.txt"],
        "cwd": "."
      }
    }"#;
    fs::create_dir_all(repo.join(".prism")).unwrap();
    fs::write(repo.join(".prism/launch.json"), launch_json).unwrap();
    fs::write(repo.join("version.txt"), "v1-stable-release\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "v1 stable release"]);
    run_git(&repo, &["tag", "prism-stable-v0.1.0"]);

    // Advance HEAD with experimental changes
    fs::write(repo.join("version.txt"), "v2-experimental-head\n").unwrap();
    run_git(&repo, &["add", "version.txt"]);
    run_git(&repo, &["commit", "-m", "v2 experimental"]);

    // Stable mode launches isolated checkout of prism-stable-v0.1.0 (sees v1-stable-release!)
    let stable_res =
        launch_workspace_app(&repo, LaunchMode::Stable).expect("stable launch succeeds");
    assert!(stable_res.ok);
    assert_eq!(stable_res.git_ref, "prism-stable-v0.1.0");
    assert_eq!(stable_res.stdout, "v1-stable-release");
    assert!(
        stable_res.checkout_path.contains("launch-stable-"),
        "stable must run in isolated worktree checkout: {}",
        stable_res.checkout_path
    );
    assert!(
        !Path::new(&stable_res.checkout_path).exists(),
        "isolated stable checkout should be cleaned after launch"
    );

    // Experimental mode launches HEAD in workspace root (sees v2-experimental-head!)
    let exp_res = launch_workspace_app(&repo, LaunchMode::Experimental)
        .expect("experimental launch succeeds");
    assert!(exp_res.ok);
    assert!(exp_res.git_ref.starts_with("HEAD"));
    assert_eq!(exp_res.stdout, "v2-experimental-head");

    let _ = fs::remove_dir_all(&repo);
}

#[cfg(unix)]
#[test]
fn antigravity_resolves_agy_with_fallback_and_claude_discovers_models_deterministically() {
    use std::os::unix::fs::PermissionsExt;

    let fake_bin_dir = temp_dir("agy-path");
    let agy_bin = fake_bin_dir.join("agy");
    fs::write(&agy_bin, "#!/usr/bin/env sh\necho ok\n").unwrap();
    let mut perms = fs::metadata(&agy_bin).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&agy_bin, perms).unwrap();

    // When `agy` exists on PATH -> resolves to `agy`
    let resolved_agy = resolve_antigravity_binary_in_path(Some(fake_bin_dir.as_os_str()));
    assert_eq!(resolved_agy, PathBuf::from("agy"));

    // When `agy` is absent -> falls back to `antigravity`
    let empty_dir = temp_dir("agy-empty");
    let fallback = resolve_antigravity_binary_in_path(Some(empty_dir.as_os_str()));
    assert_eq!(fallback, PathBuf::from("antigravity"));

    // Claude non-blocking model discovery from `--help` + `settings.json`
    let help = r#"
  --model <model>   Model for the current session. Use an alias for the latest
                    model (e.g. 'fable', 'opus', or 'sonnet') or a full name.
"#;
    let settings = r#"{
      "model": "opus",
      "modelSettings": {
        "claude-sonnet-5-5": { "effortLevel": "medium" },
        "claude-fable-5-1": { "effortLevel": "xhigh" }
      }
    }"#;
    let discovered = parse_claude_models_from_help_and_settings(help, Some(settings));
    for expected in [
        "claude-fable-5-1",
        "claude-sonnet-5-5",
        "fable",
        "haiku",
        "opus",
        "sonnet",
    ] {
        assert!(
            discovered.iter().any(|m| m == expected),
            "expected '{expected}' in {discovered:?}"
        );
    }

    let _ = fs::remove_dir_all(&fake_bin_dir);
    let _ = fs::remove_dir_all(&empty_dir);
}

#[cfg(unix)]
#[test]
fn cli_prism_run_executes_dag_via_mock_custom_harness() {
    use std::os::unix::fs::PermissionsExt;

    let repo = init_temp_git_repo("cli-prism-run");
    write_agent_specs(&repo);

    let mock_harness = repo.join("mock-agent.sh");
    fs::write(
        &mock_harness,
        r#"#!/usr/bin/env sh
set -eu
if [ "${PRISM_STATE_ID:-}" = "make_it_green" ]; then
  echo "cli run ok" > "cli-${PRISM_TICKET_ID}.txt"
fi
echo '{"signal": "advance", "summary": "mock cli step ok"}'
"#,
    )
    .unwrap();
    let mut perms = fs::metadata(&mock_harness).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&mock_harness, perms).unwrap();

    let cfg = format!(
        r#"
[harness]
active = "custom"
binary_path = "{}"

[runner]
max_human_wait_secs = 0

[planning]
default_model = "claude-agent/claude-sonnet-5"
default_execution_model = "inkling-2-mini"
ui_default_profile = "facet-mui-vscode-dense"

[context_limits]
default = 100000
"claude-agent/claude-sonnet-5" = 150000
inkling-2-mini = 90000

[models]
allowed = []
denied = []

[models.aliases]
planning = "claude-agent/claude-sonnet-5"
fast = "inkling-2-mini"
e2e_vision = "claude-agent/claude-sonnet-5"

[git]
use_worktrees = true
worktree_root = ".prism/worktrees"
stable_tag_prefix = "prism-stable-"

[acceptance]
enabled = false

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
agent_spec = ".prism/agents/discovery-grill-me.md"

[state_machines.implementation]
policy = "back_any_forward_one"

[[state_machines.implementation.states]]
id = "make_it_red"
label = "Make it red"
agent_spec = ".prism/agents/tdd-author.md"

[[state_machines.implementation.states]]
id = "make_it_green"
label = "Make it green"
agent_spec = ".prism/agents/implementer.md"

[[state_machines.implementation.states]]
id = "perform_qa"
label = "Perform QA"
agent_spec = ".prism/agents/qa-style-reviewer.md"
required_commands = ["true"]

[[state_machines.implementation.states]]
id = "vision_e2e"
label = "Vision E2E"
agent_spec = ".prism/agents/vision-e2e.md"
"#,
        mock_harness.display()
    );
    fs::write(repo.join("prism.config.toml"), cfg).unwrap();

    let dag_json = r#"{
      "project_id": "cli-run-demo",
      "project_name": "CLI Run Demo",
      "domain_profile": "cli_script",
      "architectural_layers": ["Core", "CLI"],
      "output_layers": ["CLI"],
      "tickets": [
        {
          "id": "T01",
          "title": "Single CLI Slice",
          "description": "Verify prism run subcommand",
          "status": "queued",
          "depends_on": [],
          "layers_impacted": ["Core", "CLI"],
          "implementation_state": "make_it_red",
          "milestone_id": "m1",
          "model_assignment": { "model": "fast", "rationale": "Fast slice" }
        }
      ],
      "milestones": [
        {
          "id": "m1",
          "version": "v0.1.0",
          "label": "Initial",
          "required_tickets": ["T01"],
          "vision_e2e_passed": false,
          "stable_git_tag": null
        }
      ]
    }"#;
    fs::write(repo.join(".prism/tickets-dag.json"), dag_json).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init cli run workspace"]);

    let out = Command::new(env!("CARGO_BIN_EXE_prism"))
        .args(["run", "--max-parallel", "2"])
        .current_dir(&repo)
        .output()
        .expect("run prism run");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "prism run failed: stderr={stderr}");
    assert!(stdout.contains("PRISM Run: Completed"), "stdout: {stdout}");
    assert!(stdout.contains("1 verified"), "stdout: {stdout}");
    // One terse progress line per notable event, so `> run.log` is useful.
    let progress: Vec<&str> = stdout.lines().filter(|l| l.starts_with('[')).collect();
    assert!(
        progress.iter().any(|l| l.contains("Dispatching T01")),
        "stdout: {stdout}"
    );
    assert!(
        progress.iter().any(|l| l.contains("Merged")),
        "stdout: {stdout}"
    );
    assert!(
        progress.iter().all(|l| !l.contains(repo.to_str().unwrap())),
        "no checkout paths in progress lines: {stdout}"
    );
    assert!(repo.join("cli-T01.txt").is_file());
    assert!(run_state_path(&repo).is_file());

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn parallel_wave_merge_conflict_auto_regresses_and_resolves_cleanly() {
    let repo = init_temp_git_repo("parallel-merge-conflict");
    write_agent_specs(&repo);
    write_config(&repo, &[], false);

    fs::write(repo.join("shared.txt"), "base-line\n").unwrap();
    let dag_json = r#"{
      "project_id": "conflict-demo",
      "project_name": "Conflict Demo",
      "domain_profile": "cli_script",
      "architectural_layers": ["Core", "CLI"],
      "output_layers": ["CLI"],
      "tickets": [
        {
          "id": "T01",
          "title": "Slice One",
          "description": "Modify shared.txt",
          "status": "queued",
          "depends_on": [],
          "layers_impacted": ["Core", "CLI"],
          "implementation_state": "make_it_red",
          "milestone_id": null,
          "model_assignment": { "model": "fast", "rationale": "Fast" }
        },
        {
          "id": "T02",
          "title": "Slice Two",
          "description": "Modify shared.txt in parallel",
          "status": "queued",
          "depends_on": [],
          "layers_impacted": ["Core", "CLI"],
          "implementation_state": "make_it_red",
          "milestone_id": null,
          "model_assignment": { "model": "fast", "rationale": "Fast" }
        }
      ],
      "milestones": []
    }"#;
    fs::create_dir_all(repo.join(".prism")).unwrap();
    fs::write(repo.join(".prism/tickets-dag.json"), dag_json).unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "init conflict demo"]);

    let harness = ScriptedMockHarness::new(
        false,
        Box::new(|inv, _call_idx| {
            let ticket_id = inv
                .env
                .iter()
                .find(|(k, _)| k == "PRISM_TICKET_ID")
                .map(|(_, v)| v.as_str())
                .unwrap_or("");
            let state_id = inv
                .env
                .iter()
                .find(|(k, _)| k == "PRISM_STATE_ID")
                .map(|(_, v)| v.as_str())
                .unwrap_or("");

            if state_id == "make_it_green" {
                let shared = inv.working_dir.join("shared.txt");
                if inv.prompt.contains("AUTOMATIC MERGE-CONFLICT RESOLUTION") {
                    // Conflict markers must be present in shared.txt
                    let raw = fs::read_to_string(&shared).unwrap_or_default();
                    assert!(
                        raw.contains("<<<<<<<") && raw.contains(">>>>>>>"),
                        "expected git conflict markers in shared.txt, got: {raw}"
                    );
                    fs::write(&shared, "slice-T01\nslice-T02\n").unwrap();
                    run_git(&inv.working_dir, &["add", "shared.txt"]);
                    run_git(&inv.working_dir, &["commit", "--no-edit"]);
                } else {
                    // Delay T02 slightly so T01 deterministically merges first
                    if ticket_id == "T02" {
                        std::thread::sleep(std::time::Duration::from_millis(120));
                    }
                    fs::write(&shared, format!("slice-{ticket_id}\n")).unwrap();
                }
            }

            AgentSignal::Advance {
                setup_commands_add: Vec::new(),
                target_state: None,
                summary: format!("{ticket_id} {state_id} ok"),
                notes: None,
            }
        }),
    );

    let opts = RunnerOptions {
        max_parallel: 2,
        ..RunnerOptions::default()
    };
    let final_state = run_orchestrator(&repo, &opts, &harness, &ShellCommandRunner)
        .expect("parallel conflict recovery completes cleanly");
    assert_eq!(final_state.status, RunStatus::Completed);
    assert_eq!(final_state.tickets["T01"].status, TicketStatus::Verified);
    assert_eq!(final_state.tickets["T02"].status, TicketStatus::Verified);

    let merged_content = fs::read_to_string(repo.join("shared.txt")).unwrap();
    assert!(
        merged_content.contains("slice-T01"),
        "missing T01: {merged_content}"
    );
    assert!(
        merged_content.contains("slice-T02"),
        "missing T02: {merged_content}"
    );
    assert!(
        final_state
            .events
            .iter()
            .any(|ev| ev.message.contains("Merge conflict with")),
        "expected merge conflict regression event in run log"
    );

    let _ = fs::remove_dir_all(&repo);
}

#[path = "support/tempdir.rs"]
mod tempdir;
