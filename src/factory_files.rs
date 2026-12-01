//! Factory files across PRISM upgrades.
//!
//! Prompt, agent, scaffold and workflow files are written from compiled defaults and never
//! overwritten when the user edited them. To tell an untouched older default (safe to upgrade)
//! from a real edit (kept), PRISM records the hash of what it wrote in
//! `.prism/state/factory-hashes.json` (path -> hash).
//!
//! - current == compiled default: `default` (and the record is brought up to date).
//! - current == recorded hash, differs from the default: `outdated` (upgraded on open).
//! - current != recorded hash: `modified`; the user's edit is kept.
//! - no record at all (a workspace from before this existed): the file counts as untouched when
//!   its hash matches any prior factory version in the embedded `factory_history.txt`
//!   (regenerate with `scripts/factory_history.py` at release).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Workspace-relative path of the record.
pub const HASHES_REL_PATH: &str = ".prism/state/factory-hashes.json";

const HISTORY: &str = include_str!("factory_history.txt");

/// FNV-1a 64-bit of `bytes` with CRLF normalised to LF, as 16 hex characters.
pub fn hash_bytes(bytes: &[u8]) -> String {
    let mut hash = crate::fingerprint::FNV_OFFSET_BASIS;
    let feed = |b: u8, hash: &mut u64| {
        *hash = (*hash ^ u64::from(b)).wrapping_mul(crate::fingerprint::FNV_PRIME_64);
    };
    let mut prev_cr = false;
    for &b in bytes {
        if prev_cr {
            if b != b'\n' {
                feed(b'\r', &mut hash);
            }
            prev_cr = false;
        }
        if b == b'\r' {
            prev_cr = true;
            continue;
        }
        feed(b, &mut hash);
    }
    if prev_cr {
        feed(b'\r', &mut hash);
    }
    format!("{hash:016x}")
}

fn history() -> &'static HashMap<&'static str, Vec<&'static str>> {
    static MAP: OnceLock<HashMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    MAP.get_or_init(|| {
        HISTORY
            .lines()
            .filter_map(|line| {
                let mut parts = line.split_whitespace();
                let path = parts.next()?;
                Some((path, parts.collect()))
            })
            .collect()
    })
}

/// Hashes of earlier factory versions of `rel` (embedded list).
pub fn prior_hashes(rel: &str) -> &'static [&'static str] {
    history().get(rel).map(Vec::as_slice).unwrap_or(&[])
}

/// How a workspace file relates to its compiled default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    Missing,
    /// Identical to the compiled default.
    Default,
    /// An untouched older factory version: upgraded on open.
    Outdated,
    /// Edited by the user.
    Modified,
}

/// The record of what PRISM wrote, loaded once and saved once.
pub struct Store {
    path: PathBuf,
    map: BTreeMap<String, String>,
    dirty: bool,
}

impl Store {
    pub fn load(workspace_root: &Path) -> Store {
        let path = workspace_root.join(HASHES_REL_PATH);
        let map = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Store {
            path,
            map,
            dirty: false,
        }
    }

    pub fn save(&mut self) {
        if !self.dirty {
            return;
        }
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(&self.map) {
            if crate::fs_util::atomic_write(&self.path, text.as_bytes()).is_ok() {
                self.dirty = false;
            }
        }
    }

    pub fn recorded(&self, rel: &str) -> Option<&str> {
        self.map.get(rel).map(String::as_str)
    }

    /// Record that PRISM wrote `bytes` as `rel`.
    pub fn record(&mut self, rel: &str, bytes: &[u8]) {
        let hash = hash_bytes(bytes);
        if self.map.get(rel) != Some(&hash) {
            self.map.insert(rel.to_string(), hash);
            self.dirty = true;
        }
    }

    /// State of `current` (None: no file) against `default`.
    pub fn state(&self, rel: &str, current: Option<&[u8]>, default: &[u8]) -> FileState {
        let Some(current) = current.filter(|c| !c.iter().all(u8::is_ascii_whitespace)) else {
            return FileState::Missing;
        };
        let now = hash_bytes(current);
        if now == hash_bytes(default) {
            return FileState::Default;
        }
        match self.recorded(rel) {
            Some(recorded) if recorded == now => FileState::Outdated,
            Some(_) => FileState::Modified,
            None if prior_hashes(rel).contains(&now.as_str()) => FileState::Outdated,
            None => FileState::Modified,
        }
    }

    /// Drop the record of `rel` (its file was removed).
    pub fn forget(&mut self, rel: &str) {
        if self.map.remove(rel).is_some() {
            self.dirty = true;
        }
    }

