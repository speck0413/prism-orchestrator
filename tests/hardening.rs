//! Hardening batch: safety (A), state integrity (B), fewer false interrupts (C),
//! honest gates and accounting (D). All agents and commands here are fakes.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))] // the tests that use these are unix-only

use prism_core::runner::{inbox_path, run_lock_path};
use prism_core::{
    active_run_pid, events_log_path, load_run_state, record_event, request_pause_run,
    resolve_ticket_escalation, run_orchestrator, save_run_state, AgentSignal, CliHarnessAdapter,
    CommandExecutionLog, CommandRunner, HarnessAdapter, HarnessCommandSpec, HarnessError,
    HarnessInvocation, HarnessKind, HarnessOutput, RunEvent, RunStatus, RunnerError, RunnerOptions,
    TicketDag, TicketStatus, TokenUsage, MAX_EVENTS_IN_RUN_STATE,
};
use std::collections::HashSet;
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
        "prism-hard-{prefix}-{}-{nanos}-{}",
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

const DEFAULT_STATES: &str = r#"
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

[[state_machines.implementation.states]]
id = "vision_e2e"
label = "Vision E2E"
agent_spec = ".prism/agents/vision-e2e.md"
"#;

struct Cfg<'a> {
    harness: &'a str,
    /// Extra top-level sections, e.g. `[runner]`.
    extra: &'a str,
    /// Extra keys inside `[git]`.
    git_extra: &'a str,
    states: &'a str,
}

impl Default for Cfg<'_> {
    fn default() -> Self {
        Self {
            harness: "active = \"opencode\"",
            extra: "",
            git_extra: "",
            states: DEFAULT_STATES,
        }
    }
}

fn write_config(repo: &Path, cfg: &Cfg<'_>) {
    // The run ends as soon as only people can move it on (the default waits for them).
    let extra = if cfg.extra.contains("[runner]\n") {
        cfg.extra
            .replacen("[runner]\n", "[runner]\nmax_human_wait_secs = 0\n", 1)
    } else {
        format!("{}\n[runner]\nmax_human_wait_secs = 0\n", cfg.extra)
    };
    let text = format!(
        r#"
[harness]
{harness}

[planning]
default_model = "claude-agent/claude-sonnet-5"
default_execution_model = "inkling-2-mini"
ui_default_profile = "facet-mui-vscode-dense"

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

{extra}

[state_machines.planning]
policy = "back_any_forward_one"

[[state_machines.planning.states]]
id = "discovery"
label = "Discovery"
agent_spec = ".prism/agents/discovery-grill-me.md"

[state_machines.implementation]
policy = "back_any_forward_one"
{states}
"#,
        harness = cfg.harness,
        git_extra = cfg.git_extra,
        extra = extra,
        states = cfg.states,
    );
    fs::write(repo.join("prism.config.toml"), text).unwrap();
}

fn write_dag(repo: &Path, first_state: &str, tickets: &[(&str, &[&str])], milestone: Option<&str>) {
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
        "project_id": "hardening",
        "project_name": "Hardening",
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

/// Temp git repo with agent specs, config and DAG committed.
fn init_workspace(
    prefix: &str,
    cfg: &Cfg<'_>,
    first_state: &str,
    tickets: &[(&str, &[&str])],
    milestone: Option<&str>,
) -> PathBuf {
    let repo = temp_dir(prefix);
    run_git(&repo, &["init", "-q"]);
    run_git(&repo, &["config", "user.name", "PRISM Hardening Test"]);
    run_git(
        &repo,
        &["config", "user.email", "prism-hardening@example.com"],
    );
    fs::write(repo.join("README.md"), "# Hardening Test Repo\n").unwrap();
    let agents = repo.join(".prism").join("agents");
    fs::create_dir_all(&agents).unwrap();
    for name in [
        "discovery-grill-me.md",
        "tdd-author.md",
        "implementer.md",
        "qa-style-reviewer.md",
        "vision-e2e.md",
    ] {
        fs::write(agents.join(name), format!("# {name}\n")).unwrap();
    }
    write_config(&repo, cfg);
    write_dag(&repo, first_state, tickets, milestone);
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
    state: String,
    model: String,
    visual_tier: String,
    working_dir: PathBuf,
    prompt: String,
}

type Reply = Result<(AgentSignal, Option<TokenUsage>), HarnessError>;
type Script = Box<dyn Fn(&HarnessInvocation, usize) -> Reply + Send + Sync>;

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

    fn always_advance() -> Self {
        Self::new(Box::new(|_, _| advance()))
    }

    fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn states_for(&self, ticket: &str) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|c| c.ticket == ticket)
            .map(|c| c.state)
            .collect()
    }
}

