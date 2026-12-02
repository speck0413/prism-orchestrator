use crate::config::PrismConfig;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use thiserror::Error;

/// Relative path under the workspace root for launch configuration.
pub const LAUNCH_CONFIG_REL_PATH: &str = ".prism/launch.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchMode {
    Stable,
    Experimental,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchTargetConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchConfig {
    pub stable: LaunchTargetConfig,
    pub experimental: LaunchTargetConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchResult {
    pub mode: LaunchMode,
    pub git_ref: String,
    pub checkout_path: String,
    pub command_line: String,
    pub exit_code: Option<i32>,
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
    pub message: String,
}

#[derive(Debug, Error)]
pub enum LauncherError {
    #[error("launch config not found at '{0}'")]
    MissingConfig(String),
    #[error("failed to read launch config '{path}': {source}")]
    ConfigIo {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse launch config '{path}': {source}")]
    ConfigParse {
        path: String,
        #[source]
        source: serde_json::Error,
    },
    #[error("launch command for mode '{0:?}' must not be empty")]
    EmptyCommand(LaunchMode),
    #[error("unsafe launch cwd '{0}' rejected")]
    UnsafeCwd(String),
    #[error("no stable release tag matching prefix '{prefix}*' found in repository")]
    NoStableTag { prefix: String },
    #[error("git command `{command}` failed: {stderr}")]
    Git { command: String, stderr: String },
    #[error("failed to spawn launch command `{command}`: {source}")]
    Spawn {
        command: String,
        #[source]
        source: std::io::Error,
    },
}

impl LaunchConfig {
    pub fn load_from_workspace(workspace_root: &Path) -> Result<Self, LauncherError> {
        let path = workspace_root.join(LAUNCH_CONFIG_REL_PATH);
        if !path.is_file() {
            return Err(LauncherError::MissingConfig(path.display().to_string()));
        }
        let raw = std::fs::read_to_string(&path).map_err(|source| LauncherError::ConfigIo {
            path: path.display().to_string(),
            source,
        })?;
        serde_json::from_str(&raw).map_err(|source| LauncherError::ConfigParse {
            path: path.display().to_string(),
            source,
        })
    }

    pub fn target(&self, mode: LaunchMode) -> &LaunchTargetConfig {
        match mode {
            LaunchMode::Stable => &self.stable,
            LaunchMode::Experimental => &self.experimental,
        }
    }
}

/// Find the latest git tag matching `<stable_tag_prefix>*` in `repo_root`.
pub fn latest_stable_tag(
    repo_root: &Path,
    stable_tag_prefix: &str,
) -> Result<String, LauncherError> {
    let pattern = format!("{stable_tag_prefix}*");
    let stdout = run_git(
        repo_root,
        &[
            "tag",
            "--list",
            &pattern,
            "--sort=-creatordate",
            "--sort=-v:refname",
        ],
    )?;
    stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(ToString::to_string)
        .ok_or_else(|| LauncherError::NoStableTag {
            prefix: stable_tag_prefix.to_string(),
        })
}

/// Execute the configured `.prism/launch.json` command for `Stable` (latest `<stable_tag_prefix>*`
/// tag checked out in an isolated git worktree) or `Experimental` (`HEAD` in workspace root).
pub fn launch_workspace_app(
    workspace_root: &Path,
    mode: LaunchMode,
) -> Result<LaunchResult, LauncherError> {
    let launch_cfg = LaunchConfig::load_from_workspace(workspace_root)?;
    let target = launch_cfg.target(mode);
    if target.command.trim().is_empty() {
        return Err(LauncherError::EmptyCommand(mode));
    }

    let prism_cfg = PrismConfig::load_from_file(workspace_root.join("prism.config.toml")).ok();
    let stable_prefix = prism_cfg
        .as_ref()
        .map(|c| c.git.stable_tag_prefix.clone())
        .unwrap_or_else(|| "prism-stable-".to_string());
    let worktree_root_rel = prism_cfg
        .as_ref()
        .map(|c| c.git.worktree_root.clone())
        .unwrap_or_else(|| ".prism/worktrees".to_string());

    match mode {
        LaunchMode::Stable => {
            let tag = latest_stable_tag(workspace_root, &stable_prefix)?;
            let checkout_dir =
                prepare_isolated_tag_checkout(workspace_root, &worktree_root_rel, &tag)?;

            let exec_result = execute_launch_target(mode, &tag, &checkout_dir, target);

            // Always clean up isolated temporary worktree after launch finishes
            cleanup_isolated_checkout(workspace_root, &checkout_dir);

            exec_result
        }
        LaunchMode::Experimental => {
            let head_ref = crate::gitread::head_sha(workspace_root, true)
                .map(|sha| format!("HEAD ({})", sha.trim()))
                .unwrap_or_else(|_| "HEAD".to_string());
            execute_launch_target(mode, &head_ref, workspace_root, target)
        }
    }
}

fn prepare_isolated_tag_checkout(
    workspace_root: &Path,
    worktree_root_rel: &str,
    tag: &str,
) -> Result<PathBuf, LauncherError> {
    let wt_root = if Path::new(worktree_root_rel).is_absolute() {
        PathBuf::from(worktree_root_rel)
    } else {
        workspace_root.join(worktree_root_rel)
    };
    std::fs::create_dir_all(&wt_root).map_err(|source| LauncherError::ConfigIo {
        path: wt_root.display().to_string(),
        source,
    })?;

    let slug: String = tag
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let checkout_dir = wt_root.join(format!("launch-stable-{slug}"));

    if checkout_dir.exists() {
        cleanup_isolated_checkout(workspace_root, &checkout_dir);
    }

    let checkout_str = checkout_dir.to_string_lossy().to_string();
    run_git(
        workspace_root,
        &["worktree", "add", "--detach", &checkout_str, tag],
    )?;

    #[cfg(unix)]
    {
        let root_nm = workspace_root.join("node_modules");
        let wt_nm = checkout_dir.join("node_modules");
        if root_nm.is_dir() && !wt_nm.exists() {
            let _ = std::os::unix::fs::symlink(&root_nm, &wt_nm);
        }
    }

    Ok(checkout_dir)
}

fn cleanup_isolated_checkout(workspace_root: &Path, checkout_dir: &Path) {
    let wt_nm = checkout_dir.join("node_modules");
    if let Ok(meta) = std::fs::symlink_metadata(&wt_nm) {
        if meta.file_type().is_symlink() {
            let _ = std::fs::remove_file(&wt_nm);
        }
    }
    let checkout_str = checkout_dir.to_string_lossy().to_string();
    let _ = run_git(
        workspace_root,
        &["worktree", "remove", "--force", &checkout_str],
    );
    let _ = run_git(workspace_root, &["worktree", "prune"]);
    if checkout_dir.exists() {
        let _ = std::fs::remove_dir_all(checkout_dir);
    }
}

fn resolve_safe_cwd(base: &Path, rel: Option<&str>) -> Result<PathBuf, LauncherError> {
    let Some(raw) = rel.map(str::trim).filter(|s| !s.is_empty() && *s != ".") else {
        return Ok(base.to_path_buf());
    };
    let p = Path::new(raw);
    if p.is_absolute() {
        return Err(LauncherError::UnsafeCwd(raw.to_string()));
    }
    for comp in p.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(LauncherError::UnsafeCwd(raw.to_string()));
        }
    }
    Ok(base.join(p))
}

