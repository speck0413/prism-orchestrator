use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::process::CommandExt;

/// Windows `CREATE_NO_WINDOW`: a console program started by PRISM gets no console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Number of child processes PRISM has built through [`command`] since start (every spawn goes
/// through it). A debug counter: tests read it to prove a code path is fully in-process.
static SPAWN_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Child processes requested through [`command`] so far in this process.
pub fn spawned_process_count() -> u64 {
    SPAWN_COUNT.load(Ordering::Relaxed)
}

/// A [`Command`] for `program` that never opens a console window on Windows. PRISM runs git,
/// cargo, npm, agent CLIs and gates from a GUI app with no console of its own, so without this
/// flag Windows shows a new console window for every child process. Use it for every child
/// process PRISM starts.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    SPAWN_COUNT.fetch_add(1, Ordering::Relaxed);
    let mut cmd = Command::new(program);
    hide_console(&mut cmd);
    cmd
}

thread_local! {
    static TICKET_ENV: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// While alive, every gate and step command the runner starts on this thread gets these
/// environment variables (the ticket's id, flow, domain and owned paths).
pub struct TicketEnvGuard(());

impl TicketEnvGuard {
    pub fn set(vars: Vec<(String, String)>) -> Self {
        TICKET_ENV.with(|e| *e.borrow_mut() = vars);
        TicketEnvGuard(())
    }
}

impl Drop for TicketEnvGuard {
    fn drop(&mut self) {
        TICKET_ENV.with(|e| e.borrow_mut().clear());
    }
}

/// The variables of the ticket this thread is working on (empty outside a ticket).
pub fn ticket_env() -> Vec<(String, String)> {
    TICKET_ENV.with(|e| e.borrow().clone())
}

/// Sets [`command`]'s no-console-window flag on a `Command` built elsewhere (no-op off Windows).
pub fn hide_console(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Captured result from running a subprocess inside an isolated process group.
#[derive(Debug, Clone)]
pub struct IsolatedCommandOutput {
    pub status: Option<ExitStatus>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    /// True when the command was killed because PRISM is shutting down (see [`request_shutdown`]).
    pub interrupted: bool,
}

impl IsolatedCommandOutput {
    pub fn success(&self) -> bool {
        !self.timed_out && self.status.map(|s| s.success()).unwrap_or(false)
    }

    pub fn exit_code(&self) -> Option<i32> {
        if self.timed_out {
            None
        } else {
            self.status.and_then(|s| s.code())
        }
    }
}

/// Read an optional positive integer timeout (in seconds) from an environment variable,
/// falling back to `default_secs`.
/// `[runner].command_timeout_secs` of the run in this process (0 = not set).
static COMMAND_TIMEOUT_SECS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Set the timeout of gate, setup and prerequisite commands for this process (0 clears it).
pub fn set_command_timeout_secs(secs: u64) {
    COMMAND_TIMEOUT_SECS.store(secs, std::sync::atomic::Ordering::SeqCst);
}

/// Default time limit of one gate, setup or prerequisite command (30 minutes: end-to-end suites
/// grow).
pub const DEFAULT_COMMAND_TIMEOUT_SECS: u64 = 1800;

/// Timeout of one command: the `PRISM_CMD_TIMEOUT_SECS` environment override, else
/// `[runner].command_timeout_secs`, else [`DEFAULT_COMMAND_TIMEOUT_SECS`].
pub fn command_timeout() -> Duration {
    let configured = COMMAND_TIMEOUT_SECS.load(std::sync::atomic::Ordering::SeqCst);
    env_timeout_secs(
        "PRISM_CMD_TIMEOUT_SECS",
        if configured > 0 {
            configured
        } else {
            DEFAULT_COMMAND_TIMEOUT_SECS
        },
    )
}

pub fn env_timeout_secs(var_name: &str, default_secs: u64) -> Duration {
    std::env::var(var_name)
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&secs| secs > 0)
        .map(Duration::from_secs)
        .unwrap_or_else(|| Duration::from_secs(default_secs))
}

/// Process-wide registry of live child process-group IDs spawned by [`run_command_isolated`].
/// Spawning happens while this lock is held so a shutdown can never miss a just-spawned child.
static LIVE_CHILD_GROUPS: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());

