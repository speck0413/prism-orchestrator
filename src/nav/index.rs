//! The symbol index behind `prism nav`: every definition of the code files of a checkout, kept in
//! `.prism/cache/nav/<checkout>/names.tsv` sorted by name (so one name is found by binary search
//! without parsing the file). Built lazily by universal-ctags, or by the built-in scanner when
//! ctags is missing, and then updated incrementally: only the files `git diff` names since the
//! commit the index was built at, plus the files that were uncommitted or untracked then or now.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::scan;
use super::tools::Tools;
use crate::process_util::{command, run_command_isolated};

const VERSION: u32 = 1;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// One definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    /// `fn`, `type`, `macro`, `module`, `var` or `member`.
    pub kind: String,
    pub path: String,
    pub line: usize,
    /// Last line of the definition when the backend said (0 = unknown).
    pub end: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Meta {
    version: u32,
    /// `ctags` or `builtin`.
    backend: String,
    /// The commit the index was last brought up to.
    base: String,
    /// Tracked files that differed from `base` when the index was written.
    dirty: Vec<String>,
    /// Untracked code files that were indexed.
    untracked: Vec<String>,
    files: usize,
    symbols: usize,
    built_unix: u64,
}

/// How the index was obtained this time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refresh {
    /// Nothing changed since it was written.
    Cached,
    /// This many files were scanned again.
    Updated(usize),
    /// Built from scratch (this many files).
    Built(usize),
}

pub struct Index {
    data: String,
    pub backend: String,
    pub refresh: Refresh,
    pub files: usize,
}

/// `git <args>` in `root`; stdout when it succeeded.
pub fn git(root: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = command("git");
    cmd.arg("-C").arg(root).args(args);
    let out = run_command_isolated(&mut cmd, Some(Duration::from_secs(180)), None).ok()?;
    out.success().then_some(out.stdout)
}

fn nul_list(text: &str) -> Vec<String> {
    text.split('\0')
        .filter(|s| !s.is_empty())
        .map(|s| s.replace('\\', "/"))
        .collect()
}

