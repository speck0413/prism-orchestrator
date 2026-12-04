//! Fixtures shared by the phase 4 tests: a temp git workspace, in-process fake harnesses, a
//! registry that maps harness names to them, and a fake command runner. Nothing here runs a real
//! agent CLI or touches the network.
#![allow(dead_code)]

use prism_core::{
    AgentSignal, CommandExecutionLog, CommandRunner, HarnessAdapter, HarnessCommandSpec,
    HarnessError, HarnessInvocation, HarnessOutput, HarnessRegistry, RunState, RunnerOptions,
    SessionSupport, TokenUsage,
};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    // Two calls in the same test with the same prefix can read the same clock value, so a
    // per-process counter keeps every directory unique.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "prism-p4-{prefix}-{}-{nanos}-{n}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    // Removed when the test process exits, whether the test passed or panicked.
    tempdir::remove_at_exit(&dir);
    dir
}

#[path = "../support/tempdir.rs"]
pub mod tempdir;

pub fn run_git(dir: &Path, args: &[&str]) -> String {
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

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// PRISM's default e2e_only machine.
pub const E2E_ONLY_STATES: &str = r#"
[[state_machines.implementation.states]]
id = "implement"
role = "implement"
label = "Implement + E2E tests"
agent_spec = ".prism/agents/implementer.md"

[[state_machines.implementation.states]]
id = "perform_qa"
role = "qa"
label = "QA"
agent_spec = ".prism/agents/qa.md"

[[state_machines.implementation.states]]
id = "vision_e2e"
role = "milestone_e2e"
label = "Milestone E2E"
agent_spec = ".prism/agents/vision-e2e.md"
"#;

/// PRISM's default tdd machine (roles derived from the legacy IDs).
pub const TDD_STATES: &str = r#"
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
agent_spec = ".prism/agents/qa.md"

[[state_machines.implementation.states]]
id = "vision_e2e"
label = "Vision E2E"
agent_spec = ".prism/agents/vision-e2e.md"
"#;

pub struct Cfg<'a> {
    /// Body of `[harness]`.
    pub harness: &'a str,
    /// Extra keys inside `[runner]`.
    pub runner: &'a str,
    /// Extra top-level sections (`[roles.*]`, `[[fallbacks]]`, `[harnesses.*]`).
    pub extra: &'a str,
    pub states: &'a str,
}

impl Default for Cfg<'_> {
    fn default() -> Self {
        Self {
            harness: "active = \"opencode\"",
            runner: "",
            extra: "",
            states: E2E_ONLY_STATES,
        }
    }
}

pub fn config_text(cfg: &Cfg<'_>) -> String {
    format!(
        r#"
[harness]
{harness}

[planning]
default_model = "plan-model"
default_execution_model = "exec-model"
ui_default_profile = "facet-mui-vscode-dense"

[context_limits]
default = 100000

[models]
allowed = []
denied = []

[models.aliases]
planning = "plan-model"
fast = "exec-model"
e2e_vision = "plan-model"

[runner]
{replans}{human_wait}{runner}

[git]
use_worktrees = true
worktree_root = ".prism/worktrees"
stable_tag_prefix = "prism-stable-"

[ui]
theme = "dark+"
chrome_budget_px = 122
command_palette_shortcuts = ["Ctrl+P"]
orthogonal_gantt_connectors = true

{acceptance}
{extra}

[state_machines.planning]
policy = "back_any_forward_one"

[[state_machines.planning.states]]
id = "discovery"
label = "Discovery"
agent_spec = ".prism/agents/discovery.md"

[[state_machines.planning.states]]
id = "spec_prd"
label = "Specification"
agent_spec = ".prism/agents/spec-architect.md"

[[state_machines.planning.states]]
id = "decomposition"
label = "Decomposition"
agent_spec = ".prism/agents/slice-planner.md"

[state_machines.implementation]
policy = "back_any_forward_one"
{states}
"#,
        harness = cfg.harness,
        runner = cfg.runner,
        // The run ends as soon as only people can move it on, unless a test asks to wait.
        // The autonomous planner is off unless a test sets its own allowance.
        replans = if cfg.runner.contains("max_replans_per_subject") {
            ""
        } else {
            "max_replans_per_subject = 0\n"
        },
        human_wait = if cfg.runner.contains("max_human_wait_secs") {
            ""
        } else {
            "max_human_wait_secs = 0\n"
        },
        // Release acceptance is its own stage with its own tests; the others expect a run to
        // complete at the last milestone.
        acceptance = if cfg.extra.contains("[acceptance]") {
            ""
        } else {
            "[acceptance]\nenabled = false\n"
        },
        extra = cfg.extra,
        states = cfg.states,
    )
}

