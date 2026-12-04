//! Git reads and the simple initial-commit write, in-process with `libgit2` (the vendored `git2`
//! crate), so PRISM does not start a `git` child process for them (on Windows every child costs
//! time and some open windows).
//!
//! What stays on the `git` command line, on purpose: worktree add/remove, merge, rebase, push,
//! branch writes, and any commit made in a repository the user owns (their hooks must run; libgit2
//! does not run hooks). Reads here never write: no index refresh, no lock files.

use git2::{BranchType, ErrorCode, IndexAddOption, Repository, Signature, Sort, StatusOptions};
use std::path::{Path, PathBuf};

/// Identity used for a commit when the user's git configuration has none (same as the CLI path).
pub const FALLBACK_NAME: &str = "PRISM Orchestrator";
pub const FALLBACK_EMAIL: &str = "prism@local.dev";

fn err(what: &str, e: git2::Error) -> String {
    format!("git {what}: {}", e.message())
}

/// The repository `dir` belongs to (searching upward like `git` does).
fn discover(dir: &Path) -> Result<Repository, String> {
    Repository::discover(dir).map_err(|e| err("discover", e))
}

/// True when `dir` is inside a git repository (`git rev-parse --git-dir` succeeds).
pub fn is_repo(dir: &Path) -> bool {
    Repository::discover(dir).is_ok()
}

/// `git rev-parse --abbrev-ref HEAD`: the branch name, `HEAD` when detached. Errors on a
/// repository with no commit yet, like the command.
pub fn current_branch(dir: &Path) -> Result<String, String> {
    let repo = discover(dir)?;
    let head = repo.head().map_err(|e| err("head", e))?;
    if head.is_branch() {
        Ok(head.shorthand().unwrap_or("HEAD").to_string())
    } else {
        Ok("HEAD".to_string())
    }
}

/// `git rev-parse [--short] HEAD`.
pub fn head_sha(dir: &Path, short: bool) -> Result<String, String> {
    let repo = discover(dir)?;
    let commit = repo
        .head()
        .and_then(|h| h.peel_to_commit())
        .map_err(|e| err("head", e))?;
    if short {
        let buf = commit
            .as_object()
            .short_id()
            .map_err(|e| err("short id", e))?;
        Ok(buf.as_str().unwrap_or_default().to_string())
    } else {
        Ok(commit.id().to_string())
    }
}

/// True when the full ref name (`refs/heads/x`, `MERGE_HEAD`) resolves
/// (`git rev-parse --verify --quiet <ref>`).
pub fn ref_exists(dir: &Path, full_ref: &str) -> bool {
    discover(dir)
        .map(|repo| repo.revparse_single(full_ref).is_ok())
        .unwrap_or(false)
}

/// True when the local branch exists.
pub fn branch_exists(dir: &Path, branch: &str) -> bool {
    discover(dir)
        .map(|repo| repo.find_branch(branch, BranchType::Local).is_ok())
        .unwrap_or(false)
}

/// `git rev-parse --path-format=absolute --git-common-dir`: the shared `.git` directory (the
/// main checkout's, from inside a linked worktree). Without a trailing separator.
pub fn common_dir(dir: &Path) -> Option<PathBuf> {
    let repo = discover(dir).ok()?;
    let raw = repo.commondir().to_path_buf();
    let text = raw.to_string_lossy();
    let trimmed = text.trim_end_matches(['/', '\\']);
    let path = PathBuf::from(trimmed);
    Some(if path.is_absolute() {
        path
    } else {
        std::fs::canonicalize(&path).unwrap_or(path)
    })
}

