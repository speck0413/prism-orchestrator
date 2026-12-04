//! Cross-process coordination for an orchestrator run: the exclusive run lock and the request inbox.
//!
//! Exactly one process may execute `run_orchestrator` for a workspace at a time (the run lock).
//! While it runs, it is the only writer of the DAG and run-state files; every other process (the
//! CLI, the desktop app) hands its change to the runner as one JSON line in the inbox.

use crate::fs_util::with_exclusive_lock;
use crate::process_util::pid_is_alive;
use crate::runner::RunnerError;
use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Relative path under the workspace root of the exclusive run lock (contains the runner's PID).
pub const RUN_LOCK_REL_PATH: &str = ".prism/state/run.lock";

/// Relative path under the workspace root of the request inbox drained by the active run.
pub const INBOX_REL_PATH: &str = ".prism/state/inbox.jsonl";

pub fn run_lock_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(RUN_LOCK_REL_PATH)
}

pub fn inbox_path(workspace_root: &Path) -> PathBuf {
    workspace_root.join(INBOX_REL_PATH)
}

fn io_err(path: &Path, source: std::io::Error) -> RunnerError {
    RunnerError::StateIo {
        path: path.display().to_string(),
        source,
    }
}

fn read_lock_pid(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path).ok().and_then(|raw| {
        raw.lines()
            .next()
            .and_then(|l| l.trim().parse::<u32>().ok())
    })
}