/// Files of the checkout: tracked and untracked-but-not-ignored (git), or a directory walk when
/// the folder is not a repository.
pub fn list_files(root: &Path) -> Vec<String> {
    if let Some(text) = git(root, &["ls-files", "-z", "-co", "--exclude-standard"]) {
        let mut v = nul_list(&text);
        v.retain(|p| root.join(p).is_file());
        v.sort();
        v.dedup();
        return v;
    }
    let mut out = Vec::new();
    walk(root, root, &mut out, 0);
    out.sort();
    out
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>, depth: usize) {
    if depth > 24 {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_dir() {
            if matches!(
                name.as_str(),
                ".git" | "node_modules" | "target" | ".prism" | "dist" | "__pycache__" | ".venv"
            ) {
                continue;
            }
            walk(root, &path, out, depth + 1);
        } else if ft.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

fn normalize_kind(raw: &str) -> Option<&'static str> {
    Some(match raw {
        "function" | "method" | "prototype" | "func" | "procedure" | "subroutine"
        | "constructor" | "destructor" | "operator" | "signature" | "fn" | "task" => "fn",
        "class" | "struct" | "union" | "enum" | "typedef" | "interface" | "trait" | "type"
        | "record" | "alias" | "typealias" | "protocol" | "object" | "impl" | "implementation"
        | "enumeration" | "delegate" | "mod_type" | "unit" => "type",
        "macro" | "define" => "macro",
        "module" | "mod" | "namespace" | "package" | "submodule" => "module",
        "variable" | "constant" | "externvar" | "const" | "static" | "var" => "var",
        "field" | "member" | "property" | "enumerator" | "attribute" => "member",
        _ => return None,
    })
}

/// Rows from universal-ctags' tag output (`name<TAB>path<TAB>12;"<TAB>function<TAB>line:12...`).
pub fn parse_ctags(text: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    for l in text.lines() {
        if l.starts_with("!_") || l.is_empty() {
            continue;
        }
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() < 3 {
            continue;
        }
        let path = f[1].trim_start_matches("./").replace('\\', "/");
        let mut line = f[2]
            .split(';')
            .next()
            .and_then(|n| n.trim().parse::<usize>().ok())
            .unwrap_or(0);
        let mut end = 0usize;
        let mut kind: Option<&str> = None;
        for field in &f[3..] {
            if let Some(v) = field.strip_prefix("line:") {
                line = v.parse().unwrap_or(line);
            } else if let Some(v) = field.strip_prefix("end:") {
                end = v.parse().unwrap_or(0);
            } else if let Some(v) = field.strip_prefix("kind:") {
                kind = Some(v);
            } else if !field.contains(':') && kind.is_none() {
                kind = Some(field);
            }
        }
        let Some(kind) = kind.and_then(normalize_kind) else {
            continue;
        };
        if line == 0 || f[0].is_empty() {
            continue;
        }
        rows.push(Row {
            name: f[0].to_string(),
            kind: kind.to_string(),
            path,
            line,
            end,
        });
    }
    rows
}

fn run_ctags(tools: &Tools, root: &Path, files: &[String], scratch: &Path) -> Option<Vec<Row>> {
    let ctags = tools.ctags.as_ref()?;
    std::fs::create_dir_all(scratch).ok()?;
    let list = scratch.join(format!("files-{}.txt", std::process::id()));
    std::fs::write(&list, files.join("\n")).ok()?;
    let mut cmd = command(ctags);
    cmd.current_dir(root)
        .args([
            "--fields=+nKSe",
            "--excmd=number",
            "--sort=no",
            "-f",
            "-",
            "-L",
        ])
        .arg(&list);
    let out = run_command_isolated(&mut cmd, Some(Duration::from_secs(1800)), None);
    let _ = std::fs::remove_file(&list);
    let out = out.ok()?;
    if !out.success() && out.stdout.is_empty() {
        return None;
    }
    Some(parse_ctags(&out.stdout))
}

/// The built-in scanner over `files`, in parallel.
pub fn scan_builtin(root: &Path, files: &[String]) -> Vec<Row> {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 16);
    let chunk = files.len().div_ceil(threads).max(1);
    let mut rows: Vec<Row> = Vec::new();
    std::thread::scope(|s| {
        let handles: Vec<_> = files
            .chunks(chunk)
            .map(|part| {
                s.spawn(move || {
                    let mut out = Vec::new();
                    for rel in part {
                        out.extend(scan_file(root, rel));
                    }
                    out
                })
            })
            .collect();
        for h in handles {
            if let Ok(v) = h.join() {
                rows.extend(v);
            }
        }
    });
    rows
}

/// Definitions of one file with the built-in scanner.
pub fn scan_file(root: &Path, rel: &str) -> Vec<Row> {
    let Some(lang) = scan::lang_of(rel) else {
        return Vec::new();
    };
    let path = root.join(rel);
    match std::fs::metadata(&path) {
        Ok(m) if m.is_file() && m.len() <= MAX_FILE_BYTES => {}
        _ => return Vec::new(),
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    if bytes.iter().take(4096).any(|b| *b == 0) {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    scan::scan_text(lang, &text)
        .into_iter()
        .map(|s| Row {
            name: s.name,
            kind: s.kind.to_string(),
            path: rel.to_string(),
            line: s.line,
            end: 0,
        })
        .collect()
}

/// Rows of `files` from the best backend: ctags when present (and working), else the scanner.
fn scan_files(
    tools: &Tools,
    root: &Path,
    files: &[String],
    scratch: &Path,
) -> (Vec<Row>, &'static str) {
    if tools.ctags.is_some() {
        if let Some(rows) = run_ctags(tools, root, files, scratch) {
            return (rows, "ctags");
        }
    }
    (scan_builtin(root, files), "builtin")
}

fn render(rows: &mut Vec<Row>) -> String {
    rows.sort_by(|a, b| {
        (&a.name, &a.path, a.line, &a.kind).cmp(&(&b.name, &b.path, b.line, &b.kind))
    });
    rows.dedup();
    let mut out = String::with_capacity(rows.len() * 48);
    for r in rows.iter() {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\n",
            r.name, r.kind, r.path, r.line, r.end
        ));
    }
    out
}