/// `git check-ignore -q -- rel`: true when `.gitignore` rules ignore the path. A tracked file is
/// never ignored (the command says so too).
pub fn is_ignored(dir: &Path, rel: &str) -> bool {
    let Ok(repo) = discover(dir) else {
        return false;
    };
    // libgit2 wants a clean repository-relative path: no `./`, no `..`, not absolute.
    let rel = rel.trim_start_matches("./");
    if rel.is_empty() || Path::new(rel).is_absolute() || rel.split(['/', '\\']).any(|c| c == "..") {
        return false;
    }
    if let Ok(index) = repo.index() {
        if index.get_path(Path::new(rel), 0).is_some() {
            return false;
        }
    }
    repo.is_path_ignored(rel).unwrap_or(false)
}

/// True when the checkout at `dir` is a sparse checkout (`core.sparseCheckout`, or a
/// `sparse-checkout` file in its own git directory). libgit2 ignores sparse checkout: every file
/// outside the set looks deleted, so reads and writes that would misreport use the `git` command
/// line instead (see [`status_entries`], [`diff_workdir_patch`], [`commit_all`]). The sparse
/// index is never enabled by PRISM, which libgit2 cannot read at all.
pub fn is_sparse(dir: &Path) -> bool {
    let Ok(repo) = discover(dir) else {
        return false;
    };
    if repo.path().join("info").join("sparse-checkout").is_file() {
        return true;
    }
    repo.config()
        .ok()
        .and_then(|c| c.get_bool("core.sparseCheckout").ok())
        .unwrap_or(false)
}

/// `git <args>` in `dir`, without taking optional locks (a read must not write the index).
fn git_cli(dir: &Path, args: &[&str]) -> Result<std::process::Output, String> {
    crate::process_util::command("git")
        .arg("--no-optional-locks")
        .args(args)
        .current_dir(dir)
        .output()
        .map_err(|e| format!("git {}: {e}", args.first().copied().unwrap_or("")))
}