/// Set by a host application (the desktop app) that runs the orchestrator inside its own
/// process: its runs are marked in the lock file so `prism stop` never sends a signal to the app.
static EMBEDDED_HOST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Declare that runs of this process live inside a host application, not a `prism` command.
pub fn mark_embedded_host() {
    EMBEDDED_HOST.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn lock_content() -> String {
    if EMBEDDED_HOST.load(std::sync::atomic::Ordering::SeqCst) {
        format!("{}\nembedded\n", std::process::id())
    } else {
        format!("{}\n", std::process::id())
    }
}

fn lock_is_embedded(workspace_root: &Path) -> bool {
    std::fs::read_to_string(run_lock_path(workspace_root))
        .is_ok_and(|raw| raw.lines().nth(1).is_some_and(|l| l.trim() == "embedded"))
}

/// PID of the process currently running the orchestrator for this workspace, if any.
///
/// A lock file whose PID is no longer alive is stale and reported as no active run.
pub fn active_run_pid(workspace_root: &Path) -> Option<u32> {
    read_lock_pid(&run_lock_path(workspace_root)).filter(|&pid| pid_is_alive(pid))
}

/// RAII guard for the exclusive run lock; dropping it releases the lock on every exit path.
#[derive(Debug)]
pub struct RunLock {
    path: PathBuf,
    /// Held open for the lifetime of the lock (carries the `flock` on Unix).
    _file: std::fs::File,
}

impl RunLock {
    /// Take the run lock for `workspace_root`, or fail with [`RunnerError::AlreadyRunning`].
    ///
    /// A lock left behind by a dead process is stale and is taken over.
    pub fn acquire(workspace_root: &Path) -> Result<Self, RunnerError> {
        let path = run_lock_path(workspace_root);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
        }
        Self::acquire_at(path)
    }

    #[cfg(unix)]
    fn acquire_at(path: PathBuf) -> Result<Self, RunnerError> {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::MetadataExt;

        // The kernel `flock` is the real mutual exclusion (it dies with its holder, so a crashed
        // run can never leave the lock held); the PID in the file is what other processes read.
        for _ in 0..50 {
            let mut file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)
                .map_err(|e| io_err(&path, e))?;
            // SAFETY: `file` owns a valid descriptor for the duration of the call.
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() != Some(libc::EWOULDBLOCK) {
                    return Err(io_err(&path, err));
                }
                match read_lock_pid(&path) {
                    Some(pid) => return Err(RunnerError::AlreadyRunning { pid }),
                    None => {
                        // The holder is between locking and writing its PID, or releasing.
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        continue;
                    }
                }
            }
            // The previous holder unlinks the file on release; make sure we locked the file that
            // is still at `path`, not an already-unlinked one.
            let same_file = match (file.metadata(), std::fs::metadata(&path)) {
                (Ok(held), Ok(on_disk)) => {
                    held.ino() == on_disk.ino() && held.dev() == on_disk.dev()
                }
                _ => false,
            };
            if !same_file {
                continue;
            }
            file.set_len(0).map_err(|e| io_err(&path, e))?;
            file.write_all(lock_content().as_bytes())
                .map_err(|e| io_err(&path, e))?;
            file.flush().map_err(|e| io_err(&path, e))?;
            return Ok(Self { path, _file: file });
        }
        Err(RunnerError::AlreadyRunning {
            pid: read_lock_pid(&path).unwrap_or(0),
        })
    }

    #[cfg(not(unix))]
    fn acquire_at(path: PathBuf) -> Result<Self, RunnerError> {
        for _ in 0..2 {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut file) => {
                    file.write_all(lock_content().as_bytes())
                        .map_err(|e| io_err(&path, e))?;
                    return Ok(Self { path, _file: file });
                }
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    match read_lock_pid(&path) {
                        Some(pid) if pid_is_alive(pid) && pid != std::process::id() => {
                            return Err(RunnerError::AlreadyRunning { pid });
                        }
                        _ => {
                            let _ = std::fs::remove_file(&path);
                        }
                    }
                }
                Err(err) => return Err(io_err(&path, err)),
            }
        }
        Err(RunnerError::AlreadyRunning {
            pid: read_lock_pid(&path).unwrap_or(0),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for RunLock {
    fn drop(&mut self) {
        // Unlink while still holding the lock; the descriptor (and its flock) closes afterwards.
        let _ = std::fs::remove_file(&self.path);
    }
}

/// A change requested by another process while a run is active. The runner applies it to its
/// in-memory state at the top of its next scheduling iteration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub enum ControlRequest {
    /// Clear a ticket's escalation and requeue it (see `resolve_ticket_escalation`).
    ResolveEscalation {
        ticket_id: String,
        resolution_note: String,
        #[serde(default)]
        resume_state: Option<String>,
    },
    /// Cooperatively pause the active run after in-flight agent steps finish.
    Pause,
    /// Record a generated stand-up review artifact on a milestone (`prism review generate`).
    RecordStandupArtifact {
        milestone_id: String,
        artifact_rel: String,
    },
    /// Append a comment to the ticket board (`prism board comment`); the runner stays the single
    /// writer of workspace state while a run is active.
    BoardComment {
        subject: String,
        body: String,
        author_role: String,
        #[serde(default)]
        author_model: Option<String>,
        #[serde(default)]
        state_id: Option<String>,
    },
    /// A human resolved a milestone the autonomous planner gave up on: its end-to-end check is
    /// dispatched again (see `resolve_milestone_block`).
    ResolveMilestone {
        milestone_id: String,
        resolution_note: String,
    },
    /// A human finished the implementation of a human-assigned ticket (`prism ticket submit`).
    SubmitTicket { ticket_id: String, summary: String },
    /// A human approved or rejected a ticket parked at a human gate (`prism ticket approve|reject`).
    GateDecision {
        ticket_id: String,
        approved: bool,
        #[serde(default)]
        note: String,
    },
    /// A person approved release-acceptance issues for the planner (`prism acceptance approve`):
    /// issue ids, or `all`.
    AcceptanceApprove { ids: Vec<String> },
    /// A person overrode a decision PRISM took itself (`prism decision override`): the decision
    /// id and the option number or the person's own text.
    DecisionOverride { id: String, choice: String },
    /// Reassign a ticket to a model (`model` = model ID or alias) or to a human (`model` = None).
    AssignTicket {
        ticket_id: String,
        #[serde(default)]
        model: Option<String>,
    },
    /// "Add to this project": a new release milestone with its tickets, spec addendum and
    /// decisions, merged into the plan under the runner's lock (see `increment::merge_increment`).
    AppendIncrement {
        increment: crate::increment::IncrementPatch,
    },
}

/// Append one request as a single JSON line to the workspace inbox.
pub fn append_inbox_request(
    workspace_root: &Path,
    request: &ControlRequest,
) -> Result<(), RunnerError> {
    let path = inbox_path(workspace_root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
    }
    let mut line = serde_json::to_string(request).map_err(|source| RunnerError::StateJson {
        path: path.display().to_string(),
        source,
    })?;
    line.push('\n');
    let file = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&path)
        .map_err(|e| io_err(&path, e))?;
    with_exclusive_lock(&file, |mut f| f.write_all(line.as_bytes())).map_err(|e| io_err(&path, e))
}

