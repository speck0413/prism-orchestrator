//! "Is this computer ready?" for the new-project wizard: Claude Code (installed, and signed in
//! when the tool can say so without a billable call), Git, the optional GitHub CLI, and the other
//! AI coding tools that were found.
//!
//! Nothing here calls a model. Claude Code's own `claude auth status` only reads the local
//! sign-in; only its `loggedIn` field is read, and the rest of the output (which may name an
//! account) is dropped unread.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::harness_detect::HarnessInfo;
use crate::process_util::{command, run_command_isolated};

const TOOL_TIMEOUT: Duration = Duration::from_secs(10);

/// Claude Code as the wizard needs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaudeCheck {
    pub found: bool,
    pub version: Option<String>,
    pub path: Option<String>,
    /// `Some(true/false)` when `claude auth status` answered; `None` when the installed tool has
    /// no such check (then the wizard says "Installed" only and does not block).
    pub signed_in: Option<bool>,
}

/// A plain tool: found, with its version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCheck {
    pub found: bool,
    pub version: Option<String>,
    /// For the GitHub CLI: signed in (only its exit code is read). `None` for other tools.
    pub signed_in: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComputerCheck {
    pub claude: ClaudeCheck,
    pub git: ToolCheck,
    pub gh: ToolCheck,
    /// The other AI coding tools, found or not.
    pub others: Vec<HarnessInfo>,
}

/// The `loggedIn` value of `claude auth status`'s JSON, when the text has one.
pub fn parse_claude_auth_status(text: &str) -> Option<bool> {
    let value: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    value.get("loggedIn").and_then(|v| v.as_bool())
}

/// "git version 2.47.0" -> "2.47.0"; "gh version 2.62.0 (2024-11-06)" -> "2.62.0".
pub fn tool_version(first_line: &str, name: &str) -> String {
    let line = first_line.trim();
    let rest = line
        .strip_prefix(name)
        .map(str::trim_start)
        .and_then(|r| r.strip_prefix("version"))
        .map(str::trim_start)
        .unwrap_or(line);
    rest.split_whitespace().next().unwrap_or(rest).to_string()
}

fn run(program: &str, args: &[&str]) -> Option<crate::process_util::IsolatedCommandOutput> {
    let mut cmd = command(program);
    cmd.args(args);
    let out = run_command_isolated(&mut cmd, Some(TOOL_TIMEOUT), None).ok()?;
    if out.timed_out || out.interrupted {
        return None;
    }
    Some(out)
}

fn plain_tool(program: &str, name: &str) -> ToolCheck {
    match run(program, &["--version"]) {
        Some(out) if out.success() => ToolCheck {
            found: true,
            version: out
                .stdout
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(|l| tool_version(l, name)),
            signed_in: None,
        },
        _ => ToolCheck {
            found: false,
            version: None,
            signed_in: None,
        },
    }
}

/// Asks `claude auth status` (a local read, never a model call) whether anyone is signed in.
/// `None` when the tool has no such command or answers in another shape.
pub fn claude_signed_in(program: &str) -> Option<bool> {
    run(program, &["auth", "status"]).and_then(|out| parse_claude_auth_status(&out.stdout))
}

/// Runs every check. Blocking: call it off the window's thread.
pub fn check_computer(fresh: bool, path_for: &dyn Fn(&str) -> Option<String>) -> ComputerCheck {
    let tools = crate::harness_detect::detect_harnesses_for(fresh, path_for);
    let claude_info = tools.iter().find(|t| t.name == "claude");
    let claude = match claude_info {
        Some(info) if info.found => {
            let program = info.path.clone().unwrap_or_else(|| "claude".to_string());
            let signed_in = claude_signed_in(&program);
            ClaudeCheck {
                found: true,
                version: info.version.clone(),
                path: info.path.clone(),
                signed_in,
            }
        }
        _ => ClaudeCheck {
            found: false,
            version: None,
            path: None,
            signed_in: None,
        },
    };
    let git = plain_tool("git", "git");
    let mut gh = plain_tool("gh", "gh");
    if gh.found {
        gh.signed_in = Some(crate::clone::gh_status().signed_in);
    }
    ComputerCheck {
        claude,
        git,
        gh,
        others: tools.into_iter().filter(|t| t.name != "claude").collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_logged_in() {
        assert_eq!(
            parse_claude_auth_status(r#"{"loggedIn": true, "x": 1}"#),
            Some(true)
        );
        assert_eq!(
            parse_claude_auth_status("{\"loggedIn\": false}\n"),
            Some(false)
        );
        assert_eq!(parse_claude_auth_status("not json"), None);
        assert_eq!(parse_claude_auth_status("{}"), None);
        assert_eq!(parse_claude_auth_status(""), None);
    }

    #[test]
    fn trims_versions() {
        assert_eq!(tool_version("git version 2.47.0", "git"), "2.47.0");
        assert_eq!(
            tool_version("gh version 2.62.0 (2024-11-06)", "gh"),
            "2.62.0"
        );
        assert_eq!(tool_version("weird", "git"), "weird");
    }

    #[cfg(unix)]
    #[test]
    fn signed_in_comes_from_the_auth_status_answer() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::test_tmp::registered(format!("prism-cc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = |name: &str, body: &str| {
            let p = dir.join(name);
            std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p.to_string_lossy().into_owned()
        };
        let yes = script("yes", "echo '{\"loggedIn\": true}'");
        let no = script("no", "echo '{\"loggedIn\": false}'; exit 1");
        let old = script("old", "echo 'unknown command' >&2; exit 2");
        assert_eq!(claude_signed_in(&yes), Some(true));
        assert_eq!(claude_signed_in(&no), Some(false));
        assert_eq!(claude_signed_in(&old), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_tool_that_answers_is_found() {
        let git = plain_tool("git", "git");
        let _ = git; // machine dependent; must not panic
        let missing = plain_tool("prism-no-such-tool-xyz", "x");
        assert!(!missing.found && missing.version.is_none());
    }
}