fn git_cli_ok(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = git_cli(dir, args)?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!(
            "git {}: {}",
            args.first().copied().unwrap_or(""),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// `git status --porcelain` through the command line (sparse checkouts). The `-z` form is parsed
/// and renames are shown as `old -> new`, like the libgit2 path.
fn status_entries_cli(dir: &Path, untracked_all: bool) -> Result<Vec<StatusEntry>, String> {
    let untracked = if untracked_all {
        "--untracked-files=all"
    } else {
        "--untracked-files=normal"
    };
    let text = git_cli_ok(dir, &["status", "--porcelain=v1", "-z", untracked])?;
    let mut parts = text.split('\0').filter(|p| !p.is_empty());
    let mut out = Vec::new();
    while let Some(part) = parts.next() {
        if part.len() < 4 {
            continue;
        }
        let (code, path) = part.split_at(2);
        let path = path[1..].to_string();
        let path = if code.contains('R') || code.contains('C') {
            // `-z` puts the original path in the next field.
            match parts.next() {
                Some(old) => format!("{old} -> {path}"),
                None => path,
            }
        } else {
            path
        };
        out.push(StatusEntry {
            code: code.to_string(),
            path,
        });
    }
    out.sort_by_key(|e| e.code == "??");
    Ok(out)
}

/// One `git status --porcelain` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusEntry {
    /// The two status letters (`" M"`, `"A "`, `"??"`, `"R "`, `"UU"`), untrimmed.
    pub code: String,
    /// The path (`old -> new` for a staged rename).
    pub path: String,
}

impl StatusEntry {
    /// The `git status --porcelain` line.
    pub fn porcelain_line(&self) -> String {
        format!("{} {}", self.code, self.path)
    }
}

/// `git status --porcelain` (`untracked_all`: `--untracked-files=all`, every untracked file
/// listed instead of its folder). Staged renames are detected like the command does.
pub fn status_entries(dir: &Path, untracked_all: bool) -> Result<Vec<StatusEntry>, String> {
    use git2::Status as S;
    if is_sparse(dir) {
        return status_entries_cli(dir, untracked_all);
    }
    let repo = discover(dir)?;
    let mut opts = StatusOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(untracked_all)
        .include_ignored(false)
        .renames_head_to_index(true);
    let statuses = repo
        .statuses(Some(&mut opts))
        .map_err(|e| err("status", e))?;
    let mut out = Vec::new();
    for entry in statuses.iter() {
        let flags = entry.status();
        if flags.is_ignored() || flags.is_empty() {
            continue;
        }
        let (x, y) = if flags.contains(S::CONFLICTED) {
            ('U', 'U')
        } else if flags == S::WT_NEW {
            ('?', '?')
        } else {
            let x = if flags.contains(S::INDEX_NEW) {
                'A'
            } else if flags.contains(S::INDEX_MODIFIED) {
                'M'
            } else if flags.contains(S::INDEX_DELETED) {
                'D'
            } else if flags.contains(S::INDEX_RENAMED) {
                'R'
            } else if flags.contains(S::INDEX_TYPECHANGE) {
                'T'
            } else {
                ' '
            };
            let y = if flags.contains(S::WT_MODIFIED) {
                'M'
            } else if flags.contains(S::WT_DELETED) {
                'D'
            } else if flags.contains(S::WT_TYPECHANGE) {
                'T'
            } else if flags.contains(S::WT_RENAMED) {
                'R'
            } else {
                ' '
            };
            (x, y)
        };
        let path = match entry.head_to_index() {
            Some(delta) if flags.contains(S::INDEX_RENAMED) => {
                let old = delta.old_file().path().map(|p| p.to_string_lossy());
                let new = delta.new_file().path().map(|p| p.to_string_lossy());
                match (old, new) {
                    (Some(o), Some(n)) => format!("{o} -> {n}"),
                    _ => entry.path().unwrap_or_default().to_string(),
                }
            }
            _ => entry.path().unwrap_or_default().to_string(),
        };
        out.push(StatusEntry {
            code: format!("{x}{y}"),
            path,
        });
    }
    // The command lists tracked changes first, then untracked files (each group by path).
    out.sort_by_key(|e| e.code == "??");
    Ok(out)
}

/// `git diff`: the unified patch of the working tree against the index (untracked files not
/// included), in the command's text format. No rename detection applies to this comparison, so it
/// matches the command.
pub fn diff_workdir_patch(dir: &Path) -> Result<String, String> {
    if is_sparse(dir) {
        return git_cli_ok(dir, &["diff", "--no-color", "--no-ext-diff"]);
    }
    let repo = discover(dir)?;
    let diff = repo
        .diff_index_to_workdir(None, None)
        .map_err(|e| err("diff", e))?;
    let mut text = String::new();
    diff.print(git2::DiffFormat::Patch, |_delta, _hunk, line| {
        match line.origin() {
            origin @ ('+' | '-' | ' ') => {
                text.push(origin);
                text.push_str(&String::from_utf8_lossy(line.content()));
            }
            // File and hunk headers carry their own text and newline.
            'F' | 'H' => text.push_str(&String::from_utf8_lossy(line.content())),
            _ => {}
        }
        true
    })
    .map_err(|e| err("diff", e))?;
    Ok(text)
}

/// True when the repository has a promisor remote (a partial clone: blobs outside what was
/// asked for are fetched one by one on demand). `git grep`, `log -p`, `blame` and `show` on such
/// a repository fetch silently unless `GIT_NO_LAZY_FETCH=1` is set (Git 2.45 and newer).
pub fn has_promisor_remote(dir: &Path) -> bool {
    let Ok(repo) = discover(dir) else {
        return false;
    };
    let Ok(cfg) = repo.config() else {
        return false;
    };
    if cfg.get_string("extensions.partialclone").is_ok() {
        return true;
    }
    let Ok(mut entries) = cfg.entries(Some(r"remote\..*\.promisor")) else {
        return false;
    };
    while let Some(Ok(entry)) = entries.next() {
        if entry
            .value()
            .is_ok_and(|v| v.trim().eq_ignore_ascii_case("true"))
        {
            return true;
        }
    }
    false
}

/// What a path is in `HEAD`'s tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeEntryKind {
    Dir,
    File,
}