fn parse_line(l: &str) -> Option<Row> {
    let mut it = l.split('\t');
    Some(Row {
        name: it.next()?.to_string(),
        kind: it.next()?.to_string(),
        path: it.next()?.to_string(),
        line: it.next()?.parse().ok()?,
        end: it.next()?.parse().ok()?,
    })
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn load(dir: &Path) -> Option<(Meta, String)> {
    let meta: Meta =
        serde_json::from_str(&std::fs::read_to_string(dir.join("meta.json")).ok()?).ok()?;
    if meta.version != VERSION {
        return None;
    }
    let data = std::fs::read_to_string(dir.join("names.tsv")).ok()?;
    Some((meta, data))
}

fn store(dir: &Path, meta: &Meta, data: &str) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let _ = crate::fs_util::atomic_write(&dir.join("names.tsv"), data.as_bytes());
    if let Ok(text) = serde_json::to_string(meta) {
        let _ = crate::fs_util::atomic_write(&dir.join("meta.json"), text.as_bytes());
    }
}

/// An index written for another checkout of the same repository (a sibling worktree): the
/// cheapest start for a new one, since only the difference has to be scanned.
fn seed_from_sibling(dir: &Path, backend: &str) -> Option<(Meta, String)> {
    let parent = dir.parent()?;
    let mut best: Option<(Meta, String)> = None;
    for entry in std::fs::read_dir(parent).ok()?.flatten() {
        if entry.path() == dir || !entry.path().is_dir() {
            continue;
        }
        if let Some((meta, data)) = load(&entry.path()) {
            if meta.backend == backend
                && best
                    .as_ref()
                    .map_or(true, |(b, _)| meta.built_unix > b.built_unix)
            {
                best = Some((meta, data));
            }
        }
    }
    best
}

fn is_code(p: &str) -> bool {
    scan::is_code_file(p)
}

/// The index of the checkout at `root`, built or brought up to date. `cache` is where it is kept
/// (`None` = not kept; it is rebuilt every time).
pub fn ensure(root: &Path, cache: Option<&Path>, tools: &Tools) -> Index {
    let head = git(root, &["rev-parse", "HEAD"]).map(|s| s.trim().to_string());
    let backend_wanted = if tools.ctags.is_some() {
        "ctags"
    } else {
        "builtin"
    };
    let scratch = cache
        .map(Path::to_path_buf)
        .unwrap_or_else(|| std::env::temp_dir().join("prism-nav"));
    let loaded = cache.and_then(|dir| load(dir).or_else(|| seed_from_sibling(dir, backend_wanted)));

    if let (Some(head), Some((meta, data))) = (head.as_ref(), loaded.as_ref()) {
        if meta.backend == backend_wanted {
            if let Some(index) = update(root, head, meta, data, tools, cache, &scratch) {
                return index;
            }
        }
    } else if head.is_none() {
        // Not a repository: reuse a recent index, else rebuild.
        if let Some((meta, data)) = loaded {
            if meta.backend == backend_wanted && now_unix().saturating_sub(meta.built_unix) < 30 {
                return Index {
                    data,
                    backend: meta.backend,
                    refresh: Refresh::Cached,
                    files: meta.files,
                };
            }
        }
    }
    build(root, head.as_deref(), tools, cache, &scratch)
}

fn build(
    root: &Path,
    head: Option<&str>,
    tools: &Tools,
    cache: Option<&Path>,
    scratch: &Path,
) -> Index {
    let files: Vec<String> = list_files(root)
        .into_iter()
        .filter(|p| is_code(p))
        .collect();
    let (mut rows, backend) = scan_files(tools, root, &files, scratch);
    let data = render(&mut rows);
    let (dirty, untracked) = match head {
        Some(_) => dirty_and_untracked(root),
        None => (Vec::new(), Vec::new()),
    };
    let meta = Meta {
        version: VERSION,
        backend: backend.to_string(),
        base: head.unwrap_or_default().to_string(),
        dirty,
        untracked,
        files: files.len(),
        symbols: rows.len(),
        built_unix: now_unix(),
    };
    if let Some(dir) = cache {
        store(dir, &meta, &data);
    }
    Index {
        data,
        backend: backend.to_string(),
        refresh: Refresh::Built(files.len()),
        files: files.len(),
    }
}

