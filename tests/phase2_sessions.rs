//! Phase 2 follow-on: long-lived agent sessions per ticket (5) and human-assigned tickets (6).
//! Every agent and command here is a fake; nothing touches the network.
#![allow(dead_code)]

use prism_core::planner::dag_summary;
use prism_core::{
    events_log_path, load_run_state, read_board, record_event, resolve_ticket_escalation,
    run_orchestrator, save_run_state, AgentSignal, Assignee, BoardEntry, BoardKind,
    CliHarnessAdapter, CommandExecutionLog, CommandRunner, HarnessAdapter, HarnessCommandSpec,
    HarnessError, HarnessInvocation, HarnessKind, HarnessOutput, PrismConfig, RunEvent, RunState,
    RunStatus, RunnerOptions, SessionReuse, SessionSupport, SessionUse, TicketDag, TicketStatus,
    TokenUsage,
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
        "prism-p2s-{prefix}-{}-{nanos}-{}",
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
    /// Session the runner asked the harness to continue (or create).
    resume_session: Option<String>,
}

/// What a scripted agent answers: optional text before the signal line, the signal, usage.
struct Reply {
    text: String,
    signal: AgentSignal,
    usage: Option<TokenUsage>,
    /// Overrides the session ID the fake reports.
    session_id: Option<String>,
}

type Script = Box<dyn Fn(&HarnessInvocation, usize) -> Result<Reply, HarnessError> + Send + Sync>;

/// In-process fake harness: records every invocation and answers from a script.
struct FakeHarness {
    calls: Mutex<Vec<Call>>,
    script: Script,
    /// `Reported`: behaves like Claude (reports a session ID, keeps it on resume).
    /// `ClientChosen`: behaves like OpenCode/Pi (uses the ID it is given, reports none).
    support: SessionSupport,
}