/// Global shutdown flag: once set, running children are killed, wait loops return promptly and
/// no new child is spawned.
static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

fn live_groups() -> std::sync::MutexGuard<'static, BTreeSet<u32>> {
    LIVE_CHILD_GROUPS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ask every PRISM wait loop in this process to stop: children are killed and no new ones start.
/// Only stores to an atomic, so it is safe to call from a signal handler.
pub fn request_shutdown() {
    SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
}

/// True once [`request_shutdown`] has been called.
pub fn shutdown_requested() -> bool {
    SHUTDOWN_REQUESTED.load(Ordering::SeqCst)
}

/// Clear the shutdown flag (for long-lived hosts such as the desktop app that stop one run and
/// later start another).
pub fn clear_shutdown_request() {
    SHUTDOWN_REQUESTED.store(false, Ordering::SeqCst);
}

/// Number of child process groups currently registered as running.
pub fn live_child_count() -> usize {
    live_groups().len()
}

/// Terminate every registered child process group (SIGTERM, then SIGKILL after a short grace
/// period). Returns the number of groups that were signalled. Safe to call from any thread.
pub fn terminate_all_children() -> usize {
    let groups: Vec<u32> = live_groups().iter().copied().collect();
    #[cfg(unix)]
    {
        for &pgid in &groups {
            send_signal_to_pgid(pgid, libc::SIGTERM);
        }
        for _ in 0..12 {
            if groups.iter().all(|&pgid| !pgid_is_alive(pgid)) {
                return groups.len();
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        for &pgid in &groups {
            send_signal_to_pgid(pgid, libc::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        // Windows has no process groups here: kill each registered child's process tree.
        for &pid in &groups {
            kill_process_tree_windows(pid);
        }
    }
    groups.len()
}

/// Best-effort kill of a process and its descendants with the system `taskkill`. It stays a
/// child process: walking and killing a tree through the Windows API is a larger change than this
/// rare path (shutdown, timeouts) is worth. Windows only; child cleanup there is best-effort (no job objects).
#[cfg(windows)]
pub(crate) fn kill_process_tree_windows(pid: u32) {
    let _ = command("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// True if a process with this PID currently exists (Unix `kill(pid, 0)`, Windows `OpenProcess`). On other
/// platforms a PID is assumed alive unless it is `0`.
pub fn pid_is_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        let Ok(raw) = libc::pid_t::try_from(pid) else {
            return false;
        };
        // SAFETY: signal 0 performs only the existence/permission check.
        if unsafe { libc::kill(raw, 0) } == 0 {
            return true;
        }
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_INVALID_PARAMETER};
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        /// `STILL_ACTIVE`: the exit code of a process that has not exited.
        const STILL_ACTIVE: u32 = 259;
        // SAFETY: plain Win32 calls; the handle is closed before returning.
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                // An invalid PID means no such process; anything else (e.g. access denied)
                // is the safe answer for a run lock: assume alive.
                return GetLastError() != ERROR_INVALID_PARAMETER;
            }
            let mut code = 0u32;
            let ok = GetExitCodeProcess(handle, &mut code);
            CloseHandle(handle);
            ok == 0 || code == STILL_ACTIVE
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        true
    }
}

/// Unregisters a child process group when the owning call returns (including on early error).
struct ChildRegistration(u32);

impl Drop for ChildRegistration {
    fn drop(&mut self) {
        live_groups().remove(&self.0);
    }
}

/// Spawn `cmd` and register its process group atomically with respect to shutdown.
fn spawn_registered(cmd: &mut Command) -> std::io::Result<(Child, ChildRegistration)> {
    let mut groups = live_groups();
    if shutdown_requested() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Interrupted,
            "PRISM is shutting down; refusing to spawn a new child process",
        ));
    }
    // ETXTBSY: another thread forked while a freshly written script was still open for writing.
    // The condition clears as soon as that fork execs, so retry briefly instead of failing.
    let mut attempts = 0;
    let child = loop {
        match cmd.spawn() {
            Ok(child) => break child,
            Err(err) if err.raw_os_error() == Some(26) && attempts < 10 => {
                attempts += 1;
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(err) => return Err(err),
        }
    };
    let pid = child.id();
    groups.insert(pid);
    Ok((child, ChildRegistration(pid)))
}