fn dirty_and_untracked(root: &Path) -> (Vec<String>, Vec<String>) {
    let dirty = git(root, &["diff", "--name-only", "-z", "--no-renames", "HEAD"])
        .map(|t| nul_list(&t))
        .unwrap_or_default();
    let untracked = git(root, &["ls-files", "-z", "-o", "--exclude-standard"])
        .map(|t| nul_list(&t))
        .unwrap_or_default();
    (
        dirty.into_iter().filter(|p| is_code(p)).collect(),
        untracked.into_iter().filter(|p| is_code(p)).collect(),
    )
}

fn update(
    root: &Path,
    head: &str,
    meta: &Meta,
    data: &str,
    tools: &Tools,
    cache: Option<&Path>,
    scratch: &Path,
) -> Option<Index> {
    let since_base = git(
        root,
        &["diff", "--name-only", "-z", "--no-renames", &meta.base],
    )?;
    let (dirty_now, untracked_now) = dirty_and_untracked(root);
    let mut changed: BTreeSet<String> = nul_list(&since_base)
        .into_iter()
        .filter(|p| is_code(p))
        .collect();
    changed.extend(meta.dirty.iter().cloned());
    changed.extend(meta.untracked.iter().cloned());
    changed.extend(untracked_now.iter().cloned());
    let same_state =
        meta.base == head && dirty_now == meta.dirty && untracked_now == meta.untracked;
    if changed.is_empty() && same_state {
        return Some(Index {
            data: data.to_string(),
            backend: meta.backend.clone(),
            refresh: Refresh::Cached,
            files: meta.files,
        });
    }
    if changed.len() > (meta.files / 3).max(400) {
        return None;
    }
    let rescan: Vec<String> = changed
        .iter()
        .filter(|p| root.join(p).is_file())
        .cloned()
        .collect();
    let (mut fresh, _) = scan_files(tools, root, &rescan, scratch);
    let mut rows: Vec<Row> = data
        .lines()
        .filter_map(parse_line)
        .filter(|r| !changed.contains(&r.path))
        .collect();
    rows.append(&mut fresh);
    let text = render(&mut rows);
    let files = list_files(root).iter().filter(|p| is_code(p)).count();
    let new_meta = Meta {
        version: VERSION,
        backend: meta.backend.clone(),
        base: head.to_string(),
        dirty: dirty_now,
        untracked: untracked_now,
        files,
        symbols: rows.len(),
        built_unix: now_unix(),
    };
    if let Some(dir) = cache {
        store(dir, &new_meta, &text);
    }
    Some(Index {
        data: text,
        backend: meta.backend.clone(),
        refresh: Refresh::Updated(rescan.len()),
        files,
    })
}

fn line_bounds(b: &[u8], pos: usize) -> (usize, usize) {
    let start = b[..pos]
        .iter()
        .rposition(|c| *c == b'\n')
        .map_or(0, |i| i + 1);
    let end = b[start..]
        .iter()
        .position(|c| *c == b'\n')
        .map_or(b.len(), |i| start + i);
    (start, end)
}

fn name_of(line: &[u8]) -> &[u8] {
    let end = line.iter().position(|c| *c == b'\t').unwrap_or(line.len());
    &line[..end]
}

impl Index {
    /// An index over rows already in memory (tests and the scanner on a single file).
    pub fn from_rows(mut rows: Vec<Row>) -> Index {
        let files = rows.iter().map(|r| &r.path).collect::<BTreeSet<_>>().len();
        Index {
            data: render(&mut rows),
            backend: "builtin".into(),
            refresh: Refresh::Built(files),
            files,
        }
    }