pub fn write_dag(
    repo: &Path,
    first_state: &str,
    tickets: &[(&str, &[&str])],
    milestone: Option<&str>,
) {
    let ticket_values: Vec<serde_json::Value> = tickets
        .iter()
        .map(|(id, deps)| {
            serde_json::json!({
                "id": id,
                "title": format!("Slice {id}"),
                "description": format!("Work for {id}"),
                "status": "queued",
                "depends_on": deps,
                "layers_impacted": ["Core", "CLI"],
                "implementation_state": first_state,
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
        "project_id": "phase4",
        "project_name": "Phase 4",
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

/// Temp git repo with the config, every agent spec the config names, and the DAG committed.
pub fn init_workspace(
    prefix: &str,
    cfg: &Cfg<'_>,
    first_state: &str,
    tickets: &[(&str, &[&str])],
    milestone: Option<&str>,
) -> PathBuf {
    let repo = temp_dir(prefix);
    run_git(&repo, &["init", "-q"]);
    run_git(&repo, &["config", "user.name", "PRISM Phase 4 Test"]);
    run_git(&repo, &["config", "user.email", "prism-phase4@example.com"]);
    fs::write(repo.join("README.md"), "# Phase 4 Test Repo\n").unwrap();
    fs::write(
        repo.join(".gitignore"),
        ".prism/state/\n.prism/worktrees/\n.prism/skills/\n.prism/cache/\n",
    )
    .unwrap();
    let text = config_text(cfg);
    fs::create_dir_all(repo.join(".prism/agents")).unwrap();
    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix("agent_spec = \"") {
            let rel = rest.trim_end_matches('"');
            fs::write(repo.join(rel), format!("# spec {rel}\n")).unwrap();
        }
    }
    fs::write(repo.join("prism.config.toml"), text).unwrap();
    write_dag(&repo, first_state, tickets, milestone);
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "setup"]);
    repo
}

pub fn env_val(inv: &HarnessInvocation, key: &str) -> String {
    inv.env
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
        .unwrap_or_default()
}

#[derive(Debug, Clone)]
pub struct Call {
    pub ticket: String,
    pub milestone: String,
    pub state: String,
    pub role: String,
    pub phase: String,
    pub model: String,
    pub session: Option<String>,
    pub prompt: String,
}

pub type Reply = Result<AgentSignal, HarnessError>;
pub type Script = Box<dyn Fn(&HarnessInvocation, usize) -> Reply + Send + Sync>;

/// In-process fake harness: records every invocation and answers from a script.
pub struct FakeHarness {
    pub name: String,
    calls: Mutex<Vec<Call>>,
    script: Script,
    /// Report a session ID so the runner resumes this harness's sessions.
    sessions: bool,
    /// The harness accepts the session ID PRISM chooses (like OpenCode and Pi) and reports none.
    client_chosen: bool,
    /// Text printed before the signal (a planner's plan goes here, in a fenced JSON block).
    prefix: Option<PrefixFn>,
    /// Cost the harness reports for every dispatch, in millionths of a dollar.
    cost_micro_usd: u64,
    /// Commands the harness reports as refused (`permission_denials`) for a dispatch.
    denials: Option<DenialsFn>,
    /// The models `discover_models` reports (default: plan-model and exec-model).
    models: Option<Vec<String>>,
}

type DenialsFn = Box<dyn Fn(&HarnessInvocation, usize) -> Vec<String> + Send + Sync>;

type PrefixFn = Box<dyn Fn(&HarnessInvocation) -> String + Send + Sync>;

impl FakeHarness {
    pub fn new(name: &str, script: Script) -> Self {
        Self {
            name: name.to_string(),
            calls: Mutex::new(Vec::new()),
            script,
            sessions: false,
            client_chosen: false,
            prefix: None,
            cost_micro_usd: 0,
            denials: None,
            models: None,
        }
    }

    /// Report these models from `discover_models`.
    pub fn with_models(mut self, models: &[&str]) -> Self {
        self.models = Some(models.iter().map(|m| m.to_string()).collect());
        self
    }

    /// Report these refused shell commands with each dispatch (like Claude Code's
    /// `permission_denials`).
    pub fn with_denials(mut self, denials: DenialsFn) -> Self {
        self.denials = Some(denials);
        self
    }

    /// Every dispatch reports this cost.
    pub fn with_cost_micro_usd(mut self, cost: u64) -> Self {
        self.cost_micro_usd = cost;
        self
    }

    /// Print `prefix(invocation)` before the signal.
    pub fn with_stdout_prefix(mut self, prefix: PrefixFn) -> Self {
        self.prefix = Some(prefix);
        self
    }

    pub fn with_client_chosen_sessions(mut self) -> Self {
        self.client_chosen = true;
        self
    }

    pub fn with_sessions(mut self) -> Self {
        self.sessions = true;
        self
    }

    pub fn always_advance(name: &str) -> Self {
        Self::new(name, Box::new(|_, _| advance("ok")))
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Real dispatches only (no availability probes or cross-checks).
    pub fn dispatches(&self) -> Vec<Call> {
        self.calls()
            .into_iter()
            .filter(|c| c.phase != "usage_probe" && c.phase != "limit_cross_check")
            .collect()
    }

    pub fn states_for(&self, ticket: &str) -> Vec<String> {
        self.dispatches()
            .into_iter()
            .filter(|c| c.ticket == ticket)
            .map(|c| c.state)
            .collect()
    }
}

pub fn advance(summary: &str) -> Reply {
    Ok(AgentSignal::Advance {
        setup_commands_add: Vec::new(),
        same_failure_as_last: false,
        target_state: None,
        summary: summary.into(),
        notes: None,
    })
}

pub fn regress(target: &str, reason: &str) -> Reply {
    Ok(AgentSignal::Regress {
        target_state: target.into(),
        reason: reason.into(),
        notes: None,
        scope: None,
    })
}

/// A harness failure whose stderr is `stderr` (exit code `code`).
pub fn failure(code: i32, stdout: &str, stderr: &str) -> Reply {
    Err(HarnessError::NonZeroExit {
        binary: "fake".into(),
        exit_code: Some(code),
        stdout: stdout.to_string(),
        stderr: stderr.to_string(),
    })
}

/// The verified Antigravity quota error (stderr, exit code 3).
pub const AGY_QUOTA_STDERR: &str = "error: Individual quota reached. Contact your administrator to enable overages. Resets in 79h51m36s.\nAGY_ERROR: {\"short_error\":\"RESOURCE_EXHAUSTED (code 429): Individual quota reached.\",\"status\":\"RESOURCE_EXHAUSTED\",\"error_code\":429,\"code_kind\":\"http\",\"retryable\":true}";

/// The verified Antigravity quota error as `--output-format json` prints it on stdout.
pub const AGY_QUOTA_JSON: &str = "{\"conversation_id\":\"c0ffee\",\"status\":\"ERROR\",\"response\":\"\",\"error\":\"Individual quota reached. Contact your administrator to enable overages. Resets in 79h51m28s.\",\"usage\":{},\"finished_reason\":\"error\"}";

/// Claude Code's interactive limit wording.
pub const CLAUDE_LIMIT: &str = "You've hit your 5-hour limit · resets 6:50am (America/Chicago)";

impl HarnessAdapter for FakeHarness {
    fn name(&self) -> &str {
        &self.name
    }

    fn build_command(&self, invocation: &HarnessInvocation) -> HarnessCommandSpec {
        HarnessCommandSpec {
            program: PathBuf::from(&self.name),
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
                role: env_val(invocation, "PRISM_ROLE"),
                phase: env_val(invocation, "PRISM_EXECUTION_PHASE"),
                model: invocation.model.clone().unwrap_or_default(),
                session: invocation.resume_session.clone(),
                prompt: invocation.prompt.clone(),
            });
            calls.len() - 1
        };
        let signal = (self.script)(invocation, index)?;
        Ok(HarnessOutput {
            exit_code: Some(0),
            stdout: format!(
                "{}{}",
                self.prefix
                    .as_ref()
                    .map(|f| f(invocation))
                    .unwrap_or_default(),
                serde_json::to_string(&signal).unwrap()
            ),
            stderr: String::new(),
            signal,
            usage: Some(TokenUsage {
                input_tokens: 100,
                output_tokens: 10,
                dispatches: 1,
                cost_micro_usd: self.cost_micro_usd,
                ..TokenUsage::default()
            }),
            session_id: self.sessions.then(|| format!("session-{}", self.name)),
            permission_denials: self
                .denials
                .as_ref()
                .map(|f| f(invocation, index))
                .unwrap_or_default()
                .into_iter()
                .map(|command| prism_core::PermissionDenial {
                    tool_name: if command.starts_with("Read ") {
                        "Read".into()
                    } else {
                        "Bash".into()
                    },
                    command,
                })
                .collect(),
        })
    }

    fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
        Ok(self
            .models
            .clone()
            .unwrap_or_else(|| vec!["plan-model".into(), "exec-model".into()]))
    }

    fn session_support(&self) -> SessionSupport {
        if self.client_chosen {
            SessionSupport::ClientChosen
        } else if self.sessions {
            SessionSupport::Reported
        } else {
            SessionSupport::None
        }
    }
}