/// Take every pending request out of the inbox (oldest first), leaving it empty.
///
/// Lines that are not valid requests are returned as `Err(raw_line)` so the caller can log them.
pub fn drain_inbox(
    workspace_root: &Path,
) -> Result<Vec<Result<ControlRequest, String>>, RunnerError> {
    let path = inbox_path(workspace_root);
    match std::fs::metadata(&path) {
        Ok(meta) if meta.len() == 0 => return Ok(Vec::new()),
        Ok(_) => {}
        Err(_) => return Ok(Vec::new()),
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|e| io_err(&path, e))?;
    // Read and truncate under the same lock appenders take, so no request is lost or seen twice.
    let raw = with_exclusive_lock(&file, |mut f| {
        let mut raw = String::new();
        f.seek(SeekFrom::Start(0))?;
        f.read_to_string(&mut raw)?;
        f.set_len(0)?;
        Ok(raw)
    })
    .map_err(|e| io_err(&path, e))?;

    Ok(raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|line| serde_json::from_str::<ControlRequest>(line).map_err(|_| line.to_string()))
        .collect())
}

/// True when the inbox holds a pause request the active run has not applied yet.
pub fn inbox_has_pause(workspace_root: &Path) -> bool {
    std::fs::read_to_string(inbox_path(workspace_root)).is_ok_and(|raw| {
        raw.lines().any(|line| {
            matches!(
                serde_json::from_str::<ControlRequest>(line.trim()),
                Ok(ControlRequest::Pause)
            )
        })
    })
}

/// What a run is doing, as every process (CLI, desktop app) sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunPhase {
    /// No run was ever started here.
    NotStarted,
    /// A run is active and working.
    Running,
    /// A pause was requested; the agent steps in flight are finishing.
    Pausing,
    /// No run is active; the last one paused cleanly.
    Paused,
    /// No run is active; the last one was stopped at once or died, its interrupted steps are
    /// requeued.
    Stopped,
    /// No run is active; something waits for a human.
    Blocked,
    /// Everything is done.
    Completed,
}

/// The run's control state: phase, process, who is working and what waits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunControlStatus {
    pub phase: RunPhase,
    /// Process running the orchestrator, when a run is active.
    pub pid: Option<u32>,
    /// True while a pause was requested and the run has not paused yet.
    pub pause_pending: bool,
    /// Steps in flight: agent steps and the commands PRISM runs itself (ticket + step).
    pub working: Vec<crate::runner::ActiveStep>,
    /// Tickets waiting for a person to do or submit work.
    pub awaiting_human: Vec<String>,
    /// Tickets waiting for a person's approval at a gate.
    pub awaiting_approval: Vec<String>,
    /// Blocked tickets (a person resolves them).
    pub blocked: Vec<String>,
    /// Cards and decisions that are not tickets and wait for a person: a release-acceptance
    /// decision (`acceptance:round-1`), a milestone, a request.
    #[serde(default)]
    pub waiting_subjects: Vec<String>,
    /// Tickets waiting for an exhausted agent to come back.
    pub waiting_for_usage: Vec<String>,
    /// Tickets waiting for the integration branch to be fixed (a command fails on it too).
    #[serde(default)]
    pub waiting_for_base: Vec<String>,
    /// The release-acceptance stage: round, percent and counts (None before it starts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<crate::runner::AcceptanceSummary>,
}

impl RunControlStatus {
    /// Tickets waiting for a person (blocked, work to do or submit, approval at a gate).
    pub fn waiting_for_you(&self) -> Vec<String> {
        let mut all: Vec<String> = self
            .blocked
            .iter()
            .chain(&self.awaiting_human)
            .chain(&self.awaiting_approval)
            .chain(&self.waiting_subjects)
            .cloned()
            .collect();
        all.sort();
        all.dedup();
        all
    }