    /// Every definition named exactly `name`.
    pub fn lookup(&self, name: &str) -> Vec<Row> {
        let b = self.data.as_bytes();
        let target = name.as_bytes();
        let (mut lo, mut hi) = (0usize, b.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            let (ls, le) = line_bounds(b, mid);
            if name_of(&b[ls..le]) < target {
                lo = (le + 1).min(b.len());
            } else {
                hi = ls;
            }
        }
        let mut out = Vec::new();
        let mut pos = lo;
        while pos < b.len() {
            let le = b[pos..]
                .iter()
                .position(|c| *c == b'\n')
                .map_or(b.len(), |i| pos + i);
            if name_of(&b[pos..le]) != target {
                break;
            }
            if let Some(r) = std::str::from_utf8(&b[pos..le]).ok().and_then(parse_line) {
                out.push(r);
            }
            pos = le + 1;
        }
        out
    }

    /// Definitions whose name contains `text` (case-insensitive), at most `limit`.
    pub fn search(&self, text: &str, limit: usize) -> Vec<Row> {
        let needle = text.to_lowercase();
        let mut out = Vec::new();
        for l in self.data.lines() {
            let name = l.split('\t').next().unwrap_or("");
            if name.to_lowercase().contains(&needle) {
                if let Some(r) = parse_line(l) {
                    out.push(r);
                    if out.len() >= limit {
                        break;
                    }
                }
            }
        }
        out
    }

    /// Definitions in files at or under `prefix` (a file or a directory).
    pub fn under(&self, prefix: &str, limit: usize) -> Vec<Row> {
        let dir = format!("{}/", prefix.trim_end_matches('/'));
        let mut out = Vec::new();
        for l in self.data.lines() {
            if let Some(r) = parse_line(l) {
                if r.path == prefix || r.path.starts_with(&dir) {
                    out.push(r);
                    if out.len() >= limit {
                        break;
                    }
                }
            }
        }
        out
    }
}

/// Where the index of the checkout `toplevel` lives under the workspace's cache.
pub fn cache_dir(workspace_root: &Path, toplevel: &Path) -> PathBuf {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in toplevel.to_string_lossy().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    workspace_root
        .join(".prism")
        .join("cache")
        .join("nav")
        .join(format!("{h:016x}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctags_lines_become_rows() {
        let text = "!_TAG_FILE_FORMAT\t2\t/x/\nadd\tsrc/a.c\t5;\"\tfunction\tline:5\tsignature:(int a)\tend:9\nPoint\t./src/a.h\t2;\"\tstruct\tline:2\nx\tsrc/a.c\t3;\"\tlocal\tline:3\nSIZE\tsrc/a.h\t1;\"\tmacro\tline:1\n";
        let rows = parse_ctags(text);
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[0],
            Row {
                name: "add".into(),
                kind: "fn".into(),
                path: "src/a.c".into(),
                line: 5,
                end: 9
            }
        );
        assert_eq!(rows[1].path, "src/a.h");
        assert_eq!(rows[1].kind, "type");
        assert_eq!(rows[2].kind, "macro");
    }

    #[test]
    fn lookup_finds_exact_names_by_binary_search() {
        let mk = |n: &str, p: &str, l: usize| Row {
            name: n.into(),
            kind: "fn".into(),
            path: p.into(),
            line: l,
            end: 0,
        };
        let rows: Vec<Row> = (0..500)
            .map(|i| mk(&format!("fn_{i:04}"), "a.c", i + 1))
            .chain([
                mk("dup", "b.c", 1),
                mk("dup", "a.c", 9),
                mk("zzz", "z.c", 1),
                mk("a", "a.c", 1),
            ])
            .collect();
        let idx = Index::from_rows(rows);
        assert_eq!(idx.lookup("fn_0250").len(), 1);
        assert_eq!(idx.lookup("dup").len(), 2);
        assert_eq!(idx.lookup("dup")[0].path, "a.c");
        assert!(idx.lookup("missing").is_empty());
        assert_eq!(idx.lookup("a").len(), 1);
        assert_eq!(idx.lookup("zzz").len(), 1);
        assert_eq!(idx.search("FN_049", 10).len(), 10);
        assert_eq!(idx.under("b.c", 10).len(), 1);
    }
}
