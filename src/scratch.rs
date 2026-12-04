//! Scratch folders (`$PRISM_SCRATCH`): one folder per ticket, milestone check or planner subject
//! under `.prism/state/scratch/`, for an agent's logs and small temporary files. A scratch folder
//! outlives the worktree, so PRISM removes it when its subject is finished; a small residue (logs
//! first) is moved to `.prism/state/scratch-archive/<name>/` for debugging.

use std::path::{Path, PathBuf};

/// Workspace-relative folder holding the scratch folders of milestone checks, planner passes and
/// release acceptance (their checkouts are thrown away).
pub const SCRATCH_REL_DIR: &str = ".prism/state/scratch";
/// A ticket's scratch folder, relative to its worktree: inside the folder the agent works in, so
/// it needs no absolute path and no extra permission. It ignores itself (a `.gitignore` of `*`),
/// so it is never committed.
pub const WORKTREE_SCRATCH_REL_DIR: &str = ".prism/tmp";

/// Create (if needed) and return the scratch folder of the worktree at `worktree`.
pub fn worktree_dir(worktree: &Path) -> PathBuf {
    let dir = worktree.join(WORKTREE_SCRATCH_REL_DIR);
    let _ = std::fs::create_dir_all(&dir);
    let ignore = dir.join(".gitignore");
    if !ignore.is_file() {
        let _ = std::fs::write(&ignore, "*\n");
    }
    dir
}
/// Workspace-relative folder holding the residue kept from finished scratch folders.
pub const ARCHIVE_REL_DIR: &str = ".prism/state/scratch-archive";

/// Default `[runner].scratch_keep_bytes`: residue kept per finished folder (1 MiB).
pub const DEFAULT_KEEP_BYTES: u64 = 1024 * 1024;
/// Default `[runner].scratch_warn_bytes`: size of one folder that raises a board note (2 GiB).
pub const DEFAULT_WARN_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Folder name for a scratch subject (`T01`, `milestone-m1`, `planner-T094`): anything but
/// letters, digits, `-`, `_` and `.` becomes `_`.
pub fn folder_name(subject: &str) -> String {
    let safe: String = subject
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe.is_empty() {
        "_".into()
    } else {
        safe
    }
}

pub fn folder_path(workspace_root: &Path, subject: &str) -> PathBuf {
    workspace_root
        .join(SCRATCH_REL_DIR)
        .join(folder_name(subject))
}

/// Bytes of the regular files under `path` (symbolic links are not followed).
pub fn dir_size(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries.flatten().map(|e| dir_size(&e.path())).sum()
}

struct FileInfo {
    path: PathBuf,
    rel: PathBuf,
    size: u64,
    mtime: std::time::SystemTime,
    is_log: bool,
}

fn collect_files(dir: &Path, base: &Path, out: &mut Vec<FileInfo>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            collect_files(&path, base, out);
        } else if meta.is_file() {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let is_log = name.contains("log")
                || [".out", ".err", ".txt"]
                    .iter()
                    .any(|ext| name.ends_with(ext));
            out.push(FileInfo {
                rel: path.strip_prefix(base).unwrap_or(&path).to_path_buf(),
                path,
                size: meta.len(),
                mtime: meta.modified().unwrap_or(std::time::UNIX_EPOCH),
                is_log,
            });
        }
    }
}

#[cfg(unix)]
fn open_up(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if meta.is_dir() {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                open_up(&entry.path());
            }
        }
    }
}

/// Remove `path`, making read-only directories (build tools leave them) writable when needed.
fn force_remove(path: &Path) {
    if std::fs::remove_dir_all(path).is_ok() || !path.exists() {
        return;
    }
    #[cfg(unix)]
    open_up(path);
    let _ = std::fs::remove_dir_all(path);
}

/// What finishing one folder did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Finished {
    /// The folder existed.
    pub existed: bool,
    /// Bytes it held.
    pub total: u64,
    /// Bytes moved to the archive.
    pub archived: u64,
    /// Files moved to the archive.
    pub archived_files: usize,
}

impl Finished {
    /// Bytes given back to the disk.
    pub fn freed(&self) -> u64 {
        self.total.saturating_sub(self.archived)
    }
}