/// What `rel` is in `HEAD`'s tree, or `None` when it is not there (or the folder is not a
/// repository with a commit). Reads tree objects only, so it works in sparse and partial
/// checkouts.
pub fn head_entry_kind(dir: &Path, rel: &str) -> Option<TreeEntryKind> {
    let repo = discover(dir).ok()?;
    let tree = repo.head().ok()?.peel_to_tree().ok()?;
    let entry = tree.get_path(Path::new(rel)).ok()?;
    match entry.kind() {
        Some(git2::ObjectType::Tree) => Some(TreeEntryKind::Dir),
        Some(git2::ObjectType::Blob) => Some(TreeEntryKind::File),
        _ => None,
    }
}

/// Every file path of `HEAD`'s tree, in tree order (`git ls-tree -r --name-only HEAD`).
pub fn head_paths(dir: &Path) -> Result<Vec<String>, String> {
    let repo = discover(dir)?;
    let tree = repo
        .head()
        .and_then(|h| h.peel_to_tree())
        .map_err(|e| err("head", e))?;
    let mut out = Vec::new();
    tree.walk(git2::TreeWalkMode::PreOrder, |root, entry| {
        if entry.kind() == Some(git2::ObjectType::Blob) {
            if let Ok(name) = entry.name() {
                out.push(format!("{root}{name}"));
            }
        }
        git2::TreeWalkResult::Ok
    })
    .map_err(|e| err("tree walk", e))?;
    Ok(out)
}

/// One child of a folder in `HEAD`'s tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeChild {
    pub name: String,
    pub is_dir: bool,
    /// Files in it, all the way down (1 for a file).
    pub files: usize,
}

