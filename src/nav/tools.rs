//! The programs `prism nav` can use: ripgrep and universal-ctags (the baseline, both optional:
//! without them nav falls back to `git grep` and the built-in scanner) and the language servers
//! that may give exact answers later.
//!
//! Where each baseline program comes from, first match wins:
//!   1. bundled: `<folder of the prism program>/tools/<name>` (or the desktop installer's sidecar
//!      `<folder>/prism-<name>`), put there by the release;
//!   2. downloaded: `<app data>/prism/tools/<version>/<name>`, which Settings fetches from the
//!      pinned build in `tools/manifest.toml` after the person confirmed (no administrator rights);
//!   3. configured: `[nav] rg_path` / `[nav] ctags_path`;
//!   4. `PATH`;
//!   5. none: the built-in fallbacks.
//!
//! `PRISM_NAV_RG` / `PRISM_NAV_CTAGS` (a path) still win over all of these and `PRISM_NAV_NO_RG=1` /
//! `PRISM_NAV_NO_CTAGS=1` switch a program off; they exist for tests and support. Nothing here
//! ever installs anything on the computer.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::download::{self, Manifest};
use super::NavConfig;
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
    /// Where the program in use comes from: `bundled`, `downloaded`, `configured`, `path` or
    /// `override` (`None` when not found).
    pub source: Option<String>,
    /// `source` in words, for the screen and `prism doctor`.
    pub source_label: String,
    /// PRISM has a pinned build for this computer that Settings can download (never when found).
    pub can_download: bool,
    /// The pinned build's version, address, licence and the folder it would be unpacked into
    /// (empty when `can_download` is false).
    pub download_version: String,
    pub download_url: String,
    pub download_license: String,
    pub download_folder: String,
}

/// Where a program in use was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Override,
    Bundled,
    Downloaded,
    Configured,
    Path,
}

impl Source {
    pub fn key(self) -> &'static str {
        match self {
            Source::Override => "override",
            Source::Bundled => "bundled",
            Source::Downloaded => "downloaded",
            Source::Configured => "configured",
            Source::Path => "path",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Source::Override => "chosen with an environment variable",
            Source::Bundled => "bundled with PRISM",
            Source::Downloaded => "downloaded by PRISM",
            Source::Configured => "set in [nav]",
            Source::Path => "found on PATH",
        }
    }
}

/// A program and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub source: Source,
}

/// The places [`resolve`] looks in. A struct so tests can point it at fake folders.
#[derive(Debug, Clone, Default)]
pub struct Locations {
    /// The folder of the running `prism` / `prism-desktop` program.
    pub exe_dir: Option<PathBuf>,
    /// `<app data>/prism/tools`.
    pub tools_home: Option<PathBuf>,
    pub path_env: Option<OsString>,
}

impl Locations {
    pub fn current() -> Locations {
        Locations {
            exe_dir: std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf)),
            tools_home: tools_home(),
            path_env: std::env::var_os("PATH"),
        }
    }
}

/// PRISM's own tools folder for downloads: `<app data>/prism/tools` (`PRISM_TOOLS_HOME` replaces
/// the whole path, for tests). It is per user, so writing to it never needs administrator rights.
pub fn tools_home() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("PRISM_TOOLS_HOME").filter(|p| !p.is_empty()) {
        return Some(PathBuf::from(p));
    }
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    }?;
    Some(base.join("prism").join("tools"))
}

/// The baseline programs this run of `prism nav` found (`None` = use the fallback).
#[derive(Debug, Clone, Default)]
pub struct Tools {
    pub ctags: Option<PathBuf>,
    pub rg: Option<PathBuf>,
}

impl Tools {
    /// Resolves both programs for this computer with the person's `[nav]` settings.
    pub fn detect(cfg: &NavConfig) -> Tools {
        let loc = Locations::current();
        Tools {
            ctags: ctags(&loc, cfg).map(|f| f.path),
            rg: ripgrep(&loc, cfg).map(|f| f.path),
        }
    }
}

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

fn on_path(program: &str, path_env: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    find_executable_in_path_env(program, path_env)
}

