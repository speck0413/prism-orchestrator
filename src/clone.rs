//! Starting from a GitHub (or any git) repository: validate the address, clone it with the
//! system `git`, and list the signed-in person's repositories through the `gh` command line tool.
//!
//! PRISM never asks for, reads or stores a password or token. The clone runs with
//! `GIT_TERMINAL_PROMPT=0` so git can never wait for one; credentials come from the person's own
//! git or `gh` configuration, and a refusal is reported as "sign in first".
//!
//! Every child process is started through [`crate::process_util::command`].

use crate::process_util::{command, run_command_isolated};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

/// Environment variable that lets `file://` addresses and local paths through
/// [`validate_repo_url`]. Off unless set to `1`; the desktop UAT sets it so a clone can be tested
/// without network access.
pub const ALLOW_LOCAL_ENV: &str = "PRISM_ALLOW_LOCAL_CLONE";

/// Environment variable naming the `gh` program to run (default `gh`); for tests.
pub const GH_BIN_ENV: &str = "PRISM_GH_BIN";

/// Whether local paths and `file://` addresses are accepted (see [`ALLOW_LOCAL_ENV`]).
pub fn local_clones_allowed() -> bool {
    std::env::var(ALLOW_LOCAL_ENV).is_ok_and(|v| v.trim() == "1")
}

/// A repository address that passed [`validate_repo_url`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoUrl {
    /// What the person sees: `owner/repo` when the address has both, else the repository name.
    pub display_name: String,
    /// The repository name alone, a safe default for the folder to clone into.
    pub folder_name: String,
    /// The address exactly as given.
    pub url: String,
}

fn bad_url(message: &str) -> CloneError {
    CloneError::new(CloneErrorKind::InvalidUrl, message)
}

fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('-')
        && !host.starts_with('.')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

fn valid_user(user: &str) -> bool {
    !user.is_empty()
        && user
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

/// The pieces of a repository path (`owner/repo(.git)`): at least one segment, none empty, `.` or `..`.
fn path_names(path: &str) -> Result<(String, String), CloneError> {
    let trimmed = path.trim_matches('/');
    let segments: Vec<&str> = trimmed.split('/').collect();
    if trimmed.is_empty()
        || segments
            .iter()
            .any(|s| s.is_empty() || *s == "." || *s == "..")
    {
        return Err(bad_url(
            "That address does not name a repository. It should end in owner/repository.",
        ));
    }
    let repo = segments[segments.len() - 1].trim_end_matches(".git");
    if repo.is_empty() {
        return Err(bad_url(
            "That address does not name a repository. It should end in owner/repository.",
        ));
    }
    let display = if segments.len() >= 2 {
        format!("{}/{}", segments[segments.len() - 2], repo)
    } else {
        repo.to_string()
    };
    Ok((display, repo.to_string()))
}

/// A folder name that is safe on every system, from a repository name.
pub fn safe_folder_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '.' || c == '-').to_string();
    if cleaned.is_empty() {
        "project".to_string()
    } else {
        cleaned
    }
}

fn is_local_path(url: &str) -> bool {
    url.starts_with('/')
        || url.starts_with("./")
        || url.starts_with("../")
        || url.starts_with("~/")
        || url.starts_with(".\\")
        || url.starts_with("..\\")
        || (url.len() >= 3
            && url.as_bytes()[0].is_ascii_alphabetic()
            && url.as_bytes()[1] == b':'
            && (url.as_bytes()[2] == b'\\' || url.as_bytes()[2] == b'/'))
}

/// Check a repository address using the process-wide setting for local paths
/// ([`local_clones_allowed`]).
pub fn validate_repo_url(url: &str) -> Result<RepoUrl, CloneError> {
    validate_repo_url_with(url, local_clones_allowed())
}