impl FakeHarness {
    fn new(script: Script) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            script,
            support: SessionSupport::Reported,
        }
    }

    fn with_support(mut self, support: SessionSupport) -> Self {
        self.support = support;
        self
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
        session_id: None,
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
        session_id: None,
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
        session_id: None,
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
        session_id: None,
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
                resume_session: invocation.resume_session.clone(),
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
            session_id: match self.support {
                SessionSupport::Reported => reply
                    .session_id
                    .or_else(|| invocation.resume_session.clone())
                    .or_else(|| Some(format!("sess-{index}"))),
                _ => reply.session_id,
            },
            permission_denials: vec![],
        })
    }

    fn session_support(&self) -> SessionSupport {
        self.support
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

fn set_assignee(repo: &Path, ticket_id: &str, assignee: &str) {
    let path = repo.join(".prism/tickets-dag.json");
    let mut dag: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    for ticket in dag["tickets"].as_array_mut().unwrap() {
        if ticket["id"] == ticket_id {
            ticket["assignee"] = assignee.into();
        }
    }
    fs::write(&path, serde_json::to_string_pretty(&dag).unwrap()).unwrap();
    run_git(repo, &["commit", "-q", "-am", "assignee"]);
}

fn load_dag(repo: &Path) -> TicketDag {
    TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap()
}

fn cached_usage(input: u64, turns: u64) -> Option<TokenUsage> {
    Some(TokenUsage {
        input_tokens: input,
        cache_creation_input_tokens: 400,
        cache_read_input_tokens: 8000,
        dispatches: 1,
        turns,
        ..TokenUsage::default()
    })
}

/// implement -> QA (regress once) -> implement -> QA: the standard rework scenario.
fn rework_script(usage: Option<TokenUsage>, qa_delay: Duration) -> Script {
    let qa_runs = AtomicUsize::new(0);
    Box::new(move |inv, _| {
        if !env_val(inv, "PRISM_MILESTONE_ID").is_empty() {
            return advance().map(|r| Reply {
                usage: usage.clone(),
                ..r
            });
        }
        let reply = match env_val(inv, "PRISM_STATE_ID").as_str() {
            "implement" if inv.prompt.contains("export ignores empty input") => {
                advance_with("fixed empty input")
            }
            "implement" => advance_with("built export"),
            _ => {
                std::thread::sleep(qa_delay);
                if qa_runs.fetch_add(1, Ordering::SeqCst) == 0 {
                    regress("implement", "export ignores empty input")
                } else {
                    advance_with("all criteria covered")
                }
            }
        };
        reply.map(|r| Reply {
            usage: usage.clone(),
            ..r
        })
    })
}

fn is_full_prompt(prompt: &str) -> bool {
    prompt.contains("- Product: ") && prompt.contains("Use the file tools")
}

fn is_delta_prompt(prompt: &str) -> bool {
    prompt.starts_with("role: you are resuming ") && !prompt.contains("- Product: ")
}

// ---------------------------------------------------------------------------------------------
// 5. Long-lived agent sessions
// ---------------------------------------------------------------------------------------------

#[test]
fn sessions_5_qa_rejection_resumes_the_implementer_session_with_a_short_delta_prompt() {
    let repo = init_workspace("resume", &Cfg::default(), &[("T01", &[])], Some("m1"));
    let harness = FakeHarness::new(rework_script(cached_usage(100, 2), Duration::ZERO));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);

    let calls = harness.calls();
    let order: Vec<&str> = calls.iter().map(|c| c.state.as_str()).collect();
    assert_eq!(
        order,
        vec!["implement", "perform_qa", "implement", "perform_qa", ""]
    );
    // First dispatch of each role is a fresh agent with the full prompt.
    assert_eq!(calls[0].resume_session, None);
    assert_eq!(calls[1].resume_session, None);
    assert!(is_full_prompt(&calls[0].prompt) && is_full_prompt(&calls[1].prompt));
    // The rework resumes the implementer's own session; QA then resumes its own.
    assert_eq!(calls[2].resume_session.as_deref(), Some("sess-0"));
    assert_eq!(calls[3].resume_session.as_deref(), Some("sess-1"));
    // The milestone E2E always starts fresh.
    assert_eq!(calls[4].resume_session, None);

    // Delta prompt: what happened since, the state, the contract. Nothing already known.
    let delta = &calls[2].prompt;
    assert!(
        delta.starts_with("role: you are resuming your earlier session as the `implement` agent on ticket T01 (Slice T01)"),
        "{delta}"
    );
    assert!(
        delta.contains("State now: implement (Implement + E2E tests)"),
        "{delta}"
    );
    assert!(delta.contains("task: continue from what changed since you last spoke"));
    assert!(delta.contains("Regression feedback from 'perform_qa': export ignores empty input"));
    assert!(
        delta.contains("[review changes_requested] qa@perform_qa: Changes requested: export ignores empty input"),
        "{delta}"
    );
    assert!(delta.contains("{\"signal\": \"advance\""), "{delta}");
    for repeated in [
        "- Product: ",
        "# e2e-implementer.md",
        "Use the file tools",
        "Work only inside this directory",
        "Acceptance criteria for T01",
        "advance: built export", // its own attempt
    ] {
        assert!(
            !delta.contains(repeated),
            "delta repeats `{repeated}`:\n{delta}"
        );
    }
    assert!(
        delta.len() * 2 < calls[0].prompt.len(),
        "delta {} chars vs full {} chars",
        delta.len(),
        calls[0].prompt.len()
    );
    // QA's delta: the implementer's new attempt and files, not QA's own review; it may regress.
    let qa_delta = &calls[3].prompt;
    assert!(is_delta_prompt(qa_delta), "{qa_delta}");
    assert!(
        qa_delta.contains("[attempt] implement@implement: advance: fixed empty input"),
        "{qa_delta}"
    );
    assert!(!qa_delta.contains("Changes requested"), "{qa_delta}");
    assert!(qa_delta.contains("\"target_state\": \"implement\""));
    assert!(
        !delta.contains("\"signal\": \"regress\""),
        "first state cannot regress"
    );

    // One session per role is stored on the ticket and persisted.
    let sessions = &state.tickets["T01"].sessions;
    assert_eq!(sessions.len(), 2);
    let implement = &sessions["implement"];
    assert_eq!(implement.session_id, "sess-0");
    assert_eq!(implement.dispatches, 2);
    assert_eq!(implement.model, "inkling-2-mini");
    assert_eq!(implement.last_context_tokens, (100 + 400 + 8000) / 2);
    assert!(implement.last_used_epoch_secs > 0);
    assert_eq!(sessions["qa"].session_id, "sess-1");
    assert_eq!(sessions["qa"].dispatches, 2);
    let persisted = load_run_state(&repo).unwrap().unwrap();
    assert_eq!(
        persisted.tickets["T01"].sessions["implement"].session_id,
        "sess-0"
    );

    // Usage events say whether the dispatch resumed, the idle time and the cache counts.
    let ticket_usage: Vec<&RunEvent> = state
        .events
        .iter()
        .filter(|e| e.event_type == "usage" && e.ticket_id.as_deref() == Some("T01"))
        .collect();
    let resumed: Vec<bool> = ticket_usage
        .iter()
        .map(|e| e.session.as_ref().unwrap().resumed)
        .collect();
    assert_eq!(resumed, vec![false, false, true, true]);
    assert_eq!(ticket_usage[0].session.as_ref().unwrap().idle_secs, None);
    let resumed_event = ticket_usage[2];
    let session = resumed_event.session.as_ref().unwrap();
    assert!(session.idle_secs.unwrap() < 60);
    assert_eq!(session.session_id.as_deref(), Some("sess-0"));
    let usage = resumed_event.usage.as_ref().unwrap();
    assert_eq!(
        (
            usage.cache_read_input_tokens,
            usage.cache_creation_input_tokens
        ),
        (8000, 400)
    );
    assert!(resumed_event.message.contains("resumed session"));
    let milestone_usage = state
        .events
        .iter()
        .find(|e| {
            e.event_type == "usage"
                && e.milestone_id.as_deref() == Some("m1")
                && e.ticket_id.is_none()
        })
        .unwrap();
    assert!(milestone_usage.session.is_none());
    assert!(state
        .events
        .iter()
        .any(|e| e.message.contains("resuming session sess-0")));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn sessions_5_policy_fresh_mode_idle_limit_and_context_limit_start_a_new_agent() {
    let run =
        |name: &str, runner: &str, usage: Option<TokenUsage>, qa_delay: Duration| -> Vec<Call> {
            let repo = init_workspace(
                name,
                &Cfg {
                    runner,
                    ..Cfg::default()
                },
                &[("T01", &[])],
                None,
            );
            let harness = FakeHarness::new(rework_script(usage, qa_delay));
            let state =
                run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
            assert_eq!(state.status, RunStatus::Completed, "{name}");
            let _ = fs::remove_dir_all(&repo);
            harness.calls()
        };

    // session_reuse = "fresh": never resume, always the full prompt.
    let calls = run(
        "policy-fresh",
        "session_reuse = \"fresh\"",
        cached_usage(100, 2),
        Duration::ZERO,
    );
    assert_eq!(calls.len(), 4);
    assert!(calls.iter().all(|c| c.resume_session.is_none()));
    assert!(calls.iter().all(|c| is_full_prompt(&c.prompt)));

    // Idle longer than resume_max_idle_secs: the cache is gone, start fresh.
    let calls = run(
        "policy-idle",
        "resume_max_idle_secs = 0",
        cached_usage(100, 2),
        Duration::from_millis(1100),
    );
    assert_eq!(calls[2].state, "implement");
    assert_eq!(
        calls[2].resume_session, None,
        "idle session must not be resumed"
    );
    assert!(is_full_prompt(&calls[2].prompt));

    // Last dispatch reported more context than resume_max_context_tokens: start fresh...
    let calls = run(
        "policy-context-over",
        "resume_max_context_tokens = 1000",
        cached_usage(5000, 1),
        Duration::ZERO,
    );
    assert_eq!(
        calls[2].resume_session, None,
        "oversized session must not be resumed"
    );
    assert!(is_full_prompt(&calls[2].prompt));
    // ...and the same history spread over many turns is small enough per turn to resume.
    let calls = run(
        "policy-context-under",
        "resume_max_context_tokens = 1000",
        cached_usage(5000, 20),
        Duration::ZERO,
    );
    assert_eq!(calls[2].resume_session.as_deref(), Some("sess-0"));

    // A harness without sessions is never asked to resume.
    let repo = init_workspace("policy-none", &Cfg::default(), &[("T01", &[])], None);
    let harness =
        FakeHarness::new(rework_script(None, Duration::ZERO)).with_support(SessionSupport::None);
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert!(harness.calls().iter().all(|c| c.resume_session.is_none()));
    assert!(state.tickets["T01"].sessions.is_empty());
    let _ = fs::remove_dir_all(&repo);

    // Defaults.
    let repo = init_workspace("policy-defaults", &Cfg::default(), &[("T01", &[])], None);
    let cfg = PrismConfig::load_from_file(repo.join("prism.config.toml"))
        .unwrap()
        .runner_config();
    assert_eq!(cfg.session_reuse, SessionReuse::Resume);
    assert_eq!(cfg.resume_max_idle_secs, 3300);
    assert_eq!(cfg.resume_max_context_tokens, 150_000);
    let _ = fs::remove_dir_all(&repo);
    let repo_cfg: PrismConfig = toml::from_str(
        &fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("prism.config.toml"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(repo_cfg.runner.unwrap().session_reuse, SessionReuse::Resume);
}

#[test]
fn sessions_5_planner_amend_split_and_a_recreated_worktree_start_fresh_but_resume_keeps_the_session(
) {
    // QA regresses once -> rework_loop (limit 1) -> planner. `amend` changes the plan: fresh.
    // `resume` does not: the implementer's session continues with the planner's note.
    for action in ["amend", "resume"] {
        let repo = init_workspace(
            &format!("planner-{action}"),
            &Cfg {
                runner: "max_qa_rounds = 1",
                ..Cfg::default()
            },
            &[("T01", &[])],
            None,
        );
        let harness = FakeHarness::new(Box::new(move |inv, _| {
            match env_val(inv, "PRISM_STATE_ID").as_str() {
                "planner" if action == "amend" => plan(serde_json::json!({
                    "rationale": "narrow it",
                    "actions": [{"action": "amend", "ticket_id": "T01", "description": "NARROWED scope"}]
                })),
                "planner" => plan(serde_json::json!({
                    "rationale": "clear fix",
                    "actions": [{"action": "resume", "ticket_id": "T01", "note": "Do X exactly"}]
                })),
                "implement" => advance(),
                _ if inv.prompt.contains("NARROWED") || inv.prompt.contains("Do X exactly") => {
                    advance()
                }
                _ => regress("implement", "not good enough"),
            }
        }));
        let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
        assert_eq!(
            state.status,
            RunStatus::Completed,
            "{action}: {:#?}",
            state.needs_human
        );
        let calls = harness.calls();
        let order: Vec<&str> = calls.iter().map(|c| c.state.as_str()).collect();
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
        assert_eq!(
            calls[2].resume_session, None,
            "the planner is always a fresh agent"
        );
        if action == "amend" {
            assert_eq!(
                calls[3].resume_session, None,
                "amended ticket: fresh implementer"
            );
            assert!(is_full_prompt(&calls[3].prompt) && calls[3].prompt.contains("NARROWED scope"));
            assert_eq!(calls[4].resume_session, None, "amended ticket: fresh QA");
        } else {
            assert_eq!(calls[3].resume_session.as_deref(), Some("sess-0"));
            assert!(is_delta_prompt(&calls[3].prompt));
            assert!(
                calls[3].prompt.contains("Do X exactly"),
                "{}",
                calls[3].prompt
            );
            assert_eq!(calls[4].resume_session.as_deref(), Some("sess-1"));
        }
        let _ = fs::remove_dir_all(&repo);
    }

    // A ticket created by a planner split starts fresh even though it inherits the branch.
    let repo = init_workspace("planner-split", &Cfg::default(), &[("T01", &[])], None);
    let harness = FakeHarness::new(Box::new(|inv, _| {
        match (
            env_val(inv, "PRISM_STATE_ID").as_str(),
            env_val(inv, "PRISM_TICKET_ID").as_str(),
        ) {
            ("planner", _) => plan(serde_json::json!({
                "rationale": "two slices",
                "actions": [{"action": "split", "ticket_id": "T01", "inherit_work": "T01a", "into": [
                    {"id": "T01a", "title": "A", "description": "a", "acceptance_criteria": ["it works"]},
                    {"id": "T01b", "title": "B", "description": "b", "acceptance_criteria": ["it works"]}
                ]}]
            })),
            ("implement", "T01") => escalate("too large"),
            _ => advance(),
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let first_t01a = harness
        .calls()
        .into_iter()
        .find(|c| c.ticket == "T01a")
        .unwrap();
    assert_eq!(first_t01a.resume_session, None);
    assert!(is_full_prompt(&first_t01a.prompt));
    assert_eq!(
        state.tickets["T01"].sessions["implement"].session_id,
        "sess-0"
    );
    let _ = fs::remove_dir_all(&repo);

    // Recreated worktree: fresh. Same flow with the worktree kept: QA's session is resumed.
    for recreate in [true, false] {
        let repo = init_workspace(
            &format!("worktree-{recreate}"),
            &Cfg {
                runner: "max_replans_per_subject = 0",
                ..Cfg::default()
            },
            &[("T01", &[])],
            None,
        );
        let harness = FakeHarness::new(Box::new(|inv, _| {
            match env_val(inv, "PRISM_STATE_ID").as_str() {
                "implement" => advance(),
                _ if inv.prompt.contains("go on") => advance(),
                _ => escalate("unsure about the format"),
            }
        }));
        let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
        assert_eq!(state.status, RunStatus::Blocked);
        if recreate {
            run_git(
                &repo,
                &["worktree", "remove", "--force", ".prism/worktrees/t01"],
            );
        }
        resolve_ticket_escalation(&repo, "T01", "go on", None, None).unwrap();
        let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
        assert_eq!(state.status, RunStatus::Completed);
        let qa_again = harness
            .calls()
            .into_iter()
            .filter(|c| c.state == "perform_qa")
            .nth(1)
            .unwrap();
        if recreate {
            assert_eq!(qa_again.resume_session, None, "new worktree: fresh agent");
            assert!(is_full_prompt(&qa_again.prompt));
        } else {
            assert_eq!(qa_again.resume_session.as_deref(), Some("sess-1"));
            assert!(is_delta_prompt(&qa_again.prompt) && qa_again.prompt.contains("go on"));
        }
        let _ = fs::remove_dir_all(&repo);
    }
}

#[test]
fn sessions_5_failed_resume_falls_back_to_a_fresh_dispatch_in_the_same_step() {
    // Four successful dispatches are needed and exactly four are allowed: the failed resume
    // must not consume the step budget.
    let repo = init_workspace(
        "resume-fallback",
        &Cfg {
            runner: "max_steps_per_ticket = 4",
            ..Cfg::default()
        },
        &[("T01", &[])],
        None,
    );
    let qa_runs = AtomicUsize::new(0);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        match env_val(inv, "PRISM_STATE_ID").as_str() {
            "implement" if inv.resume_session.is_some() => Err(HarnessError::NonZeroExit {
                binary: "claude".into(),
                exit_code: Some(1),
                stdout: String::new(),
                stderr: "No conversation found with session ID: sess-0".into(),
            }),
            "implement" => advance(),
            _ if qa_runs.fetch_add(1, Ordering::SeqCst) == 0 => {
                regress("implement", "handle the empty file")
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

    let calls = harness.calls();
    let order: Vec<&str> = calls.iter().map(|c| c.state.as_str()).collect();
    assert_eq!(
        order,
        vec![
            "implement",
            "perform_qa",
            "implement",
            "implement",
            "perform_qa"
        ]
    );
    assert_eq!(calls[2].resume_session.as_deref(), Some("sess-0"));
    assert!(is_delta_prompt(&calls[2].prompt));
    // Same step again, as a fresh agent with the full prompt and the same findings.
    assert_eq!(calls[3].resume_session, None);
    assert!(is_full_prompt(&calls[3].prompt));
    assert!(calls[3].prompt.contains("handle the empty file"));
    // The dead session was replaced by the new one.
    let implement = &state.tickets["T01"].sessions["implement"];
    assert_eq!(implement.session_id, "sess-3");
    assert_eq!(implement.dispatches, 1);
    // Recorded on the board and as an event; no usage event for the failed attempt.
    let board = read_board(&repo).unwrap();
    assert!(board
        .iter()
        .any(|e| e.meta_str("outcome") == Some("resume_failed")
            && e.body
                .contains("Could not resume the implement session sess-0")
            && e.body.contains("No conversation found")));
    assert!(state.events.iter().any(|e| e
        .message
        .contains("Starting a fresh agent with the full prompt")));
    assert_eq!(
        state
            .events
            .iter()
            .filter(|e| e.event_type == "usage")
            .count(),
        4
    );
    assert!(state.tickets["T01"].escalation.is_none());
    let _ = fs::remove_dir_all(&repo);

    // Create-or-reuse harnesses (OpenCode, Pi): PRISM chooses the session ID on the first
    // dispatch and passes the same one to resume.
    let repo = init_workspace(
        "resume-client-chosen",
        &Cfg::default(),
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::new(rework_script(None, Duration::ZERO))
        .with_support(SessionSupport::ClientChosen);
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let calls = harness.calls();
    let chosen = calls[0].resume_session.clone().expect("ID chosen up front");
    assert_eq!(chosen.len(), 36, "UUID-shaped: {chosen}");
    assert!(
        is_full_prompt(&calls[0].prompt),
        "the first dispatch still gets the full prompt"
    );
    assert_ne!(
        calls[1].resume_session, calls[0].resume_session,
        "one session per role"
    );
    assert_eq!(calls[2].resume_session.as_deref(), Some(chosen.as_str()));
    assert!(is_delta_prompt(&calls[2].prompt));
    assert_eq!(
        state.tickets["T01"].sessions["implement"].session_id,
        chosen
    );
    let usage: Vec<&SessionUse> = state
        .events
        .iter()
        .filter(|e| e.event_type == "usage")
        .filter_map(|e| e.session.as_ref())
        .collect();
    assert_eq!(
        usage.iter().map(|s| s.resumed).collect::<Vec<_>>(),
        vec![false, false, true, true]
    );
    let _ = fs::remove_dir_all(&repo);

    // A harness that refuses the chosen ID does not block the ticket: PRISM carries on without
    // sessions.
    let repo = init_workspace("session-refused", &Cfg::default(), &[("T01", &[])], None);
    let harness = FakeHarness::new(Box::new(|inv, _| {
        if inv.resume_session.is_some() {
            return Err(HarnessError::NonZeroExit {
                binary: "opencode".into(),
                exit_code: Some(1),
                stdout: String::new(),
                stderr: "Session not found".into(),
            });
        }
        advance()
    }))
    .with_support(SessionSupport::ClientChosen);
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        state.status,
        RunStatus::Completed,
        "{:#?}",
        state.tickets["T01"].escalation
    );
    let sessions: Vec<bool> = harness
        .calls()
        .iter()
        .map(|c| c.resume_session.is_some())
        .collect();
    assert_eq!(
        sessions,
        vec![true, false, false],
        "refused once, then no sessions"
    );
    assert!(state.tickets["T01"].sessions.is_empty());
    assert!(read_board(&repo)
        .unwrap()
        .iter()
        .any(|e| e.meta_str("outcome") == Some("sessions_disabled")));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn sessions_5_each_harness_maps_the_session_to_its_own_flag() {
    let inv = HarnessInvocation {
        working_dir: PathBuf::from("/tmp/wt"),
        prompt: "p".into(),
        model: Some("m".into()),
        skill_file: Some(PathBuf::from("/tmp/skill.md")),
        env: vec![],
        resume_session: Some("S1".into()),
    };
    let args = |kind: HarnessKind, bin: Option<&str>| {
        CliHarnessAdapter::new(kind, bin.map(PathBuf::from), "prism")
            .build_command(&inv)
            .args
    };
    assert_eq!(
        args(HarnessKind::Claude, None),
        ["-p", "p", "--model", "m", "--resume", "S1"]
    );
    assert_eq!(
        args(HarnessKind::OpenCode, None),
        ["run", "--session", "S1", "--model", "m", "p"]
    );
    assert_eq!(
        args(HarnessKind::Pi, None),
        ["-p", "--session-id", "S1", "--model", "m", "p"]
    );
    assert_eq!(
        args(HarnessKind::Codex, None),
        ["exec", "resume", "S1", "--model", "m", "p"]
    );
    assert_eq!(
        args(HarnessKind::Antigravity, Some("agy")),
        ["--conversation", "S1", "--model", "m", "-p", "p"]
    );
    // The custom harness ignores it.
    assert_eq!(
        args(HarnessKind::Custom("x".into()), Some("x")),
        ["--model", "m", "p"]
    );
    // Without a session nothing changes.
    let fresh = HarnessInvocation {
        resume_session: None,
        ..inv.clone()
    };
    assert_eq!(
        CliHarnessAdapter::new(HarnessKind::Claude, None, "prism")
            .build_command(&fresh)
            .args,
        ["-p", "p", "--model", "m"]
    );

    let support = |kind: HarnessKind| CliHarnessAdapter::new(kind, None, "prism").session_support();
    assert_eq!(support(HarnessKind::Claude), SessionSupport::Reported);
    assert_eq!(support(HarnessKind::OpenCode), SessionSupport::ClientChosen);
    assert_eq!(support(HarnessKind::Pi), SessionSupport::ClientChosen);
    assert_eq!(support(HarnessKind::Codex), SessionSupport::None);
    assert_eq!(
        support(HarnessKind::Custom("x".into())),
        SessionSupport::None
    );
}

#[cfg(unix)]
#[test]
fn sessions_5_real_claude_is_resumed_with_its_reported_session_id() {
    let dir = temp_dir("claude-resume");
    let args_copy = dir.join("args.txt");
    let stdin_copy = dir.join("stdin.txt");
    let claude = dir.join("claude");
    write_script(
        &claude,
        &format!(
            r#"#!/usr/bin/env sh
for a in "$@"; do printf '%s\n' "$a"; done > '{args}'
cat > '{stdin}'
printf '%s\n' '{{"type":"result","subtype":"success","is_error":false,"num_turns":4,"result":"{{\"signal\": \"advance\", \"summary\": \"ok\"}}","session_id":"sess-real-7","usage":{{"input_tokens":20,"output_tokens":30,"cache_creation_input_tokens":480,"cache_read_input_tokens":8300,"cache_creation":{{"ephemeral_1h_input_tokens":480}}}}}}'
"#,
            args = args_copy.display(),
            stdin = stdin_copy.display()
        ),
    );
    let adapter = CliHarnessAdapter::new(HarnessKind::Claude, Some(claude), "prism");
    let output = adapter
        .invoke(&HarnessInvocation {
            working_dir: dir.clone(),
            prompt: "delta prompt".into(),
            model: Some("sonnet".into()),
            skill_file: None,
            env: vec![],
            resume_session: Some("sess-real-7".into()),
        })
        .unwrap();
    let args: Vec<String> = fs::read_to_string(&args_copy)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert!(
        args.windows(2).any(|w| w == ["--resume", "sess-real-7"]),
        "{args:?}"
    );
    assert!(args.contains(&"-p".to_string()));
    assert_eq!(
        fs::read_to_string(&stdin_copy).unwrap(),
        "delta prompt",
        "delta goes on stdin"
    );
    assert_eq!(output.session_id.as_deref(), Some("sess-real-7"));
    let usage = output.usage.unwrap();
    assert_eq!(usage.turns, 4);
    assert_eq!(usage.context_tokens(), (20 + 480 + 8300) / 4 + 30);
    assert!((usage.cache_read_share() - 8300.0 / 8800.0).abs() < 1e-9);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn sessions_5_prism_usage_reports_resumed_vs_fresh_and_cache_share_by_idle_time() {
    let repo = init_workspace("usage-resume", &Cfg::default(), &[("T01", &[])], Some("m1"));
    let harness = FakeHarness::new(rework_script(cached_usage(100, 2), Duration::ZERO));
    run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();

    // Two more resumed dispatches from a longer run: one after 10 minutes, one after the cache expired.
    let mut state: RunState = load_run_state(&repo).unwrap().unwrap();
    for (idle, cache_read, cache_write) in [(600u64, 5000u64, 5000u64), (4000, 0, 9000)] {
        let usage = TokenUsage {
            cache_read_input_tokens: cache_read,
            cache_creation_input_tokens: cache_write,
            dispatches: 1,
            ..TokenUsage::default()
        };
        record_event(
            &repo,
            &mut state,
            RunEvent {
                config: None,
                timestamp_epoch_secs: 1,
                ticket_id: Some("T01".into()),
                milestone_id: None,
                event_type: "usage".into(),
                state: Some("implement".into()),
                model: Some("inkling-2-mini".into()),
                command: None,
                exit_code: None,
                tokens: Some(usage.total_tokens() as usize),
                usage: Some(usage),
                estimated: false,
                session: Some(SessionUse {
                    resumed: true,
                    idle_secs: Some(idle),
                    session_id: Some("sess-0".into()),
                }),
                agent: None,
                message: "synthetic".into(),
            },
        )
        .unwrap();
    }
    save_run_state(&repo, &state).unwrap();
    assert!(fs::read_to_string(events_log_path(&repo))
        .unwrap()
        .contains("\"idle_secs\":600"));

    let (ok, text, err) = prism(&repo, &["usage"], &[]);
    assert!(ok, "{err}");
    assert!(text.contains("Resumed vs fresh:"), "{text}");
    let line = |needle: &str| {
        text.lines()
            .skip_while(|l| !l.contains("Resumed vs fresh:"))
            .find(|l| l.trim_start().starts_with(needle))
            .unwrap_or_else(|| panic!("no `{needle}` line in:\n{text}"))
            .split_whitespace()
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    // fresh: implement + qa + milestone (the milestone reports the same usage: 8500 tokens each).
    assert_eq!(line("fresh")[1..3], ["3", "8500"]);
    // resumed: 2 from the run (8500 each) + 2 synthetic (10000 + 9000) = 36000 / 4.
    assert_eq!(line("resumed")[1..3], ["4", "9000"]);
    let under5 = line("<5 min").join(" ");
    assert!(
        under5.contains("2 dispatches") && under5.contains("94.1% cache read"),
        "{under5}"
    );
    assert!(under5.contains("(read 16000, write 800,"), "{under5}");
    let mid = line("5-60 min").join(" ");
    assert!(
        mid.contains("1 dispatches") && mid.contains("50.0% cache read"),
        "{mid}"
    );
    let over = line(">60 min").join(" ");
    assert!(
        over.contains("1 dispatches") && over.contains("0.0% cache read"),
        "{over}"
    );
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// 6. Ticket assignee: a model or the human
// ---------------------------------------------------------------------------------------------

#[test]
fn assignee_6_human_ticket_waits_without_blocking_and_submit_sends_it_through_qa_and_merge() {
    let repo = init_workspace(
        "human-ticket",
        &Cfg {
            // A QA limit of 1 would raise rework_loop for an agent ticket; not for a human one.
            runner: "max_qa_rounds = 1",
            ..Cfg::default()
        },
        &[("T01", &[]), ("T02", &[]), ("T03", &["T01"])],
        None,
    );
    set_assignee(&repo, "T01", "human");
    assert_eq!(load_dag(&repo).tickets[0].assignee, Assignee::Human);
    assert_eq!(
        load_dag(&repo).tickets[1].assignee,
        Assignee::Model,
        "default is the model"
    );

    let t01_qa = AtomicUsize::new(0);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        if env_val(inv, "PRISM_TICKET_ID") == "T01"
            && env_val(inv, "PRISM_STATE_ID") == "perform_qa"
            && t01_qa.fetch_add(1, Ordering::SeqCst) == 0
        {
            return regress("implement", "no test for an empty file");
        }
        advance()
    }));
    let commands = FakeCommands::all_pass();

    // Run 1: the other ticket proceeds; the human ticket waits; the run pauses (not blocked).
    let state = run_orchestrator(&repo, &opts(2), &harness, &commands).unwrap();
    assert_eq!(state.tickets["T02"].status, TicketStatus::Verified);
    assert_eq!(state.tickets["T01"].status, TicketStatus::AwaitingHuman);
    assert_eq!(state.tickets["T03"].status, TicketStatus::Queued);
    assert_eq!(
        state.status,
        RunStatus::Paused,
        "awaiting a human is neither blocked nor completed"
    );
    assert!(state.tickets["T01"].escalation.is_none());
    assert!(
        harness.calls().iter().all(|c| c.ticket != "T01"),
        "no agent implements a human ticket"
    );
    assert!(state
        .events
        .iter()
        .any(|e| e.message.contains("Run paused: waiting for a human on T01")));

    let wt = repo.join(".prism/worktrees/t01");
    assert!(wt.is_dir(), "worktree is prepared for the human");
    let board = read_board(&repo).unwrap();
    let waiting: Vec<&BoardEntry> = board
        .iter()
        .filter(|e| e.meta_str("outcome") == Some("awaiting_human"))
        .collect();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].subject, "T01");
    assert_eq!(waiting[0].author_role, "orchestrator");
    assert_eq!(
        waiting[0].meta_str("worktree_path"),
        Some(wt.to_str().unwrap())
    );
    assert_eq!(waiting[0].meta_str("branch"), Some("prism/wt-t01"));
    assert!(waiting[0].body.contains("Acceptance criteria for T01"));
    assert!(waiting[0].body.contains("prism ticket submit T01"));

    let dag = load_dag(&repo);
    assert_eq!(dag.tickets[0].status, TicketStatus::AwaitingHuman);
    assert!(
        dag.ready_tickets().is_empty(),
        "T03 waits for T01; T01 is not ready work"
    );
    assert!(!dag.all_tickets_done());
    assert!(
        dag_summary(&dag, 50).contains("- T01 [awaiting_human, human]"),
        "{}",
        dag_summary(&dag, 50)
    );
    assert!(fs::read_to_string(repo.join(".prism/tickets-dag.json"))
        .unwrap()
        .contains("\"awaiting_human\""));
    let (ok, _, err) = prism(&repo, &["dag", "validate", ".prism/tickets-dag.json"], &[]);
    assert!(ok, "{err}");
    let (ok, _, err) = prism(&repo, &["status"], &[]);
    assert!(ok, "{err}");

    // Running again changes nothing and does not nag.
    let before = harness.calls().len();
    let state = run_orchestrator(&repo, &opts(2), &harness, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Paused);
    assert_eq!(harness.calls().len(), before);
    assert_eq!(
        read_board(&repo)
            .unwrap()
            .iter()
            .filter(|e| e.meta_str("outcome") == Some("awaiting_human"))
            .count(),
        1
    );

    // Only an awaiting ticket can be submitted, and a summary is required.
    let (ok, _, err) = prism(&repo, &["ticket", "submit", "T02", "--summary", "x"], &[]);
    assert!(!ok && err.contains("not awaiting_human"), "{err}");
    let (ok, _, err) = prism(&repo, &["ticket", "submit", "T01"], &[]);
    assert!(!ok && err.contains("--summary"), "{err}");

    // The human works in the worktree and submits from there, without committing.
    fs::write(wt.join("importer.txt"), "by hand\n").unwrap();
    let (ok, out, err) = prism(
        &wt,
        &[
            "ticket",
            "submit",
            "T01",
            "--summary",
            "Wrote the importer by hand",
        ],
        &[],
    );
    assert!(ok, "{err}");
    assert!(out.contains("Ticket T01 submitted"), "{out}");
    let dag = load_dag(&repo);
    assert_eq!(dag.tickets[0].status, TicketStatus::InQa);
    assert_eq!(dag.tickets[0].implementation_state, "perform_qa");
    assert!(run_git(&repo, &["log", "-1", "--format=%s", "prism/wt-t01"]).contains("feat(T01)"));
    assert_eq!(
        run_git(&wt, &["status", "--porcelain"]),
        "",
        "PRISM committed the human's work"
    );
    let board = read_board(&repo).unwrap();
    let attempt = entries_of(&board, "T01", BoardKind::Attempt)[0];
    assert_eq!(attempt.author_role, "human");
    assert_eq!(attempt.body, "advance: Wrote the importer by hand");
    assert_eq!(
        attempt.changed_files().unwrap(),
        vec!["importer.txt".to_string()]
    );

    // Run 2: the normal QA agent reviews it and sends it back -> awaiting_human again, with the
    // findings on the board, and still no implementer agent and no rework_loop.
    let state = run_orchestrator(&repo, &opts(2), &harness, &commands).unwrap();
    assert_eq!(harness.states_for("T01"), vec!["perform_qa"]);
    let qa_call = harness
        .calls()
        .into_iter()
        .find(|c| c.ticket == "T01")
        .unwrap();
    assert!(
        qa_call.prompt.contains(
            "[attempt] human@implement: advance: Wrote the importer by hand (files: importer.txt)"
        ),
        "{}",
        qa_call.prompt
    );
    assert_eq!(state.tickets["T01"].status, TicketStatus::AwaitingHuman);
    assert_eq!(
        state.tickets["T01"].state_machine.current_state().id,
        "implement"
    );
    assert_eq!(state.status, RunStatus::Paused);
    assert!(
        state.tickets["T01"].escalation.is_none(),
        "no rework_loop for a human ticket"
    );
    assert!(harness.planner_calls().is_empty());
    let board = read_board(&repo).unwrap();
    let returned = board
        .iter()
        .rev()
        .find(|e| e.meta_str("outcome") == Some("awaiting_human"))
        .unwrap();
    assert!(
        returned.body.starts_with("Returned to the human assignee."),
        "{}",
        returned.body
    );
    assert!(returned.body.contains("no test for an empty file"));

    // Fix, submit through the library API, run 3: QA passes, gates and merge apply, T03 follows.
    fs::write(wt.join("importer.txt"), "by hand, with the empty case\n").unwrap();
    assert!(prism_core::submit_ticket(&repo, "T01", "Covered the empty file").unwrap());
    let state = run_orchestrator(&repo, &opts(2), &harness, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    assert_eq!(state.tickets["T03"].status, TicketStatus::Verified);
    assert_eq!(harness.states_for("T01"), vec!["perform_qa", "perform_qa"]);
    assert_eq!(
        fs::read_to_string(repo.join("importer.txt")).unwrap(),
        "by hand, with the empty case\n",
        "the human's work was merged"
    );
    let board = read_board(&repo).unwrap();
    assert_eq!(
        entries_of(&board, "T01", BoardKind::Handoff)[0].body,
        "Covered the empty file"
    );

    // The schema knows the new status and field.
    let schema = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("schemas/ticket-dag.schema.json"),
    )
    .unwrap();
    assert!(schema.contains("\"awaiting_human\"") && schema.contains("\"assignee\""));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn assignee_6_assign_switches_between_human_and_model_with_policy_check_and_session_reset() {
    let repo = init_workspace(
        "assign",
        &Cfg::default(),
        &[("T01", &[]), ("T02", &["T01"])],
        None,
    );
    let harness = FakeHarness::new(Box::new(|_, _| advance()));

    // Queued ticket -> human.
    let (ok, out, err) = prism(&repo, &["ticket", "assign", "T02", "--human"], &[]);
    assert!(ok, "{err}");
    assert!(out.contains("Ticket T02 assigned to a human"), "{out}");
    assert_eq!(load_dag(&repo).tickets[1].assignee, Assignee::Human);
    assert!(read_board(&repo).unwrap().iter().any(|e| e.subject == "T02"
        && e.kind == BoardKind::Decision
        && e.author_role == "human"
        && e.body.contains("assigned to a human")));
    // Argument and policy errors are clear and change nothing.
    let (ok, _, err) = prism(&repo, &["ticket", "assign", "T01"], &[]);
    assert!(!ok && err.contains("exactly one of"), "{err}");
    let (ok, _, err) = prism(
        &repo,
        &["ticket", "assign", "T01", "--human", "--model", "fast"],
        &[],
    );
    assert!(!ok && err.contains("exactly one of"), "{err}");
    let (ok, _, err) = prism(
        &repo,
        &["ticket", "assign", "T01", "--model", "no-such-model"],
        &[],
    );
    assert!(
        !ok && err.contains("cannot assign T01") && err.contains("no-such-model"),
        "{err}"
    );
    assert_eq!(load_dag(&repo).tickets[0].model_assignment.model, "fast");
    let (ok, _, err) = prism(&repo, &["ticket", "assign", "T99", "--human"], &[]);
    assert!(!ok && err.contains("T99"), "{err}");

    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    assert_eq!(state.tickets["T02"].status, TicketStatus::AwaitingHuman);
    assert_eq!(state.status, RunStatus::Paused);

    // Human -> model: an agent picks the ticket up.
    let (ok, out, err) = prism(
        &repo,
        &["ticket", "assign", "T02", "--model", "planning"],
        &[],
    );
    assert!(ok, "{err}");
    assert!(out.contains("assigned to model planning"), "{out}");
    let dag = load_dag(&repo);
    assert_eq!(dag.tickets[1].assignee, Assignee::Model);
    assert_eq!(dag.tickets[1].model_assignment.model, "planning");
    assert!(dag.tickets[1].model_assignment.user_override);
    assert_eq!(dag.tickets[1].status, TicketStatus::InProgress);
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let t02_impl = harness
        .calls()
        .into_iter()
        .find(|c| c.ticket == "T02" && c.state == "implement")
        .expect("an agent implemented T02 after the reassignment");
    assert_eq!(t02_impl.model, "claude-agent/claude-sonnet-5");
    // A verified ticket cannot be reassigned.
    let (ok, _, err) = prism(&repo, &["ticket", "assign", "T02", "--human"], &[]);
    assert!(!ok && err.contains("verified"), "{err}");
    let _ = fs::remove_dir_all(&repo);

    // A model change resets the ticket's stored sessions (they belong to the old model).
    let repo = init_workspace(
        "assign-sessions",
        &Cfg {
            runner: "max_replans_per_subject = 0",
            ..Cfg::default()
        },
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::new(Box::new(|inv, _| {
        match env_val(inv, "PRISM_STATE_ID").as_str() {
            "implement" => advance(),
            _ if inv.prompt.contains("carry on") => advance(),
            _ => escalate("which locale?"),
        }
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.tickets["T01"].status, TicketStatus::Blocked);
    assert_eq!(state.tickets["T01"].sessions.len(), 2);
    assert!(prism_core::assign_ticket(&repo, "T01", Some("planning")).unwrap());
    let state = load_run_state(&repo).unwrap().unwrap();
    assert!(state.tickets["T01"].sessions.is_empty());
    assert_eq!(
        state.tickets["T01"].resolved_model,
        "claude-agent/claude-sonnet-5"
    );
    assert_eq!(
        state.tickets["T01"].status,
        TicketStatus::Blocked,
        "still blocked until resolved"
    );
    resolve_ticket_escalation(&repo, "T01", "carry on", None, None).unwrap();
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    let qa_again = harness
        .calls()
        .into_iter()
        .filter(|c| c.state == "perform_qa")
        .nth(1)
        .unwrap();
    assert_eq!(qa_again.model, "claude-agent/claude-sonnet-5");
    assert_eq!(
        qa_again.resume_session, None,
        "new model: fresh agent, not the old session"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn assignee_6_assign_during_a_run_goes_through_the_inbox_and_is_rejected_mid_dispatch() {
    let repo = init_workspace(
        "assign-inbox",
        &Cfg::default(),
        &[("T01", &[]), ("T02", &[]), ("T03", &["T01"])],
        None,
    );
    let started = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let assigned = Arc::new(AtomicBool::new(false));
    let (started_c, release_c, assigned_c) = (
        Arc::clone(&started),
        Arc::clone(&release),
        Arc::clone(&assigned),
    );
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        match (
            env_val(inv, "PRISM_TICKET_ID").as_str(),
            env_val(inv, "PRISM_STATE_ID").as_str(),
        ) {
            ("T01", "implement") => {
                started_c.store(true, Ordering::SeqCst);
                poll(Duration::from_secs(20), || release_c.load(Ordering::SeqCst));
            }
            ("T02", "implement") => {
                // T02's worker drains the inbox right after this dispatch, while T01's agent runs.
                poll(Duration::from_secs(20), || {
                    assigned_c.load(Ordering::SeqCst)
                });
            }
            _ => {}
        }
        advance()
    }));
    let commands = FakeCommands::all_pass();
    let state = std::thread::scope(|scope| {
        let _release_guard = ReleaseOnDrop(Arc::clone(&release));
        let run = scope.spawn(|| run_orchestrator(&repo, &opts(2), &harness, &commands));
        wait_until("T01's agent to start", Duration::from_secs(20), || {
            started.load(Ordering::SeqCst)
        });
        let (ok, out, err) = prism(&repo, &["ticket", "assign", "T01", "--human"], &[]);
        assert!(ok, "{err}");
        assert!(out.contains("queued"), "{out}");
        assert_eq!(
            load_dag(&repo).tickets[0].assignee,
            Assignee::Model,
            "only the runner writes"
        );
        let (ok, _, err) = prism(&repo, &["ticket", "assign", "T03", "--human"], &[]);
        assert!(ok, "{err}");
        assigned.store(true, Ordering::SeqCst);
        // The rejection is visible while T01's agent is still running.
        wait_until(
            "the mid-dispatch rejection",
            Duration::from_secs(20),
            || {
                fs::read_to_string(events_log_path(&repo))
                    .unwrap_or_default()
                    .contains("mid-dispatch")
            },
        );
        release.store(true, Ordering::SeqCst);
        run.join().unwrap().unwrap()
    });

    // T01 was mid-dispatch: rejected with a clear message, still the model's, finished by agents.
    let dag = load_dag(&repo);
    assert_eq!(dag.tickets[0].assignee, Assignee::Model);
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    assert!(state.events.iter().any(|e| e.event_type == "error"
        && e.message.contains("Rejected assignment for T01")
        && e.message.contains("mid-dispatch")));
    assert!(read_board(&repo).unwrap().iter().any(|e| e.subject == "T01"
        && e.meta_str("outcome") == Some("rejected")
        && e.body.contains("mid-dispatch")));
    // T03 was queued: the same drain applied its assignment, so it now waits for the human.
    assert_eq!(dag.tickets[2].assignee, Assignee::Human);
    assert_eq!(state.tickets["T03"].status, TicketStatus::AwaitingHuman);
    assert!(harness.calls().iter().all(|c| c.ticket != "T03"));
    assert_eq!(state.status, RunStatus::Paused);
    let _ = fs::remove_dir_all(&repo);
}

#[path = "support/tempdir.rs"]
mod tempdir;