    /// Bring one file up to date: write it when missing or empty, upgrade it when it is an
    /// untouched older default, otherwise leave it. Returns what happened.
    pub fn sync(&mut self, workspace_root: &Path, rel: &str, default: &[u8]) -> SyncOutcome {
        let dest = workspace_root.join(rel);
        let current = std::fs::read(&dest).ok();
        let outcome = match self.state(rel, current.as_deref(), default) {
            FileState::Missing => SyncOutcome::Written,
            FileState::Outdated => SyncOutcome::Upgraded,
            FileState::Default => {
                self.record(rel, default);
                return SyncOutcome::Unchanged;
            }
            FileState::Modified => return SyncOutcome::Unchanged,
        };
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if crate::fs_util::atomic_write(&dest, default).is_err() {
            return SyncOutcome::Unchanged;
        }
        self.record(rel, default);
        outcome
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncOutcome {
    Written,
    Upgraded,
    Unchanged,
}

static UPGRADED: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());

/// Note that `files` of `workspace_root` were upgraded from an older factory version.
pub fn note_upgraded(workspace_root: &Path, files: &[String]) {
    let mut all = UPGRADED.lock().unwrap_or_else(|e| e.into_inner());
    for f in files {
        all.push((workspace_root.to_path_buf(), f.clone()));
    }
}

/// Take the files upgraded in `workspace_root` since the last call.
pub fn take_upgraded(workspace_root: &Path) -> Vec<String> {
    let mut all = UPGRADED.lock().unwrap_or_else(|e| e.into_inner());
    let (mine, rest): (Vec<_>, Vec<_>) = all.drain(..).partition(|(r, _)| r == workspace_root);
    *all = rest;
    let mut files: Vec<String> = mine.into_iter().map(|(_, f)| f).collect();
    files.sort();
    files.dedup();
    files
}

/// Sync a batch of `(workspace-relative path, default bytes)`. Returns `(written, upgraded)`.
pub fn sync_all<'a>(
    workspace_root: &Path,
    items: impl IntoIterator<Item = (String, &'a [u8])>,
) -> (Vec<String>, Vec<String>) {
    let mut store = Store::load(workspace_root);
    let (mut written, mut upgraded) = (Vec::new(), Vec::new());
    for (rel, default) in items {
        match store.sync(workspace_root, &rel, default) {
            SyncOutcome::Written => written.push(rel),
            SyncOutcome::Upgraded => upgraded.push(rel),
            SyncOutcome::Unchanged => {}
        }
    }
    store.save();
    note_upgraded(workspace_root, &upgraded);
    (written, upgraded)
}

/// Record files PRISM just wrote (restore).
pub fn record_written<'a>(
    workspace_root: &Path,
    items: impl IntoIterator<Item = (String, &'a [u8])>,
) {
    let mut store = Store::load(workspace_root);
    for (rel, bytes) in items {
        store.record(&rel, bytes);
    }
    store.save();
}

static PRUNED: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());

/// Take the template folders removed by [`prune_untouched`] in `workspace_root` since the last
/// call.
pub fn take_pruned(workspace_root: &Path) -> Vec<String> {
    let mut all = PRUNED.lock().unwrap_or_else(|e| e.into_inner());
    let (mine, rest): (Vec<_>, Vec<_>) = all.drain(..).partition(|(r, _)| r == workspace_root);
    *all = rest;
    let mut items: Vec<String> = mine.into_iter().map(|(_, f)| f).collect();
    items.sort();
    items.dedup();
    items
}

fn walk_rel(dir: &Path, base: &Path, out: &mut Vec<String>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            walk_rel(&path, base, out)?;
        } else if let Ok(rel) = path.strip_prefix(base) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

/// True when `workspace_root` is the PRISM source tree itself: its `.prism/scaffolds` and
/// `.prism/workflows` are the factory sources, never copies, and must not be pruned.
fn is_factory_source(workspace_root: &Path) -> bool {
    workspace_root.join("build.rs").is_file()
        && std::fs::read_to_string(workspace_root.join("Cargo.toml"))
            .is_ok_and(|t| t.contains("name = \"prism-core\""))
}

/// Remove untouched factory copies of template folders from a workspace. `base_rel` is the
/// workspace-relative template directory (`.prism/scaffolds`), `factory` the compiled files
/// `(path under base_rel, bytes)`. A folder (or a top-level file) goes only when it holds exactly
/// the factory files and every one is an untouched factory version (current default or a
/// recorded or historical hash); a folder with any edit, extra or missing file is kept whole.
/// Returns the workspace-relative paths removed (also noted for [`take_pruned`]).
pub fn prune_untouched(
    workspace_root: &Path,
    base_rel: &str,
    factory: &[(&str, &[u8])],
) -> Vec<String> {
    if is_factory_source(workspace_root) {
        return Vec::new();
    }
    let base = workspace_root.join(base_rel);
    if !base.is_dir() {
        return Vec::new();
    }
    let mut groups: BTreeMap<&str, Vec<(&str, &[u8])>> = BTreeMap::new();
    for (path, bytes) in factory {
        let key = path.split('/').next().unwrap_or(path);
        groups.entry(key).or_default().push((path, bytes));
    }
    let mut store = Store::load(workspace_root);
    let mut removed = Vec::new();
    for (key, files) in groups {
        let target = base.join(key);
        if !target.exists() {
            continue;
        }
        let mut on_disk = Vec::new();
        if target.is_dir() {
            let Ok(()) = walk_rel(&target, &base, &mut on_disk) else {
                continue;
            };
        } else {
            on_disk.push(key.to_string());
        }
        on_disk.sort();
        let mut expected: Vec<String> = files.iter().map(|(p, _)| p.to_string()).collect();
        expected.sort();
        if on_disk != expected {
            continue;
        }
        let untouched = files.iter().all(|(path, bytes)| {
            let rel = format!("{base_rel}/{path}");
            let current = std::fs::read(workspace_root.join(&rel)).ok();
            matches!(
                store.state(&rel, current.as_deref(), bytes),
                FileState::Default | FileState::Outdated
            )
        });
        if !untouched {
            continue;
        }
        let gone = if target.is_dir() {
            std::fs::remove_dir_all(&target)
        } else {
            std::fs::remove_file(&target)
        };
        if gone.is_err() {
            continue;
        }
        for (path, _) in &files {
            store.forget(&format!("{base_rel}/{path}"));
        }
        removed.push(format!("{base_rel}/{key}"));
    }
    store.save();
    if !removed.is_empty() {
        let _ = std::fs::remove_dir(&base); // only when now empty
        let mut all = PRUNED.lock().unwrap_or_else(|e| e.into_inner());
        for r in &removed {
            all.push((workspace_root.to_path_buf(), r.clone()));
        }
    }
    removed
}