/// Check a repository address. Accepted: `https://host/owner/repo(.git)`,
/// `git@host:owner/repo(.git)` and `ssh://[user@]host[:port]/owner/repo(.git)`; with
/// `allow_local` also `file://` addresses and plain local paths. Refused: anything starting with
/// `-` (it would be read as a git option), `ext::`, `fd::` and every other transport, passwords
/// inside the address, and whitespace or control characters.
pub fn validate_repo_url_with(url: &str, allow_local: bool) -> Result<RepoUrl, CloneError> {
    if url.is_empty() {
        return Err(bad_url("Enter the repository address."));
    }
    if url.starts_with('-') {
        return Err(bad_url("That does not look like a repository address."));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(bad_url(
            "The address has spaces or line breaks in it. Paste just the address.",
        ));
    }
    let lower = url.to_ascii_lowercase();
    if lower.contains("::") {
        return Err(bad_url(
            "That kind of address is not allowed. Use an https:// or git@ address.",
        ));
    }
    let done = |display: String, folder: String| {
        Ok(RepoUrl {
            display_name: display,
            folder_name: safe_folder_name(&folder),
            url: url.to_string(),
        })
    };

    if let Some(rest) = lower
        .strip_prefix("https://")
        .map(|_| &url["https://".len()..])
    {
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        if authority.contains('@') {
            return Err(bad_url(
                "Do not put a user name or password in the address. PRISM uses the sign-in your git or GitHub setup already has.",
            ));
        }
        let (host, port) = match authority.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        };
        if !valid_host(host)
            || port.is_some_and(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()))
        {
            return Err(bad_url("The address has no valid host name."));
        }
        let (display, folder) = path_names(path.split(['?', '#']).next().unwrap_or(""))?;
        return done(display, folder);
    }
    if let Some(rest) = lower.strip_prefix("ssh://").map(|_| &url["ssh://".len()..]) {
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let (user, hostport) = match authority.rsplit_once('@') {
            Some((u, h)) => (Some(u), h),
            None => (None, authority),
        };
        if user.is_some_and(|u| !valid_user(u)) {
            return Err(bad_url("The address has an invalid user name."));
        }
        let (host, port) = match hostport.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (hostport, None),
        };
        if !valid_host(host)
            || port.is_some_and(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()))
        {
            return Err(bad_url("The address has no valid host name."));
        }
        let (display, folder) = path_names(path)?;
        return done(display, folder);
    }
    if lower.starts_with("file://") {
        if !allow_local {
            return Err(bad_url(
                "Local addresses are not allowed. Use an https:// or git@ address.",
            ));
        }
        let (display, folder) = path_names(&url["file://".len()..])?;
        return done(display, folder);
    }
    if url.contains("://") {
        return Err(bad_url(
            "That kind of address is not allowed. Use an https:// or git@ address.",
        ));
    }
    if is_local_path(url) {
        if !allow_local {
            return Err(bad_url(
                "Local paths are not allowed here. Use an https:// or git@ address, or import the folder instead.",
            ));
        }
        let (display, folder) = path_names(&url.replace('\\', "/"))?;
        return done(display, folder);
    }
    // scp-like: user@host:owner/repo(.git)
    if let Some((front, path)) = url.split_once(':') {
        if let Some((user, host)) = front.split_once('@') {
            if valid_user(user) && valid_host(host) {
                let (display, folder) = path_names(path)?;
                return done(display, folder);
            }
        }
    }
    Err(bad_url(
        "That does not look like a repository address. Try https://github.com/owner/repository.",
    ))
}

/// Why a clone (or a check before it) did not finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloneErrorKind {
    InvalidUrl,
    AuthFailed,
    NotFound,
    Network,
    DestinationNotEmpty,
    Cancelled,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloneError {
    pub kind: CloneErrorKind,
    pub message: String,
}

