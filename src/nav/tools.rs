//! The programs `prism nav` can use: ripgrep and universal-ctags (the baseline, both optional:
//! without them nav falls back to `git grep` and the built-in scanner) and the language servers
//! that may give exact answers later. Detection only looks at `PATH`; installing runs the
//! package-manager command of the person's own computer, and only when the app asks for it after
//! the person confirmed.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::harness::find_executable_in_path_env;
use crate::process_util::{command, run_command_isolated};

/// What the person sees for one program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavTool {
    /// `rg`, `ctags`, or the language server's binary name.
    pub id: String,
    pub name: String,
    /// `tool` (baseline) or `language_server` (optional, exact navigation later).
    pub kind: String,
    pub found: bool,
    pub version: Option<String>,
    pub path: Option<String>,
    /// What PRISM does with it, or without it.
    pub purpose: String,
    /// What to run to get it on this computer (empty for language servers).
    pub install_hint: String,
    /// PRISM can run the install itself after the person confirms.
    pub can_install: bool,
    /// The exact command PRISM would run (empty when it cannot).
    pub install_command: String,
}

/// The baseline programs this run of `prism nav` found (`None` = use the fallback).
#[derive(Debug, Clone, Default)]
pub struct Tools {
    pub ctags: Option<PathBuf>,
    pub rg: Option<PathBuf>,
}

impl Tools {
    /// Looks at `PATH` (and the `PRISM_NAV_*` overrides).
    pub fn detect() -> Tools {
        Tools {
            ctags: ctags(),
            rg: ripgrep(),
        }
    }
}

/// The computers PRISM knows install commands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    Mac,
    Linux,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }
}

/// One install command: the program, its arguments and the line shown to the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallPlan {
    pub program: String,
    pub args: Vec<String>,
    pub display: String,
}

/// The programs PRISM can install: `(id, name, winget id, choco id, brew name, apt name)`.
const INSTALLABLE: &[(&str, &str, &str, &str, &str, &str)] = &[
    (
        "rg",
        "ripgrep",
        "BurntSushi.ripgrep.MSVC",
        "ripgrep",
        "ripgrep",
        "ripgrep",
    ),
    (
        "ctags",
        "universal-ctags",
        "UniversalCtags.Ctags",
        "universal-ctags",
        "universal-ctags",
        "universal-ctags",
    ),
];

/// `(binary, display name)` of the language servers worth reporting.
const LANGUAGE_SERVERS: &[(&str, &str, &str)] = &[
    (
        "typescript-language-server",
        "TypeScript",
        "typescript-language-server",
    ),
    ("rust-analyzer", "Rust", "rust-analyzer"),
    ("csharp-ls", "C#", "csharp-ls"),
    ("clangd", "C and C++", "clangd"),
    ("pyright", "Python", "pyright-langserver"),
];

fn plan(program: &str, args: &[&str]) -> InstallPlan {
    InstallPlan {
        program: program.to_string(),
        args: args.iter().map(|a| a.to_string()).collect(),
        display: std::iter::once(program)
            .chain(args.iter().copied())
            .collect::<Vec<_>>()
            .join(" "),
    }
}

/// The command that installs `id` on `os`, given which package managers exist (`has("brew")`).
/// `None` when none is available or the install needs a password PRISM cannot type (then the
/// hint is shown for the person to run in a terminal).
pub fn install_plan_for(id: &str, os: Os, has: &dyn Fn(&str) -> bool) -> Option<InstallPlan> {
    let (_, _, winget, choco, brew, apt) = INSTALLABLE.iter().find(|t| t.0 == id)?;
    match os {
        Os::Windows if has("winget") => Some(plan(
            "winget",
            &[
                "install",
                "--id",
                winget,
                "-e",
                "--accept-package-agreements",
                "--accept-source-agreements",
            ],
        )),
        Os::Windows if has("choco") => Some(plan("choco", &["install", choco, "-y"])),
        Os::Mac | Os::Linux if has("brew") => Some(plan("brew", &["install", brew])),
        Os::Linux if has("pkexec") && has("apt-get") => {
            Some(plan("pkexec", &["apt-get", "install", "-y", apt]))
        }
        _ => None,
    }
}

