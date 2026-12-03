//! Which agent CLIs are installed: name, whether it was found, its version and path.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::harness::find_executable_in_path_env;

/// What detection found for one harness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessInfo {
    pub name: String,
    pub display_name: String,
    pub found: bool,
    pub version: Option<String>,
    pub path: Option<String>,
    /// True for everything except Claude Code.
    pub experimental: bool,
}

/// `(name, display name, binaries tried in order)`.
const KNOWN: [(&str, &str, &[&str]); 5] = [
    ("claude", "Claude Code", &["claude"]),
    ("opencode", "OpenCode", &["opencode"]),
    ("pi", "Pi", &["pi"]),
    ("codex", "Codex", &["codex"]),
    ("antigravity", "Antigravity", &["agy", "antigravity"]),
];

const VERSION_TIMEOUT: Duration = Duration::from_secs(3);
const CACHE_TTL: Duration = Duration::from_secs(30);

/// Runs `<binary> --version` with a short timeout and no console window; the first line of the
/// output, trimmed. Best effort: `None` when it fails or hangs.
pub fn probe_version(binary: &Path) -> Option<String> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = crate::process_util::command(binary)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = out.by_ref().take(4096).read_to_string(&mut text);
        text
    });
    let deadline = Instant::now() + VERSION_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let text = reader.join().ok()?;
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(80).collect())
}

/// Detection against `path_env`, asking `version_of` for each found binary.
pub fn detect_harnesses_with(
    path_env: Option<&std::ffi::OsStr>,
    version_of: &dyn Fn(&Path) -> Option<String>,
) -> Vec<HarnessInfo> {
    KNOWN
        .iter()
        .map(|(name, display, binaries)| {
            let path: Option<PathBuf> = binaries
                .iter()
                .find_map(|b| find_executable_in_path_env(b, path_env));
            HarnessInfo {
                name: name.to_string(),
                display_name: display.to_string(),
                found: path.is_some(),
                version: path.as_deref().and_then(version_of),
                path: path.map(|p| p.to_string_lossy().into_owned()),
                experimental: *name != "claude",
            }
        })
        .collect()
}

static CACHE: Mutex<Option<(Instant, Vec<HarnessInfo>)>> = Mutex::new(None);

/// Detection on the process `PATH`; the result is reused for a short while so repeated calls do
/// not start the programs again.
pub fn detect_harnesses() -> Vec<HarnessInfo> {
    if let Ok(guard) = CACHE.lock() {
        if let Some((at, list)) = guard.as_ref() {
            if at.elapsed() < CACHE_TTL {
                return list.clone();
            }
        }
    }
    let list = detect_harnesses_with(std::env::var_os("PATH").as_deref(), &probe_version);
    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some((Instant::now(), list.clone()));
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn finds_binaries_on_path_and_reports_versions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("prism-detect-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("claude");
        std::fs::write(&bin, "#!/bin/sh\necho '1.2.3 (Claude Code)'\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let list = detect_harnesses_with(Some(dir.as_os_str()), &probe_version);
        let claude = list.iter().find(|h| h.name == "claude").unwrap();
        assert!(claude.found && !claude.experimental);
        assert_eq!(claude.version.as_deref(), Some("1.2.3 (Claude Code)"));
        assert_eq!(claude.display_name, "Claude Code");
        let pi = list.iter().find(|h| h.name == "pi").unwrap();
        assert!(!pi.found && pi.experimental && pi.path.is_none() && pi.version.is_none());
        assert_eq!(list.len(), 5);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn experimental_flags() {
        let list = detect_harnesses_with(Some(std::ffi::OsStr::new("")), &|_| None);
        assert!(list.iter().all(|h| !h.found));
        assert_eq!(list.iter().filter(|h| !h.experimental).count(), 1);
    }
}