impl CloneError {
    pub fn new(kind: CloneErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for CloneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CloneError {}

/// One step of a running clone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloneProgress {
    /// `Receiving objects`, `Resolving deltas`, ... or `Starting`/`Done`.
    pub phase: String,
    /// 0 to 100 when git reported a percentage.
    pub percent: Option<u8>,
}

/// A flag a caller sets to stop a clone.
#[derive(Debug, Clone, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Parse one stderr progress line from `git clone --progress`, for example
/// `remote: Counting objects:  50% (5/10)` or `Receiving objects:  45% (45/100), 1.2 MiB | 2 MiB/s`.
pub fn parse_progress(line: &str) -> Option<CloneProgress> {
    let line = line.trim().trim_start_matches("remote:").trim();
    for phase in [
        "Counting objects",
        "Compressing objects",
        "Receiving objects",
        "Resolving deltas",
        "Updating files",
    ] {
        if let Some(rest) = line.strip_prefix(phase) {
            let rest = rest.trim_start_matches(':').trim_start();
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !digits.is_empty() && rest[digits.len()..].starts_with('%') {
                return Some(CloneProgress {
                    phase: phase.to_string(),
                    percent: digits.parse::<u32>().ok().map(|n| n.min(100) as u8),
                });
            }
        }
    }
    None
}

/// Turn git's last words into one of the plain error kinds.
fn classify_failure(stderr: &str) -> CloneError {
    let s = stderr.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| s.contains(n));
    if has(&[
        "repository not found",
        "does not exist",
        "does not appear to be a git repository",
        "returned error: 404",
        "not found",
    ]) && !has(&["authentication failed", "could not read username"])
    {
        return CloneError::new(
            CloneErrorKind::NotFound,
            "That repository was not found. Check the address, and that you can see it on GitHub.",
        );
    }
    if has(&[
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "permission denied",
        "publickey",
        "returned error: 403",
        "returned error: 401",
        "repository not found",
    ]) {
        return CloneError::new(
            CloneErrorKind::AuthFailed,
            "Sign in to GitHub first: run `gh auth login`, or set up git credentials.",
        );
    }
    if has(&[
        "could not resolve host",
        "unable to access",
        "connection timed out",
        "connection refused",
        "network is unreachable",
        "failed to connect",
        "operation timed out",
        "tls",
        "early eof",
        "remote end hung up",
        "temporary failure in name resolution",
    ]) {
        return CloneError::new(
            CloneErrorKind::Network,
            "Could not reach the server. Check your internet connection and try again.",
        );
    }
    let last = stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("git could not copy the repository");
    CloneError::new(
        CloneErrorKind::Other,
        format!("The copy did not finish: {}", last.trim()),
    )
}

fn is_empty_dir(path: &Path) -> bool {
    std::fs::read_dir(path).is_ok_and(|mut d| d.next().is_none())
}