/// Finish scratch folder `name` (a folder name, see [`folder_name`]): keep up to `keep_bytes` of
/// its files, logs first and newest first, in `.prism/state/scratch-archive/<name>/`, then delete
/// the folder. With `dry_run` nothing is changed and the result says what would happen.
pub fn finish(workspace_root: &Path, name: &str, keep_bytes: u64, dry_run: bool) -> Finished {
    let dir = workspace_root.join(SCRATCH_REL_DIR).join(name);
    finish_dir(workspace_root, &dir, name, keep_bytes, dry_run)
}

/// [`finish`] for a scratch folder at any path (a worktree's `.prism/tmp`): its residue goes to
/// `.prism/state/scratch-archive/<name>/`.
pub fn finish_dir(
    workspace_root: &Path,
    dir: &Path,
    name: &str,
    keep_bytes: u64,
    dry_run: bool,
) -> Finished {
    let dir = dir.to_path_buf();
    if std::fs::symlink_metadata(&dir).is_err() {
        return Finished::default();
    }
    let mut files = Vec::new();
    collect_files(&dir, &dir, &mut files);
    files.sort_by(|a, b| {
        b.is_log
            .cmp(&a.is_log)
            .then(b.mtime.cmp(&a.mtime))
            .then(a.rel.cmp(&b.rel))
    });
    let mut kept = Vec::new();
    let mut kept_bytes = 0u64;
    for file in files {
        if kept_bytes.saturating_add(file.size) <= keep_bytes {
            kept_bytes += file.size;
            kept.push(file);
        }
    }
    let result = Finished {
        existed: true,
        total: dir_size(&dir),
        archived: kept_bytes,
        archived_files: kept.len(),
    };
    if dry_run {
        return result;
    }
    let archive = workspace_root.join(ARCHIVE_REL_DIR).join(name);
    if archive.exists() {
        force_remove(&archive);
    }
    for file in &kept {
        let dest = archive.join(&file.rel);
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::rename(&file.path, &dest).is_err() && std::fs::copy(&file.path, &dest).is_ok() {
            let _ = std::fs::remove_file(&file.path);
        }
    }
    force_remove(&dir);
    result
}

/// Bytes in scratch folder `name` when above `warn_bytes` (0 disables).
pub fn oversized(workspace_root: &Path, name: &str, warn_bytes: u64) -> Option<u64> {
    oversized_dir(&workspace_root.join(SCRATCH_REL_DIR).join(name), warn_bytes)
}

/// Bytes in the scratch folder at `dir` when above `warn_bytes` (0 disables).
pub fn oversized_dir(dir: &Path, warn_bytes: u64) -> Option<u64> {
    if warn_bytes == 0 {
        return None;
    }
    let size = dir_size(dir);
    (size > warn_bytes).then_some(size)
}

/// What a sweep did (or, with `dry_run`, would do).
#[derive(Debug, Clone, Default)]
pub struct SweepReport {
    /// `(folder, bytes freed)` for every folder finished.
    pub folders: Vec<(String, u64)>,
    /// Folders left alone because their subject is active.
    pub skipped: Vec<String>,
    /// Leftover detached checkouts removed.
    pub checkouts: Vec<String>,
    /// Bytes moved to the archive.
    pub archived: u64,
}

impl SweepReport {
    pub fn freed(&self) -> u64 {
        self.folders.iter().map(|(_, b)| *b).sum()
    }
}

/// Finish every scratch folder for which `protected(name)` is false.
pub fn sweep_folders(
    workspace_root: &Path,
    keep_bytes: u64,
    protected: &dyn Fn(&str) -> bool,
    dry_run: bool,
) -> SweepReport {
    let mut report = SweepReport::default();
    let Ok(entries) = std::fs::read_dir(workspace_root.join(SCRATCH_REL_DIR)) else {
        return report;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for name in names {
        if protected(&name) {
            report.skipped.push(name);
            continue;
        }
        let done = finish(workspace_root, &name, keep_bytes, dry_run);
        if done.existed {
            report.archived += done.archived;
            report.folders.push((name, done.freed()));
        }
    }
    report
}

/// `1.5 GiB`-style size for messages.
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KiB", "MiB", "GiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}