fn execute_launch_target(
    mode: LaunchMode,
    git_ref: &str,
    checkout_dir: &Path,
    target: &LaunchTargetConfig,
) -> Result<LaunchResult, LauncherError> {
    let run_dir = resolve_safe_cwd(checkout_dir, target.cwd.as_deref())?;
    let command_line = if target.args.is_empty() {
        target.command.clone()
    } else {
        format!("{} {}", target.command, target.args.join(" "))
    };

    let mut cmd = crate::process_util::command(&target.command);
    cmd.args(&target.args).current_dir(&run_dir);
    cmd.env(
        "PRISM_LAUNCH_MODE",
        match mode {
            LaunchMode::Stable => "stable",
            LaunchMode::Experimental => "experimental",
        },
    );
    cmd.env("PRISM_LAUNCH_REF", git_ref);
    for (k, v) in &target.env {
        cmd.env(k, v);
    }

    let timeout = crate::process_util::env_timeout_secs("PRISM_LAUNCH_TIMEOUT_SECS", 180);
    let output = crate::process_util::run_command_isolated(&mut cmd, Some(timeout), None).map_err(
        |source| LauncherError::Spawn {
            command: command_line.clone(),
            source,
        },
    )?;

    let exit_code = output.exit_code();
    let ok = output.success();
    let stdout = output.stdout.trim().to_string();
    let stderr = if output.timed_out {
        format!(
            "launch command `{command_line}` timed out after {}s and its process group was terminated\n{}",
            timeout.as_secs(),
            output.stderr
        )
        .trim()
        .to_string()
    } else {
        output.stderr.trim().to_string()
    };

    let mode_label = match mode {
        LaunchMode::Stable => "Stable",
        LaunchMode::Experimental => "Experimental",
    };
    let message = if ok {
        format!("Launched {mode_label} ({git_ref}) via `{command_line}` — exit 0")
    } else {
        format!(
            "Launch {mode_label} ({git_ref}) failed ({}): {stderr}",
            crate::runner::exit_text(exit_code)
        )
    };

    Ok(LaunchResult {
        mode,
        git_ref: git_ref.to_string(),
        checkout_path: run_dir.display().to_string(),
        command_line,
        exit_code,
        ok,
        stdout,
        stderr,
        message,
    })
}

/// Runs the `git` command line: worktree add/remove for the stable-tag checkout (a write libgit2
/// handles less completely) and the tag listing, whose version ordering is git's own.
fn run_git(repo_root: &Path, args: &[&str]) -> Result<String, LauncherError> {
    let output = crate::process_util::command("git")
        .arg("--no-optional-locks")
        .args(args)
        .current_dir(repo_root)
        .output()
        .map_err(|e| LauncherError::Git {
            command: format!("git {}", args.join(" ")),
            stderr: e.to_string(),
        })?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(LauncherError::Git {
            command: format!("git {}", args.join(" ")),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        })
    }
}