fn advance() -> Reply {
    Ok((
        AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            same_failure_as_last: false,
            target_state: None,
            summary: "ok".into(),
            notes: None,
        },
        None,
    ))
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
                model: invocation.model.clone().unwrap_or_default(),
                visual_tier: env_val(invocation, "PRISM_VISUAL_TIER"),
                working_dir: invocation.working_dir.clone(),
                prompt: invocation.prompt.clone(),
            });
            calls.len() - 1
        };
        let (signal, usage) = (self.script)(invocation, index)?;
        Ok(HarnessOutput {
            exit_code: Some(0),
            stdout: serde_json::to_string(&signal).unwrap(),
            stderr: String::new(),
            signal,
            usage,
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

/// Fake command runner: exit code decided by a closure, every call recorded.
struct FakeCommands {
    log: Mutex<Vec<(String, PathBuf)>>,
    exit: ExitFn,
}

impl FakeCommands {
    fn new(exit: ExitFn) -> Self {
        Self {
            log: Mutex::new(Vec::new()),
            exit,
        }
    }

    fn all_pass() -> Self {
        Self::new(Box::new(|_, _| 0))
    }

    fn count(&self, command: &str) -> usize {
        self.log
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(c, _)| c == command)
            .count()
    }
}

impl CommandRunner for FakeCommands {
    fn run_command(&self, command: &str, working_dir: &Path) -> CommandExecutionLog {
        // The clean integration checkout PRISM uses to tell a broken base from a broken slice is
        // healthy here and not part of the log.
        let base_check = working_dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("basecheck-"));
        if !base_check {
            self.log
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((command.to_string(), working_dir.to_path_buf()));
        }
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
            stdout: String::new(),
            stderr: if code == 0 {
                String::new()
            } else {
                format!("`{command}` failed with exit {code}")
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

/// Unblocks a gated fake agent when dropped, so a failed assertion fails the test instead of
/// hanging it while the scoped runner thread waits forever.
struct ReleaseOnDrop(Arc<AtomicBool>);

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn nonzero_exit(stderr: &str) -> HarnessError {
    HarnessError::NonZeroExit {
        binary: "fake-harness".into(),
        exit_code: Some(1),
        stdout: String::new(),
        stderr: stderr.to_string(),
    }
}

#[cfg(unix)]
fn write_script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, body).expect("write script");
    let mut perms = fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).unwrap();
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------------------------
// A1. Child agents die when PRISM stops
// ---------------------------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn a1_sigint_on_prism_run_kills_agent_processes_and_exits_nonzero() {
    let repo = temp_dir("sigint");
    let agent = repo.join("slow-agent.sh");
    let agent_pid_file = repo.join("agent.pid");
    let child_pid_file = repo.join("agent-child.pid");
    write_script(
        &agent,
        &format!(
            "#!/usr/bin/env sh\necho $$ > '{}'\nsleep 120 &\necho $! > '{}'\nwait\n",
            agent_pid_file.display(),
            child_pid_file.display()
        ),
    );
    let harness_section = format!("active = \"custom\"\nbinary_path = \"{}\"", agent.display());
    // Build the workspace in place (init_workspace creates its own dir, so set it up by hand).
    run_git(&repo, &["init", "-q"]);
    run_git(&repo, &["config", "user.name", "PRISM Hardening Test"]);
    run_git(
        &repo,
        &["config", "user.email", "prism-hardening@example.com"],
    );
    let agents = repo.join(".prism/agents");
    fs::create_dir_all(&agents).unwrap();
    for name in [
        "discovery-grill-me.md",
        "tdd-author.md",
        "implementer.md",
        "qa-style-reviewer.md",
        "vision-e2e.md",
    ] {
        fs::write(agents.join(name), "# spec\n").unwrap();
    }
    write_config(
        &repo,
        &Cfg {
            harness: &harness_section,
            ..Cfg::default()
        },
    );
    write_dag(&repo, "make_it_red", &[("T01", &[])], None);
    fs::write(repo.join(".gitignore"), "*.pid\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "setup"]);

    let mut prism = Command::new(env!("CARGO_BIN_EXE_prism"))
        .args(["run", "--max-parallel", "1"])
        .current_dir(&repo)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn prism run");

    let read_pid = |p: &Path| -> Option<u32> { fs::read_to_string(p).ok()?.trim().parse().ok() };
    wait_until("agent to start", Duration::from_secs(20), || {
        read_pid(&agent_pid_file).is_some() && read_pid(&child_pid_file).is_some()
    });
    let agent_pid = read_pid(&agent_pid_file).unwrap();
    let agent_child_pid = read_pid(&child_pid_file).unwrap();
    assert!(process_alive(agent_pid) && process_alive(agent_child_pid));
    assert_eq!(
        active_run_pid(&repo),
        Some(prism.id()),
        "run lock holds the runner PID"
    );

    let sent = Command::new("kill")
        .args(["-INT", &prism.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());

    let start = Instant::now();
    let status = loop {
        if let Some(status) = prism.try_wait().unwrap() {
            break status;
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "prism did not exit after SIGINT"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(!status.success(), "prism must exit non-zero after SIGINT");
    assert_eq!(status.code(), Some(130));

    wait_until("agent processes to die", Duration::from_secs(5), || {
        !process_alive(agent_pid) && !process_alive(agent_child_pid)
    });
    assert_eq!(active_run_pid(&repo), None, "run lock released");

    // The interrupted ticket is resumable, not falsely blocked by the killed agent.
    let state = load_run_state(&repo).unwrap().expect("run state persisted");
    assert_ne!(state.tickets["T01"].status, TicketStatus::Blocked);
    assert!(state.tickets["T01"].escalation.is_none());

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// A2. Run lock
// ---------------------------------------------------------------------------------------------

#[test]
fn a2_run_lock_rejects_concurrent_run_releases_on_every_exit_and_takes_over_stale_lock() {
    let repo = init_workspace(
        "run-lock",
        &Cfg::default(),
        "make_it_red",
        &[("T01", &[])],
        None,
    );

    let entered = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let (entered_c, release_c) = (Arc::clone(&entered), Arc::clone(&release));
    let harness = FakeHarness::new(Box::new(move |_, _| {
        entered_c.store(true, Ordering::SeqCst);
        while !release_c.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        advance()
    }));
    let commands = FakeCommands::all_pass();

    std::thread::scope(|scope| {
        let _unblock = ReleaseOnDrop(Arc::clone(&release));
        let first = scope.spawn(|| run_orchestrator(&repo, &opts(1), &harness, &commands));
        wait_until("first run to dispatch", Duration::from_secs(20), || {
            entered.load(Ordering::SeqCst)
        });

        // While the first run is active: the lock names its PID and a second run is refused.
        assert_eq!(active_run_pid(&repo), Some(std::process::id()));
        let lock_text = fs::read_to_string(run_lock_path(&repo)).unwrap();
        assert_eq!(lock_text.trim(), std::process::id().to_string());
        let second = run_orchestrator(&repo, &opts(1), &FakeHarness::always_advance(), &commands);
        match second {
            Err(RunnerError::AlreadyRunning { pid }) => assert_eq!(pid, std::process::id()),
            other => panic!("expected AlreadyRunning, got {:?}", other.map(|s| s.status)),
        }
        // The refused run must not have released the first run's lock.
        assert_eq!(active_run_pid(&repo), Some(std::process::id()));

        release.store(true, Ordering::SeqCst);
        let state = first.join().unwrap().expect("first run completes");
        assert_eq!(state.status, RunStatus::Completed);
    });

    // Released on the success path.
    assert_eq!(active_run_pid(&repo), None);
    assert!(!run_lock_path(&repo).exists());

    // Released on an error path (unreadable DAG).
    let bad = RunnerOptions {
        dag_path: Some(repo.join("missing-dag.json")),
        ..opts(1)
    };
    assert!(run_orchestrator(&repo, &bad, &harness, &commands).is_err());
    assert_eq!(active_run_pid(&repo), None);
    assert!(!run_lock_path(&repo).exists());

    // A lock whose PID is dead is stale: not reported as active, and taken over by the next run.
    let mut dead = Command::new("true").spawn().unwrap();
    let dead_pid = dead.id();
    dead.wait().unwrap();
    fs::write(run_lock_path(&repo), format!("{dead_pid}\n")).unwrap();
    assert_eq!(active_run_pid(&repo), None);
    let state =
        run_orchestrator(&repo, &opts(1), &harness, &commands).expect("takes over stale lock");
    assert_eq!(state.status, RunStatus::Completed);
    assert!(!run_lock_path(&repo).exists());

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// B4. Atomic writes
// ---------------------------------------------------------------------------------------------

#[test]
fn b4_dag_and_run_state_saves_are_atomic_under_concurrency() {
    let tickets: Vec<(String, Vec<&str>)> = (0..60).map(|i| (format!("T{i:03}"), vec![])).collect();
    let ticket_refs: Vec<(&str, &[&str])> = tickets
        .iter()
        .map(|(id, deps)| (id.as_str(), deps.as_slice()))
        .collect();
    let repo = init_workspace("atomic", &Cfg::default(), "make_it_red", &ticket_refs, None);
    let dag_path = repo.join(".prism/tickets-dag.json");
    let dag = TicketDag::load_from_file(&dag_path).unwrap();

    // DAG: a reader racing a writer never sees a truncated or partial file.
    let done = AtomicBool::new(false);
    let reads = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            for _ in 0..400 {
                dag.save_to_file(&dag_path).expect("save dag");
            }
            done.store(true, Ordering::SeqCst);
        });
        scope.spawn(|| {
            while !done.load(Ordering::SeqCst) {
                let loaded = TicketDag::load_from_file(&dag_path)
                    .expect("reader must never observe a partial DAG file");
                assert_eq!(loaded.tickets.len(), 60);
                reads.fetch_add(1, Ordering::SeqCst);
            }
        });
    });
    assert!(reads.load(Ordering::SeqCst) > 0);

    // Run state: two concurrent writers must not clobber each other's temp file.
    let cfg = prism_core::PrismConfig::load_from_file(repo.join("prism.config.toml")).unwrap();
    let state = prism_core::init_run_state_from_workspace(&repo, &dag, &dag_path, &cfg, 2).unwrap();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..150 {
                    save_run_state(&repo, &state).expect("concurrent save_run_state");
                    TicketDag::load_from_file(&dag_path).expect("dag still readable");
                    dag.save_to_file(&dag_path).expect("concurrent dag save");
                }
            });
        }
    });
    assert_eq!(load_run_state(&repo).unwrap().unwrap().tickets.len(), 60);

    // No temp files are left behind in either directory.
    for dir in [repo.join(".prism"), repo.join(".prism/state")] {
        let leftovers: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "leftover temp files: {leftovers:?}");
    }

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// B5. Single writer while a run is active (inbox)
// ---------------------------------------------------------------------------------------------

