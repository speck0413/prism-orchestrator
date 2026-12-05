//! Phase 2 hardening: ticket board (1), autonomous planner (2), test-strategy flows (3) and
//! token efficiency (4). Every agent and command here is a fake; nothing touches the network.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))] // the tests that use these are unix-only

use prism_core::{
    append_board_entry, board_archive_path, compact_board_with_limits, load_run_state,
    parse_agent_signal, read_board, render_prism_cli_skill, render_prompt_sections,
    resolve_milestone_block, resolve_ticket_escalation, run_orchestrator, AgentSignal, BoardEntry,
    BoardKind, CliHarnessAdapter, CommandExecutionLog, CommandRunner, HarnessAdapter,
    HarnessCommandSpec, HarnessError, HarnessInvocation, HarnessKind, HarnessOutput, PrismConfig,
    RunStatus, RunnerOptions, StateMachine, StateRole, TestStrategy, ThreadContext, TicketDag,
    TicketStatus, TokenUsage,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------------------------

fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    let dir = tempdir::registered(format!(
        "prism-p2-{prefix}-{}-{nanos}-{}",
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

/// The e2e_only machine written out explicitly.
const E2E_STATES: &str = r#"
[state_machines.implementation]
policy = "back_any_forward_one"

[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement + E2E tests"
agent_spec = ".prism/agents/e2e-implementer.md"

[[state_machines.implementation.states]]
id = "perform_qa"
role = "qa"
label = "QA"
agent_spec = ".prism/agents/e2e-qa-reviewer.md"

[[state_machines.implementation.states]]
id = "vision_e2e"
role = "milestone_e2e"
label = "Milestone E2E"
agent_spec = ".prism/agents/vision-e2e.md"
"#;

struct Cfg<'a> {
    harness: &'a str,
    /// Extra keys inside `[planning]`.
    planning_extra: &'a str,
    /// Body of the `[runner]` section.
    runner: &'a str,
    /// Extra keys inside `[git]`.
    git_extra: &'a str,
    /// The whole `[state_machines.implementation]` part (may be empty).
    implementation: &'a str,
}

impl Default for Cfg<'_> {
    fn default() -> Self {
        Self {
            harness: "active = \"opencode\"",
            planning_extra: "",
            runner: "",
            git_extra: "",
            implementation: E2E_STATES,
        }
    }
}

fn write_config(repo: &Path, cfg: &Cfg<'_>) {
    let text = format!(
        r#"
[harness]
{harness}

[planning]
default_model = "claude-agent/claude-sonnet-5"
default_execution_model = "inkling-2-mini"
ui_default_profile = "facet-mui-vscode-dense"
{planning_extra}

[context_limits]
default = 100000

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
{git_extra}

[acceptance]
enabled = false

[ui]
theme = "dark+"
chrome_budget_px = 122
command_palette_shortcuts = ["Ctrl+P"]
orthogonal_gantt_connectors = true

[runner]
max_human_wait_secs = 0
{runner}

[state_machines.planning]
policy = "back_any_forward_one"

[[state_machines.planning.states]]
id = "discovery"
label = "Discovery"
agent_spec = ".prism/agents/discovery-grill-me.md"
{implementation}
"#,
        harness = cfg.harness,
        planning_extra = cfg.planning_extra,
        git_extra = cfg.git_extra,
        runner = cfg.runner,
        implementation = cfg.implementation,
    );
    fs::write(repo.join("prism.config.toml"), text).unwrap();
}

fn write_dag(repo: &Path, tickets: &[(&str, &[&str])], milestone: Option<&str>) {
    let ticket_values: Vec<serde_json::Value> = tickets
        .iter()
        .map(|(id, deps)| {
            serde_json::json!({
                "id": id,
                "title": format!("Slice {id}"),
                "description": format!("Acceptance criteria for {id}"),
                "status": "queued",
                "depends_on": deps,
                "layers_impacted": ["Core", "CLI"],
                "implementation_state": "implement",
                "milestone_id": milestone,
                "worktree_branch": null,
                "model_assignment": { "model": "fast", "rationale": "small slice" }
            })
        })
        .collect();
    let milestones: Vec<serde_json::Value> = milestone
        .map(|m| {
            vec![serde_json::json!({
                "id": m,
                "version": "v0.1.0",
                "label": "First release",
                "required_tickets": tickets.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
                "vision_e2e_passed": false,
                "stable_git_tag": null
            })]
        })
        .unwrap_or_default();
    let dag = serde_json::json!({
        "project_id": "phase2",
        "project_name": "Phase 2",
        "domain_profile": "cli_script",
        "architectural_layers": ["Core", "CLI"],
        "output_layers": ["CLI"],
        "tickets": ticket_values,
        "milestones": milestones
    });
    fs::create_dir_all(repo.join(".prism")).unwrap();
    fs::write(
        repo.join(".prism/tickets-dag.json"),
        serde_json::to_string_pretty(&dag).unwrap(),
    )
    .unwrap();
}

const AGENT_SPECS: [&str; 7] = [
    "discovery-grill-me.md",
    "tdd-author.md",
    "implementer.md",
    "qa-style-reviewer.md",
    "vision-e2e.md",
    "e2e-implementer.md",
    "e2e-qa-reviewer.md",
];

/// Temp git repo with agent specs, config and DAG committed (runtime state ignored).
fn init_workspace(
    prefix: &str,
    cfg: &Cfg<'_>,
    tickets: &[(&str, &[&str])],
    milestone: Option<&str>,
) -> PathBuf {
    let repo = temp_dir(prefix);
    run_git(&repo, &["init", "-q"]);
    run_git(&repo, &["config", "user.name", "PRISM Phase 2 Test"]);
    run_git(&repo, &["config", "user.email", "prism-phase2@example.com"]);
    fs::write(repo.join("README.md"), "# Phase 2 Test Repo\n").unwrap();
    fs::write(
        repo.join(".gitignore"),
        ".prism/state/\n.prism/worktrees/\n.prism/cache/\n",
    )
    .unwrap();
    let agents = repo.join(".prism").join("agents");
    fs::create_dir_all(&agents).unwrap();
    for name in AGENT_SPECS {
        fs::write(agents.join(name), format!("# {name}\n")).unwrap();
    }
    write_config(&repo, cfg);
    write_dag(&repo, tickets, milestone);
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "setup"]);
    repo
}

fn env_val(inv: &HarnessInvocation, key: &str) -> String {
    inv.env
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

#[derive(Debug, Clone)]
struct Call {
    ticket: String,
    milestone: String,
    /// `PRISM_STATE_ID` (`planner` for a planner intervention).
    state: String,
    planner_subject: String,
    model: String,
    working_dir: PathBuf,
    prompt: String,
}

/// What a scripted agent answers: optional text before the signal line, the signal, usage.
struct Reply {
    text: String,
    signal: AgentSignal,
    usage: Option<TokenUsage>,
}

type Script = Box<dyn Fn(&HarnessInvocation, usize) -> Result<Reply, HarnessError> + Send + Sync>;

/// In-process fake harness: records every invocation and answers from a script.
struct FakeHarness {
    calls: Mutex<Vec<Call>>,
    script: Script,
}

impl FakeHarness {
    fn new(script: Script) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            script,
        }
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn planner_calls(&self) -> Vec<Call> {
        self.calls()
            .into_iter()
            .filter(|c| c.state == "planner")
            .collect()
    }

    fn states_for(&self, ticket: &str) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|c| c.ticket == ticket)
            .map(|c| c.state)
            .collect()
    }
}

fn advance_with(summary: &str) -> Result<Reply, HarnessError> {
    Ok(Reply {
        text: String::new(),
        signal: AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            same_failure_as_last: false,
            target_state: None,
            summary: summary.into(),
            notes: None,
        },
        usage: None,
    })
}

fn advance() -> Result<Reply, HarnessError> {
    advance_with("ok")
}

fn regress(target: &str, reason: &str) -> Result<Reply, HarnessError> {
    Ok(Reply {
        text: String::new(),
        signal: AgentSignal::Regress {
            target_state: target.into(),
            reason: reason.into(),
            notes: None,
            scope: None,
        },
        usage: None,
    })
}

fn escalate(reason: &str) -> Result<Reply, HarnessError> {
    Ok(Reply {
        text: String::new(),
        signal: AgentSignal::EscalateToPlanning {
            target_planning_state: "decomposition".into(),
            reason: reason.into(),
            notes: None,
        },
        usage: None,
    })
}

/// A planner answer: the plan in a fenced JSON block, then the usual signal.
fn plan(plan_json: serde_json::Value) -> Result<Reply, HarnessError> {
    Ok(Reply {
        text: format!(
            "I looked at the thread.\n```json\n{}\n```\n",
            serde_json::to_string_pretty(&plan_json).unwrap()
        ),
        signal: AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            same_failure_as_last: false,
            target_state: None,
            summary: "plan ready".into(),
            notes: None,
        },
        usage: None,
    })
}

impl HarnessAdapter for FakeHarness {
    fn name(&self) -> &str {
        "fake-harness"
    }

    fn build_command(&self, invocation: &HarnessInvocation) -> HarnessCommandSpec {
        HarnessCommandSpec {
            program: PathBuf::from("fake-harness"),
            args: vec![],
            working_dir: invocation.working_dir.clone(),
            env: invocation.env.clone(),
        }
    }