/// The children of folder `rel` (`""` = the top) in `HEAD`'s tree, folders first, then by name,
/// each with the number of files below it. Reads tree objects only.
pub fn head_tree_children(dir: &Path, rel: &str) -> Result<Vec<TreeChild>, String> {
    let repo = discover(dir)?;
    let top = repo
        .head()
        .and_then(|h| h.peel_to_tree())
        .map_err(|e| err("head", e))?;
    let tree = if rel.is_empty() {
        top
    } else {
        let entry = top
            .get_path(Path::new(rel))
            .map_err(|_| format!("`{rel}` is not in the repository."))?;
        entry
            .to_object(&repo)
            .and_then(|o| o.peel_to_tree())
            .map_err(|_| format!("`{rel}` is a file, not a folder."))?
    };
    let mut out = Vec::new();
    for entry in tree.iter() {
        let Ok(name) = entry.name() else { continue };
        match entry.kind() {
            Some(git2::ObjectType::Tree) => {
                let mut files = 0usize;
                if let Ok(sub) = entry.to_object(&repo).and_then(|o| o.peel_to_tree()) {
                    let _ = sub.walk(git2::TreeWalkMode::PreOrder, |_, e| {
                        if e.kind() == Some(git2::ObjectType::Blob) {
                            files += 1;
                        }
                        git2::TreeWalkResult::Ok
                    });
                }
                out.push(TreeChild {
                    name: name.to_string(),
                    is_dir: true,
                    files,
                });
            }
            Some(git2::ObjectType::Blob) => out.push(TreeChild {
                name: name.to_string(),
                is_dir: false,
                files: 1,
            }),
            _ => {}
        }
    }
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

/// `git tag --list <glob> --sort=-creatordate`: newest first (an annotated tag's own date, else
/// its commit's), ties by name.
pub fn tags_newest_first(dir: &Path, glob: &str) -> Result<Vec<String>, String> {
    let repo = discover(dir)?;
    let names = repo.tag_names(Some(glob)).map_err(|e| err("tag", e))?;
    let mut dated: Vec<(i64, String)> = names
        .iter()
        .flatten()
        .flatten()
        .map(|name| {
            let when = repo
                .revparse_single(&format!("refs/tags/{name}"))
                .ok()
                .and_then(|obj| match obj.as_tag() {
                    Some(tag) => tag.tagger().map(|t| t.when().seconds()),
                    None => obj.peel_to_commit().ok().map(|c| c.time().seconds()),
                })
                .unwrap_or(0);
            (when, name.to_string())
        })
        .collect();
    dated.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    Ok(dated.into_iter().map(|(_, n)| n).collect())
}

/// `git log -n <n> --pretty=format:%s`: commit subjects, newest first. Empty for a repository
/// with no commit.
pub fn log_subjects(dir: &Path, n: usize) -> Result<Vec<String>, String> {
    let repo = discover(dir)?;
    let mut walk = repo.revwalk().map_err(|e| err("log", e))?;
    walk.set_sorting(Sort::TIME).map_err(|e| err("log", e))?;
    match walk.push_head() {
        Ok(()) => {}
        Err(e) if e.code() == ErrorCode::UnbornBranch || e.code() == ErrorCode::NotFound => {
            return Ok(Vec::new());
        }
        Err(e) => return Err(err("log", e)),
    }
    let mut out = Vec::new();
    for oid in walk.take(n) {
        let oid = oid.map_err(|e| err("log", e))?;
        let commit = repo.find_commit(oid).map_err(|e| err("log", e))?;
        out.push(
            commit
                .summary()
                .ok()
                .flatten()
                .unwrap_or_default()
                .to_string(),
        );
    }
    Ok(out)
}

/// `git init` of `dir` (a no-op for an existing repository). Like the command, the template
/// directory comes from `$GIT_TEMPLATE_DIR` or `init.templateDir` (libgit2 reads only the
/// latter), so a template's hooks are copied into the new repository.
pub fn init_repo(dir: &Path) -> Result<(), String> {
    let mut opts = git2::RepositoryInitOptions::new();
    opts.mkpath(true).external_template(true);
    if let Some(template) = std::env::var_os("GIT_TEMPLATE_DIR").filter(|v| !v.is_empty()) {
        opts.template_path(Path::new(&template));
    }
    Repository::init_opts(dir, &opts)
        .map(|_| ())
        .map_err(|e| err("init", e))
}

/// Make sure commits in the repository at `dir` have an identity: when the user's git
/// configuration has no `user.name`, the repository gets PRISM's fallback name and email (the
/// later CLI commits and merges need one too).
pub fn ensure_identity(dir: &Path) -> Result<(), String> {
    let repo = Repository::open(dir).map_err(|e| err("open", e))?;
    let mut cfg = repo.config().map_err(|e| err("config", e))?;
    let has_name = cfg
        .get_string("user.name")
        .map(|n| !n.trim().is_empty())
        .unwrap_or(false);
    if !has_name {
        cfg.set_str("user.name", FALLBACK_NAME)
            .map_err(|e| err("config", e))?;
        cfg.set_str("user.email", FALLBACK_EMAIL)
            .map_err(|e| err("config", e))?;
    }
    Ok(())
}

/// The identity of a commit: the user's `user.name` / `user.email`, each falling back to
/// PRISM's.
fn signature(repo: &Repository) -> Result<Signature<'static>, String> {
    let cfg = repo.config().map_err(|e| err("config", e))?;
    let get = |key: &str, fallback: &str| {
        cfg.get_string(key)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| fallback.to_string())
    };
    Signature::now(
        &get("user.name", FALLBACK_NAME),
        &get("user.email", FALLBACK_EMAIL),
    )
    .map_err(|e| err("signature", e))
}