    /// Agent steps in flight.
    fn agents_working(&self) -> usize {
        self.working
            .iter()
            .filter(|a| a.kind == crate::runner::ActiveStepKind::Agent)
            .count()
    }

    /// Deterministic steps PRISM runs itself (gate, required commands, setup, scaffold), each
    /// as "T017 merge gate: npm run test:e2e".
    fn checks_running(&self) -> Vec<String> {
        self.working
            .iter()
            .filter(|a| a.kind == crate::runner::ActiveStepKind::Command)
            .map(|a| {
                let waiting = if a.waiting_for_heavy {
                    " (waiting for a heavy-command slot)"
                } else {
                    ""
                };
                match a.command.as_deref() {
                    Some(command) => {
                        format!("{} {}: {command}{waiting}", a.ticket_id, a.state_id)
                    }
                    None => format!("{} {}{waiting}", a.ticket_id, a.state_id),
                }
            })
            .collect()
    }

    /// The one-line status for people: "Running · 2 agents working, 1 check running (T017 merge
    /// gate: npm run test:e2e)", "Pausing — waiting for T005, T008 to finish their step",
    /// "Paused", "Stopped". "Waiting for you" is the headline only while nothing else is active.
    pub fn status_line(&self) -> String {
        match self.phase {
            RunPhase::Running if self.working.is_empty() && !self.waiting_for_you().is_empty() => {
                format!("Waiting for you: {}", self.waiting_for_you().join(", "))
            }
            RunPhase::Running => {
                let n = self.agents_working();
                let checks = self.checks_running();
                let agents = format!("{n} agent{} working", if n == 1 { "" } else { "s" });
                if checks.is_empty() {
                    format!("Running · {agents}")
                } else {
                    let k = checks.len();
                    let checks = format!(
                        "{k} check{} running ({})",
                        if k == 1 { "" } else { "s" },
                        checks.join("; ")
                    );
                    if n == 0 {
                        format!("Running · {checks}")
                    } else {
                        format!("Running · {agents}, {checks}")
                    }
                }
            }
            RunPhase::Pausing => {
                if self.working.is_empty() {
                    "Pausing — no agent step is in flight".to_string()
                } else {
                    let mut ids: Vec<&str> =
                        self.working.iter().map(|a| a.ticket_id.as_str()).collect();
                    ids.dedup();
                    format!(
                        "Pausing — waiting for {} to finish their step",
                        ids.join(", ")
                    )
                }
            }
            RunPhase::Paused => "Paused".to_string(),
            RunPhase::Stopped => "Stopped".to_string(),
            RunPhase::Blocked => "Blocked — waiting for you".to_string(),
            RunPhase::Completed => "Completed".to_string(),
            RunPhase::NotStarted => "Not started".to_string(),
        }
    }
}