fn clear_dir_contents(path: &Path) {
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() && !entry.file_type().map(|t| t.is_symlink()).unwrap_or(false) {
                let _ = std::fs::remove_dir_all(&p);
            } else {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

/// Copy `repo` into `dest` with `git clone --progress`, calling `progress` as git reports.
///
/// `dest` must not exist or must be an empty folder. The address is checked by
/// [`validate_repo_url`] first, and a refused address never starts git. The clone never prompts
/// for a password. When `cancel` is set the git process is killed through its handle and
/// whatever this call created at `dest` is removed. On a failure the partial copy is removed too.
pub fn clone_repo(
    url: &str,
    dest: &Path,
    progress: &mut dyn FnMut(CloneProgress),
    cancel: &CancelFlag,
) -> Result<PathBuf, CloneError> {
    clone_repo_with(url, dest, local_clones_allowed(), progress, cancel)
}

/// [`clone_repo`] with options (the window's "Copy only what is needed").
pub fn clone_repo_partial_aware(
    url: &str,
    dest: &Path,
    options: CloneOptions,
    progress: &mut dyn FnMut(CloneProgress),
    cancel: &CancelFlag,
) -> Result<PathBuf, CloneError> {
    clone_repo_options(url, dest, local_clones_allowed(), options, progress, cancel)
}

/// What a copy is asked to do beyond the plain `git clone`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CloneOptions {
    /// "Copy only what is needed": the history and the list of files now, the files themselves
    /// later (`--filter=blob:none --sparse`). History is never cut (no `--depth`).
    pub partial: bool,
}

/// [`clone_repo`] with the local-path setting given explicitly.
pub fn clone_repo_with(
    url: &str,
    dest: &Path,
    allow_local: bool,
    progress: &mut dyn FnMut(CloneProgress),
    cancel: &CancelFlag,
) -> Result<PathBuf, CloneError> {
    clone_repo_options(
        url,
        dest,
        allow_local,
        CloneOptions::default(),
        progress,
        cancel,
    )
}

/// [`clone_repo_with`] with options.
pub fn clone_repo_options(
    url: &str,
    dest: &Path,
    allow_local: bool,
    options: CloneOptions,
    progress: &mut dyn FnMut(CloneProgress),
    cancel: &CancelFlag,
) -> Result<PathBuf, CloneError> {
    let repo = validate_repo_url_with(url, allow_local)?;
    // A destination that starts with `-` would be read as an option to git; the path is also
    // passed after `--`, but refuse it outright.
    if dest.to_string_lossy().starts_with('-') {
        return Err(bad_url("That destination folder name is not allowed."));
    }
    let pre_existing = dest.exists();
    if pre_existing {
        if !dest.is_dir() || !is_empty_dir(dest) {
            return Err(CloneError::new(
                CloneErrorKind::DestinationNotEmpty,
                format!(
                    "{} already exists and has files in it. Choose another folder name.",
                    dest.display()
                ),
            ));
        }
    } else if let Some(parent) = dest.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| {
            CloneError::new(
                CloneErrorKind::Other,
                format!("Could not create {}: {e}", parent.display()),
            )
        })?;
    }
    let cleanup = |dest: &Path| {
        if pre_existing {
            clear_dir_contents(dest);
        } else {
            let _ = std::fs::remove_dir_all(dest);
        }
    };

    progress(CloneProgress {
        phase: "Starting".into(),
        percent: None,
    });
    let mut cmd = command("git");
    cmd.args(["clone", "--progress"]);
    if options.partial {
        cmd.args(["--filter=blob:none", "--sparse"]);
    }
    cmd.arg("--")
        .arg(&repo.url)
        .arg(dest)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("GIT_SSH_COMMAND", ssh_command())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            CloneError::new(
                CloneErrorKind::Other,
                "Git is not installed. Install git, then try again.",
            )
        } else {
            CloneError::new(CloneErrorKind::Other, format!("Could not start git: {e}"))
        }
    })?;
    // On Windows the clone and the helpers it starts (git-remote-https) share a job object that
    // ends them all when it closes; it lives until this function returns.
    #[cfg(windows)]
    let job = win_job::KillOnClose::containing(&child);
    let mut stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel::<String>();
    let reader = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut line = Vec::new();
        if let Some(pipe) = stderr.as_mut() {
            loop {
                match pipe.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        for &b in &buf[..n] {
                            // git redraws its progress with carriage returns.
                            if b == b'\r' || b == b'\n' {
                                if !line.is_empty() {
                                    let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
                                    line.clear();
                                }
                            } else {
                                line.push(b);
                            }
                        }
                    }
                }
            }
        }
        if !line.is_empty() {
            let _ = tx.send(String::from_utf8_lossy(&line).into_owned());
        }
    });

    let mut tail: Vec<String> = Vec::new();
    let mut last: Option<(String, Option<u8>)> = None;
    let mut cancelled = false;
    let status = loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => {
                if let Some(p) = parse_progress(&line) {
                    let key = (p.phase.clone(), p.percent);
                    if last.as_ref() != Some(&key) {
                        last = Some(key);
                        progress(p);
                    }
                } else {
                    tail.push(line);
                    if tail.len() > 40 {
                        tail.remove(0);
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout | mpsc::RecvTimeoutError::Disconnected) => {}
        }
        if cancel.is_cancelled() || crate::process_util::shutdown_requested() {
            cancelled = true;
            kill_clone(&mut child);
            #[cfg(windows)]
            job.kill_all();
            break child.wait().ok();
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(_) => break None,
        }
    };
    let _ = reader.join();
    // Lines that arrived between the last poll and the pipe closing.
    while let Ok(line) = rx.try_recv() {
        if parse_progress(&line).is_none() {
            tail.push(line);
        }
    }

    if cancelled {
        cleanup(dest);
        return Err(CloneError::new(
            CloneErrorKind::Cancelled,
            "The copy was cancelled.",
        ));
    }
    if status.is_some_and(|s| s.success()) {
        progress(CloneProgress {
            phase: "Done".into(),
            percent: Some(100),
        });
        return Ok(dest.to_path_buf());
    }
    cleanup(dest);
    Err(classify_failure(&tail.join("\n")))
}

/// ssh must never ask a question in a window with no terminal.
fn ssh_command() -> String {
    std::env::var("GIT_SSH_COMMAND").unwrap_or_else(|_| "ssh -o BatchMode=yes".to_string())
}

/// Stop the clone: the git process by its handle, and on Unix the group it leads, so the
/// transport helpers it started stop with it.
fn kill_clone(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        if let Ok(pid) = libc::pid_t::try_from(child.id()) {
            // SAFETY: signals the process group this call created for the child (its pid).
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
    }
    let _ = child.kill();
}