struct Borrowed<'a>(&'a FakeHarness);

impl HarnessAdapter for Borrowed<'_> {
    fn name(&self) -> &str {
        self.0.name()
    }
    fn build_command(&self, invocation: &HarnessInvocation) -> HarnessCommandSpec {
        self.0.build_command(invocation)
    }
    fn invoke(&self, invocation: &HarnessInvocation) -> Result<HarnessOutput, HarnessError> {
        self.0.invoke(invocation)
    }
    fn discover_models(&self) -> Result<Vec<String>, HarnessError> {
        self.0.discover_models()
    }
    fn session_support(&self) -> SessionSupport {
        self.0.session_support()
    }
}

/// A registry of in-process fakes, one per harness name. Asking for a harness it does not have
/// fails like an unknown harness would.
#[derive(Default)]
pub struct FakeRegistry {
    harnesses: HashMap<String, FakeHarness>,
}

impl FakeRegistry {
    pub fn with(mut self, harness: FakeHarness) -> Self {
        self.harnesses.insert(harness.name.clone(), harness);
        self
    }

    pub fn get(&self, name: &str) -> &FakeHarness {
        &self.harnesses[name]
    }
}

impl HarnessRegistry for FakeRegistry {
    fn adapter<'a>(
        &'a self,
        harness: &str,
    ) -> Result<Arc<dyn HarnessAdapter + Send + Sync + 'a>, HarnessError> {
        match self.harnesses.get(harness) {
            Some(fake) => Ok(Arc::new(Borrowed(fake))),
            None => Err(HarnessError::UnknownHarness(harness.to_string())),
        }
    }
}