/// Read the run's control state from the lock, the inbox and the persisted run state.
pub fn run_control_status(workspace_root: &Path) -> Result<RunControlStatus, RunnerError> {
    use crate::dag::TicketStatus;
    use crate::runner::{load_run_state, RunStatus};
    let pid = active_run_pid(workspace_root);
    let state = load_run_state(workspace_root)?;
    let mut status = RunControlStatus {
        phase: RunPhase::NotStarted,
        pid,
        pause_pending: false,
        working: Vec::new(),
        awaiting_human: Vec::new(),
        awaiting_approval: Vec::new(),
        blocked: Vec::new(),
        waiting_subjects: Vec::new(),
        waiting_for_usage: Vec::new(),
        waiting_for_base: Vec::new(),
        acceptance: None,
    };
    let Some(state) = state else {
        // A fresh copy of a project has no run state on this computer: the committed plan says
        // where it stands (the same rule `init_run_state_from_workspace` starts a state with).
        if pid.is_none() {
            let dag_path = crate::runner::default_dag_path(workspace_root);
            if let Ok(dag) = crate::dag::TicketDag::load_from_file(dag_path) {
                status.phase = match dag.initial_run_status() {
                    RunStatus::Completed => RunPhase::Completed,
                    RunStatus::Paused => RunPhase::Paused,
                    _ => RunPhase::NotStarted,
                };
            }
        }
        return Ok(status);
    };
    status.acceptance = state.acceptance.as_ref().map(|a| a.summary());
    status.waiting_subjects = crate::runner::people_wait_subjects(&state);
    let mut ids: Vec<&String> = state.tickets.keys().collect();
    ids.sort();
    for id in ids {
        let ts = &state.tickets[id];
        match ts.status {
            TicketStatus::AwaitingHuman if ts.awaiting_approval.is_some() => {
                status.awaiting_approval.push(id.clone())
            }
            TicketStatus::AwaitingHuman => status.awaiting_human.push(id.clone()),
            TicketStatus::Blocked => status.blocked.push(id.clone()),
            _ => {}
        }
        if ts.waiting_for_usage.is_some() {
            status.waiting_for_usage.push(id.clone());
        }
        if ts.waiting_for_base.is_some() {
            status.waiting_for_base.push(id.clone());
        }
    }
    if pid.is_some() {
        status.working = state.active_steps.clone();
        status.working.sort_by(|a, b| a.ticket_id.cmp(&b.ticket_id));
        status.pause_pending = state.pause_requested || inbox_has_pause(workspace_root);
        status.phase = if status.pause_pending {
            RunPhase::Pausing
        } else {
            RunPhase::Running
        };
    } else {
        status.phase = match state.status {
            RunStatus::Completed => RunPhase::Completed,
            RunStatus::Blocked => RunPhase::Blocked,
            _ if state.stopped => RunPhase::Stopped,
            RunStatus::Paused => RunPhase::Paused,
            // The persisted state says running but nobody holds the lock: the run died.
            RunStatus::Running => RunPhase::Stopped,
            RunStatus::Idle => RunPhase::NotStarted,
        };
    }
    Ok(status)
}

/// What a stop request did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopReport {
    pub pid: u32,
    /// Agent steps that were in flight; they are requeued and redone on the next run.
    pub interrupted: Vec<crate::runner::ActiveStep>,
    /// True once the run's process had exited when this returned.
    pub exited: bool,
}

/// Stop the active run at once: SIGTERM to the process that holds the run lock, which kills the
/// agents' process groups and saves the run (its interrupted steps stay requeued). A run inside
/// this very process (the desktop app) is stopped through the shutdown flag instead.
pub fn stop_active_run(
    workspace_root: &Path,
    wait: std::time::Duration,
) -> Result<StopReport, RunnerError> {
    let Some(pid) = active_run_pid(workspace_root) else {
        return Err(RunnerError::TicketAction(
            "no run is active for this workspace".to_string(),
        ));
    };
    let interrupted = crate::runner::load_run_state(workspace_root)?
        .map(|s| s.active_steps)
        .unwrap_or_default();
    if pid == std::process::id() {
        crate::process_util::request_shutdown();
        crate::process_util::terminate_all_children();
    } else if lock_is_embedded(workspace_root) {
        return Err(RunnerError::TicketAction(format!(
            "the active run (process {pid}) lives inside the PRISM desktop app; stop it from the app (Stop now)"
        )));
    } else {
        send_terminate(pid)?;
    }
    let deadline = std::time::Instant::now() + wait;
    let mut exited = pid == std::process::id();
    while !exited && std::time::Instant::now() < deadline {
        if !pid_is_alive(pid) {
            exited = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if pid == std::process::id() {
        // Wait for the run's own scheduler to notice and release the lock.
        while active_run_pid(workspace_root).is_some() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        exited = active_run_pid(workspace_root).is_none();
    }
    Ok(StopReport {
        pid,
        interrupted,
        exited,
    })
}

#[cfg(unix)]
fn send_terminate(pid: u32) -> Result<(), RunnerError> {
    // SAFETY: plain `kill(2)` on a PID read from the run lock.
    if unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) } != 0 {
        return Err(RunnerError::TicketAction(format!(
            "could not stop process {pid}: {}",
            std::io::Error::last_os_error()
        )));
    }
    Ok(())
}