/// A Windows job object that kills every process in it when closed.
#[cfg(windows)]
mod win_job {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    pub struct KillOnClose(HANDLE);

    impl KillOnClose {
        /// A job holding `child`. When the job cannot be made the result still works: closing it
        /// does nothing and the caller's own `child.kill()` is what stops the clone.
        pub fn containing(child: &std::process::Child) -> Self {
            // SAFETY: plain Win32 calls on handles created here and the child's own handle,
            // which `child` keeps open for as long as it lives.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    return Self(std::ptr::null_mut());
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let set = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    std::ptr::addr_of!(info).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if set == 0 || AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) == 0 {
                    CloseHandle(job);
                    return Self(std::ptr::null_mut());
                }
                Self(job)
            }
        }

        /// End every process in the job now.
        pub fn kill_all(&self) {
            if !self.0.is_null() {
                // SAFETY: the handle is the job this value owns.
                unsafe {
                    TerminateJobObject(self.0, 1);
                }
            }
        }
    }

    impl Drop for KillOnClose {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: closes the handle this value owns, once; the kill-on-close limit then
                // ends anything still in the job.
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }
}

// ---- GitHub repository listing through the `gh` command line tool ----

/// Whether the `gh` tool is installed and signed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GhStatus {
    pub installed: bool,
    pub signed_in: bool,
}

/// One repository from `gh repo list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GhRepo {
    pub name: String,
    pub name_with_owner: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub is_private: bool,
    #[serde(default)]
    pub updated_at: Option<String>,
    pub url: String,
    /// Size in kilobytes, as GitHub reports it (the window ticks "copy only what is needed" above 500 MB).
    #[serde(default)]
    pub disk_usage: Option<u64>,
}

fn gh_program() -> String {
    std::env::var(GH_BIN_ENV).unwrap_or_else(|_| "gh".to_string())
}

/// Is `gh` installed, and is anyone signed in? Only the exit code of `gh auth status` is read;
/// its output (which may name accounts) is dropped unread.
pub fn gh_status() -> GhStatus {
    gh_status_with(&gh_program())
}

pub fn gh_status_with(program: &str) -> GhStatus {
    let mut cmd = command(program);
    cmd.args(["auth", "status"]);
    match run_command_isolated(&mut cmd, Some(Duration::from_secs(10)), None) {
        Ok(out) => GhStatus {
            installed: true,
            signed_in: out.success(),
        },
        Err(_) => GhStatus {
            installed: false,
            signed_in: false,
        },
    }
}

/// The signed-in person's repositories (up to 100, newest first), optionally narrowed to those
/// whose name or description contains `query`.
pub fn list_github_repos(query: Option<&str>) -> Result<Vec<GhRepo>, String> {
    list_github_repos_with(&gh_program(), query)
}