/// The hint for every package manager of `os`, in one line.
pub fn install_hint_for(id: &str, os: Os) -> String {
    let Some((_, _, winget, choco, brew, apt)) = INSTALLABLE.iter().find(|t| t.0 == id) else {
        return String::new();
    };
    match os {
        Os::Windows => format!("winget install {winget}   (or: choco install {choco})"),
        Os::Mac => format!("brew install {brew}"),
        Os::Linux => format!("sudo apt install {apt}   (or: brew install {brew})"),
    }
}

fn on_path(program: &str) -> Option<PathBuf> {
    find_executable_in_path_env(program, std::env::var_os("PATH").as_deref())
}

/// ripgrep, when installed (and not switched off with `PRISM_NAV_NO_RG=1`; `PRISM_NAV_RG` names
/// another binary).
pub fn ripgrep() -> Option<PathBuf> {
    if env_on("PRISM_NAV_NO_RG") {
        return None;
    }
    if let Some(p) = std::env::var_os("PRISM_NAV_RG").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    on_path("rg")
}

/// Universal Ctags, when installed. Exuberant or BSD `ctags` (which cannot read this tool's
/// options) do not count. `PRISM_NAV_NO_CTAGS=1` switches it off; `PRISM_NAV_CTAGS` names a binary.
pub fn ctags() -> Option<PathBuf> {
    if env_on("PRISM_NAV_NO_CTAGS") {
        return None;
    }
    if let Some(p) = std::env::var_os("PRISM_NAV_CTAGS").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    for name in ["ctags", "universal-ctags", "uctags"] {
        if let Some(path) = on_path(name) {
            if version_of(&path).is_some_and(|v| v.contains("Universal Ctags")) {
                return Some(path);
            }
        }
    }
    None
}

fn env_on(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.is_empty() && v != "0")
}

fn version_of(path: &std::path::Path) -> Option<String> {
    let mut cmd = command(path);
    cmd.arg("--version");
    let out = run_command_isolated(&mut cmd, Some(Duration::from_secs(5)), None).ok()?;
    if !out.success() {
        return None;
    }
    out.stdout
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(str::to_string)
}

/// Every program nav knows, found or not. Spawns each baseline tool once for its version.
pub fn detect_nav_tools() -> Vec<NavTool> {
    let os = Os::current();
    let mut out = Vec::new();
    let rg_plan = install_plan_for("rg", os, &|p| on_path(p).is_some());
    let ct_plan = install_plan_for("ctags", os, &|p| on_path(p).is_some());
    let rg = ripgrep();
    out.push(NavTool {
        id: "rg".into(),
        name: "ripgrep".into(),
        kind: "tool".into(),
        found: rg.is_some(),
        version: rg
            .as_deref()
            .and_then(version_of)
            .map(|v| v.trim_start_matches("ripgrep ").to_string()),
        path: rg.map(|p| p.display().to_string()),
        purpose: "Fast search for references and call sites. Without it PRISM uses git grep."
            .into(),
        install_hint: install_hint_for("rg", os),
        can_install: rg_plan.is_some(),
        install_command: rg_plan.map(|p| p.display).unwrap_or_default(),
    });
    let ct = ctags();
    out.push(NavTool {
        id: "ctags".into(),
        name: "universal-ctags".into(),
        kind: "tool".into(),
        found: ct.is_some(),
        version: ct.as_deref().and_then(version_of).map(|v| {
            v.split(',').next().unwrap_or(&v).trim().to_string()
        }),
        path: ct.map(|p| p.display().to_string()),
        purpose: "Finds where functions, types and macros are defined, in about 150 languages. Without it PRISM uses its built-in scanner for C, C++, C#, Python, Rust and TypeScript.".into(),
        install_hint: install_hint_for("ctags", os),
        can_install: ct_plan.is_some(),
        install_command: ct_plan.map(|p| p.display).unwrap_or_default(),
    });
    for (id, language, binary) in LANGUAGE_SERVERS {
        let path = on_path(binary).or_else(|| on_path(id));
        out.push(NavTool {
            id: (*id).into(),
            name: format!("{id} ({language})"),
            kind: "language_server".into(),
            found: path.is_some(),
            version: None,
            path: path.map(|p| p.display().to_string()),
            purpose: "Available for exact navigation (later). PRISM does not use it yet.".into(),
            install_hint: String::new(),
            can_install: false,
            install_command: String::new(),
        });
    }
    out
}