/// `git add -A` then `git commit -m message` of a repository PRISM just created: everything in
/// the folder that `.gitignore` (and the user's global ignore file) leaves in. No hooks run (a
/// repository PRISM just initialised has none). Returns the new commit id.
pub fn commit_all(dir: &Path, message: &str) -> Result<String, String> {
    if is_sparse(dir) {
        return commit_all_cli(dir, message);
    }
    let repo = Repository::open(dir).map_err(|e| err("open", e))?;
    let mut index = repo.index().map_err(|e| err("index", e))?;
    index
        .add_all(["*"], IndexAddOption::DEFAULT, None)
        .map_err(|e| err("add", e))?;
    // Paths that vanished since the index was last written (`add -A` drops them too).
    index.update_all(["*"], None).map_err(|e| err("add", e))?;
    index.write().map_err(|e| err("index", e))?;
    let tree_id = index.write_tree().map_err(|e| err("write-tree", e))?;
    let tree = repo.find_tree(tree_id).map_err(|e| err("tree", e))?;
    let parent = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
    if let Some(p) = &parent {
        if p.tree_id() == tree_id {
            return Err("git commit: nothing to commit".to_string());
        }
    }
    let sig = signature(&repo)?;
    let parents: Vec<&git2::Commit<'_>> = parent.iter().collect();
    let id = repo
        .commit(
            Some("HEAD"),
            &sig,
            &sig,
            &format!("{}\n", message.trim_end()),
            &tree,
            &parents,
        )
        .map_err(|e| err("commit", e))?;
    Ok(id.to_string())
}

/// [`commit_all`] for a sparse checkout: `git add -A` and `git commit` leave the paths outside the
/// sparse set alone (libgit2 would stage their deletion). Same identity fallback; hooks run, as
/// the repository is the user's, not one PRISM just created.
fn commit_all_cli(dir: &Path, message: &str) -> Result<String, String> {
    let (name, email) = {
        let repo = Repository::open(dir).map_err(|e| err("open", e))?;
        let sig = signature(&repo)?;
        (
            sig.name().unwrap_or(FALLBACK_NAME).to_string(),
            sig.email().unwrap_or(FALLBACK_EMAIL).to_string(),
        )
    };
    // `git add` exits 1 when a file lies outside the sparse set ("will not be updated in the
    // index"): the file stays untracked and out of the commit, the rest is staged.
    if let Err(e) = git_cli_ok(dir, &["add", "-A"]) {
        if !e.contains("sparse-checkout definition") {
            return Err(e);
        }
    }
    if git_cli(dir, &["diff", "--cached", "--quiet"])?
        .status
        .success()
    {
        return Err("git commit: nothing to commit".to_string());
    }
    let user_name = format!("user.name={name}");
    let user_email = format!("user.email={email}");
    let msg = format!("{}\n", message.trim_end());
    git_cli_ok(
        dir,
        &[
            "-c",
            &user_name,
            "-c",
            &user_email,
            "commit",
            "-q",
            "-m",
            &msg,
        ],
    )?;
    Ok(git_cli_ok(dir, &["rev-parse", "HEAD"])?.trim().to_string())
}

/// True when the repository at `dir` has a commit hook a `git commit` would run (`pre-commit`,
/// `prepare-commit-msg`, `commit-msg`, `post-commit`, from `core.hooksPath` or `.git/hooks`;
/// the `.sample` files do not count). libgit2 runs no hooks, so callers use the `git` command
/// line when this is true.
pub fn has_commit_hooks(dir: &Path) -> bool {
    let Ok(repo) = discover(dir) else {
        return false;
    };
    let hooks_dir = repo
        .config()
        .ok()
        .and_then(|c| c.get_path("core.hooksPath").ok())
        .unwrap_or_else(|| repo.commondir().join("hooks"));
    [
        "pre-commit",
        "prepare-commit-msg",
        "commit-msg",
        "post-commit",
    ]
    .iter()
    .any(|name| {
        let path = hooks_dir.join(name);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            path.metadata()
                .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        }
        #[cfg(not(unix))]
        {
            path.is_file()
        }
    })
}