#[test]
fn b5_escalation_resolved_during_active_run_goes_through_inbox_and_is_not_overwritten() {
    let repo = init_workspace(
        "inbox-resolve",
        &Cfg::default(),
        "make_it_red",
        &[("T01", &[]), ("T02", &[])],
        None,
    );

    let t02_waiting = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let escalated = Arc::new(AtomicBool::new(false));
    let (waiting_c, release_c, escalated_c) = (
        Arc::clone(&t02_waiting),
        Arc::clone(&release),
        Arc::clone(&escalated),
    );
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        let ticket = env_val(inv, "PRISM_TICKET_ID");
        if ticket == "T01" && !escalated_c.swap(true, Ordering::SeqCst) {
            return Ok((
                AgentSignal::EscalateToPlanning {
                    target_planning_state: "spec_prd".into(),
                    reason: "need a decision".into(),
                    notes: None,
                },
                None,
            ));
        }
        if ticket == "T02" && env_val(inv, "PRISM_STATE_ID") == "make_it_red" {
            waiting_c.store(true, Ordering::SeqCst);
            while !release_c.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        advance()
    }));
    let commands = FakeCommands::all_pass();

    let final_state = std::thread::scope(|scope| {
        let _unblock = ReleaseOnDrop(Arc::clone(&release));
        let run = scope.spawn(|| run_orchestrator(&repo, &opts(2), &harness, &commands));

        // Wait until T01 is blocked on disk and T02's agent is still running.
        wait_until(
            "T01 blocked and T02 in flight",
            Duration::from_secs(20),
            || {
                t02_waiting.load(Ordering::SeqCst)
                    && load_run_state(&repo)
                        .ok()
                        .flatten()
                        .map(|s| s.tickets["T01"].status == TicketStatus::Blocked)
                        .unwrap_or(false)
            },
        );
        assert!(active_run_pid(&repo).is_some());

        let returned = resolve_ticket_escalation(&repo, "T01", "Use option B.", None, None)
            .expect("resolution is queued");
        // Queued, not applied: the files on disk are still the runner's.
        assert_eq!(returned.tickets["T01"].status, TicketStatus::Blocked);
        let inbox = fs::read_to_string(inbox_path(&repo)).unwrap();
        assert_eq!(
            inbox.lines().count(),
            1,
            "one JSON line per request: {inbox}"
        );
        let line: serde_json::Value = serde_json::from_str(inbox.trim()).unwrap();
        assert_eq!(line["request"], "resolve_escalation");
        assert_eq!(line["ticket_id"], "T01");
        assert_eq!(line["resolution_note"], "Use option B.");
        let dag_on_disk = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
        assert_eq!(
            dag_on_disk
                .tickets
                .iter()
                .find(|t| t.id == "T01")
                .unwrap()
                .status,
            TicketStatus::Blocked
        );
        // Unknown tickets are rejected up front instead of being queued.
        assert!(matches!(
            resolve_ticket_escalation(&repo, "NOPE", "x", None, None),
            Err(RunnerError::UnknownTicket(_))
        ));

        release.store(true, Ordering::SeqCst);
        run.join().unwrap().expect("run completes")
    });

    // The runner applied the request to its own state and finished T01 in the same run.
    assert_eq!(final_state.status, RunStatus::Completed);
    assert_eq!(final_state.tickets["T01"].status, TicketStatus::Verified);
    assert_eq!(final_state.tickets["T02"].status, TicketStatus::Verified);
    assert!(harness
        .calls()
        .iter()
        .any(|c| c.ticket == "T01" && c.prompt.contains("Use option B.")));
    assert!(final_state
        .events
        .iter()
        .any(|e| e.message.contains("Escalation resolved for T01")));
    assert_eq!(
        fs::read_to_string(inbox_path(&repo)).unwrap(),
        "",
        "inbox drained"
    );

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn b5_pause_requested_during_active_run_goes_through_inbox_and_is_not_sticky() {
    let repo = init_workspace(
        "inbox-pause",
        &Cfg::default(),
        "make_it_red",
        &[("T01", &[])],
        Some("m1"),
    );
    let dag_path = repo.join(".prism/tickets-dag.json");

    let waiting = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let (waiting_c, release_c) = (Arc::clone(&waiting), Arc::clone(&release));
    let harness = FakeHarness::new(Box::new(move |_, index| {
        if index == 0 {
            waiting_c.store(true, Ordering::SeqCst);
            while !release_c.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        advance()
    }));
    let commands = FakeCommands::all_pass();

    let paused = std::thread::scope(|scope| {
        let _unblock = ReleaseOnDrop(Arc::clone(&release));
        let run = scope.spawn(|| run_orchestrator(&repo, &opts(1), &harness, &commands));
        wait_until("agent in flight", Duration::from_secs(20), || {
            waiting.load(Ordering::SeqCst)
        });

        // Another DAG mutator (`prism review generate`) is queued too instead of writing the file.
        let mut dag_copy = TicketDag::load_from_file(&dag_path).unwrap();
        let applied = prism_core::runner::record_standup_artifact(
            &repo,
            &dag_path,
            &mut dag_copy,
            "m1",
            ".prism/reviews/m1/reel.webm",
        )
        .unwrap();
        assert!(!applied, "queued, not written, while a run is active");

        let returned = request_pause_run(&repo).expect("pause is queued");
        assert!(returned.pause_requested);
        let inbox = fs::read_to_string(inbox_path(&repo)).unwrap();
        let lines: Vec<serde_json::Value> = inbox
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["request"], "record_standup_artifact");
        assert_eq!(lines[1]["request"], "pause");

        release.store(true, Ordering::SeqCst);
        run.join().unwrap().expect("run pauses cleanly")
    });

    assert_eq!(paused.status, RunStatus::Paused);
    assert_eq!(
        harness.calls().len(),
        1,
        "no new agent step starts after the pause"
    );
    assert_ne!(paused.tickets["T01"].status, TicketStatus::Verified);
    assert_eq!(
        load_run_state(&repo).unwrap().unwrap().status,
        RunStatus::Paused
    );
    let dag_after = TicketDag::load_from_file(&dag_path).unwrap();
    assert_eq!(
        dag_after.milestones[0].standup_review_artifact.as_deref(),
        Some(".prism/reviews/m1/reel.webm"),
        "the runner applied the queued DAG update to its own copy"
    );

    // A later run is not paused by the old request and finishes the ticket.
    let resumed = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(resumed.status, RunStatus::Completed);
    assert_eq!(resumed.tickets["T01"].status, TicketStatus::Verified);

    // With no active run, a pause is applied directly (nothing is queued).
    let direct = request_pause_run(&repo).unwrap();
    assert!(direct.pause_requested);
    assert_eq!(
        fs::read_to_string(inbox_path(&repo)).unwrap_or_default(),
        ""
    );

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// B6. Poisoned mutexes and worker panics
// ---------------------------------------------------------------------------------------------

#[test]
fn b6_worker_panic_blocks_only_its_ticket_and_poisoned_lock_does_not_abort_the_run() {
    let repo = init_workspace(
        "worker-panic",
        &Cfg {
            git_extra: "merge_gate_commands = [\"gate-check\"]",
            ..Cfg::default()
        },
        "make_it_red",
        &[("T01", &[]), ("T02", &[])],
        None,
    );
    let harness = FakeHarness::always_advance();
    // The merge gate runs while the merge lock is held, so this panic poisons that lock.
    let commands = FakeCommands::new(Box::new(|command, dir| {
        if command == "gate-check" && dir.ends_with("t01") {
            panic!("simulated gate runner crash for T01");
        }
        0
    }));

    let state = run_orchestrator(&repo, &opts(1), &harness, &commands)
        .expect("a panicking worker must not abort the run");

    assert_eq!(state.status, RunStatus::Blocked);
    let t01 = &state.tickets["T01"];
    assert_eq!(t01.status, TicketStatus::Blocked);
    let esc = t01
        .escalation
        .as_ref()
        .expect("panic recorded as escalation");
    assert_eq!(esc.kind, "worker_panic");
    assert!(
        esc.reason.contains("simulated gate runner crash"),
        "{}",
        esc.reason
    );
    assert!(state
        .events
        .iter()
        .any(|e| e.event_type == "error" && e.message.contains("panicked")));

    // The other ticket ran afterwards through the poisoned merge lock and merged.
    assert_eq!(state.tickets["T02"].status, TicketStatus::Verified);
    assert_eq!(commands.count("gate-check"), 2);

    // State was persisted, including the DAG mirror.
    let persisted = load_run_state(&repo).unwrap().unwrap();
    assert_eq!(persisted.tickets["T01"].status, TicketStatus::Blocked);
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    assert_eq!(dag.tickets[0].status, TicketStatus::Blocked);
    assert_eq!(dag.tickets[1].status, TicketStatus::Verified);
    assert_eq!(active_run_pid(&repo), None);

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// B7. State machines refreshed from config on resume
// ---------------------------------------------------------------------------------------------

#[test]
fn b7_resume_rebuilds_ticket_state_machines_from_the_current_config() {
    let repo = init_workspace(
        "refresh-sm",
        &Cfg::default(),
        "make_it_red",
        &[("T01", &[])],
        None,
    );

    let block_first = AtomicBool::new(true);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        if env_val(inv, "PRISM_STATE_ID") == "make_it_green"
            && block_first.swap(false, Ordering::SeqCst)
        {
            return Ok((
                AgentSignal::Blocked {
                    reason: "waiting".into(),
                    notes: None,
                    kind: None,
                },
                None,
            ));
        }
        advance()
    }));
    let commands = FakeCommands::new(Box::new(|command, _| i32::from(command == "new-qa-gate")));

    let first = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(first.status, RunStatus::Blocked);
    let stored = &first.tickets["T01"].state_machine;
    assert_eq!(stored.current_state().id, "make_it_green");
    assert!(stored.states.iter().all(|s| s.required_commands.is_empty()));

    // Edit the config while the run is stopped: QA gains a required command and a pinned model.
    let edited_states = DEFAULT_STATES.replace(
        "agent_spec = \".prism/agents/qa-style-reviewer.md\"",
        "agent_spec = \".prism/agents/qa-style-reviewer.md\"\nrequired_commands = [\"new-qa-gate\"]\nmodel = \"planning\"",
    );
    write_config(
        &repo,
        &Cfg {
            states: &edited_states,
            ..Cfg::default()
        },
    );
    resolve_ticket_escalation(&repo, "T01", "go on", None, None).unwrap();

    let resumed = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    let t01 = &resumed.tickets["T01"];
    // Position preserved by ID; the new gate and model are in force.
    assert_eq!(
        harness.states_for("T01"),
        vec![
            "make_it_red",
            "make_it_green",
            "make_it_green",
            "perform_qa"
        ]
    );
    assert_eq!(
        commands.count("new-qa-gate"),
        1,
        "edited required_commands must run on resume"
    );
    assert_eq!(t01.status, TicketStatus::Blocked);
    assert_eq!(
        t01.escalation.as_ref().unwrap().kind,
        "required_command_failed"
    );
    assert_eq!(t01.state_machine.current_state().id, "perform_qa");
    assert_eq!(
        t01.state_machine.current_state().required_commands,
        vec!["new-qa-gate".to_string()]
    );
    let qa_call = harness
        .calls()
        .into_iter()
        .find(|c| c.state == "perform_qa")
        .unwrap();
    assert_eq!(qa_call.model, "claude-agent/claude-sonnet-5");

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// B8. Bounded event list
// ---------------------------------------------------------------------------------------------

