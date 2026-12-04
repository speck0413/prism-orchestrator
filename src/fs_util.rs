//! Small filesystem helpers shared by the DAG and run-state persistence layers.

use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Temp-file path next to `path` that is unique per process, thread and call, so two concurrent
/// writers (threads or processes) never share — and never clobber — each other's temp file.
fn unique_temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "state".to_string());
    let thread_tag: String = format!("{:?}", std::thread::current().id())
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(
        ".{name}.{}.{thread_tag}.{seq}.tmp",
        std::process::id()
    ))
}

/// Write `contents` to `path` atomically: write a uniquely named temp file in the same directory,
/// flush it, then `rename` it over the destination. Readers see either the old or the new file,
/// never a truncated one.
pub fn atomic_write(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let tmp = unique_temp_path(path);
    let result = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(contents)?;
        file.flush()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Run `f` while holding an exclusive advisory lock on `file` (Unix `flock`; a no-op elsewhere).
pub fn with_exclusive_lock<T>(
    file: &std::fs::File,
    f: impl FnOnce(&std::fs::File) -> std::io::Result<T>,
) -> std::io::Result<T> {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        let fd = file.as_raw_fd();
        // SAFETY: `fd` is a valid open descriptor owned by `file` for the duration of the call.
        if unsafe { libc::flock(fd, libc::LOCK_EX) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        let out = f(file);
        // SAFETY: same descriptor as above.
        unsafe { libc::flock(fd, libc::LOCK_UN) };
        out
    }
    #[cfg(not(unix))]
    {
        f(file)
    }
}

/// Directories (relative to the workspace root) that an editor or UI write must never touch:
/// git's own data and PRISM's run state, which only the runner writes.
pub const PROTECTED_WRITE_DIRS: &[&str] = &[".git", ".prism/state"];

/// `raw` as a relative path made only of normal components (no `..`, no root, no drive prefix).
pub fn safe_relative_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim().replace('\\', "/");
    if trimmed.is_empty() {
        return None;
    }
    let rel = PathBuf::from(&trimmed);
    if rel.is_absolute() {
        return None;
    }
    let mut out = PathBuf::new();
    for component in rel.components() {
        match component {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Resolve `relative` to a real path inside `workspace_root`, following symbolic links.
///
/// The deepest existing ancestor of the target is canonicalized, so a link anywhere along the
/// path (including a dangling one at the end) that leads out of the workspace is refused. With
/// `for_write`, targets under [`PROTECTED_WRITE_DIRS`] are refused as well.
pub fn resolve_workspace_path(
    workspace_root: &Path,
    relative: &str,
    for_write: bool,
) -> Result<PathBuf, String> {
    let rel = safe_relative_path(relative).ok_or_else(|| {
        format!(
            "unsafe path rejected (must be relative to the workspace, without `..`): {relative}"
        )
    })?;
    let root = workspace_root.canonicalize().map_err(|e| {
        format!(
            "workspace root {} is not accessible: {e}",
            workspace_root.display()
        )
    })?;
    let candidate = root.join(&rel);
    let existing = candidate
        .ancestors()
        .find(|p| p.symlink_metadata().is_ok())
        .unwrap_or(&root);
    let resolved_existing = existing.canonicalize().map_err(|_| {
        format!("path rejected: `{relative}` goes through a link that cannot be resolved")
    })?;
    let remainder = candidate.strip_prefix(existing).unwrap_or(Path::new(""));
    let resolved = if remainder.as_os_str().is_empty() {
        resolved_existing
    } else {
        resolved_existing.join(remainder)
    };
    let inside = resolved
        .strip_prefix(&root)
        .map_err(|_| format!("path rejected: `{relative}` resolves outside the workspace"))?;
    if for_write {
        for protected in PROTECTED_WRITE_DIRS {
            if inside.starts_with(protected) {
                return Err(format!(
                    "path rejected: `{relative}` is inside `{protected}/`, which PRISM does not let editors write"
                ));
            }
        }
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_relative_path_rejects_traversal_and_absolute_paths() {
        assert_eq!(
            safe_relative_path("./a/b.txt"),
            Some(PathBuf::from("a/b.txt"))
        );
        assert_eq!(
            safe_relative_path("a\\b.txt"),
            Some(PathBuf::from("a/b.txt"))
        );
        assert!(safe_relative_path("../a").is_none());
        assert!(safe_relative_path("a/../../b").is_none());
        assert!(safe_relative_path("/etc/passwd").is_none());
        assert!(safe_relative_path("  ").is_none());
        assert!(safe_relative_path(".").is_none());
    }

    fn path_test_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = crate::test_tmp::registered(format!(
            "prism-fsutil-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resolve_workspace_path_allows_new_files_and_protects_git_and_state() {
        let base = path_test_dir("resolve");
        let ws = base.join("ws");
        std::fs::create_dir_all(ws.join("src")).unwrap();
        std::fs::create_dir_all(ws.join(".git")).unwrap();
        std::fs::create_dir_all(ws.join(".prism/state")).unwrap();

        let new_file = resolve_workspace_path(&ws, "src/deep/new.rs", true).unwrap();
        assert!(new_file.starts_with(ws.canonicalize().unwrap()));
        assert!(new_file.ends_with("src/deep/new.rs"));
        std::fs::write(ws.join("src/existing.rs"), "x").unwrap();
        let existing = resolve_workspace_path(&ws, "src/existing.rs", true).unwrap();
        assert!(existing.is_file(), "{}", existing.display());
        assert_eq!(std::fs::read_to_string(&existing).unwrap(), "x");

        assert!(resolve_workspace_path(&ws, ".git/config", true)
            .unwrap_err()
            .contains(".git"));
        assert!(
            resolve_workspace_path(&ws, ".prism/state/run-state.json", true)
                .unwrap_err()
                .contains(".prism/state")
        );
        // Reading them is allowed; only writes are protected.
        assert!(resolve_workspace_path(&ws, ".prism/state/run-state.json", false).is_ok());
        assert!(resolve_workspace_path(&ws, ".prism/agents/x.md", true).is_ok());
        assert!(resolve_workspace_path(&ws, "../outside.txt", true).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn resolve_workspace_path_refuses_symlink_escapes() {
        let base = path_test_dir("symlink");
        let ws = base.join("ws");
        let outside = base.join("outside");
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "secret").unwrap();
        std::os::unix::fs::symlink(&outside, ws.join("link")).unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), ws.join("file-link")).unwrap();
        std::os::unix::fs::symlink(outside.join("not-there.txt"), ws.join("dangling")).unwrap();
        std::os::unix::fs::symlink(ws.join(".git"), ws.join("git-alias")).unwrap();
        std::fs::create_dir_all(ws.join(".git")).unwrap();
        std::fs::create_dir_all(ws.join("real")).unwrap();
        std::os::unix::fs::symlink(ws.join("real"), ws.join("inner-link")).unwrap();

        for write in [true, false] {
            assert!(resolve_workspace_path(&ws, "link/secret.txt", write).is_err());
            assert!(resolve_workspace_path(&ws, "link/new/file.txt", write).is_err());
            assert!(resolve_workspace_path(&ws, "file-link", write).is_err());
            assert!(resolve_workspace_path(&ws, "dangling", write).is_err());
        }
        // A link that stays inside the workspace is fine, but not as a way into `.git`.
        assert!(resolve_workspace_path(&ws, "inner-link/a.txt", true).is_ok());
        assert!(resolve_workspace_path(&ws, "git-alias/config", true).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn temp_paths_are_unique_per_call_and_thread() {
        let target = Path::new("/tmp/prism-example/run-state.json");
        let a = unique_temp_path(target);
        let b = unique_temp_path(target);
        let c = std::thread::spawn(move || {
            unique_temp_path(Path::new("/tmp/prism-example/run-state.json"))
        })
        .join()
        .unwrap();
        assert_ne!(a, b);
        assert_ne!(a, c);
        assert_ne!(b, c);
        assert_eq!(a.parent(), target.parent());
    }

    #[test]
    fn atomic_write_replaces_file_and_leaves_no_temp_files() {
        let dir = crate::test_tmp::registered(format!(
            "prism-fsutil-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("data.json");
        atomic_write(&target, b"one").unwrap();
        atomic_write(&target, b"two").unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "two");
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["data.json".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
