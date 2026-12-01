//! Provisioning an agent registers: `setup_commands_add` on an `advance` signal.
//!
//! A slice that adds a script which downloads gitignored runtimes or models its tests need
//! passes its own gate, but every other worktree fails until the plan's `setup_commands` run it.
//! PRISM validates each entry (a deterministic check, no judgement about the script itself) and
//! appends the accepted ones to the plan's `setup_commands` when the ticket merges. The wording
//! of the reasons lives in `.prism/prompts/reasons/setup-command-rejected.md`.

use std::path::{Component, Path, PathBuf};
use std::process::Command;

/// Longest accepted entry, in characters.
const MAX_LEN: usize = 500;

/// System package managers: running one is installing system software, not provisioning.
const SYSTEM_PACKAGE_MANAGERS: &[&str] = &[
    "apt", "apt-get", "aptitude", "dpkg", "yum", "dnf", "rpm", "zypper", "pacman", "apk", "brew",
    "port", "snap", "flatpak", "choco", "winget", "scoop", "nix-env",
];

/// One accepted or rejected entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejected {
    pub command: String,
    /// Key of the reason in `reasons/setup-command-rejected.md`.
    pub reason: &'static str,
}

/// Words of a shell command with quotes removed (a deterministic split, not a shell parser).
fn words(command: &str) -> Vec<String> {
    command
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')' | '<' | '>'))
        .map(|w| {
            w.trim_matches(|c| matches!(c, '"' | '\'' | '`'))
                .to_string()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

fn inside(path: &Path, roots: &[&Path]) -> bool {
    let mut normal = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                if !normal.pop() {
                    return false;
                }
            }
            Component::CurDir => {}
            other => normal.push(other.as_os_str()),
        }
    }
    roots.iter().any(|r| normal.starts_with(r))
}

fn git_ignored(worktree: &Path, rel: &str) -> bool {
    Command::new("git")
        .args(["check-ignore", "-q", "--", rel])
        .current_dir(worktree)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Check one entry. `worktree` is the ticket's checkout (its diff and the repo are both there);
/// `workspace_root` the main repository. Returns the reason key when the entry is refused.
pub fn validate(entry: &str, worktree: &Path, workspace_root: &Path) -> Result<(), &'static str> {
    let command = crate::cmdspec::command_of(entry).trim();
    if command.is_empty() {
        return Err("empty");
    }
    if command.contains('\n') || command.contains('\r') {
        return Err("multiline");
    }
    if command.chars().count() > MAX_LEN {
        return Err("too_long");
    }
    let words = words(command);
    if words
        .iter()
        .any(|w| matches!(w.as_str(), "sudo" | "doas" | "su" | "pkexec"))
    {
        return Err("sudo");
    }
    let tool = |w: &str| w.rsplit('/').next().unwrap_or(w).to_string();
    for (i, w) in words.iter().enumerate() {
        let name = tool(w);
        if SYSTEM_PACKAGE_MANAGERS.contains(&name.as_str()) {
            return Err("system_package");
        }
        let global = |flags: &[&str]| words.iter().any(|x| flags.contains(&x.as_str()));
        if matches!(
            name.as_str(),
            "npm" | "pnpm" | "yarn" | "pip" | "pip3" | "gem" | "cargo"
        ) && words.get(i + 1..).is_some_and(|rest| {
            rest.iter()
                .any(|x| matches!(x.as_str(), "install" | "i" | "add"))
        }) && global(&["-g", "--global", "--system", "--root", "global"])
        {
            return Err("system_package");
        }
    }
    // Downloading a script and piping it into a shell.
    let lowered = command.to_ascii_lowercase();
    if (lowered.contains("curl ") || lowered.contains("wget "))
        && ["| sh", "| bash", "|sh", "|bash", "| zsh", "| sudo"]
            .iter()
            .any(|p| lowered.contains(p))
    {
        return Err("pipe_to_shell");
    }
    let roots = [worktree, workspace_root];
    let mut referenced_file = false;
    for w in &words {
        let path_text = w.split_once('=').map(|(_, v)| v).unwrap_or(w);
        if path_text == "/dev/null" {
            continue;
        }
        let path = Path::new(path_text);
        if path_text.starts_with('~') {
            return Err("absolute_path");
        }
        if path.is_absolute() {
            if !inside(path, &roots) {
                return Err("absolute_path");
            }
            if path.is_file() {
                referenced_file = true;
            }
            continue;
        }
        if path.components().any(|c| c == Component::ParentDir) {
            let joined = worktree.join(path);
            if !inside(&joined, &roots) {
                return Err("parent_path");
            }
        }
        let on_disk = worktree.join(path);
        if on_disk.is_file() {
            if git_ignored(worktree, path_text) {
                return Err("ignored_file");
            }
            referenced_file = true;
        }
    }
    if !referenced_file {
        return Err("no_file");
    }
    Ok(())
}

/// Split `entries` into the accepted ones (trimmed, deduplicated) and the rejected ones.
pub fn partition(
    entries: &[String],
    worktree: &Path,
    workspace_root: &Path,
) -> (Vec<String>, Vec<Rejected>) {
    let mut accepted: Vec<String> = Vec::new();
    let mut rejected = Vec::new();
    for entry in entries {
        let entry = entry.trim().to_string();
        match validate(&entry, worktree, workspace_root) {
            Ok(()) => {
                if !accepted.contains(&entry) {
                    accepted.push(entry);
                }
            }
            Err(reason) => rejected.push(Rejected {
                command: entry,
                reason,
            }),
        }
    }
    (accepted, rejected)
}