type ExitFn = Box<dyn Fn(&str, usize) -> i32 + Send + Sync>;

/// Fake command runner: the exit code is decided by a closure given the command and how often it
/// ran before; every call is recorded.
pub struct FakeCommands {
    log: Mutex<Vec<String>>,
    exit: ExitFn,
    /// What the commands do in the clean checkout of the integration branch PRISM makes to tell a
    /// broken base from a broken slice (directory `basecheck-*`): healthy unless a test says
    /// otherwise. Those runs are not in `log`.
    base_exit: Option<ExitFn>,
    base_log: Mutex<Vec<String>>,
}

/// True for the clean integration checkout PRISM runs a failing command in once.
pub fn is_base_check(dir: &Path) -> bool {
    dir.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("basecheck-"))
}

impl FakeCommands {
    pub fn new(exit: ExitFn) -> Self {
        Self {
            log: Mutex::new(Vec::new()),
            exit,
            base_exit: None,
            base_log: Mutex::new(Vec::new()),
        }
    }

    /// The exit code of a command on the integration checkout (command, times run there before).
    pub fn with_base(mut self, exit: ExitFn) -> Self {
        self.base_exit = Some(exit);
        self
    }

    /// Commands run in integration-branch checks.
    pub fn base_log(&self) -> Vec<String> {
        self.base_log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn all_pass() -> Self {
        Self::new(Box::new(|_, _| 0))
    }

    pub fn count(&self, command: &str) -> usize {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|c| c.as_str() == command)
            .count()
    }

    pub fn log(&self) -> Vec<String> {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl CommandRunner for FakeCommands {
    fn run_command(&self, command: &str, working_dir: &Path) -> CommandExecutionLog {
        let code = if is_base_check(working_dir) {
            let seen = {
                let mut log = self.base_log.lock().unwrap_or_else(|e| e.into_inner());
                let seen = log.iter().filter(|c| c.as_str() == command).count();
                log.push(command.to_string());
                seen
            };
            self.base_exit.as_ref().map_or(0, |f| f(command, seen))
        } else {
            let seen = {
                let mut log = self.log.lock().unwrap_or_else(|e| e.into_inner());
                let seen = log.iter().filter(|c| c.as_str() == command).count();
                log.push(command.to_string());
                seen
            };
            (self.exit)(command, seen)
        };
        CommandExecutionLog {
            timed_out_after_secs: None,
            log_file: None,
            tool_logs: Vec::new(),
            command: command.to_string(),
            exit_code: Some(code),
            success: code == 0,
            stdout: String::new(),
            stderr: if code == 0 {
                String::new()
            } else {
                format!("`{command}` failed with exit {code}")
            },
        }
    }
}

pub fn opts(max_parallel: usize) -> RunnerOptions {
    RunnerOptions {
        max_parallel,
        ..RunnerOptions::default()
    }
}

/// The states a ticket visited, in order, from its state machine's own history.
pub fn visited(state: &RunState, ticket: &str) -> Vec<String> {
    let history = &state.tickets[ticket].state_machine.history;
    let mut out: Vec<String> = Vec::new();
    for record in history.iter().filter(|r| !r.escalated) {
        if out.is_empty() {
            out.push(record.from_state.clone());
        }
        out.push(record.to_state.clone());
    }
    out
}

#[cfg(unix)]
pub fn write_script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, body).expect("write script");
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
}