pub fn list_github_repos_with(program: &str, query: Option<&str>) -> Result<Vec<GhRepo>, String> {
    let mut cmd = command(program);
    cmd.args([
        "repo",
        "list",
        "--json",
        "name,nameWithOwner,description,isPrivate,updatedAt,url,diskUsage",
        "--limit",
        "100",
    ]);
    let out = run_command_isolated(&mut cmd, Some(Duration::from_secs(30)), None)
        .map_err(|_| "The GitHub tool (gh) is not installed.".to_string())?;
    if out.timed_out {
        return Err("GitHub took too long to answer. Try again.".into());
    }
    if !out.success() {
        return Err(
            "Could not list your repositories. Run `gh auth login`, then try again.".into(),
        );
    }
    let mut repos: Vec<GhRepo> = serde_json::from_str(&out.stdout)
        .map_err(|_| "GitHub answered in a form PRISM does not understand.".to_string())?;
    // gh only accepts https/ssh-style addresses PRISM will clone; drop anything else.
    repos.retain(|r| validate_repo_url_with(&r.url, false).is_ok());
    if let Some(q) = query
        .map(|q| q.trim().to_lowercase())
        .filter(|q| !q.is_empty())
    {
        repos.retain(|r| {
            r.name_with_owner.to_lowercase().contains(&q)
                || r.description
                    .as_deref()
                    .is_some_and(|d| d.to_lowercase().contains(&q))
        });
    }
    Ok(repos)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(url: &str) -> RepoUrl {
        validate_repo_url_with(url, false).unwrap_or_else(|e| panic!("{url}: {e}"))
    }
    fn refused(url: &str, allow_local: bool) -> CloneError {
        match validate_repo_url_with(url, allow_local) {
            Ok(_) => panic!("{url:?} should be refused"),
            Err(e) => e,
        }
    }

    #[test]
    fn good_addresses_are_accepted() {
        let r = ok("https://github.com/speck0413/prism-orchestrator");
        assert_eq!(r.display_name, "speck0413/prism-orchestrator");
        assert_eq!(r.folder_name, "prism-orchestrator");
        assert_eq!(ok("https://github.com/o/r.git").folder_name, "r");
        assert_eq!(
            ok("https://gitlab.com/group/sub/repo.git").display_name,
            "sub/repo"
        );
        assert_eq!(ok("git@github.com:o/r.git").display_name, "o/r");
        assert_eq!(ok("ssh://git@host.example:2222/o/r").folder_name, "r");
        assert_eq!(ok("ssh://host.example/o/r.git").folder_name, "r");
    }

    #[test]
    fn dangerous_or_odd_addresses_are_refused() {
        for bad in [
            "-uhttp://example.com/o/r",
            "--upload-pack=touch /tmp/x",
            "ext::sh -c touch% /tmp/x",
            "ext::sh",
            "fd::17/foo",
            "https://github.com/o/r with space",
            "https://github.com/o/r\n",
            "https://github.com/o/r\nhttps://x.y/z",
            "https://github.com/o/r\u{7}",
            "https://user:token@github.com/o/r",
            "http://github.com/o/r",
            "git://github.com/o/r",
            "ftp://github.com/o/r",
            "javascript:alert(1)",
            "https://github.com",
            "https://github.com/",
            "https://-bad.example/o/r",
            "git@-oProxyCommand=x:o/r",
            "ssh://-oProxyCommand=x/o/r",
            "ssh://host/../r",
            "",
            "just words",
            "file:///tmp/repo.git",
            "/tmp/repo.git",
            "./repo",
        ] {
            let e = refused(bad, false);
            assert_eq!(e.kind, CloneErrorKind::InvalidUrl, "{bad:?}");
        }
    }

    #[test]
    fn local_paths_need_the_flag() {
        assert!(validate_repo_url_with("/tmp/x/repo.git", true).is_ok());
        assert!(validate_repo_url_with("file:///tmp/x/repo.git", true).is_ok());
        assert_eq!(
            validate_repo_url_with("/tmp/x/repo.git", true)
                .unwrap()
                .folder_name,
            "repo"
        );
        // The flag never lets option injection or odd transports through.
        refused("-u/tmp/x", true);
        refused("ext::sh -c x", true);
    }

    #[test]
    fn folder_names_are_made_safe() {
        assert_eq!(safe_folder_name("a b/c"), "a-b-c");
        assert_eq!(safe_folder_name(".."), "project");
        assert_eq!(safe_folder_name("-x"), "x");
    }

    #[test]
    fn progress_lines_are_parsed() {
        let p = parse_progress("Receiving objects:  45% (45/100), 1.2 MiB | 2 MiB/s").unwrap();
        assert_eq!(
            (p.phase.as_str(), p.percent),
            ("Receiving objects", Some(45))
        );
        let p = parse_progress("remote: Counting objects: 100% (10/10), done.").unwrap();
        assert_eq!(p.phase, "Counting objects");
        assert!(parse_progress("Cloning into 'x'...").is_none());
    }

    #[test]
    fn failures_are_classified() {
        let kind = |s: &str| classify_failure(s).kind;
        assert_eq!(
            kind("fatal: could not read Username for 'https://github.com': terminal prompts disabled"),
            CloneErrorKind::AuthFailed
        );
        assert_eq!(
            kind("git@github.com: Permission denied (publickey)."),
            CloneErrorKind::AuthFailed
        );
        assert_eq!(
            kind("remote: Repository not found.\nfatal: repository 'https://github.com/o/r/' not found"),
            CloneErrorKind::NotFound
        );
        assert_eq!(
            kind("fatal: unable to access 'https://x/': Could not resolve host: x"),
            CloneErrorKind::Network
        );
        assert_eq!(kind("fatal: something odd"), CloneErrorKind::Other);
    }
}