/// Execute `cmd` in its own process group (on Unix) with an optional wall-clock `timeout` and an
/// optional `stdin_payload` written to the child's stdin (which is then closed).
///
/// Crucially, when the direct child exits OR times out, any surviving descendant processes
/// in its process group (e.g., an orphaned `vite preview` or background server holding
/// stdout/stderr pipes open) are terminated cleanly so PRISM never deadlocks waiting for
/// pipe EOF and never leaks orphan background processes.
///
/// The child's process group is registered for [`terminate_all_children`] while it runs, and the
/// wait loop honours [`request_shutdown`]: the group is killed and the call returns promptly with
/// `interrupted = true`.
pub fn run_command_isolated(
    cmd: &mut Command,
    timeout: Option<Duration>,
    stdin_payload: Option<&[u8]>,
) -> std::io::Result<IsolatedCommandOutput> {
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    hide_console(cmd);

    cmd.stdin(if stdin_payload.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let (mut child, _registration) = spawn_registered(cmd)?;
    #[cfg(any(unix, windows))]
    let pid = child.id();

    // Feed stdin from its own thread so a child that writes a lot before reading cannot deadlock us.
    let stdin_thread = match (child.stdin.take(), stdin_payload) {
        (Some(mut pipe), Some(payload)) => {
            let payload = payload.to_vec();
            Some(std::thread::spawn(move || {
                let _ = pipe.write_all(&payload);
                // Dropping the pipe closes it so the child sees EOF.
            }))
        }
        _ => None,
    };

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();

    let stdout_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stdout_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });

    let start = Instant::now();
    let mut poll_ms = 5u64;
    let (status, timed_out, interrupted) = loop {
        match child.try_wait()? {
            Some(exit_status) => {
                // Reap any lingering grandchildren in this process group that could
                // otherwise hold stdout/stderr pipes open forever or leak ports.
                #[cfg(unix)]
                reap_process_group_if_alive(pid);
                break (Some(exit_status), false, false);
            }
            None => {
                let shutting_down = shutdown_requested();
                let over_time = timeout
                    .map(|limit| start.elapsed() >= limit)
                    .unwrap_or(false);
                if shutting_down || over_time {
                    #[cfg(unix)]
                    terminate_process_group(pid);
                    #[cfg(windows)]
                    kill_process_tree_windows(pid);
                    let _ = child.kill();
                    let _ = child.wait();
                    break (None, over_time && !shutting_down, shutting_down);
                }
                std::thread::sleep(Duration::from_millis(poll_ms));
                poll_ms = (poll_ms * 2).min(50);
            }
        }
    };

    if let Some(handle) = stdin_thread {
        let _ = handle.join();
    }
    let stdout_bytes = stdout_thread.join().unwrap_or_default();
    let stderr_bytes = stderr_thread.join().unwrap_or_default();

    Ok(IsolatedCommandOutput {
        status,
        stdout: String::from_utf8_lossy(&stdout_bytes).into_owned(),
        stderr: String::from_utf8_lossy(&stderr_bytes).into_owned(),
        timed_out,
        interrupted,
    })
}

#[cfg(unix)]
fn pgid_is_alive(pgid: u32) -> bool {
    let Ok(raw) = libc::pid_t::try_from(pgid) else {
        return false;
    };
    // SAFETY: signal 0 to a negative PID only checks whether the process group exists.
    if unsafe { libc::kill(-raw, 0) } == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(unix)]