/// Windows cannot deliver a graceful signal to another console process without extra crates, so
/// the run is stopped forcibly with `taskkill /T /F`; the run lock it leaves behind is recovered
/// on the next start because the PID is no longer alive.
#[cfg(windows)]
fn send_terminate(pid: u32) -> Result<(), RunnerError> {
    let status = crate::process_util::command("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(RunnerError::TicketAction(format!(
            "could not stop process {pid}: taskkill exited with {s}"
        ))),
        Err(e) => Err(RunnerError::TicketAction(format!(
            "could not stop process {pid}: {e}"
        ))),
    }
}

#[cfg(not(any(unix, windows)))]
fn send_terminate(pid: u32) -> Result<(), RunnerError> {
    Err(RunnerError::TicketAction(format!(
        "stopping process {pid} from another process is not supported on this platform"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(working: Vec<crate::runner::ActiveStep>, blocked: &[&str]) -> RunControlStatus {
        RunControlStatus {
            phase: RunPhase::Running,
            pid: Some(1),
            pause_pending: false,
            working,
            awaiting_human: Vec::new(),
            awaiting_approval: Vec::new(),
            blocked: blocked.iter().map(|s| s.to_string()).collect(),
            waiting_subjects: Vec::new(),
            waiting_for_usage: Vec::new(),
            waiting_for_base: Vec::new(),
            acceptance: None,
        }
    }

    #[test]
    fn status_line_counts_agents_and_names_the_checks_and_waits_for_you_only_when_idle() {
        use crate::runner::ActiveStep;
        let agent = |id: &str| ActiveStep::agent(id, "implement", "opencode / fast", 0);
        let gate = ActiveStep::command("T17", "merge gate", Some("npm run test:e2e"));

        // Nothing active: the wait for a person is the headline.
        assert_eq!(
            status(vec![], &["T11"]).status_line(),
            "Waiting for you: T11"
        );
        // A check runs: it is shown, the person's wait is not the headline.
        assert_eq!(
            status(vec![gate.clone()], &["T11"]).status_line(),
            "Running · 1 check running (T17 merge gate: npm run test:e2e)"
        );
        assert_eq!(
            status(vec![agent("T01"), agent("T02"), gate], &["T11"]).status_line(),
            "Running · 2 agents working, 1 check running (T17 merge gate: npm run test:e2e)"
        );
        assert_eq!(
            status(vec![agent("T01")], &[]).status_line(),
            "Running · 1 agent working"
        );
        assert_eq!(
            status(vec![], &[]).status_line(),
            "Running · 0 agents working"
        );
    }

    fn temp_workspace(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = crate::test_tmp::registered(format!(
            "prism-runctl-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn inbox_round_trips_requests_in_order_and_empties_itself() {
        let ws = temp_workspace("inbox");
        assert!(drain_inbox(&ws).unwrap().is_empty());

        append_inbox_request(&ws, &ControlRequest::Pause).unwrap();
        append_inbox_request(
            &ws,
            &ControlRequest::ResolveEscalation {
                ticket_id: "T01".into(),
                resolution_note: "line one\nline two".into(),
                resume_state: None,
            },
        )
        .unwrap();
        // A corrupt line is reported, not fatal.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(inbox_path(&ws))
            .unwrap();
        f.write_all(b"not json\n").unwrap();

        let raw = std::fs::read_to_string(inbox_path(&ws)).unwrap();
        assert_eq!(raw.lines().count(), 3, "one JSON line per request: {raw}");

        let drained = drain_inbox(&ws).unwrap();
        assert_eq!(drained.len(), 3);
        assert_eq!(drained[0], Ok(ControlRequest::Pause));
        assert!(matches!(
            &drained[1],
            Ok(ControlRequest::ResolveEscalation { ticket_id, resolution_note, .. })
                if ticket_id == "T01" && resolution_note.contains("line two")
        ));
        assert_eq!(drained[2], Err("not json".to_string()));
        assert!(
            drain_inbox(&ws).unwrap().is_empty(),
            "inbox is empty after a drain"
        );

        let _ = std::fs::remove_dir_all(&ws);
    }
}