/// Resolves program `id` (`rg` or `ctags`) in the order bundled, downloaded, configured, `PATH`.
/// `version` is the folder name a download of this build of PRISM lands in; `accept` vets a
/// candidate that PRISM did not put there itself (configured, `PATH`).
pub fn resolve(
    id: &str,
    loc: &Locations,
    version: Option<&str>,
    configured: Option<&str>,
    accept: &dyn Fn(&Path) -> bool,
) -> Option<Found> {
    let file = download::program_file_name(id);
    if let Some(dir) = &loc.exe_dir {
        for candidate in [
            dir.join("tools").join(&file),
            dir.join(format!("prism-{file}")),
        ] {
            if candidate.is_file() {
                return Some(Found {
                    path: candidate,
                    source: Source::Bundled,
                });
            }
        }
    }
    if let (Some(home), Some(v)) = (&loc.tools_home, version) {
        let candidate = home.join(v).join(&file);
        if candidate.is_file() {
            return Some(Found {
                path: candidate,
                source: Source::Downloaded,
            });
        }
    }
    if let Some(p) = configured.map(str::trim).filter(|p| !p.is_empty()) {
        let candidate = PathBuf::from(p);
        if candidate.is_file() && accept(&candidate) {
            return Some(Found {
                path: candidate,
                source: Source::Configured,
            });
        }
    }
    let names: &[&str] = if id == "ctags" {
        &["ctags", "universal-ctags", "uctags"]
    } else {
        &["rg"]
    };
    for name in names {
        if let Some(path) = on_path(name, loc.path_env.as_deref()) {
            if accept(&path) {
                return Some(Found {
                    path,
                    source: Source::Path,
                });
            }
        }
    }
    None
}

fn pinned_version(id: &str) -> Option<String> {
    let platform = download::current_platform()?;
    Manifest::embedded()
        .build(id, platform)
        .map(|(_, b)| b.version.clone())
}

/// ripgrep, when there is one (and not switched off with `PRISM_NAV_NO_RG=1`; `PRISM_NAV_RG`
/// names another binary).
pub fn ripgrep(loc: &Locations, cfg: &NavConfig) -> Option<Found> {
    if env_on("PRISM_NAV_NO_RG") {
        return None;
    }
    if let Some(p) = std::env::var_os("PRISM_NAV_RG").filter(|p| !p.is_empty()) {
        return Some(Found {
            path: PathBuf::from(p),
            source: Source::Override,
        });
    }
    resolve(
        "rg",
        loc,
        pinned_version("rg").as_deref(),
        cfg.rg_path.as_deref(),
        &|_| true,
    )
}

/// Universal Ctags, when there is one. Exuberant or BSD `ctags` (which cannot read this tool's
/// options) do not count when they come from `PATH` or `[nav]`. `PRISM_NAV_NO_CTAGS=1` switches it
/// off; `PRISM_NAV_CTAGS` names a binary.
pub fn ctags(loc: &Locations, cfg: &NavConfig) -> Option<Found> {
    if env_on("PRISM_NAV_NO_CTAGS") {
        return None;
    }
    if let Some(p) = std::env::var_os("PRISM_NAV_CTAGS").filter(|p| !p.is_empty()) {
        return Some(Found {
            path: PathBuf::from(p),
            source: Source::Override,
        });
    }
    resolve(
        "ctags",
        loc,
        pinned_version("ctags").as_deref(),
        cfg.ctags_path.as_deref(),
        &|p| version_of(p).is_some_and(|v| v.contains("Universal Ctags")),
    )
}

fn env_on(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.is_empty() && v != "0")
}