#[test]
fn b8_events_go_to_jsonl_and_run_state_keeps_only_the_most_recent_500() {
    let repo = init_workspace(
        "events",
        &Cfg::default(),
        "make_it_red",
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::always_advance();
    let mut state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);

    // Every event of the run is in events.jsonl, one JSON object per line.
    let log_lines = |repo: &Path| -> Vec<RunEvent> {
        fs::read_to_string(events_log_path(repo))
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<RunEvent>(l).expect("each line is a RunEvent"))
            .collect()
    };
    let run_events = state.events.len();
    assert!(run_events > 5);
    assert_eq!(log_lines(&repo), state.events);

    for i in 0..620 {
        let event = RunEvent {
            config: None,
            timestamp_epoch_secs: i,
            ticket_id: None,
            milestone_id: None,
            event_type: "info".into(),
            state: None,
            model: None,
            command: None,
            exit_code: None,
            tokens: None,
            usage: None,
            session: None,
            estimated: false,
            agent: None,
            message: format!("synthetic event {i}"),
        };
        record_event(&repo, &mut state, event).unwrap();
    }
    assert_eq!(MAX_EVENTS_IN_RUN_STATE, 500);
    assert_eq!(
        state.events.len(),
        500,
        "run state keeps only the most recent 500"
    );
    assert_eq!(state.events.last().unwrap().message, "synthetic event 619");
    assert_eq!(state.events.first().unwrap().message, "synthetic event 120");

    save_run_state(&repo, &state).unwrap();
    assert_eq!(load_run_state(&repo).unwrap().unwrap().events.len(), 500);

    let all = log_lines(&repo);
    assert_eq!(
        all.len(),
        run_events + 620,
        "the log keeps the complete history"
    );
    assert!(all[0].message.contains("Started parallel orchestrator run"));
    assert_eq!(all.last().unwrap().message, "synthetic event 619");

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// C9. Step cap
// ---------------------------------------------------------------------------------------------

/// Harness that fails once with a missing signal the first time each state is dispatched.
fn flaky_once_per_state() -> FakeHarness {
    let seen: Mutex<HashSet<String>> = Mutex::new(HashSet::new());
    FakeHarness::new(Box::new(move |inv, _| {
        let key = format!(
            "{}:{}",
            env_val(inv, "PRISM_TICKET_ID"),
            env_val(inv, "PRISM_STATE_ID")
        );
        if seen.lock().unwrap().insert(key) {
            return Err(HarnessError::MissingSignal {
                stdout: "no signal".into(),
            });
        }
        advance()
    }))
}