/// Runs the install command of `id` and returns the tail of its output. The caller asks the
/// person first; nothing else calls this.
pub fn install_tool(id: &str) -> Result<String, String> {
    let plan = install_plan_for(id, Os::current(), &|p| on_path(p).is_some()).ok_or_else(|| {
        format!(
            "PRISM has no safe way to install this here. Run this in a terminal: {}",
            install_hint_for(id, Os::current())
        )
    })?;
    let mut cmd = command(&plan.program);
    cmd.args(&plan.args);
    let out = run_command_isolated(&mut cmd, Some(Duration::from_secs(900)), None)
        .map_err(|e| format!("could not start `{}`: {e}", plan.display))?;
    let text = tail(&format!("{}\n{}", out.stdout, out.stderr), 1200);
    if out.timed_out {
        return Err(format!("`{}` did not finish in 15 minutes.", plan.display));
    }
    if out.success() {
        Ok(text)
    } else {
        Err(format!("`{}` failed: {text}", plan.display))
    }
}

fn tail(text: &str, max: usize) -> String {
    let t = text.trim();
    if t.len() <= max {
        return t.to_string();
    }
    let mut start = t.len() - max;
    while !t.is_char_boundary(start) {
        start += 1;
    }
    t[start..].to_string()
}

/// The lines `prism doctor` prints for code navigation.
pub fn doctor_lines(tools: &[NavTool]) -> Vec<String> {
    let mut out = Vec::new();
    for t in tools.iter().filter(|t| t.kind == "tool") {
        if t.found {
            out.push(format!(
                "  [ok] {}{}",
                t.name,
                t.version
                    .as_ref()
                    .map(|v| format!(" ({v})"))
                    .unwrap_or_default()
            ));
        } else {
            let fallback = if t.id == "rg" {
                "using git grep"
            } else {
                "using the built-in scanner"
            };
            out.push(format!(
                "  [missing] {}: {fallback}. Install: {}",
                t.name, t.install_hint
            ));
        }
    }
    let servers: Vec<&str> = tools
        .iter()
        .filter(|t| t.kind == "language_server" && t.found)
        .map(|t| t.id.as_str())
        .collect();
    if servers.is_empty() {
        out.push("  Language servers for exact navigation (later): none found.".into());
    } else {
        out.push(format!(
            "  Language servers available for exact navigation (later): {}.",
            servers.join(", ")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_plans_per_os() {
        let only = |names: &'static [&'static str]| move |p: &str| names.contains(&p);
        let p = install_plan_for("rg", Os::Windows, &only(&["winget", "choco"])).unwrap();
        assert_eq!(p.program, "winget");
        assert!(p.display.contains("BurntSushi.ripgrep.MSVC"));
        let p = install_plan_for("ctags", Os::Windows, &only(&["choco"])).unwrap();
        assert_eq!(p.display, "choco install universal-ctags -y");
        let p = install_plan_for("ctags", Os::Mac, &only(&["brew"])).unwrap();
        assert_eq!(p.display, "brew install universal-ctags");
        let p = install_plan_for("rg", Os::Linux, &only(&["pkexec", "apt-get"])).unwrap();
        assert_eq!(p.display, "pkexec apt-get install -y ripgrep");
        assert!(install_plan_for("rg", Os::Linux, &only(&["apt-get"])).is_none());
        assert!(install_plan_for("clangd", Os::Linux, &only(&["brew"])).is_none());
        assert_eq!(
            install_hint_for("rg", Os::Linux),
            "sudo apt install ripgrep   (or: brew install ripgrep)"
        );
    }

    #[test]
    fn doctor_lines_name_fallbacks_and_servers() {
        let mk = |id: &str, kind: &str, found: bool| NavTool {
            id: id.into(),
            name: id.into(),
            kind: kind.into(),
            found,
            version: None,
            path: None,
            purpose: String::new(),
            install_hint: "brew install x".into(),
            can_install: false,
            install_command: String::new(),
        };
        let lines = doctor_lines(&[
            mk("rg", "tool", false),
            mk("ctags", "tool", true),
            mk("clangd", "language_server", true),
        ]);
        assert!(lines[0].contains("missing") && lines[0].contains("git grep"));
        assert!(lines[1].contains("[ok]"));
        assert!(lines[2].contains("exact navigation (later): clangd"));
    }
}