fn version_of(path: &Path) -> Option<String> {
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

fn baseline_entry(
    id: &str,
    purpose: &str,
    found: Option<Found>,
    loc: &Locations,
    tidy_version: &dyn Fn(String) -> String,
) -> NavTool {
    let manifest = Manifest::embedded();
    let build = download::current_platform().and_then(|p| manifest.build(id, p));
    let name = manifest
        .tool(id)
        .map(|t| t.name.clone())
        .unwrap_or_else(|| id.to_string());
    let can_download = found.is_none() && build.is_some() && loc.tools_home.is_some();
    let (download_version, download_url, download_license, download_folder) = match build {
        Some((entry, b)) if can_download => (
            b.version.clone(),
            b.url.clone(),
            entry.license.clone(),
            loc.tools_home
                .as_ref()
                .map(|h| h.join(&b.version).display().to_string())
                .unwrap_or_default(),
        ),
        _ => Default::default(),
    };
    NavTool {
        id: id.into(),
        name,
        kind: "tool".into(),
        found: found.is_some(),
        version: found
            .as_ref()
            .and_then(|f| version_of(&f.path))
            .map(tidy_version),
        path: found.as_ref().map(|f| f.path.display().to_string()),
        purpose: purpose.into(),
        source: found.as_ref().map(|f| f.source.key().to_string()),
        source_label: found
            .as_ref()
            .map(|f| f.source.label().to_string())
            .unwrap_or_default(),
        can_download,
        download_version,
        download_url,
        download_license,
        download_folder,
    }
}

/// Every program nav knows, found or not. Spawns each baseline tool once for its version.
/// `cfg` carries the person's `[nav] rg_path` / `ctags_path`.
pub fn detect_nav_tools(cfg: &NavConfig) -> Vec<NavTool> {
    let loc = Locations::current();
    let mut out = vec![
        baseline_entry(
            "rg",
            "Fast search for references and call sites. Without it PRISM uses git grep.",
            ripgrep(&loc, cfg),
            &loc,
            &|v| v.trim_start_matches("ripgrep ").to_string(),
        ),
        baseline_entry(
            "ctags",
            "Finds where functions, types and macros are defined, in about 150 languages. Without it PRISM uses its built-in scanner for C, C++, C#, Python, Rust and TypeScript.",
            ctags(&loc, cfg),
            &loc,
            &|v| v.split(',').next().unwrap_or(&v).trim().to_string(),
        ),
    ];
    for (id, language, binary) in LANGUAGE_SERVERS {
        let path = on_path(binary, loc.path_env.as_deref())
            .or_else(|| on_path(id, loc.path_env.as_deref()));
        out.push(NavTool {
            id: (*id).into(),
            name: format!("{id} ({language})"),
            kind: "language_server".into(),
            found: path.is_some(),
            version: None,
            path: path.map(|p| p.display().to_string()),
            purpose: "Available for exact navigation (later). PRISM does not use it yet.".into(),
            source: None,
            source_label: String::new(),
            can_download: false,
            download_version: String::new(),
            download_url: String::new(),
            download_license: String::new(),
            download_folder: String::new(),
        });
    }
    out
}

/// Downloads the pinned build of `id` for this computer into PRISM's tools folder: checked
/// against the pinned SHA-256, unpacked, no administrator rights, nothing outside the folder.
/// The caller asks the person first; nothing else calls this. Returns a sentence for the screen.
pub fn download_nav_tool(id: &str) -> Result<String, String> {
    let home = tools_home().ok_or("PRISM cannot tell where this computer keeps app data.")?;
    let path = download::download_tool_here(id, &home)?;
    match version_of(&path) {
        Some(v) => Ok(format!("Downloaded {v} to {}.", path.display())),
        None => {
            let _ = std::fs::remove_file(&path);
            Err("The download was verified but the program does not run on this computer, so PRISM removed it.".into())
        }
    }
}

/// The lines `prism doctor` prints for code navigation.
pub fn doctor_lines(tools: &[NavTool]) -> Vec<String> {
    let mut out = Vec::new();
    for t in tools.iter().filter(|t| t.kind == "tool") {
        if t.found {
            out.push(format!(
                "  [ok] {}{}, {}: {}",
                t.name,
                t.version
                    .as_ref()
                    .map(|v| format!(" ({v})"))
                    .unwrap_or_default(),
                t.source_label,
                t.path.as_deref().unwrap_or("")
            ));
        } else {
            let fallback = if t.id == "rg" {
                "using git grep"
            } else {
                "using the built-in scanner"
            };
            let how = if t.can_download {
                "Settings > AI tools and models > Code navigation can download it into PRISM's tools folder (no admin rights)"
            } else {
                "no pinned build for this computer; set its path under [nav] if you have one"
            };
            out.push(format!("  [missing] {}: {fallback}. {how}.", t.name));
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
    use crate::test_tmp::TempDir;

    fn fake(dir: &Path, file: &str, version_line: &str) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let p = dir.join(file);
        std::fs::write(&p, format!("#!/bin/sh\necho '{version_line}'\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        p
    }

    struct World {
        _root: TempDir,
        exe: PathBuf,
        home: PathBuf,
        bin: PathBuf,
        cfg_dir: PathBuf,
        loc: Locations,
    }

    fn world() -> World {
        let root = TempDir::new("nav-tools");
        let base = root.path().to_path_buf();
        let (exe, home, bin, cfg_dir) = (
            base.join("app"),
            base.join("data/tools"),
            base.join("pathbin"),
            base.join("mine"),
        );
        for d in [&exe, &home, &bin, &cfg_dir] {
            std::fs::create_dir_all(d).unwrap();
        }
        let loc = Locations {
            exe_dir: Some(exe.clone()),
            tools_home: Some(home.clone()),
            path_env: Some(std::env::join_paths([&bin]).unwrap()),
        };
        World {
            _root: root,
            exe,
            home,
            bin,
            cfg_dir,
            loc,
        }
    }

    fn rg_file() -> String {
        download::program_file_name("rg")
    }

    #[test]
    fn resolution_order_is_bundled_downloaded_configured_path_then_nothing() {
        let w = world();
        let accept = |_: &Path| true;
        let file = rg_file();
        let mine = fake(&w.cfg_dir, &file, "ripgrep mine");
        let mine_s = mine.display().to_string();
        assert_eq!(
            resolve("rg", &w.loc, Some("1.0"), Some(&mine_s), &accept),
            Some(Found {
                path: mine.clone(),
                source: Source::Configured
            })
        );

        // nothing yet but the PATH one: PATH is last.
        let on_path_rg = fake(&w.bin, &file, "ripgrep path");
        let none_configured = resolve("rg", &w.loc, Some("1.0"), None, &accept).unwrap();
        assert_eq!(
            (none_configured.path.clone(), none_configured.source),
            (on_path_rg.clone(), Source::Path)
        );
        // configured beats PATH.
        assert_eq!(
            resolve("rg", &w.loc, Some("1.0"), Some(&mine_s), &accept)
                .unwrap()
                .source,
            Source::Configured
        );
        // a configured path that does not exist falls through to PATH.
        assert_eq!(
            resolve("rg", &w.loc, Some("1.0"), Some("/no/such/rg"), &accept)
                .unwrap()
                .source,
            Source::Path
        );

        // downloaded beats configured and PATH, but only in the folder of the pinned version.
        let dl = fake(&w.home.join("1.0"), &file, "ripgrep dl");
        assert_eq!(
            resolve("rg", &w.loc, Some("1.0"), Some(&mine_s), &accept),
            Some(Found {
                path: dl.clone(),
                source: Source::Downloaded
            })
        );
        assert_eq!(
            resolve("rg", &w.loc, Some("2.0"), Some(&mine_s), &accept)
                .unwrap()
                .source,
            Source::Configured
        );

        // bundled beats everything: <exe dir>/tools/<name>, or the installer's sidecar.
        let sidecar = fake(&w.exe, &format!("prism-{file}"), "ripgrep sidecar");
        assert_eq!(
            resolve("rg", &w.loc, Some("1.0"), Some(&mine_s), &accept),
            Some(Found {
                path: sidecar.clone(),
                source: Source::Bundled
            })
        );
        let bundled = fake(&w.exe.join("tools"), &file, "ripgrep bundled");
        assert_eq!(
            resolve("rg", &w.loc, Some("1.0"), Some(&mine_s), &accept),
            Some(Found {
                path: bundled,
                source: Source::Bundled
            })
        );

        // an empty computer finds nothing: the built-in fallbacks take over.
        let empty = Locations {
            exe_dir: None,
            tools_home: None,
            path_env: None,
        };
        assert_eq!(resolve("rg", &empty, None, None, &accept), None);
    }

    #[cfg(unix)]
    #[test]
    fn ctags_from_path_or_nav_must_be_universal_ctags() {
        let w = world();
        let accept = |p: &Path| version_of(p).is_some_and(|v| v.contains("Universal Ctags"));
        fake(&w.bin, "ctags", "Exuberant Ctags 5.8");
        assert_eq!(resolve("ctags", &w.loc, None, None, &accept), None);
        let mine = fake(&w.cfg_dir, "ctags", "Universal Ctags 6.1.0");
        let found = resolve(
            "ctags",
            &w.loc,
            None,
            Some(&mine.display().to_string()),
            &accept,
        )
        .unwrap();
        assert_eq!(found.source, Source::Configured);
        // A bundled one is trusted without running it.
        fake(&w.exe.join("tools"), "ctags", "anything");
        assert_eq!(
            resolve("ctags", &w.loc, None, None, &accept)
                .unwrap()
                .source,
            Source::Bundled
        );
    }

    #[test]
    fn doctor_lines_name_the_source_the_fallbacks_and_servers() {
        let mk = |id: &str, kind: &str, found: bool, can_download: bool| NavTool {
            id: id.into(),
            name: id.into(),
            kind: kind.into(),
            found,
            version: None,
            path: found.then(|| format!("/x/{id}")),
            purpose: String::new(),
            source: found.then(|| "bundled".to_string()),
            source_label: if found {
                Source::Bundled.label().into()
            } else {
                String::new()
            },
            can_download,
            download_version: String::new(),
            download_url: String::new(),
            download_license: String::new(),
            download_folder: String::new(),
        };
        let lines = doctor_lines(&[
            mk("rg", "tool", false, true),
            mk("ctags", "tool", true, false),
            mk("clangd", "language_server", true, false),
        ]);
        assert!(
            lines[0].contains("missing")
                && lines[0].contains("git grep")
                && lines[0].contains("download")
        );
        assert!(
            lines[1].contains("[ok]")
                && lines[1].contains("bundled with PRISM")
                && lines[1].contains("/x/ctags")
        );
        assert!(lines[2].contains("exact navigation (later): clangd"));
    }
}