#[test]
fn c9_step_cap_is_configurable_and_harness_retries_do_not_count() {
    // Three states need three dispatches. With a cap of 3, three extra harness retries must not
    // push the ticket over the cap.
    let repo = init_workspace(
        "step-cap-retries",
        &Cfg {
            extra: "[runner]\nmax_steps_per_ticket = 3",
            ..Cfg::default()
        },
        "make_it_red",
        &[("T01", &[])],
        None,
    );
    let harness = flaky_once_per_state();
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        harness.calls().len(),
        6,
        "each state: one failed + one good dispatch"
    );
    assert_eq!(
        state.status,
        RunStatus::Completed,
        "retries must not consume the step budget"
    );
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    let _ = fs::remove_dir_all(&repo);

    // The cap really comes from config: 2 dispatches are not enough for three states.
    // (The autonomous planner is switched off so the ticket stays blocked on the cap.)
    let repo = init_workspace(
        "step-cap-two",
        &Cfg {
            extra: "[runner]\nmax_steps_per_ticket = 2\nmax_replans_per_subject = 0",
            ..Cfg::default()
        },
        "make_it_red",
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::always_advance();
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(harness.calls().len(), 2);
    let t01 = &state.tickets["T01"];
    assert_eq!(t01.status, TicketStatus::Blocked);
    let esc = t01.escalation.as_ref().unwrap();
    assert_eq!(esc.kind, "step_cap");
    assert!(esc.reason.contains("(2)"), "{}", esc.reason);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn c9_merge_gate_regression_does_not_consume_the_step_budget() {
    let repo = init_workspace(
        "step-cap-gate",
        &Cfg {
            extra: "[runner]\nmax_steps_per_ticket = 3",
            git_extra: "merge_gate_commands = [\"gate-check\"]",
            ..Cfg::default()
        },
        "make_it_red",
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::always_advance();
    let gate_runs = AtomicUsize::new(0);
    // The gate fails the first time, passes after the implementer's rework.
    let commands = FakeCommands::new(Box::new(move |command, _| {
        i32::from(command == "gate-check" && gate_runs.fetch_add(1, Ordering::SeqCst) == 0)
    }));

    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(
        harness.states_for("T01"),
        vec![
            "make_it_red",
            "make_it_green",
            "perform_qa",
            "make_it_green",
            "perform_qa"
        ]
    );
    assert_eq!(
        state.status,
        RunStatus::Completed,
        "5 dispatches with a cap of 3: the gate regression and its rework must be free"
    );
    assert_eq!(state.tickets["T01"].merge_gate_failures, 1);
    assert!(harness.calls()[3].prompt.contains("MERGE GATE FAILURE"));
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn c9_merge_conflict_requeue_does_not_consume_the_step_budget() {
    let repo = temp_dir("step-cap-conflict");
    // Same layout as init_workspace, plus a shared file both slices edit.
    run_git(&repo, &["init", "-q"]);
    run_git(&repo, &["config", "user.name", "PRISM Hardening Test"]);
    run_git(
        &repo,
        &["config", "user.email", "prism-hardening@example.com"],
    );
    let agents = repo.join(".prism/agents");
    fs::create_dir_all(&agents).unwrap();
    for name in [
        "discovery-grill-me.md",
        "tdd-author.md",
        "implementer.md",
        "qa-style-reviewer.md",
        "vision-e2e.md",
    ] {
        fs::write(agents.join(name), "# spec\n").unwrap();
    }
    write_config(
        &repo,
        &Cfg {
            extra: "[runner]\nmax_steps_per_ticket = 3",
            ..Cfg::default()
        },
    );
    write_dag(&repo, "make_it_red", &[("T01", &[]), ("T02", &[])], None);
    fs::write(repo.join("shared.txt"), "base\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "setup"]);

    let harness = FakeHarness::new(Box::new(|inv, _| {
        let ticket = env_val(inv, "PRISM_TICKET_ID");
        if env_val(inv, "PRISM_STATE_ID") == "make_it_green" {
            let shared = inv.working_dir.join("shared.txt");
            if inv.prompt.contains("AUTOMATIC MERGE-CONFLICT RESOLUTION") {
                fs::write(&shared, "slice-T01\nslice-T02\n").unwrap();
                run_git(&inv.working_dir, &["add", "shared.txt"]);
                run_git(&inv.working_dir, &["commit", "-q", "--no-edit"]);
            } else {
                if ticket == "T02" {
                    // Let T01 merge first so T02 deterministically hits the conflict.
                    std::thread::sleep(Duration::from_millis(300));
                }
                fs::write(&shared, format!("slice-{ticket}\n")).unwrap();
            }
        }
        advance()
    }));

    let state = run_orchestrator(&repo, &opts(2), &harness, &FakeCommands::all_pass()).unwrap();
    assert!(
        state
            .events
            .iter()
            .any(|e| e.message.contains("Merge conflict with")),
        "the scenario must actually produce a merge conflict"
    );
    assert_eq!(
        harness.states_for("T02").len(),
        5,
        "red, green, qa, then green + qa again"
    );
    assert_eq!(
        state.status,
        RunStatus::Completed,
        "5 dispatches with a cap of 3: the conflict requeue and its rework must be free"
    );
    assert_eq!(state.tickets["T02"].status, TicketStatus::Verified);
    let merged = fs::read_to_string(repo.join("shared.txt")).unwrap();
    assert!(merged.contains("slice-T01") && merged.contains("slice-T02"));
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// C10. Back off on provider unavailability
// ---------------------------------------------------------------------------------------------

#[test]
fn c10_provider_unavailable_is_retried_with_backoff_then_recovers() {
    let repo = init_workspace(
        "backoff-recover",
        &Cfg {
            extra: "[runner]\nbackoff_secs = [0, 0]",
            ..Cfg::default()
        },
        "make_it_red",
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::new(Box::new(|_, index| match index {
        0 => Err(nonzero_exit("API Error: 429 Too Many Requests")),
        1 => Err(nonzero_exit(
            "Error: Claude AI usage limit reached, resets 3pm",
        )),
        _ => advance(),
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();

    assert_eq!(
        state.status,
        RunStatus::Completed,
        "a temporary outage must not block the ticket"
    );
    assert_eq!(
        harness.states_for("T01"),
        vec![
            "make_it_red",
            "make_it_red",
            "make_it_red",
            "make_it_green",
            "perform_qa"
        ]
    );
    let backoffs: Vec<&RunEvent> = state
        .events
        .iter()
        .filter(|e| e.message.contains("backing off"))
        .collect();
    assert_eq!(backoffs.len(), 2);
    assert!(backoffs[0].message.contains("retry 1/2"));
    assert!(state.tickets["T01"].escalation.is_none());
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn c10_persistent_provider_outage_blocks_with_harness_unavailable_and_other_errors_block_at_once() {
    let cfg = Cfg {
        extra: "[runner]\nbackoff_secs = [0, 0]",
        ..Cfg::default()
    };
    let repo = init_workspace(
        "backoff-exhaust",
        &cfg,
        "make_it_red",
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::new(Box::new(|_, _| {
        Err(nonzero_exit("upstream is Overloaded, try later"))
    }));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        harness.calls().len(),
        3,
        "first attempt plus one retry per backoff entry"
    );
    let t01 = &state.tickets["T01"];
    assert_eq!(t01.status, TicketStatus::Blocked);
    let esc = t01.escalation.as_ref().unwrap();
    assert_eq!(esc.kind, "harness_unavailable");
    assert!(esc.reason.contains("Overloaded"));
    let _ = fs::remove_dir_all(&repo);

    // A failure that is not a provider outage is not retried and keeps the plain kind.
    let repo = init_workspace("backoff-other", &cfg, "make_it_red", &[("T01", &[])], None);
    let harness = FakeHarness::new(Box::new(|_, _| Err(nonzero_exit("segmentation fault"))));
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(harness.calls().len(), 1);
    assert_eq!(
        state.tickets["T01"].escalation.as_ref().unwrap().kind,
        "blocked"
    );
    let _ = fs::remove_dir_all(&repo);

    assert!(prism_core::is_provider_unavailable("Rate Limit exceeded"));
    assert!(prism_core::is_provider_unavailable(
        "monthly QUOTA exhausted"
    ));
    assert!(!prism_core::is_provider_unavailable(
        "assertion failed: left == right"
    ));
}

// ---------------------------------------------------------------------------------------------
// C11. Milestone E2E
// ---------------------------------------------------------------------------------------------

#[test]
fn c11_milestone_e2e_runs_in_detached_worktree_and_tags_the_captured_sha() {
    let repo = init_workspace(
        "milestone-worktree",
        &Cfg::default(),
        "make_it_red",
        &[("T01", &[])],
        Some("m1"),
    );
    let root = repo.clone();
    let seen: Arc<Mutex<Option<(PathBuf, String, String)>>> = Arc::new(Mutex::new(None));
    let seen_c = Arc::clone(&seen);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        if !env_val(inv, "PRISM_MILESTONE_ID").is_empty() {
            let dir = inv.working_dir.clone();
            let head_in_checkout = run_git(&dir, &["rev-parse", "HEAD"]);
            let branch = run_git(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]);
            *seen_c.lock().unwrap() = Some((dir.clone(), head_in_checkout, branch));
            // The agent scribbles in its checkout, and the integration branch moves on meanwhile.
            fs::write(dir.join("e2e-scratch.txt"), "scratch").unwrap();
            run_git(
                &root,
                &[
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    "HEAD moves during E2E",
                ],
            );
        }
        advance()
    }));

    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(state.milestones_completed, vec!["m1".to_string()]);

    let (checkout, verified_sha, branch) = seen.lock().unwrap().clone().expect("milestone ran");
    // (a) not the live checkout: a detached temporary worktree, cleaned up afterwards.
    assert_ne!(checkout, repo);
    assert!(
        checkout.starts_with(repo.join(".prism/worktrees")),
        "{}",
        checkout.display()
    );
    assert_eq!(branch, "HEAD", "checkout must be detached");
    assert!(!checkout.exists(), "temporary checkout is removed");
    assert!(
        !repo.join("e2e-scratch.txt").exists(),
        "agent never wrote into the live checkout"
    );
    assert_eq!(run_git(&repo, &["worktree", "list"]).lines().count(), 1);

    // (b) the tag names the commit that was verified, not the HEAD that exists afterwards.
    let tagged = run_git(&repo, &["rev-parse", "prism-stable-v0.1.0^{commit}"]);
    let head_now = run_git(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(tagged, verified_sha);
    assert_ne!(tagged, head_now);
    let call = harness
        .calls()
        .into_iter()
        .find(|c| c.milestone == "m1")
        .unwrap();
    assert!(call.prompt.contains(&verified_sha));

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn c11_milestone_harness_error_is_recorded_and_does_not_abort_the_run() {
    let repo = init_workspace(
        "milestone-harness-error",
        &Cfg::default(),
        "make_it_red",
        &[("T01", &[])],
        Some("m1"),
    );
    let harness = FakeHarness::new(Box::new(|inv, _| {
        if !env_val(inv, "PRISM_MILESTONE_ID").is_empty() {
            return Err(nonzero_exit("e2e agent crashed"));
        }
        advance()
    }));

    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass())
        .expect("a milestone harness error must not abort the run");
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    assert!(state.milestones_completed.is_empty());
    assert_eq!(state.pending_milestone_replans.len(), 1);
    assert_eq!(state.pending_milestone_replans[0].milestone_id, "m1");
    assert!(state.pending_milestone_replans[0]
        .reason
        .contains("e2e agent crashed"));
    assert!(state.events.iter().any(|e| e.event_type == "error"
        && e.milestone_id.as_deref() == Some("m1")
        && e.message.contains("harness failed")));
    // Not retried in a loop, no tag, no leftover checkout, lock released.
    assert_eq!(
        harness
            .calls()
            .iter()
            .filter(|c| c.milestone == "m1")
            .count(),
        1
    );
    assert_eq!(run_git(&repo, &["tag", "--list"]), "");
    assert_eq!(run_git(&repo, &["worktree", "list"]).lines().count(), 1);
    assert_eq!(active_run_pid(&repo), None);
    let persisted = load_run_state(&repo).unwrap().unwrap();
    assert_eq!(persisted.pending_milestone_replans.len(), 1);

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn c11_milestone_required_commands_run_in_the_checkout_and_gate_the_advance() {
    let states = DEFAULT_STATES.replace(
        "agent_spec = \".prism/agents/vision-e2e.md\"",
        "agent_spec = \".prism/agents/vision-e2e.md\"\nrequired_commands = [\"e2e-gate\"]",
    );
    let cfg = Cfg {
        states: &states,
        ..Cfg::default()
    };

    // Failing command: the agent's `advance` is not accepted.
    let repo = init_workspace(
        "milestone-gate-fail",
        &cfg,
        "make_it_red",
        &[("T01", &[])],
        Some("m1"),
    );
    let harness = FakeHarness::always_advance();
    let commands = FakeCommands::new(Box::new(|command, _| i32::from(command == "e2e-gate") * 7));
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert!(
        state.milestones_completed.is_empty(),
        "advance must be refused"
    );
    assert_eq!(state.pending_milestone_replans.len(), 1);
    assert!(state.pending_milestone_replans[0]
        .reason
        .contains("e2e-gate"));
    assert_eq!(run_git(&repo, &["tag", "--list"]), "");
    let dag = TicketDag::load_from_file(repo.join(".prism/tickets-dag.json")).unwrap();
    assert!(!dag.milestones[0].vision_e2e_passed);
    // It ran in the milestone checkout, not in the live checkout or a ticket worktree.
    let dirs: Vec<PathBuf> = commands
        .log
        .lock()
        .unwrap()
        .iter()
        .filter(|(c, _)| c == "e2e-gate")
        .map(|(_, d)| d.clone())
        .collect();
    assert_eq!(dirs.len(), 1);
    assert!(
        dirs[0].ends_with("milestone-e2e-m1"),
        "{}",
        dirs[0].display()
    );
    assert!(state
        .events
        .iter()
        .any(|e| e.event_type == "command_exit" && e.exit_code == Some(7)));
    let _ = fs::remove_dir_all(&repo);

    // Passing command: the milestone passes and is tagged.
    let repo = init_workspace(
        "milestone-gate-pass",
        &cfg,
        "make_it_red",
        &[("T01", &[])],
        Some("m1"),
    );
    let harness = FakeHarness::always_advance();
    let commands = FakeCommands::all_pass();
    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(state.milestones_completed, vec!["m1".to_string()]);
    assert_eq!(commands.count("e2e-gate"), 1);
    assert_eq!(run_git(&repo, &["tag", "--list"]), "prism-stable-v0.1.0");
    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// D12. State roles instead of hardcoded IDs
// ---------------------------------------------------------------------------------------------

#[test]
fn d12_custom_state_ids_with_roles_drive_the_whole_pipeline() {
    let states = r#"
[[state_machines.implementation.states]]
id = "write_tests"
role = "test_author"
label = "Write tests"
agent_spec = ".prism/agents/tdd-author.md"

[[state_machines.implementation.states]]
id = "build"
role = "implement"
label = "Build"
agent_spec = ".prism/agents/implementer.md"

[[state_machines.implementation.states]]
id = "review"
role = "qa"
label = "Review"
agent_spec = ".prism/agents/qa-style-reviewer.md"
required_commands = ["qa-cmd"]

[[state_machines.implementation.states]]
id = "release_check"
role = "milestone_e2e"
label = "Release check"
agent_spec = ".prism/agents/vision-e2e.md"
"#;
    let repo = init_workspace(
        "roles",
        &Cfg {
            states,
            ..Cfg::default()
        },
        "write_tests",
        &[("T01", &[])],
        Some("m1"),
    );
    let regressed = AtomicBool::new(false);
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        // QA sends the slice back once, using the target named in its prompt.
        if env_val(inv, "PRISM_STATE_ID") == "review" && !regressed.swap(true, Ordering::SeqCst) {
            return Ok((
                AgentSignal::Regress {
                    target_state: "build".into(),
                    reason: "needs work".into(),
                    notes: None,
                    scope: None,
                },
                None,
            ));
        }
        advance()
    }));
    let commands = FakeCommands::all_pass();

    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);

    // The milestone-role state is never dispatched per ticket; QA passing merges the slice.
    assert_eq!(
        harness.states_for("T01"),
        vec!["write_tests", "build", "review", "build", "review"]
    );
    let calls = harness.calls();
    let by_state = |id: &str| {
        calls
            .iter()
            .find(|c| c.ticket == "T01" && c.state == id)
            .unwrap()
    };
    assert_eq!(by_state("build").visual_tier, "slice_mini_visual_check");
    assert_eq!(by_state("write_tests").visual_tier, "none");
    assert!(
        by_state("build").working_dir.ends_with("t01"),
        "slice work runs in its worktree"
    );
    // The prompt is stack-neutral: no Node/Vite bootstrap text for the test-author state.
    let red_prompt = &by_state("write_tests").prompt;
    assert!(!red_prompt.contains("Bootstrap Note") && !red_prompt.contains("npm install"));
    // Prompts name the flow's own earlier steps as regress targets, never a hardcoded legacy ID:
    // the first state has nothing to regress to, the builder can send a wrong test back to the
    // test step, the reviewer can send work to either.
    let targets = |state: &str| -> Vec<&str> {
        ["write_tests", "build"]
            .into_iter()
            .filter(|t| {
                by_state(state)
                    .prompt
                    .contains(&format!("\"target_state\": \"{t}\""))
            })
            .collect()
    };
    assert!(targets("write_tests").is_empty());
    assert_eq!(targets("build"), vec!["write_tests"]);
    assert_eq!(targets("review"), vec!["write_tests", "build"]);
    for call in calls.iter().filter(|c| c.ticket == "T01") {
        assert!(!call.prompt.contains("make_it_green"), "{}", call.prompt);
    }
    // The QA-role state's required commands are also the default merge gate: QA pass + gate.
    assert_eq!(commands.count("qa-cmd"), 2);
    // The ticket was InQa while the QA-role state ran.
    assert!(state
        .events
        .iter()
        .any(|e| e.state.as_deref() == Some("review") && e.message.starts_with("Dispatching")));

    // The milestone E2E used the milestone-role state.
    let milestone_call = calls
        .iter()
        .find(|c| c.milestone == "m1")
        .expect("milestone E2E ran");
    assert!(milestone_call.prompt.contains("# vision-e2e.md"));
    assert_eq!(state.milestones_completed, vec!["m1".to_string()]);
    assert!(state
        .events
        .iter()
        .any(|e| e.event_type == "milestone_e2e" && e.state.as_deref() == Some("release_check")));
    assert!(state.usage_by_role.contains_key("milestone_e2e"));
    assert!(state.usage_by_role.contains_key("implement"));

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// D13. Prove red
// ---------------------------------------------------------------------------------------------

#[test]
fn d13_advance_out_of_test_author_state_is_refused_until_failing_commands_fail() {
    let states = DEFAULT_STATES.replace(
        "agent_spec = \".prism/agents/tdd-author.md\"",
        "agent_spec = \".prism/agents/tdd-author.md\"\nrequired_failing_commands = [\"run-new-tests\"]",
    );
    let repo = init_workspace(
        "prove-red",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "make_it_red",
        &[("T01", &[])],
        None,
    );
    let harness = FakeHarness::always_advance();
    let runs = AtomicUsize::new(0);
    // First time the "new tests" pass (exit 0: nothing is red); after the rework they fail.
    let commands = FakeCommands::new(Box::new(move |command, _| {
        i32::from(command == "run-new-tests" && runs.fetch_add(1, Ordering::SeqCst) >= 1)
    }));

    let state = run_orchestrator(&repo, &opts(1), &harness, &commands).unwrap();
    assert_eq!(state.status, RunStatus::Completed);
    assert_eq!(
        harness.states_for("T01"),
        vec!["make_it_red", "make_it_red", "make_it_green", "perform_qa"],
        "the test-author state is dispatched again instead of advancing"
    );
    let calls = harness.calls();
    assert!(calls[0].prompt.contains("each must fail"));
    assert!(calls[0].prompt.contains("run-new-tests"));
    assert!(!calls[0].prompt.contains("ADVANCE REFUSED"));
    assert!(
        calls[1]
            .prompt
            .contains("the tests passed before implementation"),
        "{}",
        calls[1].prompt
    );
    assert!(
        !calls[2].prompt.contains("ADVANCE REFUSED"),
        "note is one-shot"
    );
    assert_eq!(commands.count("run-new-tests"), 2);
    assert!(state
        .events
        .iter()
        .any(|e| e.message.contains("did not fail") && e.exit_code == Some(0)));
    assert!(state
        .events
        .iter()
        .any(|e| e.message.contains("failed as required")));
    assert!(state.tickets["T01"].escalation.is_none());

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------------------------
// D14 / D15. Real token usage, prompt on stdin
// ---------------------------------------------------------------------------------------------

#[test]
fn d14_usage_is_recorded_per_dispatch_and_summed_by_model_and_role() {
    let states = DEFAULT_STATES.replace(
        "agent_spec = \".prism/agents/qa-style-reviewer.md\"",
        "agent_spec = \".prism/agents/qa-style-reviewer.md\"\nmodel = \"planning\"",
    );
    let repo = init_workspace(
        "usage",
        &Cfg {
            states: &states,
            ..Cfg::default()
        },
        "make_it_red",
        &[("T01", &[])],
        Some("m1"),
    );
    let real = |input: u64, output: u64, cache_read: u64, cost: u64| TokenUsage {
        input_tokens: input,
        output_tokens: output,
        cache_creation_input_tokens: 10,
        cache_read_input_tokens: cache_read,
        cost_micro_usd: cost,
        dispatches: 1,
        estimated: false,
        turns: 0,
    };
    let harness = FakeHarness::new(Box::new(move |inv, _| {
        let usage = match env_val(inv, "PRISM_STATE_ID").as_str() {
            "make_it_green" => Some(real(100, 50, 1000, 2_000)),
            "perform_qa" => Some(real(400, 20, 3000, 9_000)),
            _ => None, // test author and milestone: harness reports nothing
        };
        advance().map(|(signal, _)| (signal, usage))
    }));

    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(state.status, RunStatus::Completed);

    let implement = &state.usage_by_role["implement"];
    assert_eq!(
        (
            implement.input_tokens,
            implement.output_tokens,
            implement.cache_read_input_tokens
        ),
        (100, 50, 1000)
    );
    assert_eq!(implement.cache_creation_input_tokens, 10);
    assert_eq!(implement.cost_micro_usd, 2_000);
    assert_eq!(implement.dispatches, 1);
    assert!(!implement.estimated);
    assert_eq!(state.usage_by_role["qa"].total_tokens(), 3430);
    assert!(
        state.usage_by_role["test_author"].estimated,
        "no real usage: marked estimated"
    );
    assert!(state.usage_by_role["test_author"].total_tokens() > 0);
    assert!(state.usage_by_role["milestone_e2e"].estimated);

    // Per model: the ticket's model ran red+green, the pinned planning model ran QA + milestone.
    let fast = &state.usage_by_model["inkling-2-mini"];
    let planning = &state.usage_by_model["claude-agent/claude-sonnet-5"];
    assert_eq!(fast.dispatches, 2);
    assert_eq!(planning.dispatches, 2);
    assert!(fast.estimated && planning.estimated);
    assert_eq!(fast.cost_micro_usd, 2_000);
    assert_eq!(planning.cost_micro_usd, 9_000);
    let by_model: u64 = state
        .usage_by_model
        .values()
        .map(TokenUsage::total_tokens)
        .sum();
    let by_role: u64 = state
        .usage_by_role
        .values()
        .map(TokenUsage::total_tokens)
        .sum();
    assert_eq!(by_model, by_role);

    // One usage event per dispatch, carrying the usage and the estimated flag.
    let usage_events: Vec<&RunEvent> = state
        .events
        .iter()
        .filter(|e| e.event_type == "usage")
        .collect();
    assert_eq!(usage_events.len(), 4);
    let green = usage_events
        .iter()
        .find(|e| e.state.as_deref() == Some("make_it_green"))
        .unwrap();
    assert!(!green.estimated);
    assert_eq!(green.usage.as_ref().unwrap().input_tokens, 100);
    assert_eq!(green.tokens, Some(1160));
    let red = usage_events
        .iter()
        .find(|e| e.state.as_deref() == Some("make_it_red"))
        .unwrap();
    assert!(red.estimated && red.usage.as_ref().unwrap().estimated);

    // `prism usage` prints both tables with each row's share of total tokens.
    let out = Command::new(env!("CARGO_BIN_EXE_prism"))
        .arg("usage")
        .current_dir(&repo)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        text.contains("By model:") && text.contains("By role:"),
        "{text}"
    );
    for needle in [
        "inkling-2-mini",
        "claude-agent/claude-sonnet-5",
        "implement",
        "qa",
        "milestone_e2e",
        "SHARE",
    ] {
        assert!(text.contains(needle), "missing `{needle}` in:\n{text}");
    }
    let share = |usage: &TokenUsage| {
        format!(
            "{:.1}%",
            usage.total_tokens() as f64 * 100.0 / by_model as f64
        )
    };
    let row = |key: &str| {
        text.lines()
            .find(|l| l.trim_start().starts_with(key))
            .unwrap()
            .to_string()
    };
    assert!(row("inkling-2-mini").contains(&share(fast)), "{text}");
    assert!(
        row("claude-agent/claude-sonnet-5").contains(&share(planning)),
        "{text}"
    );
    assert!(row("implement").contains(" 1160 "), "{text}");
    assert!(row("test_author").contains("est"), "{text}");
    assert!(
        text.contains(&format!("Total: {by_model} tokens")),
        "{text}"
    );

    let _ = fs::remove_dir_all(&repo);
}

#[cfg(unix)]
#[test]
fn d14_d15_real_claude_gets_prompt_on_stdin_and_json_envelope_is_parsed() {
    let dir = temp_dir("fake-claude");
    let stdin_copy = dir.join("stdin.txt");
    let args_copy = dir.join("args.txt");
    // Named `claude` so the adapter treats it as the real Claude Code CLI.
    let claude = dir.join("claude");
    write_script(
        &claude,
        &format!(
            r#"#!/usr/bin/env sh
for a in "$@"; do printf '%s\n' "$a"; done > '{args}'
cat > '{stdin}'
printf '%s\n' '{{"type":"result","subtype":"success","is_error":false,"result":"Implemented.\n{{\"signal\": \"advance\", \"summary\": \"done via envelope\"}}","session_id":"sess-42","total_cost_usd":0.0375,"usage":{{"input_tokens":321,"output_tokens":54,"cache_creation_input_tokens":1200,"cache_read_input_tokens":8800}}}}'
"#,
            args = args_copy.display(),
            stdin = stdin_copy.display()
        ),
    );
    let adapter = CliHarnessAdapter::new(HarnessKind::Claude, Some(claude), "prism");
    // Far larger than the 128 KiB a single argv element may hold.
    let prompt = format!("BEGIN {} END", "x".repeat(300_000));
    let invocation = HarnessInvocation {
        working_dir: dir.clone(),
        prompt: prompt.clone(),
        model: Some("sonnet".into()),
        skill_file: None,
        env: vec![],
        resume_session: None,
    };

    let output = adapter.invoke(&invocation).expect("fake claude runs");
    assert_eq!(
        fs::read_to_string(&stdin_copy).unwrap(),
        prompt,
        "prompt arrives on stdin"
    );
    let args: Vec<String> = fs::read_to_string(&args_copy)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(
        args[..8],
        [
            "-p",
            "--model",
            "sonnet",
            "--output-format",
            "json",
            "--permission-mode",
            "acceptEdits",
            "--system-prompt",
        ],
        "no prompt in argv; JSON output requested; default permission mode; owned call"
    );
    let rest = &args[8..];
    let sys_end = rest
        .iter()
        .position(|a| a == "--strict-mcp-config")
        .expect("owned flags follow the system prompt");
    assert!(
        rest[..sys_end]
            .join("\n")
            .starts_with("You are a coding agent run by PRISM"),
        "PRISM's own system prompt, trimmed"
    );
    assert_eq!(
        &rest[sys_end..],
        [
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--setting-sources",
            "",
            "--tools",
            "Bash,Read,Edit,Write,Grep"
        ],
        "owned call: no setting files, builder tools"
    );

    assert_eq!(
        output.signal,
        AgentSignal::Advance {
            setup_commands_add: Vec::new(),
            same_failure_as_last: false,
            target_state: None,
            summary: "done via envelope".into(),
            notes: None,
        }
    );
    assert!(
        output.stdout.starts_with("Implemented."),
        "stdout is the result text: {}",
        output.stdout
    );
    assert_eq!(output.session_id.as_deref(), Some("sess-42"));
    let usage = output.usage.expect("real usage parsed");
    assert_eq!(usage.input_tokens, 321);
    assert_eq!(usage.output_tokens, 54);
    assert_eq!(usage.cache_creation_input_tokens, 1200);
    assert_eq!(usage.cache_read_input_tokens, 8800);
    assert_eq!(usage.cost_micro_usd, 37_500);
    assert!(!usage.estimated);

    // Not an envelope: stdout is treated as plain text and there is no usage.
    let plain_dir = dir.join("plain");
    fs::create_dir_all(&plain_dir).unwrap();
    let plain = plain_dir.join("claude");
    write_script(
        &plain,
        "#!/usr/bin/env sh\ncat > /dev/null\necho 'working...'\necho '{\"signal\": \"advance\", \"summary\": \"plain text\"}'\n",
    );
    let plain_out = CliHarnessAdapter::new(HarnessKind::Claude, Some(plain), "prism")
        .with_claude_permission_mode(Some("bypassPermissions".into()))
        .invoke(&HarnessInvocation {
            prompt: "short".into(),
            ..invocation.clone()
        })
        .expect("plain-text fallback");
    assert!(plain_out.usage.is_none());
    assert!(plain_out.stdout.contains("working..."));
    assert!(matches!(plain_out.signal, AgentSignal::Advance { .. }));

    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn d15_oversized_prompt_for_argv_harness_is_a_clear_error_not_a_spawn_failure() {
    let dir = temp_dir("argv-limit");
    let script = dir.join("agent.sh");
    write_script(
        &script,
        "#!/usr/bin/env sh\necho '{\"signal\": \"advance\", \"summary\": \"ok\"}'\n",
    );
    let adapter = CliHarnessAdapter::new(HarnessKind::OpenCode, Some(script), "prism");
    let mut invocation = HarnessInvocation {
        working_dir: dir.clone(),
        prompt: "p".repeat(130 * 1024),
        model: None,
        skill_file: None,
        env: vec![],
        resume_session: None,
    };

    match adapter.invoke(&invocation) {
        Err(HarnessError::PromptTooLarge { bytes, limit, .. }) => {
            assert_eq!(bytes, 130 * 1024);
            assert_eq!(limit, 120 * 1024);
        }
        other => panic!("expected PromptTooLarge, got {other:?}"),
    }

    // A prompt under the limit still goes through argv as before.
    invocation.prompt = "p".repeat(100 * 1024);
    assert!(adapter.invoke(&invocation).is_ok());

    let _ = fs::remove_dir_all(&dir);
}

/// Harness whose `state` never ends with a JSON signal, only prose; every other state advances.
fn prose_only_in(state: &'static str) -> FakeHarness {
    FakeHarness::new(Box::new(move |inv, _| {
        if env_val(inv, "PRISM_STATE_ID") == state {
            return Err(HarnessError::MissingSignal {
                stdout: "All checks are green. Final state: component suite (10 tests) pass."
                    .into(),
            });
        }
        advance()
    }))
}

#[test]
fn implement_work_reported_in_prose_goes_on_to_verification_after_one_retry() {
    let repo = init_workspace(
        "prose-implement",
        &Cfg::default(),
        "make_it_red",
        &[("T01", &[])],
        None,
    );
    let harness = prose_only_in("make_it_green");
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_eq!(
        harness.states_for("T01"),
        vec![
            "make_it_red",
            "make_it_green",
            "make_it_green",
            "perform_qa"
        ],
        "one retry asking for the signal, then the work is handed to QA"
    );
    assert_eq!(state.tickets["T01"].status, TicketStatus::Verified);
    let events = fs::read_to_string(repo.join(".prism/state/events.jsonl")).unwrap();
    assert!(
        events.contains("ended without a JSON signal again"),
        "the hand-on is recorded"
    );
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn a_review_step_without_a_signal_is_never_treated_as_a_pass() {
    let repo = init_workspace(
        "prose-qa",
        &Cfg::default(),
        "make_it_red",
        &[("T01", &[])],
        None,
    );
    let harness = prose_only_in("perform_qa");
    let state = run_orchestrator(&repo, &opts(1), &harness, &FakeCommands::all_pass()).unwrap();
    assert_ne!(state.tickets["T01"].status, TicketStatus::Verified);
    let _ = fs::remove_dir_all(&repo);
}

/// Every child process goes through `process_util::command` (or `hide_console`), which keeps
/// Windows from opening a console window for it. A bare `Command::new` anywhere else brings the
/// windows back.
#[test]
fn every_child_process_is_started_without_a_console_window() {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    walk(&root.join("src"), &mut files);
    walk(&root.join("src-tauri/src"), &mut files);
    let offenders: Vec<String> = files
        .iter()
        .filter(|f| !f.ends_with("process_util.rs"))
        .filter_map(|f| {
            let text = fs::read_to_string(f).ok()?;
            text.contains("Command::new(")
                .then(|| f.strip_prefix(root).unwrap().display().to_string())
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "use prism_core::process_util::command instead of Command::new in: {offenders:?}"
    );
}

/// Two tracked paths that differ only by letter case break checkouts and builds on Windows and
/// macOS (rc3's first release build failed on exactly that). PRISM's own repo must have none.
#[test]
fn the_repository_has_no_paths_that_differ_only_by_case() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = prism_core::process_util::command("git")
        .args(["ls-files", "-z"])
        .current_dir(root)
        .output()
        .expect("git ls-files");
    if !out.status.success() {
        return; // not a git checkout (e.g. a source tarball)
    }
    let paths: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect();
    let (collisions, _) = prism_core::import::case_collisions(&paths);
    assert!(
        collisions.is_empty(),
        "paths differing only by case: {collisions:?}"
    );
}

#[path = "support/tempdir.rs"]
mod tempdir;