    fn invoke(&self, invocation: &HarnessInvocation) -> Result<HarnessOutput, HarnessError> {
        let index = {
            let mut calls = self.calls.lock().unwrap_or_else(|e| e.into_inner());
            calls.push(Call {
                ticket: env_val(invocation, "PRISM_TICKET_ID"),
                milestone: env_val(invocation, "PRISM_MILESTONE_ID"),
                state: env_val(invocation, "PRISM_STATE_ID"),
                planner_subject: env_val(invocation, "PRISM_PLANNER_SUBJECT"),
                model: invocation.model.clone().unwrap_or_default(),
                working_dir: invocation.working_dir.clone(),
                prompt: invocation.prompt.clone(),
            });
            calls.len() - 1
        };
        let reply = (self.script)(invocation, index)?;
        Ok(HarnessOutput {
            exit_code: Some(0),
            stdout: format!(
                "{}{}",
                reply.text,
                serde_json::to_string(&reply.signal).unwrap()
            ),
            stderr: String::new(),
            signal: reply.signal,
            usage: reply.usage,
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

type ExitFn = Box<dyn Fn(&str, &Path) -> i32 + Send + Sync>;

struct FakeCommands {
    exit: ExitFn,
}

impl FakeCommands {
    fn all_pass() -> Self {
        Self {
            exit: Box::new(|_, _| 0),
        }
    }
}

impl CommandRunner for FakeCommands {
    fn run_command(&self, command: &str, working_dir: &Path) -> CommandExecutionLog {
        // The clean integration checkout PRISM makes to tell a broken base from a broken slice
        // is healthy here and does not count as a run.
        let base_check = working_dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("basecheck-"));
        let code = if base_check {
            0
        } else {
            (self.exit)(command, working_dir)
        };
        CommandExecutionLog {
            timed_out_after_secs: None,
            log_file: None,
            tool_logs: Vec::new(),
            command: command.to_string(),
            exit_code: Some(code),
            success: code == 0,
            stdout: format!("ran {command}"),
            stderr: if code == 0 {
                String::new()
            } else {
                format!("FAILURE DETAILS for `{command}` (exit {code})")
            },
        }
    }
}

fn opts(max_parallel: usize) -> RunnerOptions {
    RunnerOptions {
        max_parallel,
        ..RunnerOptions::default()
    }
}

fn wait_until(what: &str, timeout: Duration, mut cond: impl FnMut() -> bool) {
    let start = Instant::now();
    while !cond() {
        assert!(start.elapsed() < timeout, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Poll inside a fake agent; gives up quietly so a failed expectation fails an assertion later
/// instead of hanging the run.
fn poll(timeout: Duration, mut cond: impl FnMut() -> bool) {
    let start = Instant::now();
    while !cond() && start.elapsed() < timeout {
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct ReleaseOnDrop(Arc<AtomicBool>);

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn prism(repo: &Path, args: &[&str], env: &[(&str, &str)]) -> (bool, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_prism"));
    cmd.args(args).current_dir(repo);
    for key in [
        "PRISM_TICKET_ID",
        "PRISM_STATE_ID",
        "PRISM_MODEL",
        "PRISM_MILESTONE_ID",
        "PRISM_WORKSPACE_ROOT",
    ] {
        cmd.env_remove(key);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("run prism");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

fn entries_of<'a>(board: &'a [BoardEntry], subject: &str, kind: BoardKind) -> Vec<&'a BoardEntry> {
    board
        .iter()
        .filter(|e| e.subject == subject && e.kind == kind)
        .collect()
}

#[cfg(unix)]
fn write_script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, body).expect("write script");
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
}

// ---------------------------------------------------------------------------------------------
// 1. Ticket board
// ---------------------------------------------------------------------------------------------

#[test]
fn board_1_runner_records_attempts_reviews_gates_notes_and_handoff_without_agent_help() {
    let states = E2E_STATES.replace(
        "label = \"QA\"",
        "label = \"QA\"\nrequired_commands = [\"run-e2e\"]",
    );
    let repo = init_workspace(
        "board-auto",
        &Cfg {
            runner: "dedupe_gate_commands = false",
            implementation: &states,
            ..Cfg::default()
        },
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::new(Box::new(|inv, index| {
        match env_val(inv, "PRISM_STATE_ID").as_str() {
            "implement" => {
                // The agent never mentions files: Rust must find them with git.
                fs::create_dir_all(inv.working_dir.join("src")).unwrap();
                fs::write(
                    inv.working_dir.join("src/feature.txt"),
                    format!("v{index}\n"),
                )
                .unwrap();
                Ok(Reply {
                    text: String::new(),
                    signal: AgentSignal::Advance {
                        setup_commands_add: Vec::new(),
                        same_failure_as_last: false,
                        target_state: None,
                        summary: "Added the export command".into(),
                        notes: Some(
                            "API: export(path) returns Result; touches src/feature.txt".into(),
                        ),
                    },
                    usage: None,
                })
            }
            // QA: send it back once, then approve.
            _ if index == 1 => regress("implement", "export ignores empty input"),
            _ => advance_with("criteria covered by e2e tests"),
        }
    }));

    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(
        harness.states_for("T01"),
        vec!["implement", "perform_qa", "implement", "perform_qa"]
    );

    let board = read_board(&repo).unwrap();
    // One attempt per dispatch, each with the signal and the files Rust computed.
    let attempts = entries_of(&board, "T01", BoardKind::Attempt);
    assert_eq!(attempts.len(), 4, "{board:#?}");
    assert_eq!(attempts[0].author_role, "implement");
    assert_eq!(attempts[0].state_id.as_deref(), Some("implement"));
    assert_eq!(attempts[0].author_model.as_deref(), Some("inkling-2-mini"));
    assert!(attempts[0]
        .body
        .starts_with("advance: Added the export command"));
    assert_eq!(
        attempts[0].changed_files().unwrap(),
        vec!["src/feature.txt".to_string()],
        "uncommitted files are found by git"
    );
    assert_eq!(attempts[1].author_role, "qa");
    assert!(attempts[1]
        .body
        .starts_with("regress: export ignores empty input"));
    assert!(!attempts[0].id.is_empty() && attempts[0].timestamp_epoch_secs > 0);

    // The agent's `notes` become a comment by that agent.
    let comments = entries_of(&board, "T01", BoardKind::Comment);
    assert!(
        comments
            .iter()
            .any(|c| c.author_role == "implement" && c.body.contains("export(path) returns Result")),
        "{comments:#?}"
    );

    // QA regress -> changes requested; QA advance -> approved.
    let reviews = entries_of(&board, "T01", BoardKind::Review);
    assert_eq!(reviews.len(), 2);
    assert_eq!(reviews[0].meta_str("outcome"), Some("changes_requested"));
    assert!(reviews[0].body.contains("export ignores empty input"));
    assert_eq!(reviews[1].meta_str("outcome"), Some("approved"));

    // Gate results: command, exit code, output tail (QA required command + default merge gate).
    let gates = entries_of(&board, "T01", BoardKind::Gate);
    assert!(gates.len() >= 2, "{gates:#?}");
    for gate in &gates {
        assert_eq!(gate.meta_str("command"), Some("run-e2e"));
        assert_eq!(gate.metadata["exit_code"], serde_json::json!(0));
        assert!(gate
            .meta_str("output_tail")
            .unwrap()
            .contains("ran run-e2e"));
        assert_eq!(gate.author_role, "orchestrator");
    }
    assert!(gates
        .iter()
        .any(|g| g.state_id.as_deref() == Some("merge_gate")));

    // Merge -> handoff with the implementer's summary and the final changed files.
    let handoffs = entries_of(&board, "T01", BoardKind::Handoff);
    assert_eq!(handoffs.len(), 1);
    assert_eq!(handoffs[0].body, "Added the export command");
    assert_eq!(
        handoffs[0].changed_files().unwrap(),
        vec!["src/feature.txt".to_string()]
    );

    // The next dispatches read the thread: the implementer sees QA's review, QA sees the history.
    let calls = harness.calls();
    assert!(
        !calls[0].prompt.contains("## Ticket thread"),
        "first dispatch has no thread"
    );
    let rework = &calls[2].prompt;
    assert!(rework.contains("## Ticket thread"), "{rework}");
    assert!(rework.contains(
        "[review changes_requested] qa@perform_qa: Changes requested: export ignores empty input"
    ));
    assert!(rework.contains("src/feature.txt"));
    assert!(
        rework.contains("export(path) returns Result"),
        "notes are in the thread"
    );

    // The output contract documents `notes`.
    assert!(calls[0].prompt.contains("\"notes\""));
    assert!(calls[0].prompt.contains("what other tickets must know"));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn board_1_failed_gates_conflicts_and_escalations_are_recorded() {
    let repo = init_workspace(
        "board-gates",
        &Cfg {
            git_extra: "merge_gate_commands = [\"gate-check\"]",
            runner: "max_replans_per_subject = 0",
            ..Cfg::default()
        },
        &[("T01", &[]), ("T02", &[])],
        None,
    );
    fs::write(repo.join("shared.txt"), "base\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "shared"]);

    let harness = FakeHarness::new(Box::new(|inv, _| {
        let ticket = env_val(inv, "PRISM_TICKET_ID");
        if env_val(inv, "PRISM_STATE_ID") == "implement" {
            let shared = inv.working_dir.join("shared.txt");
            if inv.prompt.contains("AUTOMATIC MERGE-CONFLICT RESOLUTION") {
                fs::write(&shared, "slice-T01\nslice-T02\n").unwrap();
                run_git(&inv.working_dir, &["add", "shared.txt"]);
                run_git(&inv.working_dir, &["commit", "-q", "--no-edit"]);
                return advance_with("resolved the conflict");
            }
            if !inv.prompt.contains("MERGE GATE FAILURE") {
                if ticket == "T02" {
                    std::thread::sleep(Duration::from_millis(1500));
                }
                fs::write(&shared, format!("slice-{ticket}\n")).unwrap();
            }
            return advance_with(&format!("built {ticket}"));
        }
        advance()
    }));
    let gate_runs = AtomicUsize::new(0);
    let commands = FakeCommands {
        exit: Box::new(move |command, _| {
            i32::from(command == "gate-check" && gate_runs.fetch_add(1, Ordering::SeqCst) == 0)
        }),
    };
    let state = run_orchestrator(&repo, &opts(2), &harness, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Completed);

    let board = read_board(&repo).unwrap();
    let failed: Vec<&BoardEntry> = board
        .iter()
        .filter(|e| e.kind == BoardKind::Gate && e.meta_str("outcome") == Some("failed"))
        .collect();
    assert_eq!(failed.len(), 1, "{board:#?}");
    assert_eq!(failed[0].meta_str("command"), Some("gate-check"));
    assert_eq!(failed[0].metadata["exit_code"], serde_json::json!(1));
    assert!(failed[0]
        .meta_str("output_tail")
        .unwrap()
        .contains("FAILURE DETAILS for `gate-check`"));

    let conflicts: Vec<&BoardEntry> = board
        .iter()
        .filter(|e| e.meta_str("outcome") == Some("merge_conflict"))
        .collect();
    assert_eq!(conflicts.len(), 1, "{board:#?}");
    assert_eq!(conflicts[0].subject, "T02");
    assert!(conflicts[0].body.contains("shared.txt"));
    // The handoff keeps what the implementer built, not the conflict-resolution summary.
    let handoff = entries_of(&board, "T02", BoardKind::Handoff);
    assert_eq!(handoff[0].body, "built T02");
    let _ = fs::remove_dir_all(&repo);

    // Escalations and human resolutions are on the thread too.
    let repo = init_workspace(
        "board-escalation",
        &Cfg {
            runner: "max_replans_per_subject = 0",
            ..Cfg::default()
        },
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::new(Box::new(|inv, _| {
        if inv.prompt.contains("Use the v2 API") {
            advance()
        } else {
            escalate("spec does not say which API version")
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Blocked);
    resolve_ticket_escalation(&repo, "T01", "Use the v2 API", None, None).unwrap();
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let board = read_board(&repo).unwrap();
    assert!(board.iter().any(|e| e.subject == "T01"
        && e.author_role == "orchestrator"
        && e.meta_str("escalation_kind") == Some("escalate_to_planning")
        && e.body.contains("which API version")));
    assert!(board.iter().any(|e| e.subject == "T01"
        && e.kind == BoardKind::Decision
        && e.author_role == "human"
        && e.body.contains("Use the v2 API")));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn board_1_prompts_carry_parent_handoffs_and_what_siblings_are_changing() {
    let repo = init_workspace(
        "board-context",
        &Cfg::default(),
        &[("T01", &[]), ("T02", &["T01"]), ("T03", &["T01"])],
        None,
    );
    let root = repo.clone();
    let t03_calls = Arc::new(AtomicUsize::new(0));
    let t03_seen = Arc::clone(&t03_calls);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        let ticket = env_val(inv, "PRISM_TICKET_ID");
        let state = env_val(inv, "PRISM_STATE_ID");
        match (ticket.as_str(), state.as_str()) {
            ("T01", "implement") => {
                fs::write(inv.working_dir.join("api.txt"), "contract\n").unwrap();
                advance_with("Introduced the storage API in api.txt")
            }
            ("T02", "implement") => {
                fs::write(inv.working_dir.join("t02-only.txt"), "t02\n").unwrap();
                advance_with("built T02")
            }
            ("T02", _) => {
                // Stay in progress until T03 has been dispatched a second time.
                poll(Duration::from_secs(10), || {
                    t03_seen.load(Ordering::SeqCst) >= 2
                });
                advance()
            }
            ("T03", _) => {
                let n = t03_seen.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    // Finish only once T02's first attempt is on the board.
                    poll(Duration::from_secs(10), || {
                        read_board(&root)
                            .unwrap_or_default()
                            .iter()
                            .any(|e| e.subject == "T02" && e.kind == BoardKind::Attempt)
                    });
                }
                advance()
            }
            _ => advance(),
        }
    }));
    let state = run_orchestrator(&repo, &opts(2), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);

    let calls = harness.calls();
    let t03: Vec<&Call> = calls.iter().filter(|c| c.ticket == "T03").collect();
    // Parent handoff: the summary and files of the ticket T03 depends on.
    for call in &t03 {
        assert!(
            call.prompt.contains("## Parent handoffs"),
            "{}",
            call.prompt
        );
        assert!(call
            .prompt
            .contains("- T01 (Slice T01): Introduced the storage API in api.txt"));
        assert!(call.prompt.contains("(files: api.txt)"));
    }
    // T01 has no parents and ran alone.
    let t01_first = calls.iter().find(|c| c.ticket == "T01").unwrap();
    assert!(!t01_first.prompt.contains("## Parent handoffs"));
    assert!(!t01_first.prompt.contains("## In progress elsewhere"));
    // Sibling in progress: one line with the files it changed so far, plus the instruction.
    let second = &t03[1].prompt;
    assert!(second.contains("## In progress elsewhere"), "{second}");
    assert!(
        second.contains("- T02 (Slice T02): t02-only.txt"),
        "{second}"
    );
    assert!(second.contains("Avoid editing the files they have changed"));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn board_1_thread_budget_is_hard_elides_oldest_and_keeps_latest_review_and_gate() {
    let entry = |kind: BoardKind, role: &str, body: String| BoardEntry {
        id: format!("id-{body}"),
        timestamp_epoch_secs: 1,
        ..BoardEntry::new("T01", kind, role, body)
    };
    let mut entries = Vec::new();
    entries.push(entry(
        BoardKind::Attempt,
        "implement",
        "attempt-oldest".into(),
    ));
    entries.push(
        entry(
            BoardKind::Review,
            "qa",
            "REVIEW-KEEP missing empty-state test".into(),
        )
        .meta("outcome", "changes_requested"),
    );
    entries.push(
        entry(
            BoardKind::Gate,
            "orchestrator",
            "GATE-KEEP `cargo test` failed (exit 101)".into(),
        )
        .meta("outcome", "failed")
        .meta("output_tail", "assertion failed: left == right"),
    );
    for i in 0..60 {
        entries.push(
            entry(
                BoardKind::Attempt,
                "implement",
                format!("attempt-{i:02} {}", "x".repeat(150)),
            )
            .meta("changed_files", vec!["src/a.rs", "src/b.rs"]),
        );
    }
    entries.push(
        BoardEntry::new("T00", BoardKind::Handoff, "implement", "parent summary")
            .meta("changed_files", vec!["src/parent.rs"]),
    );
    entries.push(
        BoardEntry::new("T09", BoardKind::Attempt, "implement", "advance: wip")
            .meta("changed_files", vec!["src/sibling.rs"]),
    );
    let ctx = ThreadContext {
        subject: "T01".into(),
        thread_heading: "Ticket thread".into(),
        parents: vec![("T00".into(), "Parent".into())],
        in_progress: vec![
            ("T09".into(), "Sibling".into()),
            ("T10".into(), "Fresh".into()),
        ],
    };

    for budget in [6000usize, 2000, 900, 300, 50] {
        let block = render_prompt_sections(&entries, &ctx, budget);
        assert!(
            block.chars().count() <= budget,
            "budget {budget} exceeded: {} chars",
            block.chars().count()
        );
    }
    let block = render_prompt_sections(&entries, &ctx, 2000);
    assert!(block.contains("older entries elided)"), "{block}");
    assert!(!block.contains("attempt-oldest"), "oldest entries go first");
    assert!(block.contains("attempt-59"), "newest entries stay");
    assert!(
        block.contains("REVIEW-KEEP"),
        "latest review is always kept:\n{block}"
    );
    assert!(
        block.contains("GATE-KEEP"),
        "latest gate is always kept:\n{block}"
    );
    assert!(block.contains("assertion failed: left == right"));
    assert!(block.contains("## Parent handoffs") && block.contains("src/parent.rs"));
    assert!(block.contains("## In progress elsewhere") && block.contains("src/sibling.rs"));
    assert!(block.contains("- T10 (Fresh): no files changed yet"));
    // Oldest to newest.
    assert!(block.find("REVIEW-KEEP").unwrap() < block.find("attempt-59").unwrap());
    let elided: usize = block
        .lines()
        .find(|l| l.contains("older entries elided"))
        .and_then(|l| l.trim_start_matches('(').split(' ').next()?.parse().ok())
        .unwrap();
    let shown = block.lines().filter(|l| l.starts_with("- [")).count();
    assert_eq!(
        elided + shown,
        63,
        "every entry is shown or counted:\n{block}"
    );

    // The budget comes from `[runner] thread_budget_chars`; 0 switches the injection off.
    let repo = init_workspace(
        "board-budget-zero",
        &Cfg {
            runner: "thread_budget_chars = 0",
            ..Cfg::default()
        },
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::new(Box::new(|_, _| advance()));
    run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert!(harness
        .calls()
        .iter()
        .all(|c| !c.prompt.contains("## Ticket thread")));
    assert_eq!(
        PrismConfig::load_from_file(repo.join("prism.config.toml"))
            .unwrap()
            .runner_config()
            .thread_budget_chars,
        0
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn board_1_cli_show_and_comment_use_env_identity_and_the_inbox_while_a_run_is_active() {
    let repo = init_workspace("board-cli", &Cfg::default(), &[("T01", &[])], None);

    // No run active: written directly. Identity comes from the PRISM_* environment.
    let (ok, out, err) = prism(
        &repo,
        &[
            "board",
            "comment",
            "T01",
            "parser",
            "returns",
            "Result<Doc>",
        ],
        &[
            ("PRISM_TICKET_ID", "T01"),
            ("PRISM_STATE_ID", "perform_qa"),
            ("PRISM_MODEL", "some-model"),
        ],
    );
    assert!(ok, "{err}");
    assert!(out.contains("as qa"), "{out}");
    let (ok, _, err) = prism(&repo, &["board", "comment", "general", "ship friday"], &[]);
    assert!(ok, "{err}");

    let board = read_board(&repo).unwrap();
    assert_eq!(board.len(), 2);
    assert_eq!(board[0].kind, BoardKind::Comment);
    assert_eq!(board[0].subject, "T01");
    assert_eq!(board[0].author_role, "qa");
    assert_eq!(board[0].author_model.as_deref(), Some("some-model"));
    assert_eq!(board[0].state_id.as_deref(), Some("perform_qa"));
    assert_eq!(board[0].body, "parser returns Result<Doc>");
    assert_eq!(board[1].author_role, "human");
    assert!(board[1].author_model.is_none());

    let (ok, out, _) = prism(&repo, &["board", "show", "T01"], &[]);
    assert!(ok);
    assert!(
        out.contains("parser returns Result<Doc>") && !out.contains("ship friday"),
        "{out}"
    );
    let (_, out, _) = prism(&repo, &["board", "show", "--limit", "1"], &[]);
    assert!(
        out.contains("ship friday") && !out.contains("parser returns"),
        "{out}"
    );
    assert!(out.contains("1 older entries not shown"), "{out}");
    let (ok, _, err) = prism(&repo, &["board", "comment", "T01"], &[]);
    assert!(!ok && err.contains("missing <text>"), "{err}");

    // Run active: the comment is queued in the inbox and the runner writes it.
    let started = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let (started_c, release_c) = (Arc::clone(&started), Arc::clone(&release));
    let worktree: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let worktree_c = Arc::clone(&worktree);
    let harness = FakeHarness::new(Box::new(move |inv, index| {
        if index == 0 {
            *worktree_c.lock().unwrap() = Some(inv.working_dir.clone());
            started_c.store(true, Ordering::SeqCst);
            poll(Duration::from_secs(20), || release_c.load(Ordering::SeqCst));
        }
        advance()
    }));
    std::thread::scope(|scope| {
        let _release_guard = ReleaseOnDrop(Arc::clone(&release));
        let run =
            scope.spawn(|| run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()));
        wait_until("agent to start", Duration::from_secs(20), || {
            started.load(Ordering::SeqCst)
        });
        // The agent runs inside its worktree; the comment must still reach the workspace board.
        let wt = worktree.lock().unwrap().clone().unwrap();
        assert_ne!(wt, repo);
        let (ok, out, err) = prism(
            &wt,
            &["board", "comment", "T01", "queued while running"],
            &[("PRISM_TICKET_ID", "T01"), ("PRISM_STATE_ID", "implement")],
        );
        assert!(ok, "{err}");
        assert!(out.contains("queued as implement"), "{out}");
        assert!(
            !read_board(&repo)
                .unwrap()
                .iter()
                .any(|e| e.body == "queued while running"),
            "only the runner writes while a run is active"
        );
        assert!(fs::read_to_string(prism_core::runner::inbox_path(&repo))
            .unwrap()
            .contains("queued while running"));
        assert!(!wt.join(".prism/state/board.jsonl").exists());
        release.store(true, Ordering::SeqCst);
        let state = run.join().unwrap().unwrap();
        assert_eq!(state.status, RunStatus::Completed);
    });
    let board = read_board(&repo).unwrap();
    let queued = board
        .iter()
        .find(|e| e.body == "queued while running")
        .unwrap();
    assert_eq!(queued.author_role, "implement");
    assert_eq!(queued.kind, BoardKind::Comment);
    // The QA dispatch that followed saw it in its thread.
    assert!(harness.calls()[1].prompt.contains("queued while running"));

    // The generated skill file tells agents about both commands and `notes`.
    let skill = render_prism_cli_skill(Path::new("/opt/prism"));
    assert!(skill.contains("board show [<subject>] [--limit <n>]"));
    assert!(!skill.contains("board comment"));
    assert!(skill.contains("\"notes\""));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn board_1_notes_parse_on_every_signal_and_growth_is_bounded() {
    for raw in [
        r#"{"signal": "advance", "summary": "s", "notes": "n1"}"#,
        r#"{"signal": "regress", "target_state": "implement", "reason": "r", "notes": "n1"}"#,
        r#"{"signal": "escalate_to_planning", "reason": "r", "notes": "n1"}"#,
        r#"{"signal": "blocked", "reason": "r", "notes": "n1"}"#,
    ] {
        assert_eq!(
            parse_agent_signal(raw).unwrap().notes(),
            Some("n1"),
            "{raw}"
        );
    }
    // Optional: old signals still parse, and a signal without notes serialises as before.
    let plain = parse_agent_signal(r#"{"signal": "advance", "summary": "s"}"#).unwrap();
    assert_eq!(plain.notes(), None);
    assert_eq!(
        serde_json::to_string(&plain).unwrap(),
        r#"{"signal":"advance","target_state":null,"summary":"s"}"#
    );

    let ws = temp_dir("board-growth");
    // Entries are size-capped when written.
    let stored = append_board_entry(
        &ws,
        BoardEntry::new("T01", BoardKind::Gate, "orchestrator", "b".repeat(50_000))
            .meta("output_tail", format!("{}THE-END", "o".repeat(50_000)))
            .meta(
                "changed_files",
                (0..5000).map(|i| format!("f{i}")).collect::<Vec<_>>(),
            ),
    )
    .unwrap();
    assert!(stored.body.len() <= 4000);
    let tail = stored.meta_str("output_tail").unwrap();
    assert!(
        tail.len() <= 2000 && tail.ends_with("THE-END"),
        "the end of output is kept"
    );
    assert_eq!(stored.changed_files().unwrap().len(), 200);

    append_board_entry(
        &ws,
        BoardEntry::new("T00", BoardKind::Handoff, "implement", "old handoff"),
    )
    .unwrap();
    for i in 0..5000 {
        append_board_entry(
            &ws,
            BoardEntry::new(
                format!("T{:02}", i % 7 + 1),
                BoardKind::Attempt,
                "implement",
                format!("advance: step {i}"),
            )
            .meta("changed_files", vec!["src/lib.rs"]),
        )
        .unwrap();
    }
    // Reading and rendering thousands of entries is cheap.
    let start = Instant::now();
    let board = read_board(&ws).unwrap();
    let block = render_prompt_sections(
        &board,
        &ThreadContext {
            subject: "T01".into(),
            thread_heading: "Ticket thread".into(),
            parents: vec![("T00".into(), "Parent".into())],
            in_progress: vec![],
        },
        6000,
    );
    let elapsed = start.elapsed();
    assert_eq!(board.len(), 5002);
    assert!(block.len() <= 6000 && block.contains("old handoff"));
    assert!(
        elapsed < Duration::from_secs(2),
        "read + render took {elapsed:?}"
    );

    // Below the threshold nothing moves; above it the oldest entries go to the archive, except
    // each subject's last handoff.
    assert_eq!(compact_board_with_limits(&ws, 10_000, 100).unwrap(), 0);
    let archived = compact_board_with_limits(&ws, 4000, 2000).unwrap();
    assert_eq!(archived, 5002 - 2000 - 1);
    let live = read_board(&ws).unwrap();
    assert_eq!(live.len(), 2001);
    assert_eq!(
        live[0].body, "old handoff",
        "the parent handoff survives compaction"
    );
    assert_eq!(live.last().unwrap().body, "advance: step 4999");
    let archive = fs::read_to_string(board_archive_path(&ws)).unwrap();
    assert_eq!(archive.lines().count(), archived);
    assert!(archive.contains("advance: step 0\""));
    let _ = fs::remove_dir_all(&ws);
}

// ---------------------------------------------------------------------------------------------
// 2. Autonomous planner
// ---------------------------------------------------------------------------------------------

#[test]
fn planner_2_rework_loop_is_raised_instead_of_another_round_and_resume_guidance_unblocks_it() {
    let repo = init_workspace(
        "planner-rework",
        &Cfg {
            runner: "max_qa_rounds = 2",
            ..Cfg::default()
        },
        &[("T01", &[])],
        None,
    );
    let real = |total: u64| TokenUsage {
        input_tokens: total,
        cost_micro_usd: 500,
        dispatches: 1,
        ..TokenUsage::default()
    };
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        match env_val(inv, "PRISM_STATE_ID").as_str() {
            "planner" => plan(serde_json::json!({
                "rationale": "QA wants pagination, the ticket never asked for it",
                "actions": [{"action": "resume", "ticket_id": "T01",
                             "note": "Implement cursor pagination exactly as QA described."}]
            }))
            .map(|r| Reply {
                usage: Some(real(700)),
                ..r
            }),
            "implement" => advance_with("built it"),
            _ if inv.prompt.contains("cursor pagination exactly")
                || inv.prompt.contains("Planner resumed") =>
            {
                advance_with("pagination covered")
            }
            _ => regress("implement", "pagination is missing"),
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();

    let calls = harness.calls();
    let order: Vec<&str> = calls.iter().map(|c| c.state.as_str()).collect();
    assert_eq!(
        order,
        vec![
            "implement",
            "perform_qa",
            "implement",
            "perform_qa",
            // Second QA regression: NOT a third implement round, the planner is asked instead.
            "planner",
            "implement",
            "perform_qa"
        ]
    );
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    assert!(
        state
            .events
            .iter()
            .any(|e| e.event_type == "escalation" && e.message.contains("QA sent T01 back 2 times")),
        "rework_loop was raised"
    );

    // The planner: planning model, throwaway detached checkout of the integration HEAD.
    let planner = &calls[4];
    assert_eq!(planner.planner_subject, "T01");
    assert_eq!(planner.model, "claude-agent/claude-sonnet-5");
    assert_ne!(planner.working_dir, repo);
    assert!(planner
        .working_dir
        .starts_with(repo.join(".prism/worktrees")));
    assert!(!planner.working_dir.exists(), "planner checkout is removed");
    assert_eq!(run_git(&repo, &["worktree", "list"]).lines().count(), 1);
    // Its prompt: subject, why, the thread, a compact DAG summary, the contract.
    let p = &planner.prompt;
    assert!(p.contains("Subject: ticket T01 — Slice T01"), "{p}");
    assert!(
        p.contains("(rework_loop)") && p.contains("pagination is missing"),
        "{p}"
    );
    assert!(
        p.contains("## Subject thread") && p.contains("[review changes_requested]"),
        "{p}"
    );
    assert!(
        p.contains("- T01 [blocked] milestone - deps - — Slice T01"),
        "{p}"
    );
    assert!(p.contains("do not change any file"));
    assert!(p.contains("\"action\": \"split\"") && p.contains("Intervention 1 of 3"));

    // The resumed implementer got the planner's guidance; counters were reset.
    assert!(calls[5]
        .prompt
        .contains("Implement cursor pagination exactly as QA described."));
    assert_eq!(state.tickets["T01"].qa_rounds, 0);
    assert_eq!(state.replan_attempts["T01"], 1);

    // Decision on the board and as run events; usage under role `planner`.
    let board = read_board(&repo).unwrap();
    let decisions = entries_of(&board, "T01", BoardKind::Decision);
    assert!(decisions.iter().any(
        |d| d.author_role == "planner" && d.body.contains("Planner resumed T01 at 'implement'")
    ));
    assert!(decisions
        .iter()
        .any(|d| d.body.contains("the ticket never asked for it")));
    assert!(state
        .events
        .iter()
        .any(|e| e.event_type == "planner" && e.message.contains("Planner resumed T01")));
    let planner_usage = &state.usage_by_role["planner"];
    assert_eq!(planner_usage.dispatches, 1);
    assert_eq!(planner_usage.input_tokens, 700);
    assert_eq!(planner_usage.cost_micro_usd, 500);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn planner_2_split_retires_the_ticket_rewires_dependents_and_inherits_the_branch() {
    let repo = init_workspace(
        "planner-split",
        &Cfg::default(),
        &[("T01", &[]), ("T02", &["T01"])],
        Some("m1"),
    );
    let seen: Arc<Mutex<Vec<(String, bool)>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_c = Arc::clone(&seen);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        let ticket = env_val(inv, "PRISM_TICKET_ID");
        match (env_val(inv, "PRISM_STATE_ID").as_str(), ticket.as_str()) {
            ("planner", _) => plan(serde_json::json!({
                "rationale": "T01 is two slices",
                "actions": [{"action": "split", "ticket_id": "T01", "inherit_work": "T01a", "into": [
                    {"id": "T01a", "title": "Parser", "description": "Parse the file", "acceptance_criteria": ["it works"],
                     "depends_on": [], "layers_impacted": ["Core", "CLI"]},
                    {"title": "Printer", "description": "Print the tree", "acceptance_criteria": ["it works"], "depends_on": ["T01a"]}
                ]}]
            })),
            ("implement", "T01") => {
                // Unfinished, uncommitted work that must not be thrown away.
                fs::write(inv.working_dir.join("wip.txt"), "half a parser\n").unwrap();
                escalate("this ticket is really a parser and a printer")
            }
            ("implement", _) => {
                seen_c
                    .lock()
                    .unwrap()
                    .push((ticket.clone(), inv.working_dir.join("wip.txt").exists()));
                advance_with(&format!("built {ticket}"))
            }
            _ => advance(),
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        state.status,
        RunStatus::Completed,
        "{:#?}",
        state.needs_human
    );
    assert_eq!(harness.planner_calls().len(), 1);

    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    let ticket = |id: &str| dag.tickets.iter().find(|t| t.id == id).unwrap();
    // The original is retired with the new terminal status; replacements are verified.
    assert_eq!(ticket("T01").status, TicketStatus::Superseded);
    assert_eq!(state.tickets["T01"].status, TicketStatus::Superseded);
    assert_eq!(ticket("T01a").status, TicketStatus::Verified);
    assert_eq!(
        ticket("T01b").status,
        TicketStatus::Verified,
        "missing id is generated"
    );
    assert_eq!(ticket("T01b").title, "Printer");
    assert_eq!(ticket("T01b").depends_on, vec!["T01a".to_string()]);
    assert_eq!(
        ticket("T01b").layers_impacted,
        ticket("T01").layers_impacted
    );
    assert_eq!(
        ticket("T01a").model_assignment.model,
        "inkling-2-mini",
        "default execution model"
    );
    assert_eq!(ticket("T01a").milestone_id.as_deref(), Some("m1"));
    // Everything that depended on the original depends on all replacements.
    assert_eq!(
        ticket("T02").depends_on,
        vec!["T01a".to_string(), "T01b".to_string()]
    );
    assert_eq!(
        dag.milestones[0].required_tickets,
        vec!["T01a".to_string(), "T01b".to_string(), "T02".to_string()]
    );
    assert!(
        dag.milestones[0].vision_e2e_passed,
        "superseded does not block the milestone"
    );
    assert_eq!(state.milestones_completed, vec!["m1".to_string()]);
    dag.validate().unwrap();
    assert!(dag.ready_tickets().is_empty());
    assert!(fs::read_to_string(repo.join(".prism/tickets-dag.json"))
        .unwrap()
        .contains("\"superseded\""));

    // T01a started from T01's branch (the uncommitted work was carried over); T01b did not; the
    // work reached the integration branch through T01a's merge.
    let seen = seen.lock().unwrap().clone();
    assert_eq!(
        seen,
        vec![
            ("T01a".to_string(), true),
            ("T01b".to_string(), true), // depends on T01a, so it sees the merged work
            ("T02".to_string(), true)
        ]
    );
    assert!(repo.join("wip.txt").exists());
    // The original worktree and branch are gone.
    assert!(!repo.join(".prism/worktrees/t01").exists());
    assert!(!run_git(&repo, &["branch", "--list"]).contains("prism/wt-t01"));
    assert_eq!(run_git(&repo, &["worktree", "list"]).lines().count(), 1);

    // Scheduling order honoured the rewired graph.
    let order: Vec<String> = harness
        .calls()
        .into_iter()
        .filter(|c| c.state == "implement")
        .map(|c| c.ticket)
        .collect();
    assert_eq!(order, vec!["T01", "T01a", "T01b", "T02"]);

    // Board + events + CLI all handle the new status.
    let board = read_board(&repo).unwrap();
    assert!(entries_of(&board, "T01", BoardKind::PlanChange)
        .iter()
        .any(|e| e.body.contains("Planner split T01 into T01a, T01b")));
    assert!(harness
        .calls()
        .iter()
        .find(|c| c.ticket == "T01a")
        .unwrap()
        .prompt
        .contains("starts from T01's branch"));
    let (ok, out, err) = prism(&repo, &["dag", "validate", ".prism/tickets-dag.json"], &[]);
    assert!(ok, "{err}");
    assert!(out.contains("Ready tickets: (none)"), "{out}");
    let (ok, _, err) = prism(&repo, &["status"], &[]);
    assert!(ok, "{err}");
    // The JSON schema lists the new status.
    let schema = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas/ticket-dag.schema.json"),
    )
    .unwrap();
    assert!(schema.contains("\"superseded\""));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn planner_2_split_without_inherit_starts_clean_and_a_superseded_dependency_never_blocks() {
    let repo = init_workspace(
        "planner-split-clean",
        &Cfg::default(),
        &[("T01", &[])],
        None,
    );
    let seen: Arc<Mutex<Vec<(String, bool)>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_c = Arc::clone(&seen);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        let ticket = env_val(inv, "PRISM_TICKET_ID");
        match (env_val(inv, "PRISM_STATE_ID").as_str(), ticket.as_str()) {
            ("planner", _) => plan(serde_json::json!({
                "rationale": "start over, smaller",
                "actions": [{"action": "split", "ticket_id": "T01", "into": [
                    // A replacement naming the ticket it replaces must not wait on it forever.
                    {"id": "A1", "title": "A", "description": "do A", "acceptance_criteria": ["it works"], "depends_on": ["T01"]},
                    {"id": "A2", "title": "B", "description": "do B", "acceptance_criteria": ["it works"]}
                ]}]
            })),
            ("implement", "T01") => {
                fs::write(inv.working_dir.join("junk.txt"), "wrong approach\n").unwrap();
                escalate("too large")
            }
            ("implement", _) => {
                seen_c
                    .lock()
                    .unwrap()
                    .push((ticket.clone(), inv.working_dir.join("junk.txt").exists()));
                advance()
            }
            _ => advance(),
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        state.status,
        RunStatus::Completed,
        "{:#?}",
        state.needs_human
    );
    assert_eq!(
        seen.lock().unwrap().clone(),
        vec![("A1".to_string(), false), ("A2".to_string(), false)]
    );
    assert!(!repo.join("junk.txt").exists());
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    assert!(dag
        .tickets
        .iter()
        .find(|t| t.id == "A1")
        .unwrap()
        .depends_on
        .is_empty());
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn planner_2_a_split_lineage_is_bounded_so_endless_re_splitting_ends_with_a_human() {
    let repo = init_workspace(
        "planner-lineage",
        &Cfg {
            runner: "max_replans_per_lineage = 2",
            ..Cfg::default()
        },
        &[("T01", &[])],
        None,
    );
    let planner_calls = Arc::new(Mutex::new(Vec::<String>::new()));
    let calls_c = Arc::clone(&planner_calls);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        match env_val(inv, "PRISM_STATE_ID").as_str() {
            "planner" => {
                let subject = env_val(inv, "PRISM_PLANNER_SUBJECT");
                calls_c.lock().unwrap().push(subject.clone());
                // Every replacement is "too large" again: split it once more.
                plan(serde_json::json!({
                    "rationale": "smaller",
                    "actions": [{"action": "split", "ticket_id": subject, "into": [
                        {"title": "Smaller", "description": "a smaller piece",
                         "acceptance_criteria": ["it works"]}
                    ]}]
                }))
            }
            "implement" => escalate("still too large"),
            _ => advance(),
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        planner_calls.lock().unwrap().clone(),
        vec!["T01".to_string(), "T01a".to_string()],
        "two interventions for the whole lineage, although each ticket has its own allowance"
    );
    assert_eq!(state.status, RunStatus::Blocked);
    let reason = state
        .needs_human
        .get("T01aa")
        .unwrap_or_else(|| panic!("{:?}", state.needs_human));
    assert!(
        reason.contains("T01") && reason.contains("split from it"),
        "{reason}"
    );
    assert_eq!(state.lineage_root["T01aa"], "T01");
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn planner_2_milestone_failure_becomes_fix_tickets_and_the_e2e_runs_again() {
    let repo = init_workspace(
        "planner-milestone",
        &Cfg::default(),
        &[("T01", &[])],
        Some("m1"),
    );
    let e2e_runs = AtomicUsize::new(0);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        if !env_val(inv, "PRISM_MILESTONE_ID").is_empty() {
            return if e2e_runs.fetch_add(1, Ordering::SeqCst) == 0 {
                regress("", "export button does nothing")
            } else {
                advance_with("all flows verified")
            };
        }
        match env_val(inv, "PRISM_STATE_ID").as_str() {
            "planner" => plan(serde_json::json!({
                "rationale": "one defect, one fix ticket",
                "actions": [{"action": "add_tickets", "milestone_id": "m1", "tickets": [
                    {"title": "Wire the export button", "description": "Clicking export writes the file", "acceptance_criteria": ["it works"]}
                ]}]
            })),
            _ => advance(),
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        state.status,
        RunStatus::Completed,
        "{:#?}",
        state.needs_human
    );
    assert!(state.pending_milestone_replans.is_empty());
    assert_eq!(state.milestones_completed, vec!["m1".to_string()]);

    let calls = harness.calls();
    let sequence: Vec<String> = calls
        .iter()
        .map(|c| {
            if !c.milestone.is_empty() {
                format!("e2e:{}", c.milestone)
            } else if c.state == "planner" {
                format!("planner:{}", c.planner_subject)
            } else {
                format!("{}:{}", c.ticket, c.state)
            }
        })
        .collect();
    assert_eq!(
        sequence,
        vec![
            "T01:implement",
            "T01:perform_qa",
            "e2e:m1",
            "planner:milestone:m1",
            "T02:implement",
            "T02:perform_qa",
            "e2e:m1"
        ]
    );
    let planner_prompt = &calls[3].prompt;
    assert!(
        planner_prompt.contains("Subject: milestone m1"),
        "{planner_prompt}"
    );
    assert!(planner_prompt.contains("export button does nothing"));
    assert!(planner_prompt.contains("Milestone m1 (v0.1.0): requires T01"));

    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    let fix = dag
        .tickets
        .iter()
        .find(|t| t.id == "T02")
        .expect("generated id T02");
    assert_eq!(fix.title, "Wire the export button");
    assert_eq!(fix.status, TicketStatus::Verified);
    assert_eq!(fix.model_assignment.model, "inkling-2-mini");
    assert_eq!(fix.milestone_id.as_deref(), Some("m1"));
    assert_eq!(
        fix.layers_impacted,
        vec!["CLI".to_string(), "Core".to_string()],
        "defaults to the output layers plus another layer, so the fix spans two layers"
    );
    assert_eq!(
        dag.milestones[0].required_tickets,
        vec!["T01".to_string(), "T02".to_string()]
    );
    assert!(dag.milestones[0].vision_e2e_passed);
    run_git(&repo, &["rev-parse", "prism-stable-v0.1.0^{commit}"]);
    assert_eq!(state.replan_attempts["milestone:m1"], 1);

    // The milestone thread carries the failure and the plan change; the second E2E read it.
    let board = read_board(&repo).unwrap();
    assert!(board.iter().any(|e| e.subject == "milestone:m1"
        && e.kind == BoardKind::PlanChange
        && e.body.contains("Planner added T02 to milestone m1")));
    assert!(
        calls[6].prompt.contains("## Milestone thread"),
        "{}",
        calls[6].prompt
    );
    assert!(calls[6].prompt.contains("export button does nothing"));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn planner_2_run_is_not_completed_while_a_milestone_has_not_passed() {
    // Planner off: the failed milestone stays pending and the run must not report Completed.
    let repo = init_workspace(
        "milestone-not-completed",
        &Cfg {
            runner: "max_replans_per_subject = 0",
            ..Cfg::default()
        },
        &[("T01", &[])],
        Some("m1"),
    );
    let fail_e2e = Arc::new(AtomicBool::new(true));
    let fail_c = Arc::clone(&fail_e2e);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        if !env_val(inv, "PRISM_MILESTONE_ID").is_empty() && fail_c.load(Ordering::SeqCst) {
            regress("", "login flow is broken")
        } else {
            advance()
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    assert_eq!(
        state.status,
        RunStatus::Blocked,
        "all tickets verified, milestone failed"
    );
    assert_eq!(state.pending_milestone_replans.len(), 1);
    assert!(harness.planner_calls().is_empty(), "planner is disabled");
    // Still not completed on the next run; the E2E is not re-dispatched until someone acts.
    let before = harness.calls().len();
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Blocked);
    assert_eq!(harness.calls().len(), before);

    // A human resolves the milestone: its E2E runs again and the run completes.
    fail_e2e.store(false, Ordering::SeqCst);
    resolve_milestone_block(&repo, "m1", "fixed by hand on the integration branch").unwrap();
    assert!(load_run_state(&repo)
        .unwrap()
        .unwrap()
        .pending_milestone_replans
        .is_empty());
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(state.milestones_completed, vec!["m1".to_string()]);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn planner_2_invalid_plan_applies_nothing_is_fed_back_counts_and_ends_with_a_human() {
    let repo = init_workspace(
        "planner-invalid",
        &Cfg {
            runner: "max_replans_per_subject = 2",
            ..Cfg::default()
        },
        &[("T01", &[]), ("T02", &["T01"])],
        None,
    );
    let human_helped = Arc::new(AtomicBool::new(false));
    let human_c = Arc::clone(&human_helped);
    let planner_runs = AtomicUsize::new(0);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        match env_val(inv, "PRISM_STATE_ID").as_str() {
            "planner" => match planner_runs.fetch_add(1, Ordering::SeqCst) {
                // Valid amend + a split whose replacement depends on a ticket that does not exist.
                0 => plan(serde_json::json!({
                    "rationale": "narrow and split",
                    "actions": [
                        {"action": "amend", "ticket_id": "T02", "description": "AMENDED TEXT"},
                        {"action": "split", "ticket_id": "T01", "into": [
                            {"id": "T01a", "title": "A", "description": "a", "acceptance_criteria": ["it works"], "depends_on": ["T99"]},
                            {"id": "T01b", "title": "B", "description": "b", "acceptance_criteria": ["it works"]}
                        ]}
                    ]
                })),
                // No plan at all.
                _ => advance_with("I think it should just be retried"),
            },
            "implement"
                if env_val(inv, "PRISM_TICKET_ID") == "T01" && !human_c.load(Ordering::SeqCst) =>
            {
                escalate("cannot be done as written")
            }
            _ => advance(),
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();

    // Two interventions, both rejected; then a human is needed and the planner stops.
    let planner_calls = harness.planner_calls();
    assert_eq!(planner_calls.len(), 2);
    assert_eq!(state.status, RunStatus::Blocked);
    assert_eq!(state.replan_attempts["T01"], 2);
    let t01 = &state.tickets["T01"];
    assert_eq!(t01.status, TicketStatus::Blocked);
    let esc = t01.escalation.as_ref().unwrap();
    assert_eq!(esc.kind, "escalate_to_planning", "the kind is kept");
    assert!(esc.reason.starts_with("Needs a human:"), "{}", esc.reason);
    assert!(esc.reason.contains("used all 2 interventions"));
    assert!(
        esc.reason.contains("cannot be done as written"),
        "original reason kept"
    );
    assert!(
        state.needs_human["T01"].contains("no plan found"),
        "{:?}",
        state.needs_human
    );

    // Nothing from the invalid plan was applied, not even its valid half.
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    assert_eq!(dag.tickets.len(), 2);
    assert_eq!(dag.tickets[1].description, "Acceptance criteria for T02");
    assert_eq!(dag.tickets[0].status, TicketStatus::Blocked);
    assert!(
        repo.join(".prism/worktrees/t01").is_dir(),
        "worktree untouched"
    );

    // The error was fed back to the planner on its next attempt.
    assert!(!planner_calls[0]
        .prompt
        .contains("previous plan was rejected"));
    let second = &planner_calls[1].prompt;
    assert!(
        second.contains("Your previous plan was rejected"),
        "{second}"
    );
    assert!(second.contains("unknown ticket 'T99'"), "{second}");
    assert!(second.contains("Intervention 2 of 2"));
    let board = read_board(&repo).unwrap();
    let rejected: Vec<&BoardEntry> = board
        .iter()
        .filter(|e| e.meta_str("outcome") == Some("rejected"))
        .collect();
    assert_eq!(rejected.len(), 2);
    assert!(board
        .iter()
        .any(|e| e.meta_str("outcome") == Some("needs_human")));

    // The planner is not asked again on the next run.
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Blocked);
    assert_eq!(harness.planner_calls().len(), 2);

    // A human resolution clears it and gives the planner a fresh allowance.
    human_helped.store(true, Ordering::SeqCst);
    let resolved =
        resolve_ticket_escalation(&repo, "T01", "Do only the happy path.", None, None).unwrap();
    assert!(resolved.needs_human.is_empty());
    assert!(!resolved.replan_attempts.contains_key("T01"));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn planner_2_escalate_human_and_human_only_kinds_stay_blocked_for_a_human() {
    // escalate_human: one intervention, then a clear reason for the human.
    let repo = init_workspace("planner-escalate", &Cfg::default(), &[("T01", &[])], None);
    let harness = FakeHarness::new(Box::new(|inv, _| {
        match env_val(inv, "PRISM_STATE_ID").as_str() {
            "planner" => plan(serde_json::json!({
                "rationale": "needs a product decision",
                "actions": [{"action": "escalate_human", "reason": "Which payment provider?"}]
            })),
            _ => escalate("payment provider is not specified"),
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Blocked);
    assert_eq!(harness.planner_calls().len(), 1);
    assert_eq!(state.needs_human["T01"], "Which payment provider?");
    assert!(state.tickets["T01"]
        .escalation
        .as_ref()
        .unwrap()
        .reason
        .starts_with("Needs a human: Which payment provider?"));
    let _ = fs::remove_dir_all(&repo);

    // An explicit `blocked` signal, a harness crash and a provider outage never reach the planner.
    let blocked: Script = Box::new(|_, _| {
        Ok(Reply {
            text: String::new(),
            signal: AgentSignal::Blocked {
                reason: "need the production API key".into(),
                notes: None,
                kind: None,
            },
            usage: None,
        })
    });
    let crash: Script = Box::new(|_, _| {
        Err(HarnessError::NonZeroExit {
            binary: "fake".into(),
            exit_code: Some(1),
            stdout: String::new(),
            stderr: "segmentation fault".into(),
        })
    });
    let outage: Script = Box::new(|_, _| {
        Err(HarnessError::NonZeroExit {
            binary: "fake".into(),
            exit_code: Some(1),
            stdout: String::new(),
            stderr: "429 Too Many Requests".into(),
        })
    });
    for (name, script, kind) in [
        ("blocked", blocked, "blocked"),
        ("crash", crash, "blocked"),
        ("outage", outage, "harness_unavailable"),
    ] {
        let repo = init_workspace(
            &format!("human-only-{name}"),
            &Cfg {
                // Phase 4: a rate limit that outlasts the back-off now WAITS for usage by
                // default; `max_usage_wait_secs = 0` keeps this test's "block at once" case.
                runner: "backoff_secs = []\nmax_usage_wait_secs = 0",
                ..Cfg::default()
            },
            &[("T01", &[])],
            None,
        );
        let harness = FakeHarness::new(script);
        let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
        assert_eq!(state.status, RunStatus::Blocked, "{name}");
        assert_eq!(state.tickets["T01"].escalation.as_ref().unwrap().kind, kind);
        assert_eq!(harness.calls().len(), 1, "{name}: no planner dispatch");
        assert!(state.replan_attempts.is_empty());
        let _ = fs::remove_dir_all(&repo);
    }
}

#[test]
fn planner_2_required_command_failure_and_amend_are_handled() {
    let states = E2E_STATES.replace(
        "label = \"QA\"",
        "label = \"QA\"\nrequired_commands = [\"lint\"]",
    );
    let repo = init_workspace(
        "planner-amend",
        &Cfg {
            implementation: &states,
            git_extra: "merge_gate_commands = [\"true-gate\"]",
            ..Cfg::default()
        },
        &[("T01", &[])],
        None,
    );
    let lint_runs = AtomicUsize::new(0);
    let commands = FakeCommands {
        exit: Box::new(move |command, _| {
            i32::from(command == "lint" && lint_runs.fetch_add(1, Ordering::SeqCst) == 0)
        }),
    };
    let harness = FakeHarness::new(Box::new(|inv, _| {
        match env_val(inv, "PRISM_STATE_ID").as_str() {
            "planner" => plan(serde_json::json!({
                "rationale": "lint rule is out of scope",
                "actions": [{"action": "amend", "ticket_id": "T01",
                             "description": "NARROWED: fix only the lint error in src/"}]
            })),
            _ => advance(),
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(
        state.status,
        RunStatus::Completed,
        "{:#?}",
        state.needs_human
    );
    let calls = harness.calls();
    let order: Vec<&str> = calls.iter().map(|c| c.state.as_str()).collect();
    // The failed QA gate goes back to the implementer after the planner's amend.
    assert_eq!(
        order,
        vec![
            "implement",
            "perform_qa",
            "planner",
            "implement",
            "perform_qa"
        ]
    );
    let planner = &calls[2].prompt;
    assert!(planner.contains("(required_command_failed)"), "{planner}");
    assert!(planner.contains("Failing gate output (tail)"), "{planner}");
    assert!(planner.contains("FAILURE DETAILS for `lint`"), "{planner}");
    // The reworked dispatch got the amended description.
    assert!(calls[3]
        .prompt
        .contains("NARROWED: fix only the lint error"));
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    assert_eq!(
        dag.tickets[0].description,
        "NARROWED: fix only the lint error in src/"
    );
    assert!(read_board(&repo)
        .unwrap()
        .iter()
        .any(|e| e.kind == BoardKind::PlanChange && e.body.contains("Planner amended T01")));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn planner_2_worker_error_blocks_only_its_ticket_instead_of_aborting_the_run() {
    let repo = init_workspace(
        "worker-error",
        &Cfg::default(),
        &[("T01", &[]), ("T02", &[])],
        None,
    );
    // A plain file where T01's worktree directory must go: `git worktree add` fails for T01 only.
    fs::create_dir_all(repo.join(".prism/worktrees")).unwrap();
    fs::write(repo.join(".prism/worktrees/t01"), "in the way").unwrap();

    let harness = FakeHarness::new(Box::new(|_, _| advance()));
    let state = run_orchestrator(&repo, &opts(2), &harness, &FakeCommands::all_pass())
        .expect("a failing worker must not abort the run");
    assert_eq!(state.tickets["T02"].status, TicketStatus::Verified);
    let t01 = &state.tickets["T01"];
    assert_eq!(t01.status, TicketStatus::Blocked);
    let esc = t01.escalation.as_ref().unwrap();
    assert_eq!(esc.kind, "worker_error");
    assert!(esc.reason.contains("already exists"), "{}", esc.reason);
    assert_eq!(state.status, RunStatus::Blocked);
    assert!(
        harness.planner_calls().is_empty(),
        "infrastructure failures wait for a human"
    );
    assert!(harness.calls().iter().all(|c| c.ticket != "T01"));
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    assert_eq!(dag.tickets[0].status, TicketStatus::Blocked);
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// 3. Test-strategy flows
// ---------------------------------------------------------------------------------------------

#[test]
fn strategy_3_e2e_only_is_the_default_machine_and_runs_without_a_test_author_state() {
    // No implementation states configured at all: the machine comes from `test_strategy`.
    let repo = init_workspace(
        "strategy-default",
        &Cfg {
            implementation: "",
            ..Cfg::default()
        },
        &[("T01", &[])],
        Some("m1"),
    );
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    assert_eq!(config.planning.test_strategy, TestStrategy::E2eOnly);
    let ids: Vec<&str> = config
        .state_machines
        .implementation
        .states
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(ids, vec!["implement", "perform_qa", "vision_e2e"]);
    let roles: Vec<Option<StateRole>> = config
        .state_machines
        .implementation
        .states
        .iter()
        .map(|s| s.effective_role())
        .collect();
    assert_eq!(
        roles,
        vec![
            Some(StateRole::Implement),
            Some(StateRole::Qa),
            Some(StateRole::MilestoneE2e)
        ]
    );
    let (ok, out, err) = prism(&repo, &["init"], &[]);
    assert!(ok, "{err}");
    assert!(out.contains("implementation (3 states)"), "{out}");
    assert!(out.contains(".prism/agents/e2e-implementer.md"), "{out}");

    // QA names a state that does not exist in this flow: the regression lands on the implement
    // state instead of stopping the run. The implementer's own regress (first state) is survivable.
    let qa_runs = AtomicUsize::new(0);
    let impl_runs = AtomicUsize::new(0);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        if !env_val(inv, "PRISM_MILESTONE_ID").is_empty() {
            return advance();
        }
        match env_val(inv, "PRISM_STATE_ID").as_str() {
            "implement" if impl_runs.fetch_add(1, Ordering::SeqCst) == 0 => {
                regress("make_it_red", "tests are wrong")
            }
            "perform_qa" if qa_runs.fetch_add(1, Ordering::SeqCst) == 0 => {
                regress("make_it_red", "criterion 2 has no e2e test")
            }
            _ => advance(),
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        state.status,
        RunStatus::Completed,
        "{:#?}",
        state.tickets["T01"].escalation
    );
    assert_eq!(
        harness.states_for("T01"),
        vec![
            "implement",
            "implement",
            "perform_qa",
            "implement",
            "perform_qa"
        ]
    );
    assert_eq!(state.milestones_completed, vec!["m1".to_string()]);
    assert!(!state.usage_by_role.contains_key("test_author"));
    let calls = harness.calls();
    assert!(
        calls[1].prompt.contains("first state"),
        "{}",
        calls[1].prompt
    );
    assert!(calls[3].prompt.contains("criterion 2 has no e2e test"));
    // The implementer (first state) is not offered a regress; QA is, to the implement state.
    assert!(!calls[0].prompt.contains("\"signal\": \"regress\""));
    assert!(calls[2].prompt.contains("\"target_state\": \"implement\""));
    assert!(calls[0].prompt.contains("# e2e-implementer.md"));
    assert!(calls[2].prompt.contains("# e2e-qa-reviewer.md"));
    let _ = fs::remove_dir_all(&repo);

    // `test_strategy = "tdd"` selects the four-state machine, and it still runs.
    let repo = init_workspace(
        "strategy-tdd",
        &Cfg {
            implementation: "",
            planning_extra: "test_strategy = \"tdd\"",
            ..Cfg::default()
        },
        &[("T01", &[])],
        None,
    );
    let config = PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    assert_eq!(config.planning.test_strategy, TestStrategy::Tdd);
    assert_eq!(config.state_machines.implementation.states.len(), 4);
    assert!(config.state_machines.implementation.states[0].has_role(StateRole::TestAuthor));
    let (ok, out, err) = prism(&repo, &["init"], &[]);
    assert!(ok, "{err}");
    assert!(out.contains("implementation (4 states)"), "{out}");
    let harness = FakeHarness::new(Box::new(|_, _| advance()));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(
        harness.states_for("T01"),
        vec!["make_it_red", "make_it_green", "perform_qa"]
    );
    let _ = fs::remove_dir_all(&repo);

    assert_eq!(
        StateMachine::default_implementation_for(TestStrategy::Tdd)
            .states
            .len(),
        4
    );
    let e2e = StateMachine::default_implementation_for(TestStrategy::E2eOnly);
    assert_eq!(e2e.index_of_role(StateRole::TestAuthor), None);
    assert_eq!(
        e2e.state_id_for_role(StateRole::Implement),
        Some("implement")
    );
}

#[test]
fn strategy_3_repo_config_defaults_to_e2e_only_and_its_tdd_alternative_also_validates() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    // `prism init` accepts the repo's own config (e2e_only machine, new agent specs present).
    let (ok, out, err) = prism(root, &["init"], &[]);
    assert!(ok, "{err}");
    assert!(out.contains("implementation (3 states)"), "{out}");
    for spec in [
        ".prism/agents/e2e-implementer.md",
        ".prism/agents/e2e-qa-reviewer.md",
    ] {
        assert!(out.contains(spec), "{out}");
        let text = fs::read_to_string(root.join(spec)).unwrap();
        assert!(
            text.len() < 2000,
            "{spec} is {} chars; keep it short",
            text.len()
        );
        for stack in ["npm", "cargo", "Vite", "pytest", "TypeScript"] {
            assert!(
                !text.contains(stack),
                "{spec} must be stack-neutral (found {stack})"
            );
        }
    }
    let implementer = fs::read_to_string(root.join(".prism/agents/e2e-implementer.md")).unwrap();
    assert!(implementer.contains("No unit tests") && implementer.contains("No mocks"));
    let qa = fs::read_to_string(root.join(".prism/agents/e2e-qa-reviewer.md")).unwrap();
    assert!(
        qa.contains("would fail without the feature")
            && qa.contains("weakened, skipped or deleted a test")
    );

    let raw = fs::read_to_string(root.join("prism.config.toml")).unwrap();
    let config: PrismConfig = toml::from_str(&raw).unwrap();
    assert_eq!(config.planning.test_strategy, TestStrategy::E2eOnly);
    assert_eq!(config.planning.spec_path, "docs/PRD.md");
    assert!(
        config
            .state_machines
            .implementation
            .states
            .iter()
            .all(|s| !s.has_role(StateRole::TestAuthor)),
        "the repo default has no test-first state"
    );
    assert!(config.harness.claude_lean);
    assert_eq!(
        config.harness.claude_tools,
        vec!["Bash", "Edit", "Read", "Write", "Glob", "Grep"]
    );
    assert!(
        raw.contains("29k") && raw.contains("8.7k"),
        "measured numbers are in the comment"
    );
    let runner = config.runner_config();
    assert_eq!(runner.thread_budget_chars, 2400);
    assert_eq!(runner.max_qa_rounds, 3);
    assert_eq!(runner.max_replans_per_subject, 3);
    assert!(runner.max_budget_usd_per_dispatch.is_none());

    // The commented tdd alternative: uncomment it in place of the e2e states and validate.
    let marker = "# --- Alternative: the tdd flow.";
    let (head, alternative) = raw
        .split_once(marker)
        .expect("tdd alternative is documented");
    let states_start = head
        .find("[[state_machines.implementation.states]]")
        .expect("e2e states present");
    let tdd_states: String = alternative
        .lines()
        .skip(2)
        .map(|l| {
            l.strip_prefix("# ")
                .or_else(|| l.strip_prefix('#'))
                .unwrap_or(l)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let tdd_raw = format!("{}{}", &head[..states_start], tdd_states)
        .replace("test_strategy = \"e2e_only\"", "test_strategy = \"tdd\"");
    let tdd: PrismConfig = toml::from_str(&tdd_raw).expect("tdd alternative parses");
    assert_eq!(tdd.planning.test_strategy, TestStrategy::Tdd);
    let ids: Vec<&str> = tdd
        .state_machines
        .implementation
        .states
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["make_it_red", "make_it_green", "perform_qa", "vision_e2e"]
    );
    tdd.validate(root)
        .expect("tdd alternative validates against the repo's agent specs");
}

// ---------------------------------------------------------------------------------------------
// 4. Token efficiency
// ---------------------------------------------------------------------------------------------

#[test]
fn tokens_4_slice_prompt_is_stack_neutral_frugal_and_points_at_the_configured_spec() {
    let repo = init_workspace(
        "prompt",
        &Cfg {
            planning_extra: "spec_path = \"SPEC.md\"",
            ..Cfg::default()
        },
        &[("T01", &[])],
        Some("m1"),
    );
    let harness = FakeHarness::new(Box::new(|_, _| advance()));
    run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    let calls = harness.calls();
    let first = &calls[0].prompt;
    for stack in [
        "npm",
        "Vite",
        "Vitest",
        "TypeScript",
        "package.json",
        "process.exit",
        "docs/PRD.md",
    ] {
        for call in &calls {
            assert!(
                !call.prompt.contains(stack),
                "`{stack}` in prompt:\n{}",
                call.prompt
            );
        }
    }
    // The spec is mentioned only when the file exists.
    assert!(!first.contains("SPEC.md"), "{first}");
    for advice in [
        "Never use `$VAR` or `$( )` in commands.",
        "When every criterion is met and any refactor is done, stop and signal.",
        "The last line of your reply must be exactly one of these JSON signals",
    ] {
        assert!(first.contains(advice), "missing `{advice}`:\n{first}");
    }
    // Process-safety rules are preserved.
    assert!(first.contains("`pkill` or `killall`"));
    assert!(first.contains("Never edit `.prism/tickets-dag.json`"));
    assert!(first.contains("Stop every process you start."));
    // Commands are never chained: the check is one command per line.
    assert!(!first.contains(" && "), "{first}");
    // Fixed part (everything but the one-line agent spec) stays small: it is re-sent every turn.
    assert!(
        first.len() < 2000,
        "fixed prompt is {} chars:\n{first}",
        first.len()
    );
    assert!(
        !first.contains("look at it once"),
        "no UI advice for a CLI profile"
    );
    // Agents get no code navigation command.
    assert!(!first.contains("nav def"), "{first}");
    let _ = fs::remove_dir_all(&repo);

    let repo = init_workspace(
        "prompt-spec",
        &Cfg {
            planning_extra: "spec_path = \"SPEC.md\"",
            ..Cfg::default()
        },
        &[("T01", &[])],
        Some("m1"),
    );
    fs::write(repo.join("SPEC.md"), "# Spec\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "spec"]);
    let harness = FakeHarness::new(Box::new(|_, _| advance()));
    run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    let calls = harness.calls();
    assert!(
        calls[0].prompt.contains("Specification: `SPEC.md`"),
        "{}",
        calls[0].prompt
    );
    let milestone = calls.iter().find(|c| c.milestone == "m1").unwrap();
    assert!(
        milestone.prompt.contains("`SPEC.md`"),
        "{}",
        milestone.prompt
    );
    let _ = fs::remove_dir_all(&repo);
}

#[cfg(unix)]
#[test]
fn tokens_4_claude_lean_launch_tools_and_budget_flags_come_from_config() {
    let dir = temp_dir("claude-flags");
    let args_copy = dir.join("args.txt");
    let claude = dir.join("claude");
    write_script(
        &claude,
        &format!(
            r#"#!/usr/bin/env sh
for a in "$@"; do printf '%s\n' "$a"; done > '{args}'
cat > /dev/null
if [ -f '{dir}/over-budget' ]; then
  printf '%s\n' '{{"type":"result","subtype":"error_max_budget_usd","is_error":true,"session_id":"s","total_cost_usd":2.51,"usage":{{"input_tokens":900,"output_tokens":100}}}}'
  exit 1
fi
printf '%s\n' '{{"type":"result","subtype":"success","is_error":false,"result":"{{\"signal\": \"advance\", \"summary\": \"ok\"}}","usage":{{"input_tokens":1,"output_tokens":1}}}}'
"#,
            args = args_copy.display(),
            dir = dir.display()
        ),
    );
    let read_args = || -> Vec<String> {
        fs::read_to_string(&args_copy)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect()
    };
    let has = |args: &[String], flag: &[&str]| args.windows(flag.len()).any(|w| w == flag);
    let invocation = HarnessInvocation {
        working_dir: dir.clone(),
        prompt: "do it".into(),
        model: Some("sonnet".into()),
        skill_file: None,
        env: vec![],
        resume_session: None,
    };
    let config_with = |harness_extra: &str, runner: &str| -> PrismConfig {
        let ws = temp_dir("claude-flags-cfg");
        write_config(
            &ws,
            &Cfg {
                harness: &format!(
                    "active = \"claude\"\nbinary_path = \"{}\"\n{harness_extra}",
                    claude.display()
                ),
                runner,
                ..Cfg::default()
            },
        );
        let cfg = PrismConfig::load_from_file(ws.join("prism.config.toml")).unwrap();
        let _ = fs::remove_dir_all(&ws);
        cfg
    };

    // Defaults: the owned call (PRISM's system prompt, no setting files, builder tools), no budget flag.
    let adapter = CliHarnessAdapter::from_prism_config(&config_with("", ""), "prism").unwrap();
    adapter.invoke(&invocation).unwrap();
    let args = read_args();
    assert!(has(&args, &["--system-prompt"]), "{args:?}");
    assert!(has(&args, &["--strict-mcp-config"]));
    assert!(has(&args, &["--disable-slash-commands"]));
    assert!(has(&args, &["--setting-sources", ""]));
    assert!(has(&args, &["--tools", "Bash,Read,Edit,Write,Grep"]));
    assert!(!has(&args, &["--max-budget-usd"]));

    // Claude Code's own call: lean launch + the six tools.
    let stock = CliHarnessAdapter::from_prism_config(
        &config_with("claude_call = \"default\"", ""),
        "prism",
    )
    .unwrap();
    stock.invoke(&invocation).unwrap();
    let args = read_args();
    assert!(!has(&args, &["--system-prompt"]), "{args:?}");
    assert!(has(&args, &["--strict-mcp-config"]));
    assert!(has(&args, &["--disable-slash-commands"]));
    assert!(has(&args, &["--setting-sources", "project"]));
    assert!(has(&args, &["--tools", "Bash,Edit,Read,Write,Glob,Grep"]));

    // Switched off / customised in `[harness]`; budget from `[runner]`.
    let cfg = config_with(
        "claude_call = \"default\"\nclaude_lean = false\nclaude_tools = []",
        "max_budget_usd_per_dispatch = 2.5",
    );
    assert_eq!(cfg.runner_config().max_budget_usd_per_dispatch, Some(2.5));
    let adapter = CliHarnessAdapter::from_prism_config(&cfg, "prism").unwrap();
    adapter.invoke(&invocation).unwrap();
    let args = read_args();
    for flag in [
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--setting-sources",
        "--tools",
    ] {
        assert!(!has(&args, &[flag]), "{flag} must not be passed: {args:?}");
    }
    assert!(has(&args, &["--max-budget-usd", "2.5"]), "{args:?}");
    let custom = CliHarnessAdapter::from_prism_config(
        &config_with("claude_tools = [\"Read\", \"Grep\"]", ""),
        "prism",
    )
    .unwrap();
    custom.invoke(&invocation).unwrap();
    assert!(has(&read_args(), &["--tools", "Read,Grep"]));

    // A dispatch stopped by the budget is its own error, carrying what it consumed.
    fs::write(dir.join("over-budget"), "").unwrap();
    match adapter.invoke(&invocation) {
        Err(HarnessError::BudgetExceeded {
            limit_usd, usage, ..
        }) => {
            assert_eq!(limit_usd, Some(2.5));
            let usage = usage.unwrap();
            assert_eq!(usage.input_tokens, 900);
            assert_eq!(usage.cost_micro_usd, 2_510_000);
        }
        other => panic!("expected BudgetExceeded, got {other:?}"),
    }
    // Non-Claude harnesses never get Claude flags.
    let other = CliHarnessAdapter::new(HarnessKind::OpenCode, Some(claude.clone()), "prism");
    assert!(!other
        .build_command(&invocation)
        .args
        .iter()
        .any(|a| a == "--tools"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn tokens_4_budget_stopped_dispatch_goes_to_the_planner_like_the_step_cap() {
    let repo = init_workspace("budget", &Cfg::default(), &[("T01", &[])], None);
    let first = AtomicBool::new(true);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        match env_val(inv, "PRISM_STATE_ID").as_str() {
            "planner" => plan(serde_json::json!({
                "rationale": "narrow it",
                "actions": [{"action": "resume", "ticket_id": "T01", "note": "Only do the list view."}]
            })),
            "implement" if first.swap(false, Ordering::SeqCst) => {
                Err(HarnessError::BudgetExceeded {
                    binary: "claude".into(),
                    limit_usd: Some(1.0),
                    usage: Some(TokenUsage {
                        input_tokens: 4000,
                        cost_micro_usd: 1_000_000,
                        dispatches: 1,
                        ..TokenUsage::default()
                    }),
                })
            }
            _ => advance(),
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        state.status,
        RunStatus::Completed,
        "{:#?}",
        state.needs_human
    );
    let calls = harness.calls();
    let order: Vec<&str> = calls.iter().map(|c| c.state.as_str()).collect();
    assert_eq!(
        order,
        vec!["implement", "planner", "implement", "perform_qa"],
        "not retried as a crash"
    );
    assert!(
        calls[1].prompt.contains("(budget_exceeded)"),
        "{}",
        calls[1].prompt
    );
    assert!(calls[1].prompt.contains("per-dispatch budget ($1.00)"));
    assert!(calls[2].prompt.contains("Only do the list view."));
    // What the stopped dispatch cost is still accounted for.
    assert_eq!(state.usage_by_role["implement"].cost_micro_usd, 1_000_000);
    assert!(state
        .events
        .iter()
        .any(|e| e.event_type == "escalation" && e.message.contains("per-dispatch budget")));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn tokens_4_prism_usage_prints_dispatches_per_role_average_and_total_cost() {
    let repo = init_workspace("usage", &Cfg::default(), &[("T01", &[])], None);
    let harness = FakeHarness::new(Box::new(|inv, _| {
        let (tokens, cost) = match env_val(inv, "PRISM_STATE_ID").as_str() {
            "implement" => (3000, 20_000),
            _ => (1000, 5_000),
        };
        let role_regress = env_val(inv, "PRISM_STATE_ID") == "perform_qa"
            && !inv.prompt.contains("[review changes_requested]");
        let reply = if role_regress {
            regress("implement", "one more thing")
        } else {
            advance()
        };
        reply.map(|r| Reply {
            usage: Some(TokenUsage {
                input_tokens: tokens,
                cost_micro_usd: cost,
                dispatches: 1,
                ..TokenUsage::default()
            }),
            ..r
        })
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(harness.calls().len(), 4);

    let (ok, text, err) = prism(&repo, &["usage"], &[]);
    assert!(ok, "{err}");
    // Dispatch counts per role.
    assert!(text.contains("Dispatches: 4 (implement 2, qa 2)"), "{text}");
    // Average tokens per dispatch: overall and per row.
    assert!(text.contains("Average: 2000 tokens per dispatch"), "{text}");
    assert!(text.contains("AVG/DISPATCH"), "{text}");
    let row = |key: &str| {
        text.lines()
            .find(|l| l.trim_start().starts_with(key))
            .unwrap_or_else(|| panic!("no row {key} in:\n{text}"))
            .to_string()
    };
    let implement: Vec<String> = row("implement")
        .split_whitespace()
        .map(str::to_string)
        .collect();
    assert_eq!(implement[1], "2", "dispatches");
    assert_eq!(implement[6], "6000", "total");
    assert_eq!(implement[7], "3000", "average per dispatch");
    assert_eq!(row("qa").split_whitespace().nth(7), Some("1000"));
    // Total cost.
    assert!(
        text.contains("Total: 8000 tokens, $0.0500 reported cost"),
        "{text}"
    );
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// Phase 3 addition: events name the model that ran the dispatch and the state's own label
// ---------------------------------------------------------------------------------------------

#[test]
fn events_3_carry_the_model_that_ran_the_state_and_the_milestone_state_label() {
    const PINNED: &str = r#"
[state_machines.implementation]
policy = "back_any_forward_one"

[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement + E2E tests"
agent_spec = ".prism/agents/e2e-implementer.md"

[[state_machines.implementation.states]]
id = "perform_qa"
role = "qa"
label = "QA"
agent_spec = ".prism/agents/e2e-qa-reviewer.md"
model = "planning"
required_commands = ["gate-cmd"]

[[state_machines.implementation.states]]
id = "vision_e2e"
role = "milestone_e2e"
label = "Release check"
agent_spec = ".prism/agents/vision-e2e.md"
"#;
    let repo = init_workspace(
        "event-models",
        &Cfg {
            implementation: PINNED,
            ..Cfg::default()
        },
        &[("T01", &[])],
        Some("m1"),
    );
    let harness = FakeHarness::new(Box::new(|_, _| advance()));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);

    let events: Vec<serde_json::Value> = fs::read_to_string(repo.join(".prism/state/events.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let implementer = "inkling-2-mini";
    let reviewer = "claude-agent/claude-sonnet-5";

    // The QA gate command ran in the QA state, which is pinned to the planning model.
    let gates: Vec<&serde_json::Value> = events
        .iter()
        .filter(|e| e["event_type"] == "command_exit" && e["state"] == "perform_qa")
        .collect();
    assert!(!gates.is_empty(), "{events:#?}");
    for gate in &gates {
        assert_eq!(gate["model"], reviewer, "{gate}");
    }
    // A transition is labelled with the model whose dispatch caused it.
    let transitions: Vec<&serde_json::Value> = events
        .iter()
        .filter(|e| e["event_type"] == "state_transition" && e["ticket_id"] == "T01")
        .collect();
    let out_of = |from: &str| {
        transitions
            .iter()
            .find(|e| {
                e["message"]
                    .as_str()
                    .unwrap_or("")
                    .contains(&format!("{from} -> "))
            })
            .unwrap_or_else(|| panic!("no transition out of {from}: {transitions:#?}"))
    };
    assert_eq!(out_of("implement")["model"], implementer);
    assert_eq!(out_of("perform_qa")["model"], reviewer);
    // Usage events were already right; they must agree.
    for usage in events
        .iter()
        .filter(|e| e["event_type"] == "usage" && e["ticket_id"] == "T01")
    {
        let expected = if usage["state"] == "perform_qa" {
            reviewer
        } else {
            implementer
        };
        assert_eq!(usage["model"], expected, "{usage}");
    }

    // Milestone messages use the state's label, never a hardcoded name.
    let milestone_messages: Vec<&str> = events
        .iter()
        .filter(|e| e["milestone_id"] == "m1" && e["ticket_id"].is_null())
        .filter_map(|e| e["message"].as_str())
        .collect();
    assert!(
        milestone_messages
            .iter()
            .any(|m| m.contains("Release check")),
        "{milestone_messages:#?}"
    );
    assert!(
        events
            .iter()
            .all(|e| !e["message"].as_str().unwrap_or("").contains("Vision E2E")),
        "{milestone_messages:#?}"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[path = "support/tempdir.rs"]
mod tempdir;
