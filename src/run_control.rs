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
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| raw.trim().parse::<u32>().ok())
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
            file.write_all(format!("{}\n", std::process::id()).as_bytes())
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
                    file.write_all(format!("{}\n", std::process::id()).as_bytes())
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
    /// Reassign a ticket to a model (`model` = model ID or alias) or to a human (`model` = None).
    AssignTicket {
        ticket_id: String,
        #[serde(default)]
        model: Option<String>,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_workspace(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("prism-runctl-{tag}-{}-{nanos}", std::process::id()));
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