fn send_signal_to_pgid(pgid: u32, signal: libc::c_int) {
    // Never signal group 0/1: `kill(-0)` would hit PRISM's own group and `kill(-1)` everything.
    let Ok(raw) = libc::pid_t::try_from(pgid) else {
        return;
    };
    if raw <= 1 {
        return;
    }
    // SAFETY: plain signal delivery to a process group PRISM created itself.
    unsafe {
        libc::kill(-raw, signal);
    }
}

#[cfg(unix)]
fn reap_process_group_if_alive(pgid: u32) {
    if !pgid_is_alive(pgid) {
        return;
    }
    send_signal_to_pgid(pgid, libc::SIGTERM);
    for _ in 0..6 {
        std::thread::sleep(Duration::from_millis(25));
        if !pgid_is_alive(pgid) {
            return;
        }
    }
    send_signal_to_pgid(pgid, libc::SIGKILL);
}

#[cfg(unix)]
fn terminate_process_group(pgid: u32) {
    send_signal_to_pgid(pgid, libc::SIGTERM);
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(25));
        if !pgid_is_alive(pgid) {
            return;
        }
    }
    send_signal_to_pgid(pgid, libc::SIGKILL);
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn reaps_leaked_grandchild_holding_stdout_pipe_without_deadlocking() {
        let start = Instant::now();
        let mut cmd = Command::new("sh");
        cmd.args([
            "-c",
            // Spawn a background grandchild inheriting stdout, print a line, and exit immediately.
            // Plain `Command::output()` would deadlock for 60s waiting on pipe EOF.
            "(sleep 60) & echo grandchild-pid=$!; exit 0",
        ]);

        let out = run_command_isolated(&mut cmd, Some(Duration::from_secs(10)), None)
            .expect("isolated command runs");
        let elapsed = start.elapsed();

        assert!(out.success(), "expected exit 0, got: {out:?}");
        assert!(
            out.stdout.contains("grandchild-pid="),
            "expected captured stdout, got: {}",
            out.stdout
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "command deadlocked on leaked grandchild pipe (elapsed={elapsed:?})"
        );
    }

    #[test]
    fn enforces_timeout_and_cleans_up_process_group() {
        let start = Instant::now();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 30"]);

        let out = run_command_isolated(&mut cmd, Some(Duration::from_millis(250)), None)
            .expect("timed-out command returns cleanly");
        let elapsed = start.elapsed();

        assert!(out.timed_out, "expected timed_out=true");
        assert!(!out.success());
        assert!(
            elapsed < Duration::from_secs(3),
            "timeout took too long to terminate process group: {elapsed:?}"
        );
    }

    #[test]
    fn feeds_stdin_payload_larger_than_a_pipe_buffer_and_closes_it() {
        let payload = vec![b'x'; 300_000];
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "wc -c"]);
        let out = run_command_isolated(&mut cmd, Some(Duration::from_secs(10)), Some(&payload))
            .expect("command with stdin runs");
        assert!(out.success(), "expected exit 0, got: {out:?}");
        assert_eq!(out.stdout.trim(), "300000");
    }

    #[test]
    fn registers_child_group_while_running_and_unregisters_on_reap() {
        let marker = format!("prism-registry-probe-{}", std::process::id());
        let script = format!("sleep 0.4; echo {marker}");
        let handle = std::thread::spawn(move || {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", &script]);
            run_command_isolated(&mut cmd, Some(Duration::from_secs(10)), None).unwrap()
        });
        let mut seen_live = false;
        for _ in 0..40 {
            if live_child_count() > 0 {
                seen_live = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(seen_live, "running child must be registered");
        let out = handle.join().unwrap();
        assert!(out.success());
        assert!(pid_is_alive(std::process::id()));
        assert!(!pid_is_alive(0));
    }
}
